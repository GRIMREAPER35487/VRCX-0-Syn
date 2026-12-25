//! The login screen (`src/features/auth/`: `LoginPage`) and the gate that
//! shows it instead of the shell while the session is signed out.
//!
//! The login calls are the ones `authExecutionService` makes through
//! `appVrchatAuthSession*`: `start_login_session` (basic or saved
//! credential), `respond_login_session` for the two-factor challenge,
//! `cancel_login_session`; the saved accounts come from
//! `saved_auth_snapshot` / `delete_saved_credential`. The runtime installs
//! the authenticated session itself; the gate switches to the shell once the
//! runtime's phase event gives the session a user.

pub mod auto_login;
mod calls;
mod legacy;
mod qr;
mod two_factor;
mod view;

pub(crate) use qr::{format_remaining, seconds_until};

use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, AsyncApp, Context, Entity, Global, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_application::auth::LoginSessionStartInput;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, secret_input_state};
use vrcx_0_native_kit::panels::ToastKind;

use crate::entity::actions::toast;
use crate::session::Session;
use crate::shell::Shell;

/// `sessionStore.databaseReady`: false until the database upgrade flow
/// (`dialogs::system::database_upgrade::initialize`) says the database is
/// usable. Sign-in and the startup auto-login wait for it.
#[derive(Default)]
struct DatabaseReady(bool);

impl Global for DatabaseReady {}

/// `setSessionState({ databaseReady })`; the login page follows it.
pub fn set_database_ready(ready: bool, cx: &mut App) {
    cx.set_global(DatabaseReady(ready));
}

/// `databaseReady`.
pub fn database_ready(cx: &App) -> bool {
    cx.try_global::<DatabaseReady>().is_some_and(|g| g.0)
}

/// Resolves once `databaseReady` is true: the startup auto-login's wait
/// (`isAutoLoginStartBlocked` while `!databaseReady`).
pub async fn wait_database_ready(cx: &mut AsyncApp) {
    loop {
        if cx.update(|cx| database_ready(cx)) {
            return;
        }
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
    }
}

/// One saved account (`SavedCredentialRecord`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Account {
    pub id: String,
    pub display_name: String,
    pub username: String,
    /// `loginParams.username`: what the form is filled with.
    pub login_username: String,
    pub icon_url: String,
    pub has_login_credentials: bool,
}

impl Account {
    /// `getLoginUserDisplayName`.
    pub fn name(&self) -> String {
        [&self.display_name, &self.username, &self.id]
            .into_iter()
            .find(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| "account".into())
    }
}

/// What the page is waiting on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Busy {
    Idle,
    /// A manual sign-in (`isSubmitting`).
    Submitting,
    /// A saved account's sign-in (`activeSavedUserId`).
    Saved(String),
    /// A two-factor code is being checked.
    Verifying,
    /// Signed in; waiting for the runtime to start the session.
    Finishing,
    /// A QR (device) sign-in is running (`executeDeviceLogin`).
    Device,
}

pub struct LoginPage {
    pub(crate) session: Entity<Session>,
    pub(crate) accounts: Vec<Account>,
    pub(crate) accounts_loaded: bool,
    accounts_loading: bool,
    /// `manualLoginSelected`: the form instead of the saved accounts.
    pub(crate) manual: bool,
    /// `preparedAccount`: a saved account without a password.
    pub(crate) prepared: Option<Account>,
    pub(crate) username: Entity<InputState>,
    pub(crate) password: Entity<InputState>,
    pub(crate) save_credentials: bool,
    pub(crate) username_error: SharedString,
    pub(crate) password_error: SharedString,
    pub(crate) busy: Busy,
    /// The last sign-in failure, drawn above the form.
    pub(crate) failure: Option<SharedString>,
    pub(crate) challenge: Option<two_factor::Challenge>,
    /// What started the running attempt (for "Resend Email").
    pub(crate) last_input: Option<LoginSessionStartInput>,
    /// The saved account being signed in (its name for the toast).
    pub(crate) saved_name: Option<String>,
    pub(crate) explainer_open: bool,
    /// `qrLogin`: the QR card's state.
    pub(crate) qr: qr::QrView,
    /// `pendingDeviceLogin`: the code being waited on.
    pub(crate) device: Option<qr::DevicePending>,
    /// `preparedAccountExpired`: the prepared account's session ran out.
    pub(crate) expired_account: bool,
    /// Bumped per attempt so a late answer for a cancelled one is ignored.
    pub(crate) attempt: u64,
    /// The attempt still waiting for its answer when the session got its
    /// user, and what it was: the runtime's phase event can beat the reply.
    overtaken: Option<(u64, Busy)>,
    was_ready: bool,
    _subs: Vec<Subscription>,
}

