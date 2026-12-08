//! World and group names for locations (`useLocationMetadata`'s world
//! profile and `groupProfileQueryOptions`): fetched once each through the
//! backend's caches, then kept for the session.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{App, Entity};
use serde_json::Value;

use crate::session::Session;

/// Where a name lookup stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    Pending,
    Known(String),
    Missing,
}

#[derive(Clone, Copy)]
enum Kind {
    World,
    Group,
    /// A world's `thumbnailImageUrl`, filled by the world fetch.
    WorldThumb,
}

/// Cheap to clone (shared).
#[derive(Clone, Default)]
pub struct Names(Rc<RefCell<HashMap<(u8, String), Lookup>>>);

impl Names {
    /// The world's name once known; the first call starts the fetch.
    pub fn world(&self, world_id: &str, session: &Entity<Session>, cx: &mut App) -> Option<String> {
        self.get(Kind::World, world_id, session, cx)
    }

    /// The group's name once known.
    pub fn group(&self, group_id: &str, session: &Entity<Session>, cx: &mut App) -> Option<String> {
        self.get(Kind::Group, group_id, session, cx)
    }

    /// The world's thumbnail once its profile is known (`useWorldSummaries`);
    /// the first call starts the fetch.
    pub fn world_thumbnail(
        &self,
        world_id: &str,
        session: &Entity<Session>,
        cx: &mut App,
    ) -> Option<String> {
        let _ = self.lookup(Kind::World, world_id, session, cx);
        match self
            .0
            .borrow()
            .get(&(Kind::WorldThumb as u8, world_id.to_string()))
        {
            Some(Lookup::Known(url)) => Some(url.clone()),
            _ => None,
        }
    }

    /// Records a world's name without a fetch (the harness fixture).
    #[cfg(feature = "harness")]
    pub(crate) fn seed_world(&self, world_id: &str, name: &str) {
        self.0.borrow_mut().insert(
            (Kind::World as u8, world_id.to_string()),
            Lookup::Known(name.to_string()),
        );
        self.0.borrow_mut().insert(
            (Kind::WorldThumb as u8, world_id.to_string()),
            Lookup::Missing,
        );
    }

    /// Records a group's name without a fetch (the harness fixture).
    #[cfg(feature = "harness")]
    pub(crate) fn seed_group(&self, group_id: &str, name: &str) {
        self.0.borrow_mut().insert(
            (Kind::Group as u8, group_id.to_string()),
            Lookup::Known(name.to_string()),
        );
    }

    /// The world name lookup: pending while fetching (the first call starts
    /// it), then known or missing.
    pub fn world_lookup(&self, world_id: &str, session: &Entity<Session>, cx: &mut App) -> Lookup {
        self.lookup(Kind::World, world_id, session, cx)
    }

    /// The group name lookup.
    pub fn group_lookup(&self, group_id: &str, session: &Entity<Session>, cx: &mut App) -> Lookup {
        self.lookup(Kind::Group, group_id, session, cx)
    }

    fn get(&self, kind: Kind, id: &str, session: &Entity<Session>, cx: &mut App) -> Option<String> {
        match self.lookup(kind, id, session, cx) {
            Lookup::Known(name) => Some(name),
            _ => None,
        }
    }

    fn lookup(&self, kind: Kind, id: &str, session: &Entity<Session>, cx: &mut App) -> Lookup {
        if id.is_empty() {
            return Lookup::Missing;
        }
        let key = (kind as u8, id.to_string());
        if let Some(found) = self.0.borrow().get(&key) {
            return found.clone();
        }
        self.0.borrow_mut().insert(key.clone(), Lookup::Pending);
        let Some(backend) = session.read(cx).backend.clone() else {
            return Lookup::Pending;
        };
        let (cache, weak, lookup) = (self.0.clone(), session.downgrade(), id.to_string());
        let thumb_key = (Kind::WorldThumb as u8, id.to_string());
        cx.spawn(async move |cx| {
            let found = backend
                .call_async(move |h| async move {
                    let data = match kind {
                        Kind::World => {
                            let input = vrcx_0_runtime_host_desktop::local_data::WorldGetInput {
                                world_id: lookup,
                                force: false,
                                full: false,
                            };
                            h.local_data().world_get(input).await.ok()?.data
                        }
                        Kind::Group | Kind::WorldThumb => {
                            let input = vrcx_0_application::social::VrchatGroupProfileInput {
                                group_id: lookup,
                                include_roles: false,
                            };
                            h.groups().get(input).await.ok()?.data
                        }
                    };
                    let json: Value = serde_json::from_str(&data).ok()?;
                    let text = |k: &str| json.get(k).and_then(Value::as_str).map(str::to_string);
                    Some((text("name"), text("thumbnailImageUrl")))
                })
                .await
                .flatten();
            let (name, thumb) = found.unwrap_or((None, None));
            if let Some(url) = thumb.filter(|u| !u.is_empty()) {
                cache.borrow_mut().insert(thumb_key, Lookup::Known(url));
            }
            cache.borrow_mut().insert(
                key,
                match name {
                    Some(name) if !name.is_empty() => Lookup::Known(name),
                    _ => Lookup::Missing,
                },
            );
            let _ = weak.update(cx, |_, cx| cx.notify());
        })
        .detach();
        Lookup::Pending
    }
}
