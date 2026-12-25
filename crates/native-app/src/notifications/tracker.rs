//! What the WebView keeps alive for the whole session around VRChat's
//! notifications, whichever page is open:
//!
//! - the sign-in sync (`AppNavMenu`'s effect: `refreshVrcNotificationsForCurrentUser`
//!   once the session is ready runs `appNotificationSync`), run again after a
//!   reconnect (`socket.onopen`'s `refreshNotifications`);
//! - the unseen count (`vrcNotificationStore.unseenCount`) re-read when the
//!   session's `notifications_revision` moves;
//! - the tray and taskbar dots (`shellNotificationDotService.ts`
//!   `syncShellNotificationDot`).

use std::time::{Duration, Instant};

use gpui::{App, Entity};
use vrcx_0_contracts::notifications::NotificationListQueryInput;
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use super::model;
use crate::platform::{main_window, taskbar};
use crate::session::Session;

/// `NOTIFICATION_LIST_LOAD_LIMIT`.
const LIST_LIMIT: i64 = 500;
/// How often the session's revision and the preferences are looked at (no
/// I/O).
const TICK: Duration = Duration::from_millis(500);
/// The wait between a projection and the re-read (the runtime's write lands
/// first).
const SETTLE: Duration = Duration::from_millis(400);
/// The safety-net re-read.
const FALLBACK: Duration = Duration::from_secs(30);
/// The least time between a sync and the one a reconnect asks for.
const RECONNECT_SYNC_GAP: Duration = Duration::from_secs(180);

/// What the loop reads from the session each tick.
struct Snapshot {
    user: String,
    ready: bool,
    revision: u64,
    connection: u64,
    backend: Option<crate::backend::Backend>,
    friend_log_dot: bool,
    notification_dot: bool,
    center_layout: bool,
    tray_dot_enabled: bool,
    taskbar_dot_enabled: bool,
}

/// The socket seen last, and whether a later one still owes a sync.
#[derive(Default)]
struct ReconnectSync {
    connection: u64,
    pending: bool,
}

impl ReconnectSync {
    /// `connection` is 0 until a socket has connected. The first one is
    /// covered by the sign-in sync.
    fn observe(&mut self, connection: u64) {
        if connection == 0 || connection == self.connection {
            return;
        }
        self.pending |= self.connection != 0;
        self.connection = connection;
    }

    fn due(&self, since_sync: Option<Duration>) -> bool {
        self.pending && since_sync.is_none_or(|since| since >= RECONNECT_SYNC_GAP)
    }
}

/// `notificationDotActive`: unread VRChat notifications, or a menu dot (the
/// notification page's own only counts when the center is not the layout).
pub fn dot_active(
    unseen: usize,
    center_layout: bool,
    notification_menu: bool,
    friend_log_menu: bool,
) -> bool {
    let unread = unseen > 0;
    if center_layout {
        return unread || friend_log_menu;
    }
    unread || notification_menu || friend_log_menu
}

/// Whether the window was built again since the last look.
fn window_returned(was_destroyed: &mut bool, destroyed: bool) -> bool {
    std::mem::replace(was_destroyed, destroyed) && !destroyed
}

/// The tray and the taskbar dots for `active`
/// (`notificationIconDot && active`, `taskbarIconDot && active`).
pub fn dots(active: bool, tray_enabled: bool, taskbar_enabled: bool) -> (bool, bool) {
    (tray_enabled && active, taskbar_enabled && active)
}

fn unseen_count(h: &DesktopRuntimeHostState, owner: String) -> Option<usize> {
    let rows = h
        .local_data()
        .notification_list_query(NotificationListQueryInput {
            user_id: owner,
            search: String::new(),
            filters: Vec::new(),
            per_table_limit: LIST_LIMIT * 2,
            limit: LIST_LIMIT,
            include_unseen: true,
            cursor: None,
        })
        .ok()?;
    Some(rows.iter().filter(|r| model::is_unseen(r)).count())
}

