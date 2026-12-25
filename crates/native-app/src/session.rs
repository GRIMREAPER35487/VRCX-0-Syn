//! The signed-in session as the WebView's `runtimeStore` / `sessionStore`
//! track it: auto-login at start, then the runtime's
//! `authenticatedRuntimePhase` snapshots (friend and favorites baselines).

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{prelude::*, App, Context, Entity, SharedString, WindowAppearance};
use serde_json::Value;
use tokio::sync::mpsc;
use vrcx_0_contracts::game_log_query::{GameLogQuery, GameLogQueryOutput};
use vrcx_0_contracts::{resolve_config_key, ConfigWriteEntry};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::theme::{set_mode, Mode};

use crate::backend::{Backend, Event};
use crate::entity::json;
use crate::nav::{self, MenuItem};
use crate::revisions::{self, Topic};
use crate::roster::Roster;

#[derive(Default)]
pub struct Session {
    pub backend: Option<Backend>,
    /// `auth` startup task text: what the login is doing.
    pub auth: SharedString,
    /// The start-up auto-login is running (the login screen waits for it).
    pub auto_login: bool,
    pub user_id: SharedString,
    /// `authenticatedRuntimePhase.phase`.
    pub phase: SharedString,
    pub friend_count: usize,
    pub events: usize,
    /// The latest `AuthenticatedRuntimePhaseSnapshot`.
    pub phase_snapshot: Value,
    /// `vrcStatus.indicator` ("none" when all is well).
    pub vrc_indicator: String,
    /// `transport.websocketConnected`.
    pub ws_connected: bool,
    /// The transport generation of the socket that connected last (0 before
    /// the first); a new one means a reconnect.
    pub realtime_connection: u64,
    /// `gameState.isGameRunning` / `isSteamVRRunning`.
    pub game_running: bool,
    pub steamvr_running: bool,
    /// `AncillaryRuntimeSnapshot` (do-not-disturb, widgets, now playing...).
    pub ancillary: Value,
    /// `PreferencesSnapshot`.
    pub preferences: Value,
    /// The nav menu (`loadNavMenuModel`).
    pub nav: Vec<MenuItem>,
    /// Config: `navIsCollapsed`, `rightSidebarOpen`.
    pub nav_collapsed: bool,
    /// The stored `VRCX_customNavMenuLayoutList` and `VRCX_dashboardConfigs`
    /// (the nav menu is rebuilt from them).
    pub nav_layout_raw: String,
    pub dashboards_raw: String,
    /// `navWidth` (`normalizeNavWidth`; 0 until the config loads).
    pub nav_width: f32,
    /// `shellStore.notifiedMenus`: nav keys with a notification dot.
    pub notified_menus: Vec<String>,
    pub right_sidebar_open: bool,
    /// `rightSidebarWidth` (`clampSidePanelWidth`: 240..700, else 320).
    pub right_sidebar_width: f32,
    /// Config as stored: `VRCX_statusBarVisibility` (JSON),
    /// `VRCX_statusBarClockCount` and `VRCX_ZoomLevel` (the status bar
    /// parses them).
    pub status_bar_visibility: String,
    pub status_bar_clock_count: String,
    pub zoom_level: String,
    /// `friendRosterStore` + `favoriteStore`.
    pub roster: Roster,
    /// `favoriteGroupItems` of `useSidePanelTabData`: the favourite friend
    /// groups' key and label (remote, then `local:<id>`).
    pub favorite_group_items: Vec<(String, String)>,
    /// `auth.currentUserSnapshot` with realtime patches applied.
    pub current_user: Value,
    /// `auth.currentUserEndpoint`.
    pub endpoint: String,
    /// Bumped on every roster change (row caches key on it).
    pub roster_revision: u64,
    /// Bumped on each `favoritesChanged` event (favorites pages reload).
    pub favorites_revision: u64,
    /// The favourites baseline as the backend last sent it, before any
    /// `favoritesChanged` patch: a phase event repeating it keeps the patched
    /// copy in `phase_snapshot`.
    favorites_baseline_raw: Value,
    /// A remote change came without its details (`requiresRefresh`): the
    /// favorites page refetches the baseline (`pendingRemote`).
    pub favorites_remote_refresh_pending: bool,
    /// Which favorites page runs that refetch.
    pub(crate) favorites_refresh: crate::favorites::RefreshClaim,
    /// A local friend favorite or group changed: the baseline's copy is read
    /// again (`refreshLocalFavoritesForKinds`), by the latest request only.
    local_friends_stale: bool,
    local_friends_request: u64,
    /// `gameLog.currentLocation`: the instance the game is in.
    pub current_location: String,
    /// `groupInstances.instances.length` (the Groups tab count).
    pub group_instance_count: usize,
    /// Bumped when live feed entries arrive (`realtimeFeedProjection`).
    pub feed_revision: u64,
    /// Bumped by `addGameLogEvent`: a game log row was written, some (video
    /// plays) after their batch's `gameLogProjection`.
    pub game_log_rows: u64,
    /// World and group names for locations.
    pub names: crate::names::Names,
    /// `groupInstances.instances`: the cached instance records locations
    /// read names and closed flags from (`buildCachedInstanceMap`).
    pub group_instances: Vec<Value>,
    /// `groupInstances.groupOrder`, `.status` (`idle`, `loading`, `ready`,
    /// `error`) and `.error`.
    pub group_order: Vec<String>,
    pub group_instances_status: String,
    pub group_instances_error: String,
    /// Profile decoration templates (frames, nameplates, effects).
    pub decorations: crate::entity::decorations::Decorations,
    /// When each user's latest live `Online` feed entry was made (ms since
    /// the epoch), for `useRecentlyOnline`.
    pub online_at: std::collections::HashMap<String, f64>,
    /// `instanceJoinHistoryStore.joinedAtByLocation`: the first join (ms)
    /// per `world:instance` over the past week, from the game log.
    pub joined_at: std::collections::HashMap<String, f64>,
    /// `lastJoinedAtByLocation`.
    pub last_joined_at: std::collections::HashMap<String, f64>,
    /// Whose join history is loaded.
    join_history_user: String,
    /// What the status bar's connection and game segments read.
    pub status: StatusState,
    /// Bumped on `realtimeNotificationProjection`, a notification
    /// `realtimeEntryCorrection` and `realtimeProjectionSync`: the title
    /// bell and the Notifications page re-read their rows.
    pub notifications_revision: u64,
    /// `useVrcNotificationStore.unseenCount`, kept by the notification
    /// tracker (the dashboard's notification metric).
    pub notifications_unseen: usize,
    /// A projection asked for `clearNotificationMenuIfNoUnseen`; the title
    /// bell takes it once it has counted the unseen rows.
    pub notification_menu_clear: bool,
    /// `vrcNotificationStore.markAllSeenProgress`: set while "mark all as
    /// seen" runs, filled from `notificationMarkAllSeenProgress`.
    pub mark_all_progress: Option<MarkAllProgress>,
    /// `markAllSeenFailedIds`: the rows the last mark-all (or a single
    /// mark-read) could not sync to VRChat.
    pub mark_all_failed_ids: Vec<String>,
    /// Bumped on each `favoriteImportStatus` / `groupBanImportStatus` event
    /// (the latest payload is in `ancillary` under the event name).
    pub favorite_import_revision: u64,
    pub group_ban_import_revision: u64,
    /// `handleAuthSessionExpired`'s pending run: the user and the `auth`
    /// startup text to restore on `unchanged`.
    expiry: Option<(String, SharedString)>,
    /// The sign-in failure the login page shows (`failed`).
    pub auth_failure: SharedString,
    /// `lastPrintCleanupWarning`: a repeated cleanup warning toasts once.
    last_print_cleanup_warning: Option<String>,
    /// `lastPresentedFailure`: the integration API start failure last
    /// toasted (key and time), so a repeat within 5 s is dropped.
    last_integration_failure: Option<(String, f64)>,
    /// `lastDebugLoggingCheckId`.
    last_debug_logging_check: u64,
    /// `FriendProfileLoadHost`'s `notifiedRunRef`.
    friend_profile_notified_run: u64,
    /// `friendRosterStore.loadStatus === 'error'` with its `detail`: the
    /// friends step is waiting to retry after a failure.
    pub roster_error: Option<String>,
    /// The label of the instance the queue just said is ready; the event
    /// loop turns it into the "ready to join" toast.
    queue_ready_label: Option<String>,
    /// Bumped each time a user is signed in or replaced (caches of the
    /// saved accounts key on it).
    pub sign_ins: u64,
    /// The last user signed in, kept after signing out.
    last_account: String,
    /// Another account was signed in: the event loop tells the pages.
    account_changed: bool,
    /// A friend projection wrote friend log rows: the event loop bumps the
    /// topic.
    friend_log_changed: bool,
    /// The notification layout and language `nav` was built for.
    nav_key: (bool, &'static str),
}

/// `runtimeStore`'s `transport`, `vrcStatus`, `gameState` and
/// `instanceQueue` fields the status bar segments read. Times are ms since
/// the epoch, 0 when unset.
#[derive(Default, Clone)]
pub struct StatusState {
    pub vrc_status: String,
    pub vrc_summary: String,
    pub vrc_last_fetched_ms: f64,
    pub vrc_refreshing: bool,
    pub vrc_error: String,
    /// `transport.interrupted` / `retryWaiting` / `retryAt` / `lastError` /
    /// `outageStartedAt` / `lastConnectedAt`.
    pub interrupted: bool,
    pub retry_waiting: bool,
    pub retry_at_ms: f64,
    pub last_error: String,
    pub outage_started_ms: f64,
    pub last_connected_ms: f64,
    /// `gameState.lastGameStartedAt` / `currentLocationStartedAt` /
    /// `currentWorldId` / `currentWorldName` / `lastGameLogAt` /
    /// `lastGameLogType`.
    pub game_started_ms: f64,
    pub location_started_ms: f64,
    pub world_id: String,
    pub world_name: String,
    pub last_game_log_ms: f64,
    pub last_game_log_type: String,
    pub queue: InstanceQueue,
}

/// `runtimeStore.instanceQueue`.
#[derive(Default, Clone)]
pub struct InstanceQueue {
    pub active: bool,
    pub instance_location: String,
    pub position: i64,
    pub queue_size: i64,
    pub label: String,
    pub updated_ms: f64,
}

/// `Date.now()`.
pub fn now_ms() -> f64 {
    vrcx_0_native_kit::dates::now_ms() as f64
}

/// `normalizeNavWidth`: 64..480, else 240.
pub fn normalize_nav_width(width: Option<f32>) -> f32 {
    match width {
        Some(w) if w.is_finite() => w.round().clamp(64., 480.),
        _ => 240.,
    }
}

/// `clampSidePanelWidth`.
pub fn clamp_side_panel_width(width: Option<f32>) -> f32 {
    match width {
        Some(w) if w.is_finite() => w.clamp(240., 700.),
        _ => 320.,
    }
}

/// `instanceLocationKey`: `world:instance` for a real instance.
pub fn instance_location_key(location: &str) -> Option<String> {
    vrcx_0_core::location::instance_parts(location)
        .map(|(world_id, instance_id)| format!("{world_id}:{instance_id}"))
}

/// `handleGameClientEvent`: a `notification` becomes a toast (title, message
/// as the description). The other kinds have no native surface.
fn game_client_toast(payload: &Value, cx: &mut App) {
    if payload.get("kind").and_then(Value::as_str) != Some("notification") {
        return;
    }
    let Some(note) = payload.get("payload") else {
        return;
    };
    let text = |k: &str| note.get(k).and_then(Value::as_str).unwrap_or_default();
    let (kind, title, message) = (toast_kind(text("level")), text("title"), text("message"));
    if let Some(toaster) = cx
        .try_global::<crate::entity::actions::EntityActions>()
        .and_then(|a| a.toaster.clone())
    {
        toaster.update(cx, |toaster, cx| {
            toaster.add(
                kind,
                title.to_string(),
                Some(message).filter(|m| !m.is_empty()),
                cx,
            );
        });
    }
}

/// `handleDebugLoggingOutcome`: whether a `gameClientEvent` is a new
/// `needsUserAction` outcome (each check id is handled once).
fn debug_logging_needs_alert(last_check: &mut u64, payload: &Value) -> bool {
    if payload.get("kind").and_then(Value::as_str) != Some("debugLoggingOutcome") {
        return false;
    }
    let Some(outcome) = payload.get("payload") else {
        return false;
    };
    let check = outcome.get("checkId").and_then(Value::as_u64).unwrap_or(0);
    if check <= *last_check {
        return false;
    }
    *last_check = check;
    if outcome.get("kind").and_then(Value::as_str) != Some("needsUserAction") {
        return false;
    }
    if let Some(error) = outcome.get("error").and_then(Value::as_str) {
        tracing::error!("Failed to enable VRChat debug logging: {error}");
    }
    true
}

/// The alert telling the user to turn on VRChat's debug logging.
fn debug_logging_alert(cx: &mut App) {
    let options = crate::entity::modal::Confirm {
        title: t("message.gamelog.debug_logging_title", cx).to_string(),
        description: t("message.gamelog.debug_logging_description", cx).to_string(),
        ..Default::default()
    };
    // The main window, in front or not: VRChat usually is.
    let shown = crate::platform::main_window::current(cx).is_some_and(|handle| {
        handle
            .update(cx, |_, window, cx| {
                crate::entity::modal::confirm(options, |_, _, _| {}, window, cx);
            })
            .is_ok()
    });
    DEBUG_LOGGING_ALERT_PENDING.store(!shown, Ordering::Release);
}

/// The alert came while background mode had no window.
static DEBUG_LOGGING_ALERT_PENDING: AtomicBool = AtomicBool::new(false);

/// Shows [`debug_logging_alert`] in a main window that was just built, if it
/// came while there was none.
pub fn show_pending_debug_logging_alert(cx: &mut App) {
    if DEBUG_LOGGING_ALERT_PENDING.swap(false, Ordering::AcqRel) {
        debug_logging_alert(cx);
    }
}

/// `toast.add({ type: level })`.
fn toast_kind(level: &str) -> ToastKind {
    match level {
        "success" => ToastKind::Success,
        "error" => ToastKind::Error,
        "warning" => ToastKind::Warning,
        "info" => ToastKind::Info,
        _ => ToastKind::Plain,
    }
}

/// `notifyNotificationMenu`: a v2 notification that is not explicitly
/// unseen leaves the menu alone.
fn notification_notifies_menu(notification: &Value) -> bool {
    let v2 = notification.get("version").and_then(Value::as_i64) == Some(2);
    !v2 || notification.get("seen").and_then(Value::as_bool) == Some(false)
}

/// A toast: kind, i18n key and its `{{name}}` values.
type ToastSpec = (ToastKind, &'static str, Vec<(&'static str, String)>);

