//! Fetching the graph (`useMutualFriendsGraphFetch.ts`,
//! `mutualGraphFetchService.ts`, `mutualGraphPersistenceRepository.ts`):
//! the runtime's fetch status, the snapshot read and the start, cancel and
//! per-friend refresh calls. Nothing here runs by itself; the page calls
//! these from the user's actions.

use serde_json::{json, Value};
use vrcx_0_contracts::mutual_graph::MutualGraphSnapshotOutput;

use crate::backend::Backend;

/// The runtime's `MutualGraphFetchStatus` as the page reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FetchStatus {
    pub run_id: u64,
    pub revision: u64,
    /// `idle`, `running`, `cancelling`, `completed`, `cancelled`, `error`.
    pub status: String,
    pub owner_user_id: String,
    pub total_friends: u32,
    pub processed_friends: u32,
    pub cancel_requested: bool,
    pub last_error: Option<String>,
}

impl FetchStatus {
    pub fn from_value(value: &Value) -> Option<Self> {
        let obj = value.as_object()?;
        let number = |k: &str| obj.get(k).and_then(Value::as_u64).unwrap_or(0);
        let text = |k: &str| {
            obj.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        Some(Self {
            run_id: number("runId"),
            revision: number("revision"),
            status: text("status"),
            owner_user_id: text("ownerUserId"),
            total_friends: number("totalFriends") as u32,
            processed_friends: number("processedFriends") as u32,
            cancel_requested: obj
                .get("cancelRequested")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            last_error: obj
                .get("lastError")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(String::from),
        })
    }

    /// `ACTIVE_STATUSES`.
    pub fn is_active(&self) -> bool {
        self.status == "running" || self.status == "cancelling"
    }

    /// `isNewerStatus`: later runs, then later revisions of the same run.
    pub fn is_newer_than(&self, run_id: u64, revision: u64) -> bool {
        self.run_id > run_id || (self.run_id == run_id && self.revision > revision)
    }

    /// `isCurrentUserFetch`.
    pub fn belongs_to(&self, user_id: &str) -> bool {
        self.owner_user_id.is_empty() || self.owner_user_id == user_id
    }
}

/// `MutualFriendsFetchProgress`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub is_fetching: bool,
    pub processed: u32,
    pub total: u32,
    pub cancel_requested: bool,
}

impl Progress {
    /// The `fetchProgress` memo for the signed-in user.
    pub fn of(status: &FetchStatus, user_id: &str) -> Self {
        let mine = status.belongs_to(user_id);
        Self {
            is_fetching: mine && status.is_active(),
            processed: if mine { status.processed_friends } else { 0 },
            total: if mine { status.total_friends } else { 0 },
            cancel_requested: status.cancel_requested || status.status == "cancelling",
        }
    }

    /// `FetchProgressPill`'s bar, 0..=100.
    pub fn percent(&self) -> u32 {
        if self.total == 0 {
            return 0;
        }
        (f64::from(self.processed) / f64::from(self.total) * 100.)
            .round()
            .min(100.) as u32
    }
}

/// What the page does about a status it has not handled yet
/// (the effect in `useMutualFriendsGraphFetch`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing to do.
    None,
    /// The run completed: reload the snapshot.
    Reload,
    /// The run failed: show this detail.
    Failed(Option<String>),
}

/// The outcome of `status` when the last handled run was `last_handled`.
pub fn outcome_of(status: &FetchStatus, user_id: &str, last_handled: u64) -> (Outcome, u64) {
    if !status.belongs_to(user_id) || status.run_id == 0 || status.run_id == last_handled {
        return (Outcome::None, last_handled);
    }
    match status.status.as_str() {
        "completed" => (Outcome::Reload, status.run_id),
        "cancelled" => (Outcome::None, status.run_id),
        "error" => (Outcome::Failed(status.last_error.clone()), status.run_id),
        _ => (Outcome::None, last_handled),
    }
}

/// `appMutualGraphSnapshotGet` (a local read).
pub async fn load_snapshot(
    backend: &Backend,
    user_id: String,
) -> Result<MutualGraphSnapshotOutput, String> {
    backend
        .call(move |h| {
            h.local_data()
                .mutual_graph_snapshot_get(user_id.trim().to_string())
        })
        .await
        .ok_or_else(|| "runtime stopped".to_string())?
        .map_err(|e| e.to_string())
}

