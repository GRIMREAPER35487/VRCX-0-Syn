//! World and group names for locations (`useLocationMetadata`'s world
//! profile and `groupProfileQueryOptions`): fetched once each through the
//! backend's caches, then kept for the session, unless a rename replaces one
//! or the request failed and is due again.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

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

/// How long after a failed request a drawn name is asked for again.
const RETRY_AFTER: Duration = Duration::from_secs(300);

/// Whether a response status says nothing about whether the thing exists.
fn transient(status: i32) -> bool {
    !(200..300).contains(&status) && status != 404
}

type Key = (u8, String);

#[derive(Clone, Copy)]
enum Kind {
    World,
    Group,
    /// A world's `thumbnailImageUrl`, filled by the world fetch.
    WorldThumb,
}

/// Cheap to clone (shared): the lookups, and when the failed ones failed.
#[derive(Clone, Default)]
pub struct Names(
    Rc<RefCell<HashMap<Key, Lookup>>>,
    Rc<RefCell<HashMap<Key, Instant>>>,
);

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

    /// The world's name if it is cached; never asks for it.
    pub fn known_world(&self, world_id: &str) -> Option<String> {
        self.known(Kind::World, world_id)
    }

    /// The group's name if it is cached; never asks for it.
    pub fn known_group(&self, group_id: &str) -> Option<String> {
        self.known(Kind::Group, group_id)
    }

    /// Asks for the names not asked for yet, a few at a time: each answer
    /// notifies the session, whose observers then ask for the next.
    pub fn fetch_unknown(
        &self,
        worlds: &[String],
        groups: &[String],
        session: &Entity<Session>,
        cx: &mut App,
    ) {
        const AT_ONCE: usize = 2;
        let pending = |found: &&Lookup| **found == Lookup::Pending;
        let mut running = self.0.borrow().values().filter(pending).count();
        let wanted = worlds
            .iter()
            .map(|id| (Kind::World, id))
            .chain(groups.iter().map(|id| (Kind::Group, id)));
        for (kind, id) in wanted {
            if running >= AT_ONCE {
                return;
            }
            if !id.is_empty() && !self.0.borrow().contains_key(&(kind as u8, id.clone())) {
                self.lookup(kind, id, session, cx);
                running += 1;
            }
        }
    }

    /// How many names are cached: grows as answers arrive.
    pub fn known_count(&self) -> usize {
        self.0
            .borrow()
            .values()
            .filter(|found| matches!(found, Lookup::Known(_)))
            .count()
    }

    fn known(&self, kind: Kind, id: &str) -> Option<String> {
        match self.0.borrow().get(&(kind as u8, id.to_string())) {
            Some(Lookup::Known(name)) => Some(name.clone()),
            _ => None,
        }
    }

    /// Replaces a world's name (a rename, or a fresher profile).
    pub fn set_world(&self, world_id: &str, name: &str, cx: &mut App) {
        self.set(Kind::World, world_id, name, cx);
    }

    /// Replaces a group's name.
    pub fn set_group(&self, group_id: &str, name: &str, cx: &mut App) {
        self.set(Kind::Group, group_id, name, cx);
    }

    fn set(&self, kind: Kind, id: &str, name: &str, cx: &mut App) {
        if id.is_empty() || name.is_empty() {
            return;
        }
        let key = (kind as u8, id.to_string());
        let next = Lookup::Known(name.to_string());
        self.1.borrow_mut().remove(&key);
        let previous = self.0.borrow_mut().insert(key, next.clone());
        if previous.is_some_and(|previous| previous != next) {
            cx.refresh_windows();
        }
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
        let found = self.0.borrow().get(&key).cloned();
        let retry = found == Some(Lookup::Missing)
            && self
                .1
                .borrow()
                .get(&key)
                .is_some_and(|failed| failed.elapsed() >= RETRY_AFTER);
        if let Some(found) = found.as_ref().filter(|_| !retry) {
            return found.clone();
        }
        let Some(backend) = session.read(cx).backend.clone() else {
            return found.unwrap_or(Lookup::Pending);
        };
        // A retry stays `Missing` while it runs; dropping the failure time
        // keeps it to one request.
        let shown = found.unwrap_or(Lookup::Pending);
        self.0.borrow_mut().insert(key.clone(), shown.clone());
        self.1.borrow_mut().remove(&key);
        let (cache, weak, lookup) = (self.0.clone(), session.downgrade(), id.to_string());
        let failures = self.1.clone();
        let thumb_key = (Kind::WorldThumb as u8, id.to_string());
        cx.spawn(async move |cx| {
            // `Err`: the request failed; `Ok(None)`: there is no such thing.
            let found = backend
                .call_async(move |h| async move {
                    let response = match kind {
                        Kind::World => {
                            let input = vrcx_0_runtime_host_desktop::local_data::WorldGetInput {
                                world_id: lookup,
                                force: false,
                                full: false,
                            };
                            h.local_data().world_get(input).await.map_err(|_| ())?
                        }
                        Kind::Group | Kind::WorldThumb => {
                            let input = vrcx_0_application::social::VrchatGroupProfileInput {
                                group_id: lookup,
                                include_roles: false,
                            };
                            h.groups().get(input).await.map_err(|_| ())?
                        }
                    };
                    if transient(response.status) {
                        return Err(());
                    }
                    let json: Option<Value> = serde_json::from_str(&response.data).ok();
                    Ok(json.map(|json| {
                        let text =
                            |k: &str| json.get(k).and_then(Value::as_str).map(str::to_string);
                        (text("name"), text("thumbnailImageUrl"))
                    }))
                })
                .await
                .unwrap_or(Err(()));
            if found.is_err() {
                failures.borrow_mut().insert(key.clone(), Instant::now());
            }
            let (name, thumb) = found.ok().flatten().unwrap_or((None, None));
            if let Some(url) = thumb.filter(|u| !u.is_empty()) {
                cache.borrow_mut().insert(thumb_key, Lookup::Known(url));
            }
            // A name set meanwhile (a rename) stays.
            if !matches!(cache.borrow().get(&key), Some(Lookup::Known(_))) {
                cache.borrow_mut().insert(
                    key,
                    match name {
                        Some(name) if !name.is_empty() => Lookup::Known(name),
                        _ => Lookup::Missing,
                    },
                );
            }
            let _ = weak.update(cx, |_, cx| cx.notify());
        })
        .detach();
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_answer_about_the_thing_is_kept() {
        assert!(!transient(200));
        assert!(!transient(404));
        assert!(transient(401));
        assert!(transient(429));
        assert!(transient(503));
    }
}