/// What `showPrintCleanupToast` shows for a `printsAutoCleanup` event: the
/// toast kind, the i18n key and its params. `last` is
/// `lastPrintCleanupWarning`: a warning that repeats is not shown again.
fn print_cleanup_outcome(last: &mut Option<String>, payload: &Value) -> Option<ToastSpec> {
    let number = |k: &str| payload.get(k).and_then(Value::as_i64).unwrap_or(0);
    let warning = payload.get("warning").and_then(Value::as_str);
    // `printCleanupWarningMessageKey`: only `too_many_favorites` is known.
    if warning == Some("too_many_favorites") {
        if last.as_deref() == warning {
            return None;
        }
        *last = warning.map(str::to_string);
        return Some((
            ToastKind::Warning,
            "view.tools.prints_favorites.warning.too_many_favorites_event",
            vec![("remaining", number("remaining").to_string())],
        ));
    }
    *last = None;
    (number("deleted") > 0).then(|| {
        (
            ToastKind::Success,
            "view.tools.prints_favorites.cleanup_deleted",
            vec![
                ("count", number("deleted").to_string()),
                ("remaining", number("remaining").to_string()),
            ],
        )
    })
}

/// `presentStartFailure`'s dedupe key and the reason's i18n key.
fn integration_failure(payload: &Value) -> (String, &'static str, i64) {
    let port = payload.get("port").and_then(Value::as_i64).unwrap_or(0);
    let reason = payload.get("reason").and_then(Value::as_str).unwrap_or("");
    let key = format!("{reason}:{port}");
    let reason_key = if reason == "portInUse" {
        "view.settings.integrations.integration_api.port_in_use"
    } else {
        "view.settings.integrations.integration_api.bind_failed"
    };
    (key, reason_key, port)
}

/// `shouldApplyFriendProfileLoadStatusPayload`: a status older than the
/// latest (an older run, a terminal run, an earlier phase) is dropped.
fn friend_profile_status_applies(latest: Option<&Value>, payload: &Value) -> bool {
    let Some(latest) = latest.filter(|v| v.is_object()) else {
        return true;
    };
    let run = |v: &Value| v.get("runId").and_then(Value::as_u64).unwrap_or(0);
    let phase = |v: &Value| match v.get("status").and_then(Value::as_str) {
        Some("running") => 1,
        Some("cancelling") => 2,
        Some("completed" | "cancelled") => 3,
        _ => 0,
    };
    match run(payload).cmp(&run(latest)) {
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Equal => phase(latest) < 3 && phase(payload) >= phase(latest),
    }
}

/// What `FriendProfileLoadHost` toasts for a status: once per run, a
/// success with the loaded count (none when nothing loaded) or the
/// cancellation warning. `notified` is `notifiedRunRef`.
fn friend_profile_outcome(notified: &mut u64, payload: &Value) -> Option<ToastSpec> {
    let run = payload.get("runId").and_then(Value::as_u64).unwrap_or(0);
    if run == 0 || *notified == run {
        return None;
    }
    match payload.get("status").and_then(Value::as_str) {
        Some("completed") => {
            *notified = run;
            let loaded = payload.get("loaded").and_then(Value::as_u64).unwrap_or(0);
            (loaded > 0).then(|| {
                (
                    ToastKind::Success,
                    "view.friends.dynamic.loaded_value_friend_profiles",
                    vec![("value", loaded.to_string())],
                )
            })
        }
        Some("cancelled") => {
            *notified = run;
            Some((
                ToastKind::Warning,
                "view.friend_list.success.friend_detail_loading_cancelled",
                Vec::new(),
            ))
        }
        _ => None,
    }
}

/// `shouldNotifyInstanceClosed`: no filters, or one for `instance.closed`.
fn instance_closed_enabled(filters: &str) -> bool {
    let list: Vec<String> = serde_json::from_str(filters).unwrap_or_default();
    list.is_empty() || list.iter().any(|f| f == "instance.closed")
}

/// `epochMs`: a number, or a date string, as ms; 0 when neither.
fn epoch_ms(value: &Value) -> f64 {
    let ms = match value {
        Value::Number(n) => n.as_f64().unwrap_or(0.),
        Value::String(text) => vrcx_0_native_kit::dates::parse_date(text)
            .map(|ts| ts.as_millisecond() as f64)
            .unwrap_or(0.),
        _ => 0.,
    };
    if ms.is_finite() && ms > 0. {
        ms
    } else {
        0.
    }
}

/// A join's `world:instance` key and its time in ms; none for a place that
/// is not a real instance or an unset time.
fn instance_join(location: &str, joined_at: &Value) -> Option<(String, f64)> {
    let key = instance_location_key(location)?;
    let epoch = epoch_ms(joined_at);
    (epoch != 0.).then_some((key, epoch))
}

/// The toast title for a failed config read or write: the error's own
/// message, else the `failure_key` text.
fn failure_title(message: String, failure_key: &str, cx: &App) -> String {
    if message.trim().is_empty() {
        t(failure_key, cx).to_string()
    } else {
        message
    }
}

/// `MarkAllSeenProgress`.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct MarkAllProgress {
    pub total: u32,
    pub done: u32,
    pub active_id: String,
    pub queued_ids: Vec<String>,
}

/// `MarkAllSeenRowState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkAllRowState {
    Queued,
    Active,
    Failed,
}

/// Keeps what the profile endpoint gave (bio, links, banner) when the
/// signed-in user's record is replaced by a newer one without it.
fn keep_profile_fields(before: &Value, user: &mut Value) {
    if before.get("id") != user.get("id") {
        return;
    }
    let Some(user) = user.as_object_mut() else {
        return;
    };
    for key in crate::dialogs::user::PROFILE_ENDPOINT_FIELDS {
        if let (None, Some(value)) = (user.get(key), before.get(key)) {
            user.insert(key.into(), value.clone());
        }
    }
}

impl Session {
    /// `startMarkAllSeen`.
    pub fn start_mark_all(&mut self) {
        self.mark_all_progress = Some(MarkAllProgress::default());
        self.mark_all_failed_ids.clear();
    }

    /// `finishMarkAllSeen`.
    pub fn finish_mark_all(&mut self, failed_ids: Vec<String>) {
        self.mark_all_progress = None;
        self.mark_all_failed_ids = failed_ids;
    }

    /// `flagReadFailure`.
    pub fn flag_read_failure(&mut self, id: &str) {
        self.mark_all_failed_ids.retain(|f| f != id);
        self.mark_all_failed_ids.push(id.to_string());
    }

    /// `selectMarkAllSeenRowState`.
    pub fn mark_all_row_state(&self, id: &str) -> Option<MarkAllRowState> {
        if id.is_empty() {
            return None;
        }
        if let Some(progress) = &self.mark_all_progress {
            if progress.active_id == id {
                return Some(MarkAllRowState::Active);
            }
            if progress.queued_ids.iter().any(|q| q == id) {
                return Some(MarkAllRowState::Queued);
            }
        }
        self.mark_all_failed_ids
            .iter()
            .any(|f| f == id)
            .then_some(MarkAllRowState::Failed)
    }