/// `appMutualGraphFetchStart`: starts the runtime's rate-limited fetch for
/// the friends. Only called from the user's click.
pub async fn start_fetch(
    backend: &Backend,
    owner_user_id: String,
    endpoint: String,
    friend_ids: Vec<String>,
) -> Result<FetchStatus, String> {
    let input = json!({
        "ownerUserId": owner_user_id,
        "endpoint": endpoint,
        "friendIds": friend_ids,
    });
    backend
        .call(move |h| {
            let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
            let status = h
                .local_data()
                .mutual_graph_fetch_start(input)
                .map_err(|e| e.to_string())?;
            serde_json::to_value(status).map_err(|e| e.to_string())
        })
        .await
        .ok_or_else(|| "runtime stopped".to_string())?
        .and_then(|v| FetchStatus::from_value(&v).ok_or_else(|| "bad status".to_string()))
        .inspect(|status| super::context::record_fetch_started(status.run_id))
}

/// `appMutualGraphFetchCancel`.
pub async fn cancel_fetch(backend: &Backend, owner_user_id: String) -> Result<FetchStatus, String> {
    let input = json!({ "ownerUserId": owner_user_id });
    backend
        .call(move |h| {
            let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
            let status = h
                .local_data()
                .mutual_graph_fetch_cancel(input)
                .map_err(|e| e.to_string())?;
            serde_json::to_value(status).map_err(|e| e.to_string())
        })
        .await
        .ok_or_else(|| "runtime stopped".to_string())?
        .and_then(|v| FetchStatus::from_value(&v).ok_or_else(|| "bad status".to_string()))
}

/// `appMutualGraphFriendRefresh`: whether the friend's mutuals are
/// unavailable (`optedOut`).
pub async fn refresh_friend(
    backend: &Backend,
    owner_user_id: String,
    friend_id: String,
) -> Result<bool, String> {
    let input = json!({ "ownerUserId": owner_user_id, "friendId": friend_id });
    backend
        .call_async(move |h| async move {
            let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
            let out = h
                .local_data()
                .mutual_graph_friend_refresh(input)
                .await
                .map_err(|e| e.to_string())?;
            let value = serde_json::to_value(out).map_err(|e| e.to_string())?;
            Ok(value.get("status").and_then(Value::as_str) == Some("optedOut"))
        })
        .await
        .unwrap_or_else(|| Err("runtime stopped".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(run: u64, rev: u64, name: &str) -> FetchStatus {
        FetchStatus::from_value(&json!({
            "runId": run, "revision": rev, "status": name, "ownerUserId": "usr_a",
            "totalFriends": 10, "processedFriends": 4, "cancelRequested": false,
            "lastError": "boom"
        }))
        .unwrap()
    }

    #[test]
    fn parses_status_and_orders_revisions() {
        let s = status(2, 5, "running");
        assert!(s.is_active());
        assert_eq!((s.total_friends, s.processed_friends), (10, 4));
        assert!(s.is_newer_than(2, 4));
        assert!(s.is_newer_than(1, 99));
        assert!(!s.is_newer_than(2, 5));
        assert!(!s.is_newer_than(3, 0));
    }

    #[test]
    fn progress_follows_the_owner() {
        let s = status(1, 1, "cancelling");
        let mine = Progress::of(&s, "usr_a");
        assert!(mine.is_fetching && mine.cancel_requested);
        assert_eq!(mine.percent(), 40);
        let other = Progress::of(&s, "usr_b");
        assert!(!other.is_fetching);
        assert_eq!((other.processed, other.total), (0, 0));
        assert_eq!(other.percent(), 0);
    }

    #[test]
    fn outcomes_are_handled_once_per_run() {
        let done = status(3, 9, "completed");
        assert_eq!(outcome_of(&done, "usr_a", 2), (Outcome::Reload, 3));
        assert_eq!(outcome_of(&done, "usr_a", 3), (Outcome::None, 3));
        assert_eq!(outcome_of(&done, "usr_b", 2), (Outcome::None, 2));
        let failed = status(4, 1, "error");
        assert_eq!(
            outcome_of(&failed, "usr_a", 3),
            (Outcome::Failed(Some("boom".into())), 4)
        );
        let cancelled = status(5, 1, "cancelled");
        assert_eq!(outcome_of(&cancelled, "usr_a", 4), (Outcome::None, 5));
        let running = status(6, 1, "running");
        assert_eq!(outcome_of(&running, "usr_a", 5), (Outcome::None, 5));
    }
}