/// Starts the sync, the count and the dots. Call once with the session.
pub fn start(session: &Entity<Session>, cx: &mut App) {
    let session = session.clone();
    cx.spawn(async move |cx| {
        let mut synced_for = String::new();
        let mut reconnect = ReconnectSync::default();
        let mut last_sync: Option<Instant> = None;
        let mut seen_revision = u64::MAX;
        let mut last_read = Instant::now() - FALLBACK;
        let mut unseen = 0usize;
        // The dots as last applied (`force` applies both once).
        let mut applied: Option<(bool, bool)> = None;
        let mut was_destroyed = false;
        let mut published = 0usize;
        loop {
            cx.background_executor().timer(TICK).await;
            let snap = cx.update(|cx| {
                let s = session.read(cx);
                Snapshot {
                    user: s.user_id.to_string(),
                    ready: s.ready(),
                    revision: s.notifications_revision,
                    connection: s.realtime_connection,
                    backend: s.backend.clone(),
                    friend_log_dot: s.notified_menus.iter().any(|k| k == "friend-log"),
                    notification_dot: s.notified_menus.iter().any(|k| k == "notification"),
                    center_layout: s.pref_str("notificationLayout") == "notification-center",
                    tray_dot_enabled: s.pref_bool("notificationIconDot", true),
                    taskbar_dot_enabled: s.pref_bool("taskbarIconDot", true),
                }
            });

            // Background mode cleared the tray's dot and destroyed the
            // window with the taskbar button: apply both again.
            if window_returned(&mut was_destroyed, main_window::is_destroyed()) {
                applied = None;
            }

            // Signed out (`resetVrcNotificationState`).
            if !snap.ready {
                synced_for.clear();
                reconnect = ReconnectSync::default();
                seen_revision = u64::MAX;
                unseen = 0;
            }

            // `refreshVrcNotificationsForCurrentUser` once the session is
            // ready: `appNotificationSync`, then the rows are read again. A
            // reconnect syncs again for what arrived while the socket was down.
            let signed_in = snap.ready && synced_for != snap.user;
            if signed_in {
                reconnect = ReconnectSync::default();
            }
            if snap.ready {
                reconnect.observe(snap.connection);
            }
            let reconnected =
                snap.ready && !signed_in && reconnect.due(last_sync.map(|at| at.elapsed()));
            if signed_in || reconnected {
                if let Some(backend) = snap.backend.clone() {
                    synced_for = snap.user.clone();
                    reconnect.pending = false;
                    last_sync = Some(Instant::now());
                    let result = backend
                        .call_async(|h| async move {
                            h.sync_notifications()
                                .await
                                .map(|_| ())
                                .map_err(|e| e.to_string())
                        })
                        .await;
                    if let Some(Err(error)) = result {
                        tracing::warn!(%error, "notification sync failed");
                        // A reconnect's sync is tried again after the gap.
                        reconnect.pending |= reconnected;
                    }
                    // The pages and the bell follow this revision.
                    cx.update(|cx| {
                        session.update(cx, |s, cx| {
                            s.notifications_revision += 1;
                            cx.notify();
                        })
                    });
                    seen_revision = u64::MAX;
                    continue;
                }
            }

            let due =
                snap.ready && (snap.revision != seen_revision || last_read.elapsed() >= FALLBACK);
            if due {
                if seen_revision != u64::MAX && snap.revision != seen_revision {
                    cx.background_executor().timer(SETTLE).await;
                }
                if let Some(backend) = snap.backend.clone() {
                    let owner = snap.user.clone();
                    let count = backend.call(move |h| unseen_count(h, owner)).await;
                    seen_revision = snap.revision;
                    last_read = Instant::now();
                    if let Some(Some(count)) = count {
                        unseen = count;
                    }
                }
            }

            if unseen != published {
                published = unseen;
                cx.update(|cx| {
                    session.update(cx, |s, cx| {
                        s.notifications_unseen = unseen;
                        cx.notify();
                    })
                });
            }

            // `syncShellNotificationDot`.
            let active = dot_active(
                unseen,
                snap.center_layout,
                snap.notification_dot,
                snap.friend_log_dot,
            );
            let next = dots(active, snap.tray_dot_enabled, snap.taskbar_dot_enabled);
            if applied != Some(next) {
                let (tray_changed, taskbar_changed) = match applied {
                    Some(previous) => (previous.0 != next.0, previous.1 != next.1),
                    None => (true, true),
                };
                applied = Some(next);
                if tray_changed {
                    if let Some(backend) = snap.backend.clone() {
                        let notify = next.0;
                        let _ = backend
                            .call(move |h| h.set_frontend_tray_notification(notify))
                            .await;
                    }
                }
                if taskbar_changed {
                    taskbar::set_notification(next.1);
                }
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_layout_ignores_the_notification_menu_dot() {
        assert!(!dot_active(0, true, true, false));
        assert!(dot_active(2, true, false, false));
        assert!(dot_active(0, true, false, true));
    }

    #[test]
    fn table_layout_counts_the_notification_menu_dot() {
        assert!(dot_active(0, false, true, false));
        assert!(!dot_active(0, false, false, false));
        assert!(dot_active(0, false, false, true));
    }

    #[test]
    fn only_a_later_socket_asks_for_a_sync_and_not_too_often() {
        let mut reconnect = ReconnectSync::default();
        reconnect.observe(0);
        reconnect.observe(3);
        reconnect.observe(3);
        assert!(!reconnect.due(None));
        reconnect.observe(4);
        assert!(!reconnect.due(Some(Duration::from_secs(10))));
        assert!(reconnect.due(Some(RECONNECT_SYNC_GAP)));
        assert!(reconnect.due(None));
    }

    #[test]
    fn the_dots_are_applied_again_once_the_window_returns() {
        let mut was = false;
        assert!(!window_returned(&mut was, false));
        assert!(!window_returned(&mut was, true));
        assert!(!window_returned(&mut was, true));
        assert!(window_returned(&mut was, false));
        assert!(!window_returned(&mut was, false));
    }

    #[test]
    fn dots_follow_their_settings() {
        assert_eq!(dots(true, true, false), (true, false));
        assert_eq!(dots(false, true, true), (false, false));
        assert_eq!(dots(true, false, true), (false, true));
    }
}