    /// `updateMarkAllSeenProgress`: only while a mark-all is running.
    fn apply_mark_all_progress(&mut self, payload: &Value) {
        if self.mark_all_progress.is_none() {
            return;
        }
        let count = |key: &str| payload.get(key).and_then(Value::as_u64).unwrap_or(0) as u32;
        self.mark_all_progress = Some(MarkAllProgress {
            total: count("total"),
            done: count("done"),
            active_id: payload
                .get("activeId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            queued_ids: payload
                .get("queuedIds")
                .and_then(Value::as_array)
                .map(|ids| {
                    ids.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        });
    }
}

impl Session {
    /// `recordInstanceJoin`: keeps the first and the last join.
    pub fn record_instance_join(&mut self, location: &str, joined_at: &Value) {
        let Some((key, epoch)) = instance_join(location, joined_at) else {
            return;
        };
        let first = self.joined_at.entry(key.clone()).or_insert(epoch);
        *first = first.min(epoch);
        let last = self.last_joined_at.entry(key).or_insert(epoch);
        *last = last.max(epoch);
    }

    /// `loadInstanceJoinHistory`: once per signed-in user, the past week's
    /// joins (`getInstanceJoinHistory`), then the current instance's.
    fn load_join_history(&mut self, cx: &mut Context<Self>) {
        let user = self.user_id.to_string();
        if user.is_empty() || user == self.join_history_user {
            return;
        }
        self.join_history_user = user.clone();
        let Some(backend) = self.backend.clone() else {
            return;
        };
        let user_read = user.clone();
        cx.spawn(async move |this, cx| {
            // `new Date(Date.now() - 604800000).toJSON()`.
            let since = (chrono::Utc::now() - chrono::Duration::days(7))
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let rows = backend
                .call(move |h| {
                    h.local_data()
                        .game_log_query(GameLogQuery::InstanceJoinHistory {
                            user_id: user,
                            created_at: since,
                        })
                        .ok()
                })
                .await
                .flatten();
            let Some(GameLogQueryOutput::InstanceJoinHistory(rows)) = rows else {
                return;
            };
            let _ = this.update(cx, |s, cx| {
                // Signed out or switched while it was read.
                if s.join_history_user != user_read {
                    return;
                }
                // `setInstanceJoinHistory` keeps the earliest per key.
                let mut joined = std::collections::HashMap::new();
                for row in rows {
                    let Some((key, epoch)) =
                        instance_join(&row.location, &Value::String(row.created_at))
                    else {
                        continue;
                    };
                    let first = joined.entry(key).or_insert(epoch);
                    *first = f64::min(*first, epoch);
                }
                s.joined_at = joined;
                cx.notify();
            });
        })
        .detach();
    }

    /// Records live `Online` entries for `useRecentlyOnline`.
    fn note_online_entries(&mut self, payload: &Value) {
        let Some(upserts) = payload.get("upserts").and_then(Value::as_array) else {
            return;
        };
        for upsert in upserts {
            let Some(entry) = upsert.get("entry") else {
                continue;
            };
            if entry.get("type").and_then(Value::as_str) != Some("Online") {
                continue;
            }
            let user = entry.get("userId").and_then(Value::as_str).unwrap_or("");
            let at = entry
                .get("created_at")
                .and_then(Value::as_str)
                .and_then(vrcx_0_native_kit::dates::parse_date)
                .map(|ts| ts.as_millisecond() as f64);
            if let (false, Some(at)) = (user.is_empty(), at) {
                let latest = self.online_at.entry(user.to_string()).or_insert(at);
                *latest = latest.max(at);
            }
        }
    }

    /// How much longer `user_id` counts as just come online
    /// (`useRecentlyOnline`).
    pub fn recently_online(&self, user_id: &str) -> Option<std::time::Duration> {
        crate::entity::user::recently_online(self.online_at.get(user_id).copied(), now_ms())
    }

    /// `setFavoritesSnapshot`: the roster's favourites and the group labels.
    /// The favourites baseline snapshot with the `favoritesChanged` patches
    /// made since it arrived (`useFavoriteStore`).
    pub fn favorites_snapshot(&self) -> Option<Value> {
        self.phase_snapshot
            .pointer("/favoritesBaseline/snapshot")
            .filter(|v| v.is_object())
            .cloned()
    }

    /// A favourites baseline fetched again (the favorites page's refresh,
    /// `bootstrapFavorites`): it replaces the copy every reader uses, with
    /// the renamed groups and moved favourites the patches can't carry.
    pub fn replace_favorites_baseline(&mut self, snapshot: &Value) {
        self.favorites_baseline_raw = snapshot.clone();
        if !self.phase_snapshot.is_object() {
            self.phase_snapshot = Value::Object(Default::default());
        }
        if let Some(phase) = self.phase_snapshot.as_object_mut() {
            phase.insert(
                "favoritesBaseline".into(),
                serde_json::json!({ "snapshot": snapshot }),
            );
        }
        self.apply_favorites_snapshot(snapshot);
        self.favorites_revision += 1;
    }

    /// `handleFavoritesChangedEvent`: remote changes patch the favourites
    /// baseline (`applyFavoriteChange`); one that came without its details
    /// marks the baseline for a refetch (`bumpRevision`'s `pendingRemote`).
    fn apply_favorites_changed(&mut self, payload: &Value) {
        let owner = payload
            .get("ownerUserId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if owner.is_empty() || owner != self.user_id.trim() {
            return;
        }
        let flag = |key: &str| payload.get(key).and_then(Value::as_bool).unwrap_or(false);
        let unknown = payload.get("kind").and_then(Value::as_str) == Some("unknown");
        if flag("requiresRefresh") && (flag("remote") || unknown) {
            self.favorites_remote_refresh_pending = true;
            self.favorites_refresh.ask();
        }
        self.local_friends_stale |= flag("local")
            && (unknown || payload.get("kind").and_then(Value::as_str) == Some("friend"));
        let Some(changes) = payload.get("changes").and_then(Value::as_array) else {
            return;
        };
        let Some(snapshot) = self
            .phase_snapshot
            .pointer_mut("/favoritesBaseline/snapshot")
            .filter(|v| v.is_object())
        else {
            return;
        };
        let mut changed = false;
        for change in changes {
            changed |=
                vrcx_0_application::favorites::apply_remote_favorite_change(snapshot, change);
        }
        if changed {
            let snapshot = snapshot.clone();
            self.apply_favorites_snapshot(&snapshot);
        }
    }

    /// Reads the local friend favorites again after one changed.
    fn refresh_local_friends(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.local_friends_stale) {
            return;
        }
        let Some(backend) = self.backend.clone() else {
            return;
        };
        self.local_friends_request += 1;
        let request = self.local_friends_request;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(|h| {
                    h.local_data()
                        .favorite_snapshot(vrcx_0_core::FavoriteEntityKind::Friend)
                })
                .await;
            let local = match result {
                Some(Ok(local)) => local,
                Some(Err(error)) => {
                    tracing::warn!("local friend favorites refresh failed: {error}");
                    return;
                }
                None => return,
            };
            let _ = this.update(cx, |s, cx| {
                if s.local_friends_request == request {
                    s.set_local_friends(&local);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `setLocalFavoritesForKind('friend', …)`: the local groups and their
    /// members (newest first) replace those of the favourites baseline.
    fn set_local_friends(&mut self, local: &vrcx_0_application::favorites::LocalFavoriteSnapshot) {
        let Some(snapshot) = self
            .phase_snapshot
            .pointer_mut("/favoritesBaseline/snapshot")
            .and_then(Value::as_object_mut)
        else {
            return;
        };
        let mut members: serde_json::Map<String, Value> = local
            .groups
            .iter()
            .map(|group| (group.id.to_string(), Value::Array(Vec::new())))
            .collect();
        for row in &local.favorites {
            let id = row.user_id.as_deref().unwrap_or_default().trim();
            let bucket = members
                .get_mut(&row.group_id.to_string())
                .and_then(Value::as_array_mut);
            if let Some(bucket) = bucket.filter(|_| !id.is_empty()) {
                if !bucket.iter().any(|member| member == id) {
                    bucket.insert(0, id.into());
                }
            }
        }
        snapshot.insert("localFriendFavorites".into(), Value::Object(members));
        snapshot.insert(
            "localFriendFavoriteGroups".into(),
            serde_json::to_value(&local.groups).unwrap_or_default(),
        );
        let snapshot = Value::Object(snapshot.clone());
        self.apply_favorites_snapshot(&snapshot);
        self.favorites_revision += 1;
    }

    pub fn apply_favorites_snapshot(&mut self, snapshot: &Value) {
        self.roster.apply_favorites(snapshot);
        let text = |g: &Value, k: &str| json::s(Some(g), k).to_string();
        let list = |k: &str| -> Vec<Value> {
            snapshot
                .get(k)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        let mut items = Vec::new();
        for g in list("favoriteFriendGroups") {
            let key = text(&g, "key");
            let label = [text(&g, "displayName"), text(&g, "name"), key.clone()]
                .into_iter()
                .find(|l| !l.is_empty())
                .unwrap_or_default();
            items.push((key, label));
        }
        for g in list("localFriendFavoriteGroups") {
            let id = match g.get("id") {
                Some(Value::String(s)) => s.trim().to_string(),
                Some(Value::Number(n)) => n.to_string(),
                _ => String::new(),
            };
            items.push((format!("local:{id}"), text(&g, "name")));
        }
        items.retain(|(key, _)| !key.is_empty() && key != "local:");
        self.favorite_group_items = items;
        self.roster_revision += 1;
    }

    /// `isSessionReady`: signed in with the runtime running.
    pub fn ready(&self) -> bool {
        !self.user_id.is_empty()
    }

    /// `weekStartsOn` as a day index (0 Sunday to 6 Saturday, 1 by default).
    pub fn week_start_index(&self) -> usize {
        self.preferences
            .get("weekStartsOn")
            .and_then(Value::as_i64)
            .filter(|d| (0..7).contains(d))
            .unwrap_or(1) as usize
    }

    /// `weekStartsOn` as a weekday (Monday by default).
    pub fn week_start(&self) -> chrono::Weekday {
        use chrono::Weekday::*;
        [Sun, Mon, Tue, Wed, Thu, Fri, Sat][self.week_start_index()]
    }

    pub fn pref_bool(&self, key: &str, fallback: bool) -> bool {
        self.preferences
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(fallback)
    }

    pub fn pref_str(&self, key: &str) -> &str {
        self.preferences
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
    }

    /// Stores a new nav layout and/or dashboard list and rebuilds the menu
    /// (`saveNavMenuModel`, `saveDashboards`).
    pub fn set_nav_config(
        &mut self,
        layout: Option<String>,
        dashboards: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.set_nav_config_or(
            layout,
            dashboards,
            "view.settings.toast.failed_to_save_setting",
            cx,
        );
    }

    /// [`Self::set_nav_config`] with the toast title key to show when the
    /// write fails and the error has no message of its own.
    pub fn set_nav_config_or(
        &mut self,
        layout: Option<String>,
        dashboards: Option<String>,
        failure_key: &'static str,
        cx: &mut Context<Self>,
    ) {
        let mut writes = Vec::new();
        if let Some(layout) = layout {
            writes.push(("VRCX_customNavMenuLayoutList", layout.clone()));
            self.nav_layout_raw = layout;
        }
        if let Some(dashboards) = dashboards {
            writes.push(("VRCX_dashboardConfigs", dashboards.clone()));
            self.dashboards_raw = dashboards;
        }
        self.rebuild_nav(cx);
        self.set_config_or(writes, failure_key, cx);
        cx.notify();
    }

    /// What the nav depends on besides its stored layout and dashboards.
    fn wanted_nav_key(&self, cx: &App) -> (bool, &'static str) {
        (
            self.pref_str("notificationLayout") == "notification-center",
            vrcx_0_native_kit::i18n::current_locale(cx),
        )
    }

    /// Rebuilds the nav menu from the stored layout and dashboards.
    fn rebuild_nav(&mut self, cx: &App) {
        self.nav_key = self.wanted_nav_key(cx);
        let center = self.nav_key.0;
        self.nav = nav::load(&self.nav_layout_raw, &self.dashboards_raw, center, |k| {
            t(k, cx).to_string()
        });
    }

    /// Writes config values (`configRepository.setString`), off the UI. A
    /// failed write toasts the error (`useSettingsCommit`).
    pub fn set_config(&self, entries: Vec<(&str, String)>, cx: &mut App) {
        self.set_config_or(entries, "view.settings.toast.failed_to_save_setting", cx);
    }

    /// [`Self::set_config`] with the toast title key to show when the
    /// write fails and the error has no message of its own.
    pub fn set_config_or(
        &self,
        entries: Vec<(&str, String)>,
        failure_key: &'static str,
        cx: &mut App,
    ) {
        let Some(backend) = self.backend.clone() else {
            return;
        };
        for (key, _) in &entries {
            crate::revisions::config_written(key);
        }
        let entries: Vec<ConfigWriteEntry> = entries
            .into_iter()
            .map(|(key, value)| ConfigWriteEntry {
                key: resolve_config_key(key),
                value,
            })
            .collect();
        cx.spawn(async move |cx| {
            if let Some(Err(error)) = backend.call(move |h| h.config_set_values(entries)).await {
                tracing::warn!("config write failed: {error}");
                let message = error.to_string();
                cx.update(|cx| {
                    // A database error gets its own dialog
                    // (`sqliteErrorDialogService`) instead of the toast.
                    if crate::dialogs::system::report_sqlite_error(&message, cx) {
                        return;
                    }
                    let title = failure_title(message, failure_key, cx);
                    crate::entity::actions::toast(ToastKind::Error, title, cx);
                });
            }
        })
        .detach();
    }

    /// `loadPreferenceSnapshot` when the preferences are not loaded yet
    /// (`openProxyDialog`): reads them, toasts `failure_key` (or the
    /// error's message) when that fails, then runs `then`.
    pub fn ensure_preferences(
        this: &Entity<Self>,
        failure_key: &'static str,
        cx: &mut App,
        then: impl FnOnce(&mut App) + 'static,
    ) {
        let backend = {
            let s = this.read(cx);
            if s.preferences.is_object() {
                None
            } else {
                s.backend.clone()
            }
        };
        let Some(backend) = backend else {
            return then(cx);
        };
        let session = this.downgrade();
        cx.spawn(async move |cx| {
            let loaded = backend
                .call(|h| {
                    h.preferences_load()
                        .map_err(|e| e.to_string())
                        .and_then(|p| serde_json::to_value(p).map_err(|e| e.to_string()))
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            cx.update(|cx| {
                match loaded {
                    Ok(prefs) => {
                        let _ = session.update(cx, |s, cx| {
                            s.preferences = prefs;
                            cx.notify();
                        });
                    }
                    Err(message) => {
                        let title = failure_title(message, failure_key, cx);
                        crate::entity::actions::toast(ToastKind::Error, title, cx);
                    }
                }
                then(cx);
            });
        })
        .detach();
    }

    /// Startup reads the WebView makes before its first paint: preferences,
    /// the nav layout, and the runtime snapshots (`hydrateBackendRuntimeSnapshot`,
    /// `hydrateVrcStatus`, `hydrateAncillaryRuntimeState`).
    fn hydrate(this: &Entity<Self>, backend: &Backend, cx: &mut App) {
        let session = this.downgrade();
        let backend = backend.clone();
        cx.spawn(async move |cx| {
            let prefs = backend
                .call(|h| {
                    let prefs = h
                        .preferences_load()
                        .map_err(|e| e.to_string())
                        .and_then(|p| serde_json::to_value(p).map_err(|e| e.to_string()));
                    let layout = h.config_string("VRCX_customNavMenuLayoutList", "");
                    let dashboards = h.config_string("VRCX_dashboardConfigs", "");
                    let collapsed = h.config_bool("navIsCollapsed", false);
                    let right = h.config_bool("rightSidebarOpen", true);
                    let width = h.config_string("rightSidebarWidth", "");
                    let nav_width = h.config_string("navWidth", "");
                    let status_bar = (
                        h.config_string("VRCX_statusBarVisibility", ""),
                        h.config_string("VRCX_statusBarClockCount", ""),
                        h.config_string("VRCX_ZoomLevel", ""),
                    );
                    (
                        prefs,
                        layout,
                        dashboards,
                        collapsed,
                        (right, width, status_bar, nav_width),
                    )
                })
                .await;
            if let Some((
                prefs,
                layout,
                dashboards,
                collapsed,
                (right, width, status_bar, nav_width),
            )) = prefs
            {
                let _ = session.update(cx, |s, cx| {
                    match prefs {
                        Ok(prefs) => s.preferences = prefs,
                        Err(message) => {
                            // `loadPreferenceSnapshot` failing: the settings
                            // stay at their defaults.
                            s.preferences = Value::Null;
                            let title = failure_title(
                                message,
                                "view.settings.toast.failed_to_load_settings",
                                cx,
                            );
                            crate::entity::actions::toast(ToastKind::Error, title, cx);
                        }
                    }
                    s.nav_layout_raw = layout;
                    s.dashboards_raw = dashboards;
                    s.rebuild_nav(cx);
                    s.nav_width = normalize_nav_width(nav_width.trim().parse().ok());
                    s.nav_collapsed = collapsed;
                    s.right_sidebar_open = right;
                    s.right_sidebar_width = clamp_side_panel_width(width.trim().parse().ok());
                    (
                        s.status_bar_visibility,
                        s.status_bar_clock_count,
                        s.zoom_level,
                    ) = status_bar;
                    cx.notify();
                });
            }
            // `resolveThemeMode`: "dark"/"light", "midnight" is dark, and
            // anything else (including "system") follows the OS appearance.
            if let Some(saved) = backend.call(|h| h.config_string("ThemeMode", "")).await {
                let _ = session.update(cx, |_, cx| {
                    let mode = match saved.as_str() {
                        "dark" | "midnight" => Mode::Dark,
                        "light" => Mode::Light,
                        _ => match cx.window_appearance() {
                            WindowAppearance::Light | WindowAppearance::VibrantLight => Mode::Light,
                            _ => Mode::Dark,
                        },
                    };
                    set_mode(mode, None, cx);
                    cx.refresh_windows();
                });
            }
            // The saved language (`setAppLanguagePreference` writes
            // `appLanguage`); on a first run it comes from the system locale
            // (`appSystemLanguage`) and is not saved until chosen.
            if let Some((saved, system)) = backend
                .call(|h| {
                    (
                        h.config_string("appLanguage", ""),
                        vrcx_0_runtime_host_desktop::system_language(),
                    )
                })
                .await
            {
                let source = if saved.trim().is_empty() {
                    system
                } else {
                    saved.clone()
                };
                let locale = vrcx_0_native_kit::i18n::normalize_locale(&source);
                let rewrite = !saved.trim().is_empty() && saved.trim() != locale;
                let _ = session.update(cx, |s, cx| {
                    vrcx_0_native_kit::i18n::set_locale(locale, cx);
                    if rewrite {
                        s.set_config(vec![("appLanguage", locale.to_string())], cx);
                    }
                    // The nav labels were built before the language was known.
                    s.rebuild_nav(cx);
                    cx.refresh_windows();
                    cx.notify();
                });
            }
            let snapshots = backend
                .call(|h| {
                    let combined = serde_json::to_value(h.backend_runtime_combined_snapshot()).ok();
                    let status = serde_json::to_value(h.vrc_status_snapshot()).ok();
                    (combined, status)
                })
                .await;
            if let Some((combined, status)) = snapshots {
                let _ = session.update(cx, |s, cx| {
                    if let Some(phase) = combined
                        .as_ref()
                        .and_then(|c| c.get("authenticatedRuntimePhase"))
                    {
                        s.apply_phase(phase);
                    }
                    if let Some(session) = combined
                        .as_ref()
                        .and_then(|c| c.pointer("/authenticatedSession/session"))
                    {
                        s.apply_session(session);
                    }
                    if let Some(times) =
                        combined.as_ref().and_then(|c| c.get("friendLocationTimes"))
                    {
                        s.roster.apply_projection(
                            &serde_json::json!({ "locationTimeSnapshot": times }),
                        );
                        s.roster_revision += 1;
                    }
                    if let Some(status) = status {
                        s.apply_vrc_status(&status);
                    }
                    s.load_join_history(cx);
                    cx.notify();
                });
            }
            let ancillary = backend
                .call_async(|h| async move {
                    let mut value =
                        serde_json::to_value(h.ancillary_runtime_snapshot().await).ok()?;
                    // `ChatboxToggle` loads the saved config and status once.
                    if let Some(map) = value.as_object_mut() {
                        let chatbox = h.chatbox();
                        if let Ok(config) = serde_json::to_value(chatbox.editor_state().config) {
                            map.insert("chatboxConfig".into(), config);
                        }
                        if let Some(status) = chatbox.status() {
                            if let Ok(status) = serde_json::to_value(status) {
                                map.insert("chatboxState".into(), status);
                            }
                        }
                    }
                    Some(value)
                })
                .await
                .flatten();
            if let Some(ancillary) = ancillary {
                let _ = session.update(cx, |s, cx| {
                    if let Some(game) = ancillary
                        .get("gameProcessSnapshot")
                        .filter(|g| g.is_object())
                    {
                        s.apply_game(game);
                    }
                    s.ancillary = ancillary;
                    crate::platform::app_update::hydrate(&s.ancillary, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn apply_phase(&mut self, payload: &Value) {
        let str_of = |k: &str| payload.get(k).and_then(Value::as_str).unwrap_or_default();
        // A stopped run still names the user it ran for: it signs nobody in
        // (after a logout the session is empty by now).
        if str_of("phase") == "stopped" {
            self.apply_realtime_recovery(payload);
            if !self.user_id.is_empty() {
                self.phase = "stopped".into();
            }
            return;
        }
        self.enter_account(str_of("userId"));
        self.user_id = str_of("userId").to_string().into();
        self.phase = str_of("phase").to_string().into();
        if let Some(friends) = payload
            .pointer("/friendBaseline/snapshot/friendsById")
            .and_then(Value::as_object)
        {
            self.friend_count = friends.len();
        }
        if phase_connected(payload) {
            if !self.ws_connected {
                self.status.last_connected_ms = payload.get("updatedAt").map_or(0., epoch_ms);
                if self.status.last_connected_ms == 0. {
                    self.status.last_connected_ms = now_ms();
                }
            }
            self.ws_connected = true;
        }
        self.apply_realtime_recovery(payload);
        // `applyFriendStep`: a retry wait with an error is the roster's
        // error state; running or ready ends it.
        let step = |k: &str| payload.pointer(&format!("/friends/{k}"));
        match step("status").and_then(Value::as_str) {
            Some("retryWaiting") => {
                if let Some(error) = step("lastError")
                    .and_then(Value::as_str)
                    .filter(|e| !e.is_empty())
                {
                    self.roster_error = Some(error.to_string());
                }
            }
            Some("running") if !self.roster.loaded => self.roster_error = None,
            Some("ready") => self.roster_error = None,
            _ => {}
        }
        if let Some(snapshot) = payload
            .pointer("/friendBaseline/snapshot")
            .filter(|v| v.is_object())
        {
            self.roster.apply_baseline(snapshot);
            self.roster_revision += 1;
        }
        let mut patched = None;
        if let Some(snapshot) = payload
            .pointer("/favoritesBaseline/snapshot")
            .filter(|v| v.is_object())
        {
            if self.favorites_baseline_raw != *snapshot {
                // A new baseline (not every phase event repeats a changed
                // one): the favorites pages reload from it.
                self.favorites_baseline_raw = snapshot.clone();
                self.favorites_revision += 1;
                self.apply_favorites_snapshot(snapshot);
            } else {
                // The same baseline again: the `favoritesChanged` patches
                // made to it since stay.
                patched = self
                    .phase_snapshot
                    .pointer("/favoritesBaseline/snapshot")
                    .cloned();
            }
        }
        if let Some(endpoint) = payload.get("endpoint").and_then(Value::as_str) {
            self.endpoint = endpoint.to_string();
        }
        let mut kept = kept_phase(payload);
        keep_baselines(&self.phase_snapshot, &mut kept);
        self.phase_snapshot = kept;
        if let (Some(patched), Some(slot)) = (
            patched,
            self.phase_snapshot
                .pointer_mut("/favoritesBaseline/snapshot"),
        ) {
            *slot = patched;
        }
    }

    /// Before `user_id` is applied: nothing of a different account stays.
    fn enter_account(&mut self, user_id: &str) {
        if user_id.is_empty() || user_id == self.user_id.as_ref() {
            return;
        }
        if !self.user_id.is_empty() {
            // The new account's session projection may be in already.
            let current_user = std::mem::take(&mut self.current_user);
            let endpoint = std::mem::take(&mut self.endpoint);
            self.sign_out();
            if current_user.get("id").and_then(Value::as_str) == Some(user_id) {
                self.current_user = current_user;
                self.endpoint = endpoint;
            }
        }
        self.sign_ins += 1;
        self.account_changed |= !self.last_account.is_empty() && self.last_account != user_id;
        self.last_account = user_id.to_string();
    }

    /// Merges a friend projection into the records the pages read from
    /// `phase_snapshot` ([`KEPT_FRIEND_FIELDS`]).
    fn patch_friend_records(&mut self, payload: &Value) {
        let Some(friends) = self
            .phase_snapshot
            .pointer_mut("/friendBaseline/snapshot/friendsById")
            .and_then(Value::as_object_mut)
        else {
            return;
        };
        let list = |k: &str| payload.get(k).and_then(Value::as_array);
        for patch in list("patches").into_iter().flatten() {
            let id = json::s(Some(patch), "userId");
            let Some(record) = patch.get("record").and_then(Value::as_object) else {
                continue;
            };
            if id.is_empty() {
                continue;
            }
            let kept = friends
                .entry(id.to_string())
                .or_insert_with(|| Value::Object(Default::default()));
            if let Some(kept) = kept.as_object_mut() {
                for field in KEPT_FRIEND_FIELDS {
                    if let Some(value) = record.get(field) {
                        kept.insert(field.to_string(), value.clone());
                    }
                }
            }
        }
        for removal in list("removals").into_iter().flatten() {
            let id = removal
                .as_str()
                .unwrap_or_else(|| json::s(Some(removal), "userId"));
            friends.remove(id);
        }
        self.friend_count = friends.len();
    }

    /// `authenticatedSessionProjection` / the combined snapshot's
    /// `authenticatedSession`.
    fn apply_session(&mut self, session: &Value) {
        if let Some(user) = session.get("currentUserSnapshot").filter(|u| u.is_object()) {
            let before = std::mem::replace(&mut self.current_user, user.clone());
            keep_profile_fields(&before, &mut self.current_user);
        }
        if let Some(endpoint) = session
            .get("endpoint")
            .and_then(Value::as_str)
            .filter(|e| !e.is_empty())
        {
            self.endpoint = endpoint.to_string();
        }
    }

    /// `handleRealtimeNotificationProjection`: the rows themselves are read
    /// from the database by the bell and the page (bumping the revision);
    /// the menu dot is the store's `notifyNotificationMenu`.
    fn apply_notification_projection(&mut self, payload: &Value) {
        self.notifications_revision += 1;
        let list = |k: &str| payload.get(k).and_then(Value::as_array);
        for upsert in list("upserts").into_iter().flatten() {
            let notify = upsert
                .get("notifyMenu")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if notify
                && upsert
                    .get("notification")
                    .is_some_and(notification_notifies_menu)
                && !self.notified_menus.iter().any(|k| k == "notification")
            {
                self.notified_menus.push("notification".into());
            }
        }
        if payload
            .get("clearMenuIfNoUnseen")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            self.notification_menu_clear = true;
        }
    }

    /// `handleRealtimeInstanceClosedProjection`: the closed-instance
    /// notification is in the database already, so the bell and the page
    /// re-read; the menu dot follows the notification filters.
    fn apply_instance_closed(&mut self, payload: &Value, cx: &mut Context<Self>) {
        let has_id = payload
            .pointer("/notification/id")
            .and_then(Value::as_str)
            .is_some_and(|id| !id.is_empty());
        if !has_id {
            return;
        }
        self.notifications_revision += 1;
        let Some(backend) = self.backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            // The config read failing counts as "notify" (`catch`).
            let filters = backend
                .call(|h| h.config_string("VRCX_notificationTableFilters", "[]"))
                .await
                .unwrap_or_else(|| "[]".to_string());
            if instance_closed_enabled(&filters) {
                let _ = this.update(cx, |s, cx| {
                    if !s.notified_menus.iter().any(|k| k == "notification") {
                        s.notified_menus.push("notification".into());
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// `applyFriendProfileLoadStatusPayload` for a command's answer: the
    /// events keep their own order.
    pub fn apply_friend_profile_status(&mut self, payload: &Value) {
        if friend_profile_status_applies(self.ancillary.get("friendProfileLoadStatus"), payload) {
            self.set_ancillary("friendProfileLoadStatus", payload);
        }
    }

    /// `FriendProfileLoadHost`'s completion and cancellation toasts.
    fn friend_profile_toast(&mut self, payload: &Value, cx: &mut App) {
        if let Some((kind, key, params)) =
            friend_profile_outcome(&mut self.friend_profile_notified_run, payload)
        {
            let title = t_with(key, &params, cx);
            crate::entity::actions::toast(kind, title, cx);
        }
    }

    /// `showPrintCleanupToast`.
    fn print_cleanup_toast(&mut self, payload: &Value, cx: &mut App) {
        if let Some((kind, key, params)) =
            print_cleanup_outcome(&mut self.last_print_cleanup_warning, payload)
        {
            let title = t_with(key, &params, cx);
            crate::entity::actions::toast(kind, title, cx);
        }
    }

    /// `presentStartFailure`: one toast per failure within 5 s.
    fn integration_failure_toast(&mut self, payload: &Value, cx: &mut App) {
        let (key, reason_key, port) = integration_failure(payload);
        let now = now_ms();
        if self
            .last_integration_failure
            .as_ref()
            .is_some_and(|(last, at)| *last == key && now - at < 5000.)
        {
            return;
        }
        self.last_integration_failure = Some((key, now));
        let reason = t_with(reason_key, &[("port", port.to_string())], cx);
        let title = t_with(
            "view.settings.integrations.integration_api.start_failed",
            &[("reason", reason.to_string())],
            cx,
        );
        crate::entity::actions::toast(ToastKind::Error, title, cx);
    }

    /// `handleAuthSessionExpired`. `started` announces it (toast and the
    /// `auth` startup text); `ended` and `failed` sign the session out so the
    /// gate shows the login page; `unchanged` restores the text.
    fn apply_auth_expired(&mut self, payload: &Value, cx: &mut Context<Self>) {
        let user = payload
            .get("userId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        match payload.get("status").and_then(Value::as_str) {
            Some("started") => {
                let title = t("message.auth.session_expired", cx);
                let key = if payload
                    .get("requiresLogin")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    "message.auth.session_requires_login"
                } else {
                    "message.auth.session_restore_available"
                };
                let description = t(key, cx);
                self.expiry = Some((user, std::mem::replace(&mut self.auth, title.clone())));
                if let Some(toaster) = cx
                    .try_global::<crate::entity::actions::EntityActions>()
                    .and_then(|a| a.toaster.clone())
                {
                    toaster.update(cx, |toaster, cx| {
                        toaster.add(ToastKind::Warning, title, Some(&description), cx);
                    });
                }
            }
            Some(status @ ("unchanged" | "failed" | "ended")) => {
                let Some((pending_user, previous)) = self.expiry.take() else {
                    return;
                };
                if pending_user != user {
                    self.expiry = Some((pending_user, previous));
                    return;
                }
                match status {
                    "unchanged" => self.auth = previous,
                    "failed" => {
                        self.sign_out();
                        let message = payload
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        self.auth = message.to_string().into();
                        self.auth_failure = self.auth.clone();
                    }
                    _ => {
                        self.sign_out();
                        // `applySavedAuthSnapshot`: the startup text is the
                        // snapshot's `autoLoginReason`.
                        self.auth = payload
                            .pointer("/snapshot/autoLoginReason")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string()
                            .into();
                    }
                }
            }
            _ => {}
        }
    }

    /// `resetCurrentUserRuntimeAuth` + `setSignedOutSessionState`: nothing
    /// of the signed-in user stays (the gate shows the login page).
    fn sign_out(&mut self) {
        self.user_id = SharedString::default();
        self.phase = SharedString::default();
        self.friend_count = 0;
        self.phase_snapshot = Value::Null;
        self.favorites_baseline_raw = Value::Null;
        self.favorites_remote_refresh_pending = false;
        self.local_friends_stale = false;
        self.local_friends_request += 1;
        self.current_user = Value::Null;
        self.ws_connected = false;
        self.realtime_connection = 0;
        self.auto_login = false;
        self.roster = Roster::default();
        self.roster_error = None;
        self.roster_revision += 1;
        self.favorite_group_items.clear();
        self.favorites_revision += 1;
        self.feed_revision += 1;
        self.endpoint.clear();
        self.current_location.clear();
        self.group_instances.clear();
        self.group_instance_count = 0;
        self.group_order.clear();
        self.group_instances_status.clear();
        self.group_instances_error.clear();
        self.online_at.clear();
        self.joined_at.clear();
        self.last_joined_at.clear();
        self.join_history_user.clear();
        self.status.queue = InstanceQueue::default();
        self.queue_ready_label = None;
        self.notified_menus.clear();
        self.notifications_revision += 1;
        self.notifications_unseen = 0;
        self.notification_menu_clear = false;
        self.mark_all_progress = None;
        self.mark_all_failed_ids.clear();
        self.last_print_cleanup_warning = None;
        // The account's own runs.
        if let Some(ancillary) = self.ancillary.as_object_mut() {
            for key in [
                "friendProfileLoadStatus",
                "mutualGraphFetchStatus",
                "groupMembershipBatchProgress",
                "groupModerationBatchProgress",
                "favoriteImportStatus",
                "groupBanImportStatus",
                "noteExportStatus",
            ] {
                ancillary.remove(key);
            }
        }
    }

    /// `realtimeCurrentUserProjection`: merges the patch into the user.
    fn apply_current_user_patch(&mut self, patch: &Value) {
        let (Some(user), Some(patch)) = (self.current_user.as_object_mut(), patch.as_object())
        else {
            return;
        };
        for (k, v) in patch {
            user.insert(k.clone(), v.clone());
        }
    }

    pub fn apply_vrc_status(&mut self, payload: &Value) {
        self.vrc_indicator = payload
            .get("indicator")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let text = |k: &str| {
            payload
                .get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        self.status.vrc_status = text("status");
        self.status.vrc_summary = text("summary");
        self.status.vrc_error = text("error");
        self.status.vrc_last_fetched_ms = payload.get("lastFetchedAt").map_or(0., epoch_ms);
        self.status.vrc_refreshing = payload
            .get("refreshing")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    }

    /// `handleGameRunningUpdate` with a `HostSessionProjection`: a new
    /// session clears the location, a stopped one does too and stamps the
    /// last game event.
    fn apply_game(&mut self, payload: &Value) {
        let flag = |k: &str| payload.get(k).and_then(Value::as_bool).unwrap_or(false);
        let was_running = self.game_running;
        let running = flag("isGameRunning");
        self.game_running = running;
        self.steamvr_running = flag("isSteamVRRunning");
        let at = |k: &str| payload.get(k).map_or(0., epoch_ms);
        let now = [at("lastGameStateChangedAt"), at("changedAt")]
            .into_iter()
            .find(|ms| *ms > 0.)
            .unwrap_or_else(now_ms);
        let started = at("lastGameStartedAt");
        let status = &mut self.status;
        if started > 0. {
            status.game_started_ms = started;
        }
        let reset_location = |status: &mut StatusState| {
            status.location_started_ms = 0.;
            status.world_id.clear();
            status.world_name.clear();
        };
        if running && !was_running {
            if started <= 0. {
                status.game_started_ms = now;
            }
            reset_location(status);
        } else if was_running && !running {
            reset_location(status);
            status.last_game_log_ms = now;
            status.last_game_log_type = "game-stopped".into();
        }
    }

    /// `applyRealtimeStep`'s recovery fields from an
    /// `authenticatedRuntimePhase` snapshot.
    fn apply_realtime_recovery(&mut self, payload: &Value) {
        let status = &mut self.status;
        let phase = payload.get("phase").and_then(Value::as_str);
        if matches!(phase, Some("error" | "stopped")) {
            status.interrupted = false;
            status.retry_waiting = false;
            status.retry_at_ms = 0.;
            status.last_error.clear();
            status.outage_started_ms = 0.;
            self.ws_connected = false;
            return;
        }
        let health = payload.get("realtimeHealth");
        status.interrupted = health
            .and_then(|h| h.get("interrupted"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        status.retry_waiting =
            payload.pointer("/realtime/status").and_then(Value::as_str) == Some("retryWaiting");
        status.retry_at_ms = health.and_then(|h| h.get("retryAt")).map_or(0., epoch_ms);
        status.last_error = payload
            .pointer("/realtime/lastError")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        status.outage_started_ms = health
            .and_then(|h| h.get("disconnectedAt"))
            .map_or(0., epoch_ms);
    }

    /// `handleRealtimeInstanceQueueProjection`.
    fn apply_instance_queue(&mut self, payload: &Value) {
        let text = |k: &str| json::s(Some(payload), k).to_string();
        let location = text("instanceLocation");
        if location.is_empty() {
            return;
        }
        // The toast label: the queue's own, else the world's name.
        let label = |queue: &InstanceQueue| {
            if queue.instance_location == location && !queue.label.is_empty() {
                queue.label.clone()
            } else {
                [text("worldName"), text("worldId"), location.clone()]
                    .into_iter()
                    .find(|s| !s.is_empty())
                    .unwrap_or_default()
            }
        };
        let queue = &mut self.status.queue;
        match payload.get("kind").and_then(Value::as_str) {
            Some("ready") => {
                let label = label(queue);
                if queue.instance_location.is_empty() || queue.instance_location == location {
                    *queue = InstanceQueue::default();
                }
                self.queue_ready_label = Some(label);
            }
            Some("left") => {
                if queue.instance_location == location {
                    *queue = InstanceQueue::default();
                }
            }
            _ => {
                let label = label(queue);
                let number = |k: &str| payload.get(k).and_then(Value::as_i64).unwrap_or(0).max(0);
                *queue = InstanceQueue {
                    active: true,
                    instance_location: location,
                    position: number("position"),
                    queue_size: number("queueSize"),
                    label,
                    updated_ms: payload.get("receivedAt").map_or(0., epoch_ms),
                };
            }
        }
    }

    /// Starts reading runtime events and logs in with the saved account
    /// (`executeReactAutoLogin`).
    pub fn start(
        this: &Entity<Self>,
        backend: Backend,
        mut events: mpsc::UnboundedReceiver<Event>,
        cx: &mut App,
    ) {
        this.update(cx, |s, _| s.backend = Some(backend.clone()));
        // The nav follows the notification layout and the language, whoever
        // changes them (both writers notify the session).
        cx.observe(this, |session, cx| {
            session.update(cx, |s, cx| {
                if !s.nav.is_empty() && s.nav_key != s.wanted_nav_key(cx) {
                    s.rebuild_nav(cx);
                    cx.notify();
                }
            });
        })
        .detach();
        Self::hydrate(this, &backend, cx);
        let session = this.downgrade();
        cx.spawn(async move |cx| {
            while let Some((name, payload)) = events.recv().await {
                let ok = session.update(cx, |s, cx| {
                    let (signed_in, connected) = (s.sign_ins, s.ws_connected);
                    s.apply(&name, &payload);
                    match name.as_str() {
                        "appUpdateStatus" | "appUpdateDownloadProgress" | "appUpdateInstalled" => {
                            let session = cx.entity();
                            crate::platform::app_update::on_event(&name, &payload, &session, cx);
                        }
                        "authSessionExpired" => s.apply_auth_expired(&payload, cx),
                        "feedLoggerSync" => {
                            crate::dialogs::tools::offline_record::on_sync_event(&payload, cx)
                        }
                        "profileBackupStatus" => {
                            crate::dialogs::tools::profile_backup::on_status_event(&payload, cx)
                        }
                        "gameClientEvent" => {
                            game_client_toast(&payload, cx);
                            if debug_logging_needs_alert(&mut s.last_debug_logging_check, &payload)
                            {
                                debug_logging_alert(cx);
                            }
                        }
                        "realtimeInstanceQueueProjection" => {
                            if let Some(label) = s.queue_ready_label.take() {
                                let title = t_with(
                                    "status_bar.instance_queue_ready_to_join",
                                    &[("location", label)],
                                    cx,
                                );
                                crate::entity::actions::toast(ToastKind::Success, title, cx);
                            }
                        }
                        "realtimeInstanceClosedProjection" => s.apply_instance_closed(&payload, cx),
                        // You left a group or a role of yours changed, in
                        // VRChat or on the website.
                        "realtimeNotificationProjection" if tells_group_change(&payload) => {
                            revisions::bump(Topic::Groups, cx);
                        }
                        "printsAutoCleanup" => {
                            s.print_cleanup_toast(&payload, cx);
                            if payload.get("deleted").and_then(Value::as_i64).unwrap_or(0) > 0 {
                                revisions::bump(Topic::Gallery, cx);
                            }
                        }
                        "friendProfileLoadStatus" => s.friend_profile_toast(&payload, cx),
                        "integrationApiStartFailed" => s.integration_failure_toast(&payload, cx),
                        "favoritesChanged" => {
                            s.refresh_local_friends(cx);
                            // `invalidateQuickSearchWorkingSet`: the palette's
                            // remote rows are rebuilt on the next search.
                            if let Some(backend) = s.backend.clone() {
                                cx.background_spawn(async move {
                                    backend
                                        .call(|h| h.invalidate_quick_search_working_set())
                                        .await;
                                })
                                .detach();
                            }
                        }
                        _ => {}
                    }
                    if std::mem::take(&mut s.friend_log_changed) {
                        revisions::bump(Topic::FriendLog, cx);
                    }
                    // Pages still hold the previous account's rows.
                    if std::mem::take(&mut s.account_changed) {
                        for topic in ACCOUNT_TOPICS {
                            revisions::bump(topic, cx);
                        }
                    }
                    // Images that failed while offline or signed out.
                    if s.sign_ins != signed_in || (s.ws_connected && !connected) {
                        vrcx_0_native_kit::images::retry_failed(cx);
                    }
                    s.load_join_history(cx);
                    cx.notify();
                });
                if ok.is_err() {
                    break;
                }
                // Unfocused (VRChat is in front): what comes in during the
                // next moment is drawn together, not one frame an event.
                if events.is_empty() && cx.update(|cx| cx.active_window().is_none()) {
                    cx.background_executor().timer(UNFOCUSED_PACE).await;
                }
            }
        })
        .detach();

        let session = this.downgrade();
        cx.spawn(async move |cx| {
            let saved = backend.call(|h| h.saved_auth_snapshot()).await;
            let snapshot = match saved {
                Some(Ok(snapshot)) => snapshot,
                Some(Err(error)) => {
                    let _ = session.update(cx, |s, cx| {
                        s.auth = format!("Saved login unreadable: {error}").into();
                        cx.notify();
                    });
                    return;
                }
                None => return,
            };
            if snapshot
                .last_user_logged_in
                .as_deref()
                .unwrap_or_default()
                .trim()
                .is_empty()
            {
                let _ = session.update(cx, |s, cx| {
                    s.auth = "No saved login.".into();
                    cx.notify();
                });
                return;
            }
            // `isAutoLoginStartBlocked`: wait for the database upgrade.
            crate::auth::wait_database_ready(cx).await;
            let text = crate::auth::auto_login::run(&backend, snapshot, &session, cx).await;
            let _ = session.update(cx, |s, cx| {
                s.auth = text;
                s.auto_login = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// Stores one ancillary slice under its event name.
    pub fn set_ancillary(&mut self, key: &str, value: &Value) {
        if !self.ancillary.is_object() {
            self.ancillary = Value::Object(Default::default());
        }
        self.ancillary[key] = value.clone();
    }

    /// Applies one runtime event as if the backend sent it (the harness's
    /// fixture replay).
    #[cfg(feature = "harness")]
    pub(crate) fn apply_event(&mut self, name: &str, payload: &Value) {
        self.apply(name, payload);
    }

    fn apply(&mut self, name: &str, payload: &Value) {
        self.events += 1;
        // Debug aid: `VRCX0_NATIVE_DUMP=<dir>` writes each event's latest
        // payload there.
        if let Ok(dir) = std::env::var("VRCX0_NATIVE_DUMP") {
            let path = std::path::Path::new(&dir).join(format!("{name}.json"));
            let _ = std::fs::write(
                path,
                serde_json::to_string_pretty(payload).unwrap_or_default(),
            );
        }
        // The assistant dialog queues its own streaming events.
        crate::dialogs::assistant::ingest(name, payload);
        match name {
            "authenticatedRuntimePhase" => self.apply_phase(payload),
            // `handleGameLogSideEffect`: the now-playing track the status
            // bar reads from `ancillary.nowPlaying`.
            "gameLogSideEffect" => match payload.get("kind").and_then(Value::as_str) {
                Some("nowPlaying") => {
                    let state = payload.get("payload").cloned().unwrap_or(Value::Null);
                    self.ancillary["nowPlaying"] = state;
                }
                Some("nowPlayingReset") => {
                    if let Some(map) = self.ancillary.as_object_mut() {
                        map.remove("nowPlaying");
                    }
                }
                _ => {}
            },
            // The status bar toggles read these from `ancillary`
            // (`setDesktopWidget`, `setNotificationDoNotDisturb`,
            // `setGameIsolation`, `useChatboxStore`).
            "desktopWidgetState"
            | "notificationDoNotDisturbState"
            | "gameIsolationState"
            | "chatboxConfig"
            | "chatboxState"
            // Progress the pages poll (friend list, mutual graph, my groups,
            // group moderation) and the favorites change signal.
            | "mutualGraphFetchStatus"
            | "friendProfileLoadStatus"
            | "groupMembershipBatchProgress"
            | "groupModerationBatchProgress"
            | "favoriteImportStatus"
            | "groupBanImportStatus"
            // Tool status the chatbox, tools page and tool dialogs read.
            | "heartRateState"
            | "noteExportStatus"
            | "screenshotExportProgress"
            | "screenshotBackfillProgress"
            | "realtimeEconomyBalance"
            | "appLauncherSnapshot"
            | "profileBackupStatus"
            | "profileRestoreProgress"
            | "feedLoggerHealth"
            | "feedLoggerSync"
            // The Themes page and its update toast.
            | "communityThemeState"
            | "backgroundImageState"
            | "favoritesChanged" => {
                match name {
                    "favoritesChanged" => {
                        self.apply_favorites_changed(payload);
                        self.favorites_revision += 1;
                    }
                    "favoriteImportStatus" => self.favorite_import_revision += 1,
                    "groupBanImportStatus" => self.group_ban_import_revision += 1,
                    // A late status of an older run or phase is dropped.
                    "friendProfileLoadStatus"
                        if !friend_profile_status_applies(
                            self.ancillary.get("friendProfileLoadStatus"),
                            payload,
                        ) =>
                    {
                        return;
                    }
                    _ => {}
                }
                self.set_ancillary(name, payload)
            }
            "notificationMarkAllSeenProgress" => self.apply_mark_all_progress(payload),
            "realtimeNotificationProjection" => self.apply_notification_projection(payload),
            "realtimeEntryCorrection" => {
                if payload.get("stream").and_then(Value::as_str) == Some("notification") {
                    self.notifications_revision += 1;
                }
            }
            // The snapshot carries the notification state too.
            "realtimeProjectionSync" => self.notifications_revision += 1,
            "vrcStatus" => self.apply_vrc_status(payload),
            "updateIsGameRunning" => self.apply_game(payload),
            "realtimeInstanceQueueProjection" => self.apply_instance_queue(payload),
            // `handleRealtimeFeedProjection`: the signed-in user's entries.
            "realtimeFeedProjection" => {
                let owner = payload
                    .get("ownerUserId")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let any = |k: &str| {
                    payload
                        .get(k)
                        .and_then(Value::as_array)
                        .is_some_and(|a| !a.is_empty())
                };
                if owner == self.user_id.as_ref() && (any("upserts") || any("patches")) {
                    self.feed_revision += 1;
                }
                if owner == self.user_id.as_ref() {
                    self.note_online_entries(payload);
                }
            }
            "runtimeGroupInstancesProjection" => {
                if let Some(list) = payload.get("instances").and_then(Value::as_array) {
                    self.group_instance_count = list.len();
                    self.group_instances = list.clone();
                }
                if let Some(order) = payload.get("groupOrder").and_then(Value::as_array) {
                    self.group_order = order
                        .iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect();
                }
                if let Some(status) = payload.get("status").and_then(Value::as_str) {
                    self.group_instances_status = status.to_string();
                }
                self.group_instances_error = json::s(Some(payload), "error").to_string();
            }
            "addGameLogEvent" => self.game_log_rows += 1,
            "gameLogProjection" => {
                if let Some(location) = payload.get("currentLocation").and_then(Value::as_str) {
                    self.current_location = location.to_string();
                }
                // `applyRuntimeGameLogProjection` (skipped while game
                // isolation is on).
                let isolated = self
                    .ancillary
                    .pointer("/gameIsolationState/enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if !isolated {
                    let text = |k: &str| {
                        payload
                            .get(k)
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string()
                    };
                    let status = &mut self.status;
                    status.world_id = text("currentWorldId");
                    status.world_name = text("currentWorldName");
                    status.location_started_ms =
                        payload.get("currentLocationStartedAt").map_or(0., epoch_ms);
                    status.last_game_log_ms = payload.get("lastGameLogAt").map_or(0., epoch_ms);
                    status.last_game_log_type = text("lastGameLogType");
                }
                if let Some(started) = payload.get("currentLocationStartedAt") {
                    let location = self.current_location.clone();
                    self.record_instance_join(&location, started);
                }
            }
            "realtimeFriendProjection" => {
                self.roster.apply_projection(payload);
                self.patch_friend_records(payload);
                self.roster_revision += 1;
                // `signalFriendLogChanged`.
                if payload.get("friendLogChanged").and_then(Value::as_bool) == Some(true) {
                    self.friend_log_changed = true;
                    if self.pref_bool("friendLogNotificationDot", true)
                        && !self.notified_menus.iter().any(|k| k == "friend-log")
                    {
                        self.notified_menus.push("friend-log".into());
                    }
                }
            }
            // No session: logged out, expired, or an account switch under
            // way. The login page shows until a session is back.
            "authenticatedSessionProjection" => match payload.get("session") {
                Some(session) if session.is_object() => self.apply_session(session),
                _ if self.ready() => self.sign_out(),
                _ => {}
            },
            "realtimeCurrentUserProjection" => {
                if let Some(patch) = payload.get("patch") {
                    self.apply_current_user_patch(patch);
                }
            }
            // `applyRealtimeStatus` (the epoch checks are the WebView's
            // guard against stale listeners; this process has one).
            "realtimeWsStatus" => match payload.get("status").and_then(Value::as_str) {
                Some("connected") => {
                    self.ws_connected = true;
                    if let Some(generation) = payload.get("generation").and_then(Value::as_u64) {
                        self.realtime_connection = generation;
                    }
                    let at = payload.get("at").map_or(0., epoch_ms);
                    self.status.last_connected_ms = if at > 0. { at } else { now_ms() };
                }
                Some("error" | "authFailure" | "disconnected") => self.ws_connected = false,
                _ => {}
            },
            _ => {}
        }
    }
}

/// `initializeRealtimeTransport`: connected once the realtime step is ready
/// with a transport epoch. The event that announces a lost socket still
/// carries both, and says since when it is gone.
fn phase_connected(payload: &Value) -> bool {
    let set = |path: &str| payload.pointer(path).is_some_and(|v| !v.is_null());
    set("/realtimeTransport")
        && !set("/realtimeHealth/disconnectedAt")
        && payload.pointer("/realtime/status").and_then(Value::as_str) == Some("ready")
}

/// The least time between two redraws for runtime events while no window of
/// ours has the focus.
const UNFOCUSED_PACE: std::time::Duration = std::time::Duration::from_millis(33);

/// The topics whose views hold rows of the signed-in account.
const ACCOUNT_TOPICS: [Topic; 14] = [
    Topic::Avatars,
    Topic::Worlds,
    Topic::Moderation,
    Topic::Notes,
    Topic::Notifications,
    Topic::GameLog,
    Topic::FriendLog,
    Topic::Gallery,
    Topic::Groups,
    Topic::SavedGroups,
    Topic::EntityMemos,
    Topic::Inventory,
    Topic::InviteMessages,
    Topic::MutualGraph,
];

/// Whether a notification projection brings a `groupChange` row.
fn tells_group_change(payload: &Value) -> bool {
    payload
        .get("upserts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .any(|upsert| upsert.pointer("/notification/type") == Some(&Value::from("groupChange")))
}

/// Only the event that commits a baseline carries it: the later phase events
/// of the run keep the one already held.
fn keep_baselines(previous: &Value, next: &mut Value) {
    let Some(next) = next.as_object_mut() else {
        return;
    };
    for key in ["friendBaseline", "favoritesBaseline"] {
        let has = |v: Option<&Value>| {
            v.and_then(|v| v.get("snapshot"))
                .is_some_and(Value::is_object)
        };
        if !has(next.get(key)) && has(previous.get(key)) {
            next.insert(key.to_string(), previous[key].clone());
        }
    }
}

/// The fields of a friend record the pages read from
/// `phase_snapshot.friendBaseline.snapshot.friendsById` (the friend list's
/// extra columns, the instance widget's platform, trust and languages).
const KEPT_FRIEND_FIELDS: [&str; 17] = [
    "id",
    "$friendNumber",
    "friendNumber",
    "memo",
    "$memo",
    "$trustLevel",
    "$trustClass",
    "$trustSortNum",
    "$languages",
    "languages",
    "language",
    "tags",
    "bio",
    "bioLinks",
    "note",
    "date_joined",
    "$platform",
];

/// What `phase_snapshot` keeps of a phase payload: `updatedAt`, the
/// favourites baseline, and each friend record cut to [`KEPT_FRIEND_FIELDS`].
/// The rest (presence, full profiles, the friend baseline's other parts) is
/// already in the typed roster, and keeping the whole payload held a second
/// copy of every friend for the session.
fn kept_phase(payload: &Value) -> Value {
    let mut kept = serde_json::Map::new();
    for key in ["updatedAt", "favoritesBaseline"] {
        if let Some(value) = payload.get(key) {
            kept.insert(key.to_string(), value.clone());
        }
    }
    if let Some(friends) = payload
        .pointer("/friendBaseline/snapshot/friendsById")
        .and_then(Value::as_object)
    {
        let friends: serde_json::Map<String, Value> = friends
            .iter()
            .map(|(id, record)| {
                let cut: serde_json::Map<String, Value> = KEPT_FRIEND_FIELDS
                    .iter()
                    .filter_map(|field| record.get(*field).map(|v| (field.to_string(), v.clone())))
                    .collect();
                (id.clone(), Value::Object(cut))
            })
            .collect();
        kept.insert(
            "friendBaseline".to_string(),
            serde_json::json!({ "snapshot": { "friendsById": friends } }),
        );
    }
    Value::Object(kept)
}

#[cfg(test)]
mod event_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn kept_phase_cuts_friend_records_and_drops_the_rest() {
        let payload = json!({
            "updatedAt": "2026-12-08T00:00:00Z",
            "presenceById": { "usr_a": { "status": "active" } },
            "favoritesBaseline": { "snapshot": { "favoriteWorldGroups": [{ "name": "g" }] } },
            "friendBaseline": { "snapshot": {
                "order": ["usr_a"],
                "friendsById": { "usr_a": {
                    "id": "usr_a", "bio": "hi", "$platform": "standalonewindows",
                    "tags": ["language_eng"], "currentAvatarImageUrl": "https://x/big",
                    "statusDescription": "busy"
                } }
            } }
        });
        let kept = kept_phase(&payload);
        assert_eq!(kept["updatedAt"], payload["updatedAt"]);
        assert_eq!(kept["favoritesBaseline"], payload["favoritesBaseline"]);
        assert!(kept.get("presenceById").is_none());
        assert!(kept.pointer("/friendBaseline/snapshot/order").is_none());
        let record = &kept["friendBaseline"]["snapshot"]["friendsById"]["usr_a"];
        assert_eq!(
            record,
            &json!({ "id": "usr_a", "bio": "hi", "$platform": "standalonewindows", "tags": ["language_eng"] })
        );
    }

    fn phase_with_world_favorite() -> Value {
        json!({ "userId": "usr_me", "favoritesBaseline": { "snapshot": {
            "remoteFavoritesById": { "fvrt_1": {
                "id": "fvrt_1", "type": "world", "favoriteId": "wrld_a",
                "tags": ["worlds1"], "$groupKey": "world:worlds1"
            } },
            "favoritesSortOrder": ["wrld_a"],
            "favoriteWorldIds": ["wrld_a"],
            "favoriteWorldGroups": [{ "key": "world:worlds1", "count": 1 }]
        } } })
    }

    #[test]
    fn a_removed_favorite_leaves_the_snapshot_and_a_repeated_phase_keeps_it_out() {
        let mut s = Session::default();
        s.apply_phase(&phase_with_world_favorite());
        let revision = s.favorites_revision;
        s.apply(
            "favoritesChanged",
            &json!({
                "ownerUserId": "usr_me", "endpoint": "", "kind": "world",
                "local": false, "remote": true, "requiresRefresh": false,
                "changes": [{ "type": "remoteRemoved", "objectId": "wrld_a" }]
            }),
        );
        let ids = |s: &Session| s.favorites_snapshot().unwrap()["favoriteWorldIds"].clone();
        assert_eq!(ids(&s), json!([]));
        assert!(s.favorites_revision > revision);
        assert!(!s.favorites_remote_refresh_pending);
        // The runtime sends its unchanged (stale) baseline again.
        s.apply_phase(&phase_with_world_favorite());
        assert_eq!(ids(&s), json!([]));
    }

    #[test]
    fn local_friend_favorites_replace_the_baseline_copy() {
        use vrcx_0_contracts::{FavoriteRow, LocalFavoriteGroup};
        use vrcx_0_core::FavoriteEntityKind;
        let mut s = Session::default();
        s.apply_phase(&phase_with_world_favorite());
        s.apply(
            "favoritesChanged",
            &json!({
                "ownerUserId": "usr_me", "endpoint": "", "kind": "friend",
                "local": true, "remote": false, "requiresRefresh": false,
                "changes": [{ "type": "localAdded", "kind": "friend",
                    "entityId": "usr_a", "groupId": 1 }]
            }),
        );
        assert!(s.local_friends_stale);
        let row = |id: &str| {
            let kind = FavoriteEntityKind::Friend;
            FavoriteRow::new(kind, String::new(), id.into(), 1, "Pals".into())
        };
        let revision = s.favorites_revision;
        s.set_local_friends(&vrcx_0_application::favorites::LocalFavoriteSnapshot {
            favorites: vec![row("usr_a"), row("usr_b")],
            groups: vec![LocalFavoriteGroup {
                id: 1,
                kind: FavoriteEntityKind::Friend,
                name: "Pals".into(),
                shared: false,
            }],
        });
        assert_eq!(s.roster.local_favorites["1"], ["usr_b", "usr_a"]);
        assert!(s.roster.favorites.contains("usr_a"));
        assert!(s
            .favorite_group_items
            .contains(&("local:1".to_string(), "Pals".to_string())));
        assert!(s.favorites_revision > revision);
        // A repeated phase keeps them.
        s.apply_phase(&phase_with_world_favorite());
        assert!(s.roster.favorites.contains("usr_a"));
    }

    #[test]
    fn a_refetched_baseline_replaces_the_copy_with_renamed_groups() {
        let mut s = Session::default();
        s.apply_phase(&phase_with_world_favorite());
        let mut refetched = phase_with_world_favorite()["favoritesBaseline"]["snapshot"].clone();
        refetched["favoriteWorldGroups"][0]["displayName"] = json!("Renamed");
        let revision = s.favorites_revision;
        s.replace_favorites_baseline(&refetched);
        assert!(s.favorites_revision > revision);
        let name = |s: &Session| {
            s.favorites_snapshot().unwrap()["favoriteWorldGroups"][0]["displayName"].clone()
        };
        assert_eq!(name(&s), json!("Renamed"));
        // The runtime's phase now carries the same refetched baseline.
        let mut phase = phase_with_world_favorite();
        phase["favoritesBaseline"]["snapshot"] = refetched;
        s.apply_phase(&phase);
        assert_eq!(name(&s), json!("Renamed"));
    }

    #[test]
    fn a_remote_change_without_details_marks_a_refresh_and_other_users_are_ignored() {
        let mut s = Session::default();
        s.apply_phase(&phase_with_world_favorite());
        let bulk = |owner: &str| {
            json!({
                "ownerUserId": owner, "endpoint": "", "kind": "world",
                "local": false, "remote": true, "requiresRefresh": true, "changes": []
            })
        };
        s.apply("favoritesChanged", &bulk("usr_other"));
        assert!(!s.favorites_remote_refresh_pending);
        s.apply("favoritesChanged", &bulk("usr_me"));
        assert!(s.favorites_remote_refresh_pending);
    }

    #[test]
    fn mark_all_progress_only_updates_while_running() {
        let payload = json!({
            "total": 3, "done": 1, "activeId": "n1", "queuedIds": ["n2", "n3"]
        });
        let mut s = Session::default();
        s.apply("notificationMarkAllSeenProgress", &payload);
        assert!(s.mark_all_progress.is_none());
        s.start_mark_all();
        s.apply("notificationMarkAllSeenProgress", &payload);
        assert_eq!(s.mark_all_progress.as_ref().map(|p| p.done), Some(1));
        assert_eq!(s.mark_all_row_state("n1"), Some(MarkAllRowState::Active));
        assert_eq!(s.mark_all_row_state("n3"), Some(MarkAllRowState::Queued));
        s.finish_mark_all(vec!["n2".into()]);
        assert_eq!(s.mark_all_row_state("n2"), Some(MarkAllRowState::Failed));
        assert_eq!(s.mark_all_row_state("n1"), None);
    }

    #[test]
    fn notification_projection_bumps_and_marks_the_menu() {
        let mut s = Session::default();
        s.apply(
            "realtimeNotificationProjection",
            &json!({
                "upserts": [
                    { "notifyMenu": true, "notification": { "version": 2, "seen": true } },
                    { "notifyMenu": true, "notification": { "version": 1 } }
                ],
                "clearMenuIfNoUnseen": true
            }),
        );
        assert_eq!(s.notifications_revision, 1);
        assert_eq!(s.notified_menus, vec!["notification".to_string()]);
        assert!(s.notification_menu_clear);
    }

    #[test]
    fn seen_v2_and_silent_upserts_leave_the_menu() {
        let mut s = Session::default();
        s.apply(
            "realtimeNotificationProjection",
            &json!({ "upserts": [
                { "notifyMenu": true, "notification": { "version": 2, "seen": true } },
                { "notifyMenu": false, "notification": { "version": 1 } }
            ] }),
        );
        assert!(s.notified_menus.is_empty());
        assert_eq!(s.notifications_revision, 1);
    }

    #[test]
    fn only_notification_corrections_count() {
        let mut s = Session::default();
        s.apply("realtimeEntryCorrection", &json!({ "stream": "feed" }));
        assert_eq!(s.notifications_revision, 0);
        s.apply(
            "realtimeEntryCorrection",
            &json!({ "stream": "notification" }),
        );
        assert_eq!(s.notifications_revision, 1);
    }

    #[test]
    fn import_status_events_store_the_payload() {
        let mut s = Session::default();
        s.apply("favoriteImportStatus", &json!({ "runId": "a" }));
        s.apply("groupBanImportStatus", &json!({ "runId": "b" }));
        assert_eq!(s.favorite_import_revision, 1);
        assert_eq!(s.group_ban_import_revision, 1);
        assert_eq!(s.ancillary["groupBanImportStatus"]["runId"], "b");
    }

    #[test]
    fn print_cleanup_warns_once_and_reports_deletions() {
        let mut last = None;
        let warn = serde_json::json!({"warning": "too_many_favorites", "remaining": 3});
        let (kind, key, _) = print_cleanup_outcome(&mut last, &warn).unwrap();
        assert!(kind == ToastKind::Warning);
        assert!(key.ends_with("too_many_favorites_event"));
        assert!(print_cleanup_outcome(&mut last, &warn).is_none());
        let done = serde_json::json!({"deleted": 2, "remaining": 40});
        let (kind, key, params) = print_cleanup_outcome(&mut last, &done).unwrap();
        assert!(kind == ToastKind::Success);
        assert!(key.ends_with("cleanup_deleted"));
        assert_eq!(params[0].1, "2");
        assert!(last.is_none());
        // The same warning shows again once something else came between.
        assert!(print_cleanup_outcome(&mut last, &warn).is_some());
        assert!(print_cleanup_outcome(&mut None, &serde_json::json!({"deleted": 0})).is_none());
    }

    #[test]
    fn integration_failure_keys_and_reason() {
        let (key, reason, port) =
            integration_failure(&serde_json::json!({"port": 4000, "reason": "portInUse"}));
        assert_eq!((key.as_str(), port), ("portInUse:4000", 4000));
        assert!(reason.ends_with("port_in_use"));
        let (_, reason, _) = integration_failure(&serde_json::json!({"port": 1, "reason": "x"}));
        assert!(reason.ends_with("bind_failed"));
    }

    #[test]
    fn instance_closed_follows_the_notification_filters() {
        assert!(instance_closed_enabled("[]"));
        assert!(instance_closed_enabled("not json"));
        assert!(instance_closed_enabled(r#"["instance.closed","invite"]"#));
        assert!(!instance_closed_enabled(r#"["invite"]"#));
    }

    #[test]
    fn a_ready_queue_event_keeps_a_toast_label() {
        let mut s = Session::default();
        s.status.queue = InstanceQueue {
            active: true,
            instance_location: "wrld_1:2".into(),
            label: "My World".into(),
            ..Default::default()
        };
        s.apply_instance_queue(
            &serde_json::json!({"kind": "ready", "instanceLocation": "wrld_1:2"}),
        );
        assert_eq!(s.queue_ready_label.as_deref(), Some("My World"));
        assert!(!s.status.queue.active);
    }

    #[test]
    fn debug_logging_alerts_once_per_check() {
        let event = |id: u64, kind: &str| {
            serde_json::json!({"kind": "debugLoggingOutcome",
                "payload": {"checkId": id, "kind": kind, "error": null}})
        };
        let mut last = 0;
        assert!(!debug_logging_needs_alert(&mut last, &event(1, "enabled")));
        assert!(debug_logging_needs_alert(
            &mut last,
            &event(2, "needsUserAction")
        ));
        assert!(!debug_logging_needs_alert(
            &mut last,
            &event(2, "needsUserAction")
        ));
        assert!(!debug_logging_needs_alert(
            &mut last,
            &serde_json::json!({"kind": "notification", "payload": {}})
        ));
    }

    #[test]
    fn friend_profile_status_order_and_toasts() {
        let status = |run: u64, status: &str, loaded: u64| serde_json::json!({"runId": run, "status": status, "loaded": loaded});
        let running = status(2, "running", 0);
        assert!(friend_profile_status_applies(None, &running));
        assert!(!friend_profile_status_applies(
            Some(&running),
            &status(1, "running", 0)
        ));
        assert!(friend_profile_status_applies(
            Some(&running),
            &status(3, "running", 0)
        ));
        assert!(friend_profile_status_applies(
            Some(&running),
            &status(2, "cancelling", 0)
        ));
        assert!(!friend_profile_status_applies(
            Some(&status(2, "cancelling", 0)),
            &running
        ));
        assert!(!friend_profile_status_applies(
            Some(&status(2, "completed", 5)),
            &status(2, "running", 0)
        ));
        let mut notified = 0;
        assert!(friend_profile_outcome(&mut notified, &running).is_none());
        let (kind, _, params) =
            friend_profile_outcome(&mut notified, &status(2, "completed", 7)).unwrap();
        assert!(kind == ToastKind::Success);
        assert_eq!(params[0].1, "7");
        // Once per run; nothing loaded toasts nothing.
        assert!(friend_profile_outcome(&mut notified, &status(2, "completed", 7)).is_none());
        assert!(friend_profile_outcome(&mut notified, &status(3, "completed", 0)).is_none());
        let (kind, _, _) =
            friend_profile_outcome(&mut notified, &status(4, "cancelled", 0)).unwrap();
        assert!(kind == ToastKind::Warning);
    }

    #[test]
    fn toast_levels_map_to_kinds() {
        assert!(matches!(toast_kind("warning"), ToastKind::Warning));
        assert!(matches!(toast_kind("error"), ToastKind::Error));
        assert!(matches!(toast_kind("other"), ToastKind::Plain));
    }

    #[test]
    fn a_group_change_is_told_apart_from_other_notifications() {
        let row = |kind: &str| json!({ "upserts": [{ "notification": { "type": kind } }] });
        assert!(tells_group_change(&row("groupChange")));
        assert!(!tells_group_change(&row("friendRequest")));
        assert!(!tells_group_change(&json!({})));
    }

    fn phase_with_friend(user: &str) -> Value {
        json!({ "userId": user, "phase": "starting", "friendBaseline": { "snapshot": {
            "friendsById": { "usr_a": { "id": "usr_a", "bio": "old" } }
        } } })
    }

    #[test]
    fn a_later_phase_keeps_the_baselines_and_projections_patch_them() {
        let mut s = Session::default();
        s.apply_phase(&phase_with_friend("usr_me"));
        s.apply_phase(&json!({ "userId": "usr_me", "phase": "ready" }));
        s.apply(
            "realtimeFriendProjection",
            &json!({ "patches": [
                { "userId": "usr_a", "record": { "id": "usr_a", "bio": "new" } },
                { "userId": "usr_b", "record": { "id": "usr_b", "$friendNumber": 2 } }
            ] }),
        );
        let records =
            |s: &Session| s.phase_snapshot["friendBaseline"]["snapshot"]["friendsById"].clone();
        assert_eq!(records(&s)["usr_a"]["bio"], "new");
        assert_eq!(records(&s)["usr_b"]["$friendNumber"], 2);
        assert_eq!(s.friend_count, 2);
        s.apply(
            "realtimeFriendProjection",
            &json!({ "removals": ["usr_b"] }),
        );
        assert!(records(&s).get("usr_b").is_none());
        assert_eq!(s.friend_count, 1);
    }

    #[test]
    fn a_logout_stays_signed_out_after_the_stopped_phase() {
        let mut s = Session::default();
        s.apply_phase(&phase_with_friend("usr_me"));
        s.apply(
            "authenticatedSessionProjection",
            &json!({ "session": null }),
        );
        s.apply_phase(&json!({ "userId": "usr_me", "phase": "stopped" }));
        assert!(!s.ready());
        assert!(!s.roster.loaded);
        assert!(s.phase_snapshot.is_null());
    }

    #[test]
    fn another_user_starts_from_nothing() {
        let mut s = Session::default();
        s.apply_phase(&phase_with_friend("usr_me"));
        assert!(!s.account_changed);
        s.current_user = json!({ "id": "usr_other" });
        s.apply_phase(&json!({ "userId": "usr_other", "phase": "starting" }));
        assert!(s.account_changed);
        assert_eq!(s.sign_ins, 2);
        assert_eq!(s.friend_count, 0);
        assert!(!s.roster.loaded);
        assert!(s.phase_snapshot.get("friendBaseline").is_none());
        assert_eq!(s.current_user["id"], "usr_other");
    }

    #[test]
    fn friend_log_changes_set_the_dot_unless_turned_off() {
        let changed = json!({ "friendLogChanged": true });
        let mut s = Session::default();
        s.apply("realtimeFriendProjection", &changed);
        s.apply("realtimeFriendProjection", &changed);
        assert!(s.friend_log_changed);
        assert_eq!(s.notified_menus, vec!["friend-log".to_string()]);
        let mut off = Session {
            preferences: json!({ "friendLogNotificationDot": false }),
            ..Session::default()
        };
        off.apply("realtimeFriendProjection", &changed);
        assert!(off.friend_log_changed);
        assert!(off.notified_menus.is_empty());
    }

    #[test]
    fn a_new_snapshot_keeps_the_profile_fields_it_lacks() {
        let before = json!({ "id": "usr_a", "bio": "hi", "status": "busy", "pronouns": "x" });
        let mut user = json!({ "id": "usr_a", "pronouns": "y" });
        keep_profile_fields(&before, &mut user);
        assert_eq!(user, json!({ "id": "usr_a", "bio": "hi", "pronouns": "y" }));
        let mut other = json!({ "id": "usr_b" });
        keep_profile_fields(&before, &mut other);
        assert_eq!(other, json!({ "id": "usr_b" }));
    }

    #[test]
    fn a_lost_socket_is_not_shown_as_connected() {
        let mut phase = json!({
            "phase": "ready",
            "userId": "usr_1",
            "realtime": { "status": "ready" },
            "realtimeTransport": { "generation": 1 },
            "realtimeHealth": { "interrupted": false, "disconnectedAt": null },
        });
        let mut s = Session::default();
        s.apply_phase(&phase);
        assert!(s.ws_connected);

        s.apply("realtimeWsStatus", &json!({ "status": "disconnected" }));
        phase["realtimeHealth"]["disconnectedAt"] = json!("2026-12-25T10:00:00.000Z");
        s.apply_phase(&phase);
        assert!(!s.ws_connected);

        phase["realtimeHealth"]["disconnectedAt"] = Value::Null;
        s.apply_phase(&phase);
        assert!(s.ws_connected);
    }

    #[test]
    fn a_written_game_log_row_is_counted() {
        let mut s = Session::default();
        s.apply("addGameLogEvent", &json!({}));
        s.apply("addGameLogEvent", &json!({}));
        assert_eq!(s.game_log_rows, 2);
        assert_eq!(s.status.last_game_log_ms, 0.);
    }

    #[test]
    fn signing_out_clears_the_user() {
        let mut s = Session {
            user_id: "usr_1".into(),
            ..Session::default()
        };
        s.notified_menus.push("notification".into());
        s.sign_out();
        assert!(!s.ready());
        assert!(s.notified_menus.is_empty());
    }
}
