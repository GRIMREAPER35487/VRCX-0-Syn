//! `PrivacyLockPasswordDialog`: set, change or clear the lock code (opened
//! from the settings and, with `engage_after_setup`, from the side panel's
//! lock action).

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, FontWeight, Window};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Tabs};
use vrcx_0_native_kit::extras::{focus_otp, InputOtp, OtpPattern, OtpState};
use vrcx_0_native_kit::forms::{field_description, field_error, label};
use vrcx_0_native_kit::i18n::{t, t_count};
use vrcx_0_native_kit::input::{secret_input_state, TextInput};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_xl, text, theme};

use super::actions::{failed_text, message_text, run, Call, Outcome};
use super::model::{validate_new_password, DialogView, LOCK_CODE_LENGTH};
use super::qr_verify::QrVerify;
use super::PrivacyLockHost;
use crate::dialogs::host;
use crate::entity::actions::toast;
use crate::session::Session;

const DIALOG: &str = "privacy-lock-password";

/// `sm:max-w-sm`.
fn width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    384f32.min(f32::from(viewport.width) - 32.)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
    Password,
    Qr,
}

#[derive(Default)]
struct Errors {
    current: String,
    next: String,
    confirm: String,
    account: String,
    form: String,
}

pub(crate) struct PasswordDialog {
    session: Entity<Session>,
    host: gpui::WeakEntity<PrivacyLockHost>,
    engage_after_setup: bool,
    view: Option<DialogView>,
    clear_method: Method,
    current: Entity<OtpState>,
    next: Entity<OtpState>,
    confirm: Entity<OtpState>,
    account: Entity<InputState>,
    errors: Errors,
    submitting: bool,
    qr: Option<Entity<QrVerify>>,
    window: gpui::AnyWindowHandle,
    _subscription: gpui::Subscription,
}

/// `openPrivacyLockDialog`.
pub(crate) fn open(
    session: &Entity<Session>,
    host_entity: &Entity<PrivacyLockHost>,
    engage_after_setup: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let host_weak = host_entity.downgrade();
    host_entity.update(cx, |h, cx| h.refresh_saved_password(cx));
    let session = session.clone();
    let dialog =
        cx.new(|cx| PasswordDialog::new(&session, host_weak, engage_after_setup, window, cx));
    let footer_dialog = dialog.clone();
    let close_dialog = dialog.clone();
    let mut spec =
        host::DialogSpec::popover(width).footer(move |_, cx| footer_bar(&footer_dialog, cx));
    // However it closes, a QR verification in flight is cancelled.
    spec.on_close = Some(Box::new(move |_, cx| {
        close_dialog.update(cx, |d, cx| d.stop_qr(cx));
    }));
    host::open(DIALOG, dialog.clone(), spec, window, cx);
    // `autoFocus` of the first field.
    window.defer(cx, move |window, cx| {
        let first = {
            let d = dialog.read(cx);
            match d.active_view(cx) {
                DialogView::Change => Some(d.current.clone()),
                DialogView::Create => Some(d.next.clone()),
                DialogView::Clear => None,
            }
        };
        if let Some(first) = first {
            focus_otp(&first, window, cx);
        }
    });
}

