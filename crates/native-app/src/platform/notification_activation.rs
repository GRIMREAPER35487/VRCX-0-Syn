//! A clicked desktop notification opens what it is about
//! (`src-tauri`'s `desktop_notification_activation.rs`,
//! `commands/application/desktop_notification.rs`,
//! `desktopNotificationActivationService.ts`).
//!
//! The toast (or a desktop widget row) calls [`queue`] from any thread with a
//! `DesktopNotificationAction`. The latest one waits [`ACTIVATION_DELAY`]
//! (clicks in a burst keep only the last), then is held until the pump
//! ([`start`]) finds a signed-in user: it must belong to that user
//! (`take_for_owner`), shows the main window, and opens the user, group or
//! world dialog (`openUserDialog`, `openGroupDialog`, `openWorldDialog`).

use std::sync::Mutex;
use std::time::Duration;

use gpui::{App, Entity, Window};
use vrcx_0_core::vrchat_ids::{is_group_id, is_user_id};
use vrcx_0_runtime_host_desktop::notification::{
    DesktopNotificationAction, DesktopNotificationTarget,
};

use crate::entity::actions::{self, WorldTarget};
use crate::session::Session;

/// `DESKTOP_NOTIFICATION_ACTIVATION_DELAY`.
const ACTIVATION_DELAY: Duration = Duration::from_millis(300);
/// How often a ready activation is looked for.
const POLL: Duration = Duration::from_millis(200);

#[derive(Default)]
struct State {
    generation: u64,
    scheduled: Option<DesktopNotificationAction>,
    ready: Option<DesktopNotificationAction>,
}

/// `PendingDesktopNotificationActivations`.
pub struct Pending {
    state: Mutex<State>,
}

impl Pending {
    const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                generation: 0,
                scheduled: None,
                ready: None,
            }),
        }
    }

    /// Makes `action` the one waiting; returns its generation (0 on a
    /// poisoned lock).
    pub fn replace(&self, action: DesktopNotificationAction) -> u64 {
        let Ok(mut state) = self.state.lock() else {
            return 0;
        };
        state.generation = state.generation.wrapping_add(1).max(1);
        state.scheduled = Some(action);
        state.ready = None;
        state.generation
    }

    /// Makes the waiting action ready when `generation` is still the latest.
    pub fn promote_if_latest(&self, generation: u64) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if generation == 0 || state.generation != generation {
            return false;
        }
        state.ready = state.scheduled.take();
        state.ready.is_some()
    }

    pub fn has_ready(&self) -> bool {
        self.state.lock().is_ok_and(|state| state.ready.is_some())
    }

    /// `take_for_owner`: the ready target when it was for `owner`; it is
    /// taken either way.
    pub fn take_for_owner(&self, owner: &str) -> Option<DesktopNotificationTarget> {
        let action = self.state.lock().ok()?.ready.take()?;
        (action.owner_user_id.as_str() == owner).then_some(action.target)
    }
}

static PENDING: Pending = Pending::new();

/// `queue_desktop_notification_activation`: from the toast's `on_activated`
/// and the runtime's `open_activity_target`. Safe from any thread.
pub fn queue(action: DesktopNotificationAction) {
    let generation = PENDING.replace(action);
    if generation == 0 {
        tracing::warn!("failed to queue desktop notification activation");
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(ACTIVATION_DELAY);
        PENDING.promote_if_latest(generation);
    });
}

/// `takePendingDesktopNotificationActivation`'s dialogs.
fn open_target(target: DesktopNotificationTarget, window: &mut Window, cx: &mut App) {
    match target {
        DesktopNotificationTarget::OpenUserProfile { user_id } => {
            if !is_user_id(&user_id) {
                tracing::warn!(%user_id, "ignored desktop notification activation with invalid user id");
                return;
            }
            actions::open_user((user_id, String::new()), window, cx);
        }
        DesktopNotificationTarget::OpenLocation { location } => actions::open_world(
            WorldTarget {
                target: location,
                ..Default::default()
            },
            window,
            cx,
        ),
        DesktopNotificationTarget::OpenGroupProfile { group_id } => {
            if !is_group_id(&group_id) {
                tracing::warn!(%group_id, "ignored desktop notification activation with invalid group id");
                return;
            }
            actions::open_group((group_id, String::new()), window, cx);
        }
    }
}

/// Opens clicked notifications once a user is signed in. Call once with the
/// session.
pub fn start(session: &Entity<Session>, cx: &mut App) {
    let session = session.clone();
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(POLL).await;
        if !PENDING.has_ready() {
            continue;
        }
        cx.update(|cx| {
            let owner = session.read(cx).user_id.to_string();
            if owner.is_empty() {
                return;
            }
            let Some(target) = PENDING.take_for_owner(&owner) else {
                return;
            };
            // `show_main_window_for_desktop_notification` (built again when
            // background mode destroyed it).
            super::window_control::reveal(cx);
            let Some(handle) = super::main_window::current(cx) else {
                return;
            };
            let _ = handle.update(cx, |_, window, cx| open_target(target, window, cx));
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrcx_0_core::OwnerId;

    const OWNER: &str = "usr_12345678-1234-1234-1234-1234567890ab";
    const FIRST: &str = "usr_aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    const LAST: &str = "usr_bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";

    fn action(user: &str) -> DesktopNotificationAction {
        DesktopNotificationAction::open_user_profile(&OwnerId::new(OWNER), user).unwrap()
    }

    #[test]
    fn rapid_replacements_promote_only_the_latest_target() {
        let pending = Pending::new();
        let first = pending.replace(action(FIRST));
        let last = pending.replace(action(LAST));
        assert!(!pending.promote_if_latest(first));
        assert!(pending.promote_if_latest(last));
        assert_eq!(
            pending.take_for_owner(OWNER),
            Some(DesktopNotificationTarget::OpenUserProfile {
                user_id: LAST.into()
            })
        );
        assert!(!pending.has_ready());
    }

    #[test]
    fn a_target_for_another_owner_is_dropped() {
        let pending = Pending::new();
        let generation = pending.replace(action(FIRST));
        assert!(pending.promote_if_latest(generation));
        assert_eq!(
            pending.take_for_owner("usr_00000000-0000-0000-0000-000000000000"),
            None
        );
        assert_eq!(pending.take_for_owner(OWNER), None);
    }

    #[test]
    fn nothing_is_ready_before_the_delay() {
        let pending = Pending::new();
        pending.replace(action(FIRST));
        assert!(!pending.has_ready());
        assert_eq!(pending.take_for_owner(OWNER), None);
    }
}
