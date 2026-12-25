//! The privacy lock (`features/privacy-lock`): the overlay over the shell
//! while locked, and its password dialog.
//!
//! The shell draws [`overlay`] once per frame, last but for the dialogs
//! and toasts. The overlay is a view that follows the runtime's lock state
//! itself (a short poll of the runtime's snapshot, which also picks up the
//! side panel's and the tray's request to set up and engage the lock), so it
//! needs nothing from the shell but that one call.

mod actions;
mod lock_screen;
mod model;
mod password_dialog;
mod qr_verify;

use std::time::Duration;

use gpui::{
    anchored, deferred, div, point, prelude::*, AnyElement, AnyWindowHandle, App, Context, Entity,
    FocusHandle, Global, KeyDownEvent, MouseButton, Window,
};
use vrcx_0_native_kit::components::spinner;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::theme;
use vrcx_0_runtime_host_desktop::PrivacyLockSnapshot;

use lock_screen::LockScreen;
use model::{resolve_phase, Phase};

use crate::session::Session;

/// The window's title bar, which the overlay leaves uncovered
/// (`.vrcx-0-app-overlay`: `top: 2rem`).
const TITLE_BAR: f32 = 32.;
/// How often the runtime's lock state is read.
const POLL: Duration = Duration::from_millis(250);

/// The overlay's host, kept for the process.
struct HostGlobal(Entity<PrivacyLockHost>);

impl Global for HostGlobal {}

/// The state the runtime keeps for the signed-in user
/// (`useRuntimeStore.privacyLock`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LockState {
    pub revision: u64,
    pub user_id: String,
    pub locked: bool,
    pub has_password: bool,
}

impl From<PrivacyLockSnapshot> for LockState {
    fn from(s: PrivacyLockSnapshot) -> Self {
        Self {
            revision: s.revision,
            user_id: s.user_id,
            locked: s.locked,
            has_password: s.has_password,
        }
    }
}

pub(crate) struct PrivacyLockHost {
    session: Entity<Session>,
    window: AnyWindowHandle,
    state: LockState,
    /// `getCachedAuthSnapshot()`'s `hasLoginCredentials` for the current
    /// account.
    has_saved_password: bool,
    screen: Option<Entity<LockScreen>>,
    /// The window `screen`'s fields belong to.
    screen_window: Option<AnyWindowHandle>,
    focus: FocusHandle,
    _observe: gpui::Subscription,
}

impl PrivacyLockHost {
    fn new(session: &Entity<Session>, window: AnyWindowHandle, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(session, |_, _, cx| cx.notify());
        let this = Self {
            session: session.clone(),
            window,
            state: LockState::default(),
            has_saved_password: false,
            screen: None,
            screen_window: None,
            focus: cx.focus_handle(),
            _observe: observe,
        };
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(POLL).await;
            let Ok(Some(backend)) =
                this.update(cx, |this, cx| this.session.read(cx).backend.clone())
            else {
                if this.update(cx, |_, _| ()).is_err() {
                    break;
                }
                continue;
            };
            // `appPrivacyLockSetupRequestTake` and the lock state.
            let polled = backend
                .call(|h| {
                    let lock = h.privacy_lock();
                    (lock.snapshot(), lock.take_setup_request())
                })
                .await;
            let Some((snapshot, setup)) = polled else {
                continue;
            };
            if this
                .update(cx, |this, cx| {
                    this.apply(snapshot, cx);
                    if setup {
                        this.open_setup(true, cx);
                    }
                })
                .is_err()
            {
                break;
            }
        })
        .detach();
        this
    }

    /// The lock state as last read.
    pub fn snapshot(&self) -> &LockState {
        &self.state
    }

    pub fn has_saved_password(&self) -> bool {
        self.has_saved_password
    }

    /// `applyOutcome` / the `privacyLockState` event: a newer state replaces
    /// the old.
    pub fn apply(&mut self, snapshot: PrivacyLockSnapshot, cx: &mut Context<Self>) {
        let next = LockState::from(snapshot);
        if next.revision < self.state.revision || next == self.state {
            return;
        }
        let account_changed = next.user_id != self.state.user_id;
        self.state = next;
        if account_changed {
            self.refresh_saved_password(cx);
        }
        cx.notify();
    }

    /// Whether the signed-in account has a saved password
    /// (`savedCredentialsList.find(user.id === currentUserId)`).
    pub fn refresh_saved_password(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let user_id = self.session.read(cx).user_id.to_string();
        cx.spawn(async move |this, cx| {
            let saved = backend
                .call(move |h| {
                    h.saved_auth_snapshot()
                        .map(|snapshot| {
                            snapshot
                                .saved_credentials_list
                                .iter()
                                .find(|c| c.user.id == user_id)
                                .is_some_and(|c| c.has_login_credentials)
                        })
                        .unwrap_or(false)
                })
                .await
                .unwrap_or(false);
            let _ = this.update(cx, |this, cx| {
                this.has_saved_password = saved;
                cx.notify();
            });
        })
        .detach();
    }

    /// `openPrivacyLockDialog`.
    fn open_setup(&mut self, engage_after_setup: bool, cx: &mut Context<Self>) {
        let (session, host, first) = (self.session.clone(), cx.entity(), self.window);
        // `open` updates this host, which is in its own update here.
        cx.defer(move |cx| {
            // Background mode replaces the main window.
            let window = crate::platform::main_window::current(cx).unwrap_or(first);
            let _ = window.update(cx, |_, window, cx| {
                password_dialog::open(&session, &host, engage_after_setup, window, cx);
            });
        });
    }

    fn phase(&self, cx: &App) -> Phase {
        let current = self.session.read(cx).user_id.to_string();
        resolve_phase(&current, &self.state.user_id, self.state.locked)
    }
}