impl LoginPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let username = input_state("", "", window, cx);
        let password = secret_input_state("", "", window, cx);
        let mut subs = vec![
            cx.observe_in(&session, window, |this, session, window, cx| {
                let ready = session.read(cx).ready();
                if ready && !this.was_ready {
                    this.signed_in(window, cx);
                } else if !ready && this.was_ready {
                    // Signed out: the saved accounts may have changed.
                    this.accounts_loaded = false;
                }
                this.was_ready = ready;
                // `authSessionExpired` `failed`: the startup task's error text.
                let failure = session.update(cx, |s, _| std::mem::take(&mut s.auth_failure));
                if !failure.is_empty() {
                    this.failure = Some(failure);
                }
                this.load_accounts(cx);
                cx.notify();
            }),
        ];
        // `databaseReady` changing enables or disables the controls.
        subs.push(cx.observe_global::<DatabaseReady>(|_, cx| cx.notify()));
        // The startup auto-login's results for this page (`render` takes them).
        subs.push(cx.observe_global::<auto_login::Handoff>(|_, cx| cx.notify()));
        for (state, is_password) in [(&username, false), (&password, true)] {
            subs.push(cx.subscribe_in(
                state,
                window,
                move |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        // `onCancelAutoLogin`: typing stops the countdown.
                        auto_login::cancel_pending(cx);
                        // `setLoginErrors`: typing clears that field's error.
                        if is_password {
                            this.password_error = SharedString::default();
                        } else {
                            this.username_error = SharedString::default();
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } if !input.read(cx).is_composing() => {
                        this.submit(window, cx)
                    }
                    _ => {}
                },
            ));
        }
        let was_ready = session.read(cx).ready();
        let mut page = Self {
            session,
            accounts: Vec::new(),
            accounts_loaded: false,
            accounts_loading: false,
            manual: false,
            prepared: None,
            username,
            password,
            save_credentials: true,
            username_error: SharedString::default(),
            password_error: SharedString::default(),
            busy: Busy::Idle,
            failure: None,
            challenge: None,
            last_input: None,
            saved_name: None,
            explainer_open: false,
            qr: qr::QrView::Closed,
            device: None,
            expired_account: false,
            attempt: 0,
            overtaken: None,
            was_ready,
            _subs: subs,
        };
        page.load_accounts(cx);
        page
    }

    /// The typed username and password are not kept past a sign-in.
    fn clear_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for input in [&self.username, &self.password] {
            input.update(cx, |i, cx| i.set_value("", window, cx));
        }
        self.username_error = SharedString::default();
        self.password_error = SharedString::default();
    }

    /// The session got its user: the gate shows the shell now.
    fn signed_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waiting = matches!(
            self.busy,
            Busy::Submitting | Busy::Saved(_) | Busy::Verifying | Busy::Device
        );
        self.overtaken = waiting.then(|| (self.attempt, self.busy.clone()));
        self.clear_form(window, cx);
        self.busy = Busy::Idle;
        self.challenge = None;
        self.last_input = None;
        self.failure = None;
        self.manual = false;
        self.prepared = None;
        self.expired_account = false;
        self.qr = qr::QrView::Closed;
        self.device = None;
        self.attempt += 1;
        // `closeAuthFailureToasts`.
        auto_login::close_failure_toasts(cx);
        cx.notify();
    }

    /// What the startup auto-login left for this page: the saved accounts
    /// of its snapshot, an account to sign in again by hand
    /// (`pendingLoginAccountStore`) or a two-factor challenge.
    pub(crate) fn consume_handoff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handoff = auto_login::take_handoff(cx);
        if let Some(accounts) = handoff.accounts {
            self.accounts = accounts;
            self.accounts_loaded = true;
        }
        if let Some(pending) = handoff.pending {
            // `onCancelAutoLogin` + `onPrepareSavedAccount` +
            // `setPreparedAccountExpired` + `setManualLoginSelected`.
            self.use_other_account(Some(&pending.account), window, cx);
            self.expired_account = pending.expired;
        } else if let Some(challenge) = handoff.challenge {
            self.last_input = Some(LoginSessionStartInput::SavedCredential {
                user_id: challenge.user_id,
            });
            self.show_challenge(challenge.attempt_id, challenge.mode, false, window, cx);
        }
        cx.notify();
    }

    /// `isAuthBusy`: the controls are disabled (`isDatabaseBlocked` is
    /// `!databaseReady`).
    pub(crate) fn auth_busy(&self, cx: &gpui::App) -> bool {
        let session = self.session.read(cx);
        !database_ready(cx)
            || self.busy != Busy::Idle
            || session.auto_login
            || session.backend.is_none()
    }

    /// The `!databaseReady` guard every sign-in starts with: the error
    /// toast and true while the database is still starting up.
    pub(crate) fn database_pending(&self, cx: &mut Context<Self>) -> bool {
        if database_ready(cx) {
            return false;
        }
        toast(
            ToastKind::Error,
            t("common.status.database_initialization_is_still_pending", cx),
            cx,
        );
        true
    }

    /// `getSavedAuthSnapshot`.
    fn load_accounts(&mut self, cx: &mut Context<Self>) {
        if self.accounts_loaded || self.accounts_loading {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.accounts_loading = true;
        cx.spawn(async move |this, cx| {
            let snapshot = backend.call(|h| h.saved_auth_snapshot()).await;
            let _ = this.update(cx, |this, cx| {
                this.accounts_loading = false;
                this.accounts_loaded = true;
                match snapshot {
                    Some(Ok(snapshot)) => this.accounts = calls::accounts_of(&snapshot),
                    Some(Err(error)) => {
                        let error = error.to_string();
                        let message = if error.is_empty() {
                            t("view.auth.toast.failed_to_load_saved_auth_snapshot", cx)
                        } else {
                            error.into()
                        };
                        toast(ToastKind::Error, message, cx);
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `hasSavedAccounts`.
    pub(crate) fn has_saved_accounts(&self) -> bool {
        self.accounts_loaded && !self.accounts.is_empty()
    }
}

/// The root view: the login screen while signed out, the shell once the
/// session has a user.
pub struct AuthGate {
    session: Entity<Session>,
    shell: Entity<Shell>,
    login: Entity<LoginPage>,
    /// Whether the login page was showing last frame (the router's
    /// `/login` effect for sidebar window mode).
    on_login: Option<bool>,
}

impl AuthGate {
    pub fn new(
        session: Entity<Session>,
        shell: Entity<Shell>,
        login: Entity<LoginPage>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        Self {
            session,
            shell,
            login,
            on_login: None,
        }
    }
}

impl Render for AuthGate {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::shell::apply_display_prefs(&self.session, window, cx);
        let ready = self.session.read(cx).ready();
        if self.on_login != Some(!ready) {
            if self.on_login == Some(false) {
                // Signed out: nothing of that account stays open over the
                // login page, or into the next account.
                window.defer(cx, |window, cx| {
                    crate::entity::modal::dismiss_all(window, cx);
                    crate::dialogs::host::close_all(window, cx);
                    crate::notifications::set_open(false, cx);
                });
            }
            self.on_login = Some(!ready);
            if ready {
                cx.defer(crate::platform::sidebar_mode::restore_after_login);
            } else {
                cx.defer(crate::platform::sidebar_mode::leave_for_login);
            }
        }
        let child: AnyElement = if ready {
            self.shell.clone().into_any_element()
        } else {
            self.login.clone().into_any_element()
        };
        div().size_full().child(child)
    }
}