impl PasswordDialog {
    fn new(
        session: &Entity<Session>,
        host: gpui::WeakEntity<PrivacyLockHost>,
        engage_after_setup: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = cx.weak_entity();
        let code = |cx: &mut Context<Self>| {
            let state = cx.new(|cx| OtpState::new(LOCK_CODE_LENGTH, OtpPattern::Digits, cx));
            let this = this.clone();
            // `setErrors({})` on every edit.
            state.update(cx, |otp, _| {
                otp.on_change(move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.errors = Errors::default();
                        cx.notify();
                    });
                });
            });
            state
        };
        let (current, next, confirm) = (code(cx), code(cx), code(cx));
        let placeholder = t("privacy_lock.field.account_password", cx);
        let account = secret_input_state(&placeholder, "", window, cx);
        let subscription = cx.subscribe_in(
            &account,
            window,
            |this: &mut PasswordDialog, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                InputEvent::Change => {
                    this.errors = Errors::default();
                    cx.notify();
                }
                _ => {}
            },
        );
        Self {
            session: session.clone(),
            host,
            engage_after_setup,
            view: None,
            clear_method: Method::Password,
            current,
            next,
            confirm,
            account,
            errors: Errors::default(),
            submitting: false,
            qr: None,
            window: window.window_handle(),
            _subscription: subscription,
        }
    }

    fn has_password(&self, cx: &App) -> bool {
        self.host
            .upgrade()
            .is_some_and(|h| h.read(cx).snapshot().has_password)
    }

    fn locked(&self, cx: &App) -> bool {
        self.host
            .upgrade()
            .is_some_and(|h| h.read(cx).snapshot().locked)
    }

    fn has_saved_account_password(&self, cx: &App) -> bool {
        self.host
            .upgrade()
            .is_some_and(|h| h.read(cx).has_saved_password())
    }

    /// `activeView`.
    fn active_view(&self, cx: &App) -> DialogView {
        self.view.unwrap_or(if self.has_password(cx) {
            DialogView::Change
        } else {
            DialogView::Create
        })
    }

    /// `showSubmit`.
    fn show_submit(&self, cx: &App) -> bool {
        self.active_view(cx) != DialogView::Clear
            || (self.clear_method == Method::Password && self.has_saved_account_password(cx))
    }

    /// `resetForm`.
    fn reset_form(
        &mut self,
        next_view: Option<DialogView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view = next_view;
        for otp in [&self.current, &self.next, &self.confirm] {
            otp.update(cx, |otp, _| otp.set_value(""));
        }
        self.account.update(cx, |a, cx| a.set_value("", window, cx));
        self.errors = Errors::default();
        cx.notify();
    }

    fn stop_qr(&mut self, cx: &mut App) {
        if let Some(qr) = self.qr.take() {
            qr.update(cx, |qr, cx| qr.stop(cx));
        }
    }

    /// The QR verification is shown on the clear view's QR tab, and only
    /// while the app is not locked (the lock screen runs its own).
    fn sync_qr(&mut self, cx: &mut Context<Self>) {
        let show = self.active_view(cx) == DialogView::Clear
            && self.clear_method == Method::Qr
            && !self.locked(cx);
        if show && self.qr.is_none() {
            let (session, host, this) = (self.session.clone(), self.host.clone(), cx.weak_entity());
            let verified: std::rc::Rc<dyn Fn(&mut App)> = std::rc::Rc::new(move |cx| {
                if let Some(this) = this.upgrade() {
                    this.update(cx, |this, cx| this.qr_verified(cx));
                }
            });
            self.qr = Some(cx.new(|cx| QrVerify::new(&session, host, Some(verified), cx)));
        } else if !show && self.qr.is_some() {
            self.stop_qr(cx);
        }
    }

    /// `handleQrVerified`.
    fn qr_verified(&mut self, cx: &mut Context<Self>) {
        toast(ToastKind::Success, t("privacy_lock.toast.cleared", cx), cx);
        self.view = None;
        self.errors = Errors::default();
        self.stop_qr(cx);
        let _ = self
            .window
            .update(cx, |_, window, cx| host::close(DIALOG, window, cx));
    }

    /// `handleOpenChange(false)`.
    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        self.reset_form(None, window, cx);
        host::close(DIALOG, window, cx);
    }

    fn open_clear_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_form(Some(DialogView::Clear), window, cx);
        self.clear_method = if self.has_saved_account_password(cx) {
            Method::Password
        } else {
            Method::Qr
        };
    }

    fn set_submitting(&mut self, submitting: bool, cx: &mut Context<Self>) {
        self.submitting = submitting;
        host::set_busy(DIALOG, submitting, cx);
        cx.notify();
    }

    /// `handleSubmit`.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        let view = self.active_view(cx);
        if view == DialogView::Clear {
            if !self.show_submit(cx) {
                return;
            }
            let account = self.account.read(cx).value().to_string();
            if account.is_empty() {
                self.errors = Errors {
                    account: t("privacy_lock.error.account_password_required", cx).to_string(),
                    ..Errors::default()
                };
                cx.notify();
                return;
            }
            self.send(Call::ClearPassword(account), view, window, cx);
            return;
        }
        let (current, next, confirm) = (
            self.current.read(cx).value().to_string(),
            self.next.read(cx).value().to_string(),
            self.confirm.read(cx).value().to_string(),
        );
        let found = validate_new_password(view, &current, &next, &confirm);
        if !found.none() {
            self.errors = Errors {
                next: if found.next {
                    t_count(
                        "privacy_lock.error.incomplete",
                        LOCK_CODE_LENGTH as i64,
                        &[("count", LOCK_CODE_LENGTH.to_string())],
                        cx,
                    )
                    .to_string()
                } else {
                    String::new()
                },
                confirm: if found.confirm {
                    t("privacy_lock.error.mismatch", cx).to_string()
                } else {
                    String::new()
                },
                current: if found.current {
                    t("privacy_lock.error.current_required", cx).to_string()
                } else {
                    String::new()
                },
                ..Errors::default()
            };
            cx.notify();
            return;
        }
        let call = if view == DialogView::Change {
            Call::ChangePassword(current, next)
        } else {
            Call::SetPassword(next)
        };
        self.send(call, view, window, cx);
    }

    /// `submit(run)`: the command, then its toast and close.
    fn send(&mut self, call: Call, view: DialogView, window: &mut Window, cx: &mut Context<Self>) {
        self.set_submitting(true, cx);
        self.errors = Errors::default();
        let backend = self.session.read(cx).backend.clone();
        let engage = self.engage_after_setup && view == DialogView::Create;
        cx.spawn_in(window, async move |this, cx| {
            let outcome = run(backend.clone(), call).await;
            let done = matches!(outcome, Outcome::Done(_));
            let _ = this.update_in(cx, |this, window, cx| {
                this.set_submitting(false, cx);
                match outcome {
                    Outcome::Done(snapshot) => {
                        if let Some(host) = this.host.upgrade() {
                            host.update(cx, |h, cx| h.apply(snapshot, cx));
                        }
                        let key = match view {
                            DialogView::Clear => "privacy_lock.toast.cleared",
                            DialogView::Change => "privacy_lock.toast.changed",
                            DialogView::Create => "privacy_lock.toast.set",
                        };
                        toast(ToastKind::Success, t(key, cx), cx);
                        this.reset_form(None, window, cx);
                        host::close(DIALOG, window, cx);
                    }
                    Outcome::Rejected(outcome) => {
                        let message = message_text(&outcome, cx);
                        this.errors = if outcome
                            == vrcx_0_runtime_host_desktop::PrivacyLockOutcome::WrongPassword
                        {
                            if view == DialogView::Clear {
                                Errors {
                                    account: message,
                                    ..Errors::default()
                                }
                            } else {
                                Errors {
                                    current: message,
                                    ..Errors::default()
                                }
                            }
                        } else {
                            Errors {
                                form: message,
                                ..Errors::default()
                            }
                        };
                    }
                    Outcome::Failed(error) => {
                        this.errors = Errors {
                            form: failed_text(&error, cx),
                            ..Errors::default()
                        };
                    }
                }
                cx.notify();
            });
            // `engagePrivacyLock` once the first code is set.
            if done && engage {
                let outcome = run(backend, Call::Engage).await;
                if let Outcome::Done(snapshot) = outcome {
                    let _ = this.update(cx, |this, cx| {
                        if let Some(host) = this.host.upgrade() {
                            host.update(cx, |h, cx| h.apply(snapshot, cx));
                        }
                    });
                }
            }
        })
        .detach();
    }

    /// `LockCodeField`.
    fn code_field(
        &self,
        id: &'static str,
        label_text: gpui::SharedString,
        state: &Entity<OtpState>,
        error: &str,
        cx: &App,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .items_center()
            .w_full()
            .gap(px(8.))
            .child(label(label_text, cx))
            .child(InputOtp::new(id, state).masked().large())
            .children((!error.is_empty()).then(|| field_error(error.to_string(), cx).text_center()))
            .into_any_element()
    }
}

