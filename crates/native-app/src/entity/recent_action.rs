//! The recent action cooldown (`services/recentActionService.ts`): which
//! invites and friend requests the current user already sent to someone,
//! kept in the `VRCX_recentActions` storage key as `ownerId:userId:action`
//! to a millisecond timestamp. While `recentActionCooldownEnabled` is on, an
//! action done within `recentActionCooldownMinutes` is shown with a clock
//! beside it in the menus that offer it (`isActionRecent`).
//!
//! [`start`] loads the stored map once (the notification center's `install`
//! calls it); [`record`] is `recordRecentAction` and [`is_recent`] is
//! `isActionRecent`.

use std::collections::HashMap;

use gpui::{App, Entity, Global};
use serde_json::Value;

use crate::session::Session;

/// `STORAGE_KEYS.recentActions`.
pub const STORAGE_KEY: &str = "VRCX_recentActions";
/// `normalizeMinutes`' fallback.
const DEFAULT_MINUTES: i64 = 60;
/// `MINUTES_PER_DAY`.
const MAX_MINUTES: i64 = 1440;

/// `RecentActionType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    SendFriendRequest,
    RequestInvite,
    Invite,
    RequestInviteMessage,
    InviteMessage,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Action::SendFriendRequest => "Send Friend Request",
            Action::RequestInvite => "Request Invite",
            Action::Invite => "Invite",
            Action::RequestInviteMessage => "Request Invite Message",
            Action::InviteMessage => "Invite Message",
        }
    }
}

/// `normalizeMinutes`: 60 when not a number, else 1..=1440 (truncated).
pub fn normalize_minutes(value: Option<f64>) -> i64 {
    match value {
        Some(v) if v.is_finite() => (v.trunc() as i64).clamp(1, MAX_MINUTES),
        _ => DEFAULT_MINUTES,
    }
}

/// `actionKey`: `owner:user:action`, empty when either id is.
pub fn action_key(owner: &str, user: &str, action: Action) -> Option<String> {
    let (owner, user) = (owner.trim(), user.trim());
    (!owner.is_empty() && !user.is_empty()).then(|| format!("{owner}:{user}:{}", action.name()))
}

/// `readActions`: the stored object, its numeric values only.
pub fn parse_actions(raw: &str) -> HashMap<String, i64> {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(raw) else {
        return HashMap::new();
    };
    map.into_iter()
        .filter_map(|(key, value)| value.as_f64().map(|v| (key, v as i64)))
        .collect()
}

/// `isActionRecent`'s test: `now - timestamp < minutes`.
pub fn within_cooldown(timestamp: i64, now_ms: i64, minutes: i64) -> bool {
    now_ms - timestamp < minutes * 60_000
}

/// `recordRecentAction` on the map; entries past `max_minutes` are dropped
/// (`isActionRecent` removes an expired entry when it reads it).
pub fn record_into(actions: &mut HashMap<String, i64>, key: String, now_ms: i64, max_minutes: i64) {
    actions.retain(|_, at| within_cooldown(*at, now_ms, max_minutes.max(1)));
    actions.insert(key, now_ms);
}

#[derive(Default)]
struct Store {
    actions: HashMap<String, i64>,
}

impl Global for Store {}

/// Loads the stored actions. Call once with the session.
pub fn start(session: &Entity<Session>, cx: &mut App) {
    cx.set_global(Store::default());
    let session = session.clone();
    cx.spawn(async move |cx| {
        // The backend is there once the session has one.
        let backend = loop {
            let backend = cx.update(|cx| session.read(cx).backend.clone());
            if let Some(backend) = backend {
                break backend;
            }
            cx.background_executor()
                .timer(std::time::Duration::from_millis(500))
                .await;
        };
        let raw = backend
            .call(|h| h.storage_get(STORAGE_KEY))
            .await
            .flatten()
            .unwrap_or_default();
        let stored = parse_actions(&raw);
        cx.update(|cx| {
            // What was recorded before the read finished wins.
            let store = cx.default_global::<Store>();
            for (key, at) in stored {
                store.actions.entry(key).or_insert(at);
            }
        });
    })
    .detach();
}

/// `recordRecentAction(userId, actionType)`.
pub fn record(session: &Entity<Session>, user_id: &str, action: Action, cx: &mut App) {
    let (owner, backend) = {
        let s = session.read(cx);
        (s.user_id.to_string(), s.backend.clone())
    };
    let Some(key) = action_key(&owner, user_id, action) else {
        return;
    };
    let now = chrono::Utc::now().timestamp_millis();
    let store = cx.default_global::<Store>();
    record_into(&mut store.actions, key, now, MAX_MINUTES);
    let json = serde_json::to_string(&store.actions).unwrap_or_else(|_| "{}".into());
    if let Some(backend) = backend {
        cx.spawn(async move |_| {
            let _ = backend
                .call(move |h| h.storage_set(STORAGE_KEY.to_string(), json))
                .await;
        })
        .detach();
    }
}

/// `isActionRecent(userId, actionType)`: always false while the cooldown is
/// off.
pub fn is_recent(session: &Session, user_id: &str, action: Action, cx: &App) -> bool {
    if !session.pref_bool("recentActionCooldownEnabled", false) {
        return false;
    }
    let minutes = normalize_minutes(
        session
            .preferences
            .get("recentActionCooldownMinutes")
            .and_then(Value::as_f64),
    );
    let Some(key) = action_key(&session.user_id, user_id, action) else {
        return false;
    };
    let Some(timestamp) = cx
        .try_global::<Store>()
        .and_then(|store| store.actions.get(&key).copied())
    else {
        return false;
    };
    within_cooldown(timestamp, chrono::Utc::now().timestamp_millis(), minutes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutes_are_clamped_and_default_to_an_hour() {
        assert_eq!(normalize_minutes(None), 60);
        assert_eq!(normalize_minutes(Some(f64::NAN)), 60);
        assert_eq!(normalize_minutes(Some(0.)), 1);
        assert_eq!(normalize_minutes(Some(90.9)), 90);
        assert_eq!(normalize_minutes(Some(99999.)), 1440);
    }

    #[test]
    fn keys_need_both_ids() {
        assert_eq!(
            action_key(" usr_a ", "usr_b", Action::RequestInvite).as_deref(),
            Some("usr_a:usr_b:Request Invite")
        );
        assert_eq!(action_key("", "usr_b", Action::Invite), None);
        assert_eq!(action_key("usr_a", "  ", Action::Invite), None);
    }

    #[test]
    fn stored_maps_keep_numbers_only() {
        let map = parse_actions(r#"{"a:b:Invite": 1000, "c": "x", "d": null}"#);
        assert_eq!(map.len(), 1);
        assert_eq!(map["a:b:Invite"], 1000);
        assert!(parse_actions("not json").is_empty());
        assert!(parse_actions("[1]").is_empty());
    }

    #[test]
    fn the_cooldown_ends_after_the_minutes() {
        let minute = 60_000;
        assert!(within_cooldown(0, 59 * minute, 60));
        assert!(!within_cooldown(0, 60 * minute, 60));
        assert!(!within_cooldown(0, 61 * minute, 60));
    }

    #[test]
    fn recording_drops_entries_past_a_day() {
        let day = 1440 * 60_000;
        let mut actions = HashMap::from([("old".to_string(), 0), ("fresh".to_string(), day)]);
        record_into(&mut actions, "new".into(), day + 1, MAX_MINUTES);
        assert!(!actions.contains_key("old"));
        assert!(actions.contains_key("fresh"));
        assert_eq!(actions["new"], day + 1);
    }
}