impl Render for PrivacyLockHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let phase = self.phase(cx);
        // A rebuilt window needs its own lock screen.
        if self.screen_window != Some(window.window_handle()) {
            if let Some(screen) = self.screen.take() {
                screen.update(cx, |s, cx| s.dispose(cx));
            }
            self.screen_window = Some(window.window_handle());
        }
        if !phase.covering() {
            if let Some(screen) = self.screen.take() {
                screen.update(cx, |s, cx| s.dispose(cx));
            }
            return div().absolute().size_0().into_any_element();
        }
        let p = theme(cx).palette().clone();
        let content: AnyElement = if phase == Phase::Locked {
            if self.screen.is_none() {
                // Queued ahead of `LockScreen`'s own focus of the code field
                // (deferred calls run in order), which must win.
                let focus = self.focus.clone();
                window.defer(cx, move |window, cx| window.focus(&focus, cx));
                let (session, host) = (self.session.clone(), cx.weak_entity());
                self.screen = Some(cx.new(|cx| LockScreen::new(&session, host, window, cx)));
                self.refresh_saved_password(cx);
            }
            div().children(self.screen.clone()).into_any_element()
        } else {
            // `pending`: a spinner while the lock state catches up.
            if let Some(screen) = self.screen.take() {
                screen.update(cx, |s, cx| s.dispose(cx));
            }
            spinner("privacy-lock-pending", cx).into_any_element()
        };
        let viewport = window.viewport_size();
        // `bg-background/60 backdrop-blur-lg`: the kit cannot blur, so the
        // cover is nearly opaque.
        let cover = p.alpha("background", 94.);
        deferred(
            anchored().position(point(px(0.), px(TITLE_BAR))).child(
                div()
                    .id("privacy-lock")
                    .occlude()
                    .track_focus(&self.focus)
                    // The lock swallows every key: no shortcut reaches the app.
                    .on_key_down(|_: &KeyDownEvent, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .w(viewport.width)
                    .h(viewport.height - px(TITLE_BAR))
                    .flex()
                    .flex_col()
                    // `overflow-y-auto`: centred by the child's auto margins,
                    // so a short window scrolls from the top, not clipped.
                    .smooth_scroll_y(window, cx)
                    .items_center()
                    .p(px(24.))
                    .bg(cover)
                    .child(div().flex_none().my_auto().child(content)),
            ),
        )
        // `z-[10000]`: over the app's dialogs and prompts.
        .with_priority(10_000)
        .into_any_element()
    }
}

/// Settings' Set / Change button: the lock code dialog without engaging the
/// lock afterwards (`openPrivacyLockDialog()`).
pub fn open_code_dialog(cx: &mut App) {
    let Some(host) = cx.try_global::<HostGlobal>().map(|g| g.0.clone()) else {
        return;
    };
    host.update(cx, |host, cx| host.open_setup(false, cx));
}

/// The harness's backend-free session: `user_id`'s lock state is unlocked
/// with no password (what the runtime reports for an account without a
/// privacy lock), so the overlay does not wait for a snapshot.
#[cfg(feature = "harness")]
pub fn harness_unlock(user_id: &str, cx: &mut App) {
    let Some(host) = cx.try_global::<HostGlobal>().map(|g| g.0.clone()) else {
        return;
    };
    host.update(cx, |host, cx| {
        if host.state.user_id != user_id {
            host.state = LockState {
                revision: host.state.revision + 1,
                user_id: user_id.to_string(),
                locked: false,
                has_password: false,
            };
            cx.notify();
        }
    });
}

/// The lock overlay (`PrivacyLockOverlay`), drawn over the shell while the
/// app is locked; `None` before there is a session to follow. Call it every
/// frame, after the page and before `dialogs::host::host`.
pub fn overlay(session: &Entity<Session>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    if cx.try_global::<HostGlobal>().is_none() {
        let (session, handle) = (session.clone(), window.window_handle());
        let host = cx.new(|cx| PrivacyLockHost::new(&session, handle, cx));
        cx.set_global(HostGlobal(host));
    }
    let host = cx.global::<HostGlobal>().0.clone();
    Some(host.into_any_element())
}