impl Render for PasswordDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_qr(cx);
        let p = theme(cx).palette().clone();
        let view = self.active_view(cx);
        let (title, description, _) = view.copy();
        let this = cx.entity();
        let mut fields = div().flex().flex_col().gap(px(12.));
        if view == DialogView::Clear {
            let saved = self.has_saved_account_password(cx);
            let tabs = {
                let this = this.clone();
                Tabs::new(
                    "privacy-lock-clear-method",
                    [
                        t("privacy_lock.recover.method_password", cx),
                        t("privacy_lock.recover.method_qr", cx),
                    ],
                )
                .selected(match self.clear_method {
                    Method::Password => 0,
                    Method::Qr => 1,
                })
                .on_select(move |index, _, cx| {
                    if this.read(cx).submitting {
                        return;
                    }
                    this.update(cx, |this, cx| {
                        this.clear_method = if index == 1 {
                            Method::Qr
                        } else {
                            Method::Password
                        };
                        this.errors = Errors::default();
                        cx.notify();
                    });
                })
            };
            let body: AnyElement = match self.clear_method {
                Method::Password if saved => div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label(t("privacy_lock.field.account_password", cx), cx))
                    .child(
                        TextInput::new(&self.account)
                            .disabled(self.submitting)
                            .invalid(!self.errors.account.is_empty()),
                    )
                    .children(
                        (!self.errors.account.is_empty())
                            .then(|| field_error(self.errors.account.clone(), cx)),
                    )
                    .into_any_element(),
                Method::Password => div()
                    .text_size(px(text::XS))
                    .text_color(p.get("muted-foreground"))
                    .text_center()
                    .child(t("privacy_lock.recover.password_unavailable", cx))
                    .into_any_element(),
                Method::Qr => div().w_full().children(self.qr.clone()).into_any_element(),
            };
            fields = fields
                .child(div().flex().child(tabs))
                .child(div().pt(px(8.)).child(body));
        } else {
            if view == DialogView::Change {
                fields = fields.child(self.code_field(
                    "privacy-lock-current-code",
                    t("privacy_lock.field.current_password", cx),
                    &self.current,
                    &self.errors.current,
                    cx,
                ));
            }
            fields = fields
                .child(self.code_field(
                    "privacy-lock-new-code",
                    t("privacy_lock.field.new_password", cx),
                    &self.next,
                    &self.errors.next,
                    cx,
                ))
                .child(self.code_field(
                    "privacy-lock-confirm-code",
                    t("privacy_lock.field.confirm_password", cx),
                    &self.confirm,
                    &self.errors.confirm,
                    cx,
                ));
        }
        let _ = window;
        let link = |id: &'static str,
                    key: &str,
                    target: Option<DialogView>,
                    this: Entity<PasswordDialog>| {
            Button::new(id, t(key, cx))
                .variant(ButtonVariant::Link)
                .size(ButtonSize::Xs)
                .text_color(p.get("muted-foreground"))
                .disabled(self.submitting)
                .on_click(move |_, window, cx| {
                    this.update(cx, |this, cx| match target {
                        Some(view) => this.reset_form(Some(view), window, cx),
                        None => this.open_clear_view(window, cx),
                    });
                })
        };
        let link_row = match view {
            DialogView::Change => Some(div().flex().justify_center().child(link(
                "privacy-lock-clear-link",
                "privacy_lock.action.clear_link",
                None,
                this.clone(),
            ))),
            DialogView::Clear => Some(div().flex().justify_center().child(link(
                "privacy-lock-clear-back",
                "privacy_lock.action.back",
                Some(DialogView::Change),
                this.clone(),
            ))),
            DialogView::Create => None,
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .line_height(px(16.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.get("foreground"))
                            .child(t(title, cx)),
                    )
                    .child(field_description(t(description, cx), cx)),
            )
            .child(fields)
            .children((!self.errors.form.is_empty()).then(|| {
                div()
                    .text_size(px(text::XS))
                    .text_color(p.get("destructive"))
                    .child(self.errors.form.clone())
            }))
            .children(link_row)
    }
}

/// `DialogFooter`: Cancel and the view's submit.
fn footer_bar(dialog: &Entity<PasswordDialog>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let d = dialog.read(cx);
    let (submitting, view, show) = (d.submitting, d.active_view(cx), d.show_submit(cx));
    let (_, _, submit_key) = view.copy();
    let (cancel, submit) = (dialog.clone(), dialog.clone());
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
        .child(
            Button::new("privacy-lock-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Outline)
                .disabled(submitting)
                .on_click(move |_, window, cx| {
                    cancel.update(cx, |d, cx| d.request_close(window, cx));
                }),
        )
        .children(show.then(|| {
            Button::new("privacy-lock-submit", t(submit_key, cx))
                .variant(if view == DialogView::Clear {
                    ButtonVariant::Destructive
                } else {
                    ButtonVariant::Default
                })
                .loading(submitting)
                .disabled(submitting)
                .on_click(move |_, window, cx| {
                    submit.update(cx, |d, cx| d.submit(window, cx));
                })
        }))
        .into_any_element()
}
