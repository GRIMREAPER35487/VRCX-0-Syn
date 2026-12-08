//! The signed-in session as the WebView's `runtimeStore` / `sessionStore`
//! track it: auto-login at start, then the runtime's
//! `authenticatedRuntimePhase` snapshots (friend and favorites baselines).

use gpui::{prelude::*, App, Context, Entity, SharedString, WindowAppearance};
use serde_json::Value;
use tokio::sync::mpsc;
use vrcx_0_application::auth::AutoLoginStartInput;
use vrcx_0_contracts::game_log_query::{GameLogQuery, GameLogQueryOutput};
use vrcx_0_contracts::{resolve_config_key, ConfigWriteEntry};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::theme::{set_mode, Mode};

use crate::backend::{Backend, Event};
use crate::nav::{self, MenuItem};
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
    /// `gameLog.currentLocation`: the instance the game is in.
    pub current_location: String,
    /// `groupInstances.instances.length` (the Groups tab count).
    pub group_instance_count: usize,
    /// Bumped when live feed entries arrive (`realtimeFeedProjection`).
    pub feed_revision: u64,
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
    /// A projection asked for `clearNotificationMenuIfNoUnseen`; the title
    /// bell takes it once it has counted the unseen rows.
    pub notification_menu_clear: bool,
    /// Bumped on each `favoriteImportStatus` / `groupBanImportStatus` event
    /// (the latest payload is in `ancillary` under the event name).
    pub favorite_import_revision: u64,
    pub group_ban_import_revision: u64,
    /// `handleAuthSessionExpired`'s pending run: the user and the `auth`
    /// startup text to restore on `unchanged`.
    expiry: Option<(String, SharedString)>,
    /// The sign-in failure the login page shows (`failed`).
    pub auth_failure: SharedString,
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
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.)
}

/// `instanceLocationKey`: `world:instance` for a real instance.
/// `clampSidePanelWidth`.
/// `normalizeNavWidth`: 64..480, else 240.
pub fn normalize_nav_width(width: Option<f32>) -> f32 {
    match width {
        Some(w) if w.is_finite() => w.round().clamp(64., 480.),
        _ => 240.,
    }
}

pub fn clamp_side_panel_width(width: Option<f32>) -> f32 {
    match width {
        Some(w) if w.is_finite() => w.clamp(240., 700.),
        _ => 320.,
    }
}

pub fn instance_location_key(location: &str) -> Option<String> {
    let place = crate::roster::Place::parse(location.trim());
    (place.is_real_instance && !place.world_id.is_empty() && !place.instance_id.is_empty())
        .then(|| format!("{}:{}", place.world_id, place.instance_id))
}

/// `epochMs`: a number, or a date string, as ms; 0 when neither.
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

impl Session {
    /// `recordInstanceJoin`: keeps the first and the last join.
    pub fn record_instance_join(&mut self, location: &str, joined_at: &Value) {
        let (Some(key), epoch) = (instance_location_key(location), epoch_ms(joined_at)) else {
            return;
        };
        if epoch == 0. {
            return;
        }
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
                // `setInstanceJoinHistory` keeps the earliest per key.
                let mut joined = std::collections::HashMap::new();
                for row in rows {
                    let (Some(key), epoch) = (
                        instance_location_key(&row.location),
                        epoch_ms(&Value::String(row.created_at)),
                    ) else {
                        continue;
                    };
                    if epoch == 0. {
                        continue;
                    }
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
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as f64)
            .unwrap_or(0.);
        crate::entity::user::recently_online(self.online_at.get(user_id).copied(), now)
    }

