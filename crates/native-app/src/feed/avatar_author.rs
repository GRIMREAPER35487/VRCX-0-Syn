//! `useAvatarImageInfo`: the avatar's name and author from its image URL
//! (`appFileMetadataGet`), fetched once per URL and only when the row did
//! not carry a name or an owner. The cache is per session endpoint, like
//! the TSX `cacheKey`; a pending URL is never requested twice.

use std::cell::RefCell;
use std::collections::HashMap;

use gpui::{App, Entity, Window};
use serde_json::Value;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;

use crate::entity::actions::{self, AvatarTarget};

use crate::session::Session;

#[derive(Clone)]
enum Lookup {
    Running,
    Ready { name: String, owner: String },
    Failed,
}

thread_local! {
    static CACHE: RefCell<HashMap<String, Lookup>> = RefCell::new(HashMap::new());
}

/// The resolved info (`AvatarImageInfo`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AvatarInfo {
    pub name: String,
    pub owner: String,
    /// `status === 'running'`.
    pub resolving: bool,
    /// `status === 'error'`.
    pub failed: bool,
}

/// `useAvatarImageInfo`: hints win and skip the request; otherwise the
/// file metadata is requested lazily and the windows refresh when it lands.
pub fn avatar_info(
    session: &Entity<Session>,
    image_url: &str,
    name: &str,
    owner: &str,
    cx: &App,
) -> AvatarInfo {
    let (name, owner, image_url) = (name.trim(), owner.trim(), image_url.trim());
    let hinted = AvatarInfo {
        name: name.to_string(),
        owner: owner.to_string(),
        ..Default::default()
    };
    if image_url.is_empty() || !name.is_empty() || !owner.is_empty() {
        return hinted;
    }
    let s = session.read(cx);
    let Some(backend) = s.backend.clone() else {
        return hinted;
    };
    let key = format!("{}\n{image_url}", s.endpoint.trim());
    let cached = CACHE.with(|c| c.borrow().get(&key).cloned());
    match cached {
        Some(Lookup::Ready { name, owner }) => {
            return AvatarInfo {
                name,
                owner,
                ..Default::default()
            }
        }
        Some(Lookup::Failed) => {
            return AvatarInfo {
                failed: true,
                ..Default::default()
            }
        }
        Some(Lookup::Running) => {
            return AvatarInfo {
                resolving: true,
                ..Default::default()
            }
        }
        None => {}
    }
    CACHE.with(|c| c.borrow_mut().insert(key.clone(), Lookup::Running));
    let url = image_url.to_string();
    cx.spawn(async move |cx| {
        let file = backend
            .call_async(move |h| async move { h.local_data().file_metadata_get(url).await })
            .await;
        let next = match file {
            Some(file) => {
                let file = file.unwrap_or_default();
                Lookup::Ready {
                    name: file.avatar_name.unwrap_or_default().trim().to_string(),
                    owner: file.owner_id.trim().to_string(),
                }
            }
            None => Lookup::Failed,
        };
        CACHE.with(|c| c.borrow_mut().insert(key, next));
        cx.refresh();
    })
    .detach();
    AvatarInfo {
        resolving: true,
        ..hinted
    }
}

/// What `openAvatarAuthorTarget` ended up doing.
enum Outcome {
    Failed,
    Avatar(Value, String),
    NoAuthor,
    Private,
    Author(String, String),
}

/// `openAvatarAuthorTarget` (`FeedAvatarInfoLine`): your own row opens your
/// current avatar; otherwise the avatar found by its image URL (the local
/// cache; the avatar search provider is not ported), else its author, with
/// the same warnings. `info` is what [`avatar_info`] resolved.
pub fn open_author(
    session: &Entity<Session>,
    image_url: &str,
    info: &AvatarInfo,
    user_id: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let image_url = image_url.trim().to_string();
    let user_id = user_id.trim().to_string();
    if image_url.is_empty() {
        return;
    }
    let (backend, current_user, own_id) = {
        let s = session.read(cx);
        (
            s.backend.clone(),
            s.current_user.clone(),
            s.user_id.to_string(),
        )
    };
    let text = |key: &str| {
        current_user
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let current_avatar = text("currentAvatar");
    if !user_id.is_empty() && own_id == user_id && !current_avatar.is_empty() {
        let title = [
            text("currentAvatarName"),
            text("avatarName"),
            info.name.clone(),
        ]
        .into_iter()
        .find(|v| !v.is_empty())
        .unwrap_or_default();
        actions::open_avatar(
            AvatarTarget {
                avatar_id: current_avatar,
                title,
                seed: None,
            },
            window,
            cx,
        );
        return;
    }
    let Some(backend) = backend else {
        return;
    };
    let (mut owner, mut name) = (info.owner.trim().to_string(), info.name.clone());
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let outcome = async {
            if owner.is_empty() {
                let url = image_url.clone();
                let file = backend
                    .call_async(move |h| async move { h.local_data().file_metadata_get(url).await })
                    .await
                    .ok_or(())?;
                if let Some(file) = file {
                    owner = file.owner_id.trim().to_string();
                    if let Some(avatar_name) = file.avatar_name.filter(|n| !n.is_empty()) {
                        name = avatar_name;
                    }
                }
            }
            // `findAvatarByImageUrl`: the cache, for a file id and a query.
            let file_id = vrcx_0_core::files::extract_file_id(&image_url);
            let query = if name.trim().is_empty() {
                file_id.clone().unwrap_or_default()
            } else {
                name.trim().to_string()
            };
            let found = if file_id.is_some() && query.chars().count() >= 3 {
                let url = image_url.clone();
                backend
                    .call(move |h| h.local_data().avatar_find_by_image_url(url).ok().flatten())
                    .await
                    .flatten()
                    .map(|r| r.into_value())
                    .filter(|a| {
                        a.get("id")
                            .and_then(Value::as_str)
                            .is_some_and(|id| !id.trim().is_empty())
                    })
            } else {
                None
            };
            Ok::<_, ()>(if let Some(avatar) = found {
                Outcome::Avatar(avatar, name.clone())
            } else if owner.is_empty() {
                Outcome::NoAuthor
            } else if owner == user_id {
                Outcome::Private
            } else {
                Outcome::Author(owner.clone(), name.clone())
            })
        }
        .await
        .unwrap_or(Outcome::Failed);
        let _ = handle.update(cx, |_, window, cx| match outcome {
            Outcome::Failed => {
                let text = t("view.feed.toast.failed_to_resolve_avatar_author", cx);
                actions::toast(ToastKind::Error, text, cx);
            }
            Outcome::Avatar(avatar, name) => {
                let id = avatar["id"].as_str().unwrap_or("").trim().to_string();
                let title = match avatar.get("name").and_then(Value::as_str) {
                    Some(n) if !n.is_empty() => n.to_string(),
                    _ => name,
                };
                actions::open_avatar(
                    AvatarTarget {
                        avatar_id: id,
                        title,
                        seed: Some(avatar),
                    },
                    window,
                    cx,
                );
            }
            Outcome::NoAuthor => {
                let text = t("view.feed.error.avatar_author_unavailable", cx);
                actions::toast(ToastKind::Warning, text, cx);
            }
            Outcome::Private => {
                let text = t("view.feed.error.avatar_is_private_or_not_found", cx);
                actions::toast(ToastKind::Warning, text, cx);
            }
            Outcome::Author(owner, name) => actions::open_user((owner, name), window, cx),
        });
    })
    .detach();
}
