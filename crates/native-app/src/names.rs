//! World and group names for locations (`useLocationMetadata`'s world
//! profile and `groupProfileQueryOptions`): fetched once each through the
//! backend's caches, then kept for the session, unless a rename replaces one
//! or the request failed and is due again. A world's thumbnail is read again
//! after its profile is set anew.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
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

/// Whether a drawn thumbnail has to be asked for: never read, or read before
/// the world changed, or its failed request is due again.
fn thumb_due(entry: Option<&Lookup>, stale: bool, retry: bool) -> bool {
    match entry {
        None => true,
        Some(Lookup::Pending) => false,
        Some(Lookup::Known(_)) => stale,
        Some(Lookup::Missing) => stale || retry,
    }
}

/// Cheap to clone (shared): the lookups, when the failed ones failed, how
/// many names were replaced and the worlds whose thumbnail may be old.
#[derive(Clone, Default)]
pub struct Names(
    Rc<RefCell<HashMap<Key, Lookup>>>,
    Rc<RefCell<HashMap<Key, Instant>>>,
    Rc<Cell<usize>>,
    Rc<RefCell<HashSet<String>>>,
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
        if world_id.is_empty() {
            return None;
        }
        let key = (Kind::WorldThumb as u8, world_id.to_string());
        let entry = self.0.borrow().get(&key).cloned();
        let retry = self
            .1
            .borrow()
            .get(&key)
            .is_some_and(|failed| failed.elapsed() >= RETRY_AFTER);
        let stale = self.3.borrow().contains(world_id);
        // The name may be known without the thumbnail (`set_world`).
        if thumb_due(entry.as_ref(), stale, retry) {
            self.fetch(Kind::World, world_id, session, cx);
        }
        match self.0.borrow().get(&key) {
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
        let mut running = self
            .0
            .borrow()
            .iter()
            .filter(|((kind, _), found)| {
                *kind != Kind::WorldThumb as u8 && **found == Lookup::Pending
            })
            .count();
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

    /// How many names are cached plus how many were replaced: moves as
    /// answers and renames arrive.
    pub fn known_count(&self) -> usize {
        let known = self
            .0
            .borrow()
            .values()
            .filter(|found| matches!(found, Lookup::Known(_)))
            .count();
        known + self.2.get()
    }

    fn known(&self, kind: Kind, id: &str) -> Option<String> {
        match self.0.borrow().get(&(kind as u8, id.to_string())) {
            Some(Lookup::Known(name)) => Some(name.clone()),
            _ => None,
        }
    }

    /// Replaces a world's name (a rename, or a fresher profile). Its
    /// thumbnail is read again the next time it is drawn.
    pub fn set_world(&self, world_id: &str, name: &str, cx: &mut App) {
        self.set(Kind::World, world_id, name, cx);
        let thumb = (Kind::WorldThumb as u8, world_id.to_string());
        if self.0.borrow().contains_key(&thumb) {
            self.3.borrow_mut().insert(world_id.to_string());
        }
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
            self.2.set(self.2.get() + 1);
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
        self.fetch(kind, id, session, cx)
    }

    /// Asks the backend; what the name shows meanwhile is returned.
    fn fetch(&self, kind: Kind, id: &str, session: &Entity<Session>, cx: &mut App) -> Lookup {
        let key = (kind as u8, id.to_string());
        let found = self.0.borrow().get(&key).cloned();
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
        let world = matches!(kind, Kind::World);
        if world {
            self.3.borrow_mut().remove(id);
            self.1.borrow_mut().remove(&thumb_key);
            self.0
                .borrow_mut()
                .entry(thumb_key.clone())
                .or_insert(Lookup::Pending);
        }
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
            let failed = found.is_err();
            if failed {
                failures.borrow_mut().insert(key.clone(), Instant::now());
            }
            let (name, thumb) = found.ok().flatten().unwrap_or((None, None));
            if world {
                match thumb.filter(|u| !u.is_empty()) {
                    Some(url) => {
                        cache.borrow_mut().insert(thumb_key, Lookup::Known(url));
                    }
                    // A failed re-read keeps the picture already shown.
                    None => {
                        let mut cache = cache.borrow_mut();
                        if !failed || !matches!(cache.get(&thumb_key), Some(Lookup::Known(_))) {
                            cache.insert(thumb_key.clone(), Lookup::Missing);
                            if failed {
                                failures.borrow_mut().insert(thumb_key, Instant::now());
                            }
                        }
                    }
                }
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

    #[test]
    fn a_known_name_without_a_thumbnail_is_still_asked_for() {
        let known = Lookup::Known("url".into());
        assert!(thumb_due(None, false, false));
        assert!(!thumb_due(Some(&Lookup::Pending), true, true));
        assert!(!thumb_due(Some(&known), false, false));
        assert!(thumb_due(Some(&known), true, false));
        assert!(!thumb_due(Some(&Lookup::Missing), false, false));
        assert!(thumb_due(Some(&Lookup::Missing), false, true));
    }
}