    /// `setFavoritesSnapshot`: the roster's favourites and the group labels.
    pub fn apply_favorites_snapshot(&mut self, snapshot: &Value) {
        self.roster.apply_favorites(snapshot);
        let text = |g: &Value, k: &str| {
            g.get(k)
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string()
        };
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
        let mut writes = Vec::new();
        if let Some(layout) = layout {
            writes.push(("VRCX_customNavMenuLayoutList", layout.clone()));
            self.nav_layout_raw = layout;
        }
        if let Some(dashboards) = dashboards {
            writes.push(("VRCX_dashboardConfigs", dashboards.clone()));
            self.dashboards_raw = dashboards;
        }
        let center = self.pref_str("notificationLayout") == "notification-center";
        self.nav = nav::load(&self.nav_layout_raw, &self.dashboards_raw, center, |k| {
            t(k, cx).to_string()
        });
        self.set_config(writes, cx);
        cx.notify();
    }

    /// Writes config values (`configRepository.setString`), off the UI.
    pub fn set_config(&self, entries: Vec<(&str, String)>, cx: &mut App) {
        let Some(backend) = self.backend.clone() else {
            return;
        };
        let entries: Vec<ConfigWriteEntry> = entries
            .into_iter()
            .map(|(key, value)| ConfigWriteEntry {
                key: resolve_config_key(key),
                value,
            })
            .collect();
        cx.background_spawn(async move {
            if let Some(Err(error)) = backend.call(move |h| h.config_set_values(entries)).await {
                tracing::warn!("config write failed: {error}");
            }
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
                        .ok()
                        .and_then(|p| serde_json::to_value(p).ok());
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
                    s.preferences = prefs.unwrap_or(Value::Null);
                    let center = s.pref_str("notificationLayout") == "notification-center";
                    s.nav = nav::load(&layout, &dashboards, center, |k| t(k, cx).to_string());
                    s.nav_layout_raw = layout;
                    s.dashboards_raw = dashboards;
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
            // The saved language (`setAppLanguagePreference` writes `appLanguage`).
            if let Some(saved) = backend.call(|h| h.config_string("appLanguage", "")).await {
                if !saved.trim().is_empty() {
                    let _ = session.update(cx, |_, cx| {
                        vrcx_0_native_kit::i18n::set_locale(saved.trim(), cx);
                        cx.refresh_windows();
                    });
                }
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
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn apply_phase(&mut self, payload: &Value) {
        let str_of = |k: &str| payload.get(k).and_then(Value::as_str).unwrap_or_default();
        self.user_id = str_of("userId").to_string().into();
        self.phase = str_of("phase").to_string().into();
        if let Some(friends) = payload
            .pointer("/friendBaseline/snapshot/friendsById")
            .and_then(Value::as_object)
        {
            self.friend_count = friends.len();
        }
        // `initializeRealtimeTransport`: connected once the realtime step is
        // ready with a transport epoch.
        let realtime = payload.pointer("/realtime/status").and_then(Value::as_str);
        if payload
            .get("realtimeTransport")
            .is_some_and(|t| !t.is_null())
            && realtime == Some("ready")
        {
            if !self.ws_connected {
                self.status.last_connected_ms = payload.get("updatedAt").map_or(0., epoch_ms);
                if self.status.last_connected_ms == 0. {
                    self.status.last_connected_ms = now_ms();
                }
            }
            self.ws_connected = true;
        }
        self.apply_realtime_recovery(payload);
        if let Some(snapshot) = payload
            .pointer("/friendBaseline/snapshot")
            .filter(|v| v.is_object())
        {
            self.roster.apply_baseline(snapshot);
            self.roster_revision += 1;
        }
        if let Some(snapshot) = payload
            .pointer("/favoritesBaseline/snapshot")
            .filter(|v| v.is_object())
        {
            // A new baseline (not every phase event repeats a changed one):
            // the favorites pages reload from it.
            if self.phase_snapshot.pointer("/favoritesBaseline/snapshot") != Some(snapshot) {
                self.favorites_revision += 1;
            }
            self.apply_favorites_snapshot(snapshot);
        }
        if let Some(endpoint) = payload.get("endpoint").and_then(Value::as_str) {
            self.endpoint = endpoint.to_string();
        }
        self.phase_snapshot = payload.clone();
    }

    /// `authenticatedSessionProjection` / the combined snapshot's
    /// `authenticatedSession`.
    fn apply_session(&mut self, session: &Value) {
        if let Some(user) = session.get("currentUserSnapshot").filter(|u| u.is_object()) {
            self.current_user = user.clone();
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
        self.current_user = Value::Null;
        self.ws_connected = false;
        self.auto_login = false;
        self.roster = Roster::default();
        self.roster_revision += 1;
        self.group_instances.clear();
        self.group_instance_count = 0;
        self.notified_menus.clear();
        self.notifications_revision += 1;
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
        let text = |k: &str| {
            payload
                .get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        let location = text("instanceLocation");
        if location.is_empty() {
            return;
        }
        let queue = &mut self.status.queue;
        match payload.get("kind").and_then(Value::as_str) {
            Some("ready") => {
                if queue.instance_location.is_empty() || queue.instance_location == location {
                    *queue = InstanceQueue::default();
                }
            }
            Some("left") => {
                if queue.instance_location == location {
                    *queue = InstanceQueue::default();
                }
            }
            _ => {
                let label = if queue.instance_location == location && !queue.label.is_empty() {
                    queue.label.clone()
                } else {
                    [text("worldName"), text("worldId"), location.clone()]
                        .into_iter()
                        .find(|s| !s.is_empty())
                        .unwrap_or_default()
                };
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
        Self::hydrate(this, &backend, cx);
        let session = this.downgrade();
        cx.spawn(async move |cx| {
            while let Some((name, payload)) = events.recv().await {
                let ok = session.update(cx, |s, cx| {
                    s.apply(&name, &payload);
                    match name.as_str() {
                        "authSessionExpired" => s.apply_auth_expired(&payload, cx),
                        "gameClientEvent" => game_client_toast(&payload, cx),
                        _ => {}
                    }
                    s.load_join_history(cx);
                    cx.notify();
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();

        let session = this.downgrade();
        cx.spawn(async move |cx| {
            let saved = backend.call(|h| h.saved_auth_snapshot()).await;
            let user = match saved {
                Some(Ok(snapshot)) => snapshot.last_user_logged_in.unwrap_or_default(),
                Some(Err(error)) => {
                    let _ = session.update(cx, |s, cx| {
                        s.auth = format!("Saved login unreadable: {error}").into();
                        cx.notify();
                    });
                    return;
                }
                None => return,
            };
            if user.is_empty() {
                let _ = session.update(cx, |s, cx| {
                    s.auth = "No saved login.".into();
                    cx.notify();
                });
                return;
            }
            // `isAutoLoginStartBlocked`: wait for the database upgrade.
            crate::auth::wait_database_ready(cx).await;
            let _ = session.update(cx, |s, cx| {
                s.auth = format!("Logging in as {user}…").into();
                s.auto_login = true;
                cx.notify();
            });
            let outcome = backend
                .call_async(move |h| async move {
                    h.start_auto_login(AutoLoginStartInput { user_id: user })
                        .await
                })
                .await;
            let text: SharedString = match outcome {
                Some(Ok(outcome)) => serde_json::to_value(&outcome)
                    .ok()
                    .and_then(|v| v.get("status").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_else(|| "done".into())
                    .into(),
                Some(Err(error)) => format!("Login failed: {error}").into(),
                None => "Login task stopped.".into(),
            };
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
                    "favoritesChanged" => self.favorites_revision += 1,
                    "favoriteImportStatus" => self.favorite_import_revision += 1,
                    "groupBanImportStatus" => self.group_ban_import_revision += 1,
                    _ => {}
                }
                self.set_ancillary(name, payload)
            }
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
                self.group_instances_error = payload
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
            }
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
                self.roster_revision += 1;
            }
            "authenticatedSessionProjection" => {
                if let Some(session) = payload.get("session") {
                    self.apply_session(session);
                }
            }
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

#[cfg(test)]
mod event_tests {
    use super::*;
    use serde_json::json;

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
    fn toast_levels_map_to_kinds() {
        assert!(matches!(toast_kind("warning"), ToastKind::Warning));
        assert!(matches!(toast_kind("error"), ToastKind::Error));
        assert!(matches!(toast_kind("other"), ToastKind::Plain));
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
