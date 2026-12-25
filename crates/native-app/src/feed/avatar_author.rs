//! `useAvatarImageInfo`: the avatar's name and author from its image URL
//! (`appFileMetadataGet`), fetched once per URL and only when the row did
//! not carry a name or an owner. The cache is per session endpoint, like
//! the TSX `cacheKey`; a pending URL is never requested twice.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{App, Entity, Window};
use serde_json::Value;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;

use crate::backend::Backend;
use crate::entity::actions::{self, AvatarTarget};
use crate::entity::json;
use crate::session::Session;

#[derive(Clone)]
enum Lookup {
    Running,
    Ready {
        name: String,
        owner: String,
    },
    /// The metadata request brought nothing back, at this time.
    Missing(Instant),
    Failed,
}

/// The backend's `FILE_RESOLVE_FAILURE_TTL`: how long it answers a failed
/// request with nothing before it asks VRChat again.
const RETRY_AFTER: Duration = Duration::from_secs(3600);

/// Whether a lookup that found nothing at `at` is asked for again.
fn retry_due(at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(at) >= RETRY_AFTER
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
        Some(Lookup::Missing(at)) if !retry_due(at, Instant::now()) => {
            return AvatarInfo::default()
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
        Some(Lookup::Missing(_)) | None => {}
    }
    CACHE.with(|c| c.borrow_mut().insert(key.clone(), Lookup::Running));
    let url = image_url.to_string();
    cx.spawn(async move |cx| {
        let file = backend
            .call_async(move |h| async move { h.local_data().file_metadata_get(url).await })
            .await;
        let next = match file {
            Some(Some(file)) => Lookup::Ready {
                name: file.avatar_name.unwrap_or_default().trim().to_string(),
                owner: file.owner_id.trim().to_string(),
            },
            Some(None) => Lookup::Missing(Instant::now()),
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

/// An avatar record with an id.
fn has_id(avatar: &Value) -> bool {
    !json::s(Some(avatar), "id").is_empty()
}

/// `avatarMatchesFileId`: the avatar has an id and its image or thumbnail
/// is the file.
fn matches_file_id(avatar: &Value, file_id: &str) -> bool {
    if !has_id(avatar) {
        return false;
    }
    ["imageUrl", "thumbnailImageUrl"].iter().any(|key| {
        let url = avatar.get(*key).and_then(Value::as_str).unwrap_or("");
        vrcx_0_core::files::extract_file_id(url).as_deref() == Some(file_id)
    })
}

/// `findAvatarByImageUrl`'s second half: the selected avatar search
/// provider's result for `query` whose image is the file. A disabled
/// database, a failed search or no match is `None`.
async fn provider_match(backend: &Backend, query: String, file_id: &str) -> Option<Value> {
    let results = backend
        .call_async(move |h| crate::dialogs::avatar::provider_search(h, query))
        .await?
        .ok()?;
    results.into_iter().find(|a| matches_file_id(a, file_id))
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
/// cache, then the avatar search provider), else its author, with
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
    let user = Some(&current_user);
    let current_avatar = json::s(user, "currentAvatar").to_string();
    if !user_id.is_empty() && own_id == user_id && !current_avatar.is_empty() {
        let title = [
            json::s(user, "currentAvatarName"),
            json::s(user, "avatarName"),
            info.name.as_str(),
        ]
        .into_iter()
        .find(|v| !v.is_empty())
        .unwrap_or_default()
        .to_string();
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
            // `findAvatarByImageUrl`: the cache, then the avatar search
            // provider, for a file id and a query.
            let file_id = vrcx_0_core::files::extract_file_id(&image_url);
            let query = if name.trim().is_empty() {
                file_id.clone().unwrap_or_default()
            } else {
                name.trim().to_string()
            };
            let found = match &file_id {
                Some(file_id) if query.chars().count() >= 3 => {
                    let url = image_url.clone();
                    let cached = backend
                        .call(move |h| h.local_data().avatar_find_by_image_url(url).ok().flatten())
                        .await
                        .flatten()
                        .map(|r| r.into_value())
                        .filter(has_id);
                    match cached {
                        Some(avatar) => Some(avatar),
                        None => provider_match(&backend, query.clone(), file_id).await,
                    }
                }
                _ => None,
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
                let id = json::s(Some(&avatar), "id").to_string();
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_missing_lookup_is_asked_again_after_the_backend_forgets_the_failure() {
        let at = Instant::now();
        assert!(!retry_due(at, at));
        assert!(!retry_due(at, at + RETRY_AFTER - Duration::from_secs(1)));
        assert!(retry_due(at, at + RETRY_AFTER));
    }

    #[test]
    fn an_avatar_matches_by_the_file_of_its_image_or_thumbnail() {
        let file = "file_6d8b7f8c-3c1f-4d5e-9d57-111111111111";
        let image = format!("https://api.vrchat.cloud/api/1/file/{file}/1/file");
        let other =
            "https://api.vrchat.cloud/api/1/file/file_00000000-0000-0000-0000-000000000000/1/file";
        let by_image = json!({ "id": "avtr_a", "imageUrl": image, "thumbnailImageUrl": other });
        let by_thumbnail = json!({ "id": "avtr_b", "imageUrl": other, "thumbnailImageUrl": image });
        let no_id = json!({ "imageUrl": image });
        let elsewhere = json!({ "id": "avtr_c", "imageUrl": other });
        assert!(matches_file_id(&by_image, file));
        assert!(matches_file_id(&by_thumbnail, file));
        assert!(!matches_file_id(&no_id, file));
        assert!(!matches_file_id(&elsewhere, file));
    }
}
