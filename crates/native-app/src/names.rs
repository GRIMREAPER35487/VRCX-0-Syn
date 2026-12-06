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
        cx.spawn(async move |cx| {
            let name = backend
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
                        Kind::Group => {
                            let input = vrcx_0_application::social::VrchatGroupProfileInput {
                                group_id: lookup,
                                include_roles: false,
                            };
                            h.groups().get(input).await.ok()?.data
                        }
                    };
                    let json: Value = serde_json::from_str(&data).ok()?;
                    json.get("name").and_then(Value::as_str).map(str::to_string)
                })
                .await
                .flatten();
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
