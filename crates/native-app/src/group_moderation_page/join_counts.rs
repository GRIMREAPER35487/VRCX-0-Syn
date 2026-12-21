//! `useGroupJoinRequestCounts.ts`: the pending join request count of each
//! group in the rail, kept for two minutes (`JOIN_REQUEST_COUNT_STALE_MS`)
//! as the web's query cache keeps it. The lookups go out through
//! `join_request_count`, which throttles them (at most three in flight,
//! rate limits retried with backoff).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{App, BorrowAppContext, Global};

/// `JOIN_REQUEST_COUNT_STALE_MS`.
const STALE: Duration = Duration::from_secs(2 * 60);

/// (current user, endpoint, group): the web's query key.
pub type Key = (String, String, String);

/// One group's count (`GroupJoinRequestCount` and its query state).
#[derive(Clone, Copy, Debug, Default)]
pub struct Entry {
    /// `None` until a lookup gave a list.
    pub count: Option<u32>,
    pub loading: bool,
    failed: bool,
    invalidated: bool,
    fetched_at: Option<Instant>,
}

impl Entry {
    /// Whether to look the count up: never looked up or marked stale, and,
    /// when the rail has just been opened, failed or older than [`STALE`].
    fn needs_fetch(&self, mounted: bool, now: Instant) -> bool {
        if self.loading {
            return false;
        }
        if self.invalidated {
            return true;
        }
        match self.fetched_at {
            None => true,
            Some(at) => mounted && (self.failed || now.saturating_duration_since(at) >= STALE),
        }
    }

    fn start(&mut self) {
        self.loading = true;
        self.invalidated = false;
    }

    /// `None`: the lookup failed, which keeps the count already shown.
    fn finish(&mut self, result: Option<Option<u32>>, now: Instant) {
        self.loading = false;
        self.fetched_at = Some(now);
        self.failed = result.is_none();
        if let Some(count) = result {
            self.count = count;
        }
    }
}

#[derive(Default)]
struct Cache(HashMap<Key, Entry>);

impl Global for Cache {}

/// The entry of `key`.
pub fn get(key: &Key, cx: &App) -> Entry {
    cx.try_global::<Cache>()
        .and_then(|c| c.0.get(key).copied())
        .unwrap_or_default()
}

/// Marks `key` as being looked up when it needs a lookup; the caller then
/// runs it and reports to [`finish`].
pub fn begin(key: &Key, mounted: bool, cx: &mut App) -> bool {
    let now = Instant::now();
    if !get(key, cx).needs_fetch(mounted, now) {
        return false;
    }
    cx.default_global::<Cache>()
        .0
        .entry(key.clone())
        .or_default()
        .start();
    true
}

pub fn finish(key: &Key, result: Option<Option<u32>>, cx: &mut App) {
    cx.default_global::<Cache>()
        .0
        .entry(key.clone())
        .or_default()
        .finish(result, Instant::now());
}

fn invalidate(cx: &mut App, matches: impl Fn(&Key) -> bool) {
    if !cx.has_global::<Cache>() {
        return;
    }
    cx.update_global::<Cache, _>(|cache, _| {
        for (key, entry) in cache.0.iter_mut() {
            if matches(key) {
                entry.invalidated = true;
            }
        }
    });
    cx.refresh_windows();
}

/// `invalidateGroupJoinRequestCount`.
pub fn invalidate_group(group_id: &str, cx: &mut App) {
    invalidate(cx, |key| key.2 == group_id);
}

/// `refresh`: every count of this user and endpoint.
pub fn invalidate_scope(user_id: &str, endpoint: &str, cx: &mut App) {
    invalidate(cx, |key| key.0 == user_id && key.1 == endpoint);
}

/// `canCountGroupJoinRequests`.
pub fn can_count(permissions: &[String]) -> bool {
    permissions.iter().any(|p| {
        p == "*"
            || super::perms::Tab::Requests
                .permissions()
                .contains(&p.as_str())
    })
}

/// `formatGroupJoinRequestCount`.
pub fn format_count(count: u32) -> String {
    if count > 99 {
        "99+".to_string()
    } else {
        count.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perms(list: &[&str]) -> Vec<String> {
        list.iter().map(|p| p.to_string()).collect()
    }

    #[test]
    fn counts_join_requests_only_where_invites_can_be_managed() {
        assert!(can_count(&perms(&["group-invites-manage"])));
        assert!(can_count(&perms(&["*"])));
        assert!(!can_count(&perms(&["group-members-manage"])));
    }

    #[test]
    fn caps_the_shown_count() {
        assert_eq!(format_count(3), "3");
        assert_eq!(format_count(99), "99");
        assert_eq!(format_count(100), "99+");
    }

    #[test]
    fn a_count_is_looked_up_again_when_stale_or_marked() {
        let now = Instant::now();
        let mut entry = Entry::default();
        assert!(entry.needs_fetch(false, now));
        entry.start();
        assert!(!entry.needs_fetch(true, now));
        entry.finish(Some(Some(2)), now);
        assert!(!entry.needs_fetch(true, now));
        assert!(entry.needs_fetch(true, now + STALE));
        assert!(!entry.needs_fetch(false, now + STALE));
        entry.invalidated = true;
        assert!(entry.needs_fetch(false, now));
    }

    #[test]
    fn a_failed_lookup_keeps_the_count_and_waits_for_the_next_opening() {
        let now = Instant::now();
        let mut entry = Entry::default();
        entry.finish(Some(Some(4)), now);
        entry.finish(None, now);
        assert_eq!(entry.count, Some(4));
        assert!(!entry.needs_fetch(false, now));
        assert!(entry.needs_fetch(true, now));
    }
}
