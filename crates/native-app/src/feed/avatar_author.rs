//! `useAvatarImageInfo`: the avatar's name and author from its image URL
//! (`appFileMetadataGet`), fetched once per URL and only when the row did
//! not carry a name or an owner. The cache is per session endpoint, like
//! the TSX `cacheKey`; a pending URL is never requested twice.

use std::cell::RefCell;
use std::collections::HashMap;

use gpui::{App, Entity};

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
