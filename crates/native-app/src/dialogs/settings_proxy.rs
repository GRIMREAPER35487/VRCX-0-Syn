//! `ProxySettingsDialog` + `ProxySettingsEditor` (`src/components/proxy/`):
//! the proxy switch and address, a connectivity test, save, and save and
//! restart. Stored in the backend storage as `VRCX_ProxyEnabled` and
//! `VRCX_ProxyServer` (see `settings/system_storage.rs`).

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, FontWeight, Window};
use gpui_component::input::InputState;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Switch};
use vrcx_0_native_kit::forms::{field_description, label};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_xl, text, theme};

use super::host;
use crate::entity::actions::toast;
use crate::session::Session;
use crate::settings::state::mark_restart_pending;
use crate::settings::system_storage::{self, flag};

const DIALOG: &str = "settings-proxy";

struct ProxyDialog {
    session: Entity<Session>,
    enabled: bool,
    server: Entity<InputState>,
    busy: bool,
    /// The title a failed save without a message falls back to.
    failure_key: &'static str,
}

fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    512f32.min(f32::from(viewport.width) - 32.)
}

/// Opens the dialog (`setSystemHostOpen('proxySettingsOpen', true)`).
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    open_with(
        session,
        "view.settings.toast.failed_to_save_proxy_settings",
        window,
        cx,
    );
}

/// [`open`] with the failure toast title (`ProxySettingsDialog` under the
/// settings, `useLoginPageState` with `view.auth.toast.failed_to_save_proxy_settings`).
pub fn open_with(
    session: &Entity<Session>,
    failure_key: &'static str,
    window: &mut Window,
    cx: &mut App,
) {
    let (enabled, server) = {
        let s = session.read(cx);
        (
            s.pref_bool("proxyEnabled", false),
            s.pref_str("proxyServer").to_string(),
        )
    };
    let input = vrcx_0_native_kit::input::input_state("127.0.0.1:7890", &server, window, cx);
    let dialog = cx.new(|_| ProxyDialog {
        session: session.clone(),
        enabled,
        server: input,
        busy: false,
        failure_key,
    });
    let footer_dialog = dialog.clone();
    host::open(
        DIALOG,
        dialog,
        host::DialogSpec::popover(dialog_width).footer(move |_, cx| footer(&footer_dialog, cx)),
        window,
        cx,
    );
}

impl ProxyDialog {
    fn draft(&self, cx: &App) -> String {
        self.server.read(cx).value().trim().to_string()
    }
}

/// `save(restart)`: server first, then the enabled flag.
fn save(dialog: &Entity<ProxyDialog>, restart: bool, window: &mut Window, cx: &mut App) {
    let (session, enabled, server, failure_key) = {
        let d = dialog.read(cx);
        (d.session.clone(), d.enabled, d.draft(cx), d.failure_key)
    };
    dialog.update(cx, |d, cx| {
        d.busy = true;
        cx.notify();
    });
    let task = system_storage::save_or(
        &session,
        vec![
            (
                system_storage::PROXY_SERVER.0,
                system_storage::PROXY_SERVER.1,
                serde_json::json!(server),
            ),
            flag(system_storage::PROXY_ENABLED, enabled),
        ],
        failure_key,
        cx,
    );
    let dialog = dialog.clone();
    let window_handle = window.window_handle();
    cx.spawn(async move |cx| {
        let saved = task.await;
        cx.update(|cx| {
            // A failed save has toasted its error: no restart, no "saved".
            if !saved {
                dialog.update(cx, |d, cx| {
                    d.busy = false;
                    cx.notify();
                });
                return;
            }
            if restart {
                cx.restart();
                return;
            }
            mark_restart_pending(cx);
            toast(
                ToastKind::Success,
                t("prompt.proxy_settings.saved_restart_required", cx),
                cx,
            );
            dialog.update(cx, |d, cx| {
                d.busy = false;
                cx.notify();
            });
            let _ = window_handle.update(cx, |_, window, cx| host::close(DIALOG, window, cx));
        });
    })
    .detach();
}

/// `testProxySettings`.
fn test(dialog: &Entity<ProxyDialog>, cx: &mut App) {
    let (session, server) = {
        let d = dialog.read(cx);
        (d.session.clone(), d.draft(cx))
    };
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    dialog.update(cx, |d, cx| {
        d.busy = true;
        cx.notify();
    });
    let dialog = dialog.clone();
    cx.spawn(async move |cx| {
        let result = backend
            .call_async(move |_| async move {
                vrcx_0_runtime_host_desktop::test_proxy_connectivity(
                    server.trim(),
                    env!("CARGO_PKG_VERSION"),
                )
                .await
                .map(|r| r.status)
                .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|| Err(String::new()));
        cx.update(|cx| {
            dialog.update(cx, |d, cx| {
                d.busy = false;
                cx.notify();
            });
            match result {
                Ok(status) => toast(
                    ToastKind::Success,
                    t_with(
                        "prompt.proxy_settings.test_success",
                        &[("status", status.to_string())],
                        cx,
                    ),
                    cx,
                ),
                Err(message) => toast(
                    ToastKind::Error,
                    t_with(
                        "prompt.proxy_settings.test_failed",
                        &[("message", message)],
                        cx,
                    ),
                    cx,
                ),
            }
        });
    })
    .detach();
}

fn footer(dialog: &Entity<ProxyDialog>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let busy = dialog.read(cx).busy;
    let (a, b, c) = (dialog.clone(), dialog.clone(), dialog.clone());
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
            Button::new("proxy-test", t("prompt.proxy_settings.test", cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("flask-conical")
                .disabled(busy)
                .on_click(move |_, _, cx| test(&a, cx)),
        )
        .child(
            Button::new("proxy-save", t("common.actions.save", cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("save")
                .disabled(busy)
                .on_click(move |_, window, cx| save(&b, false, window, cx)),
        )
        .child(
            Button::new("proxy-save-restart", t("prompt.proxy_settings.restart", cx))
                .size(ButtonSize::Sm)
                .icon("rotate-cw")
                .disabled(busy)
                .on_click(move |_, window, cx| save(&c, true, window, cx)),
        )
        .into_any_element()
}

impl Render for ProxyDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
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
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("prompt.proxy_settings.header", cx)),
                    )
                    .child(field_description(
                        t("prompt.proxy_settings.description", cx),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(label(t("prompt.proxy_settings.enabled", cx), cx))
                            .child(field_description(
                                t("prompt.proxy_settings.enabled_description", cx),
                                cx,
                            )),
                    )
                    .child(
                        Switch::new("proxy-enabled", self.enabled)
                            .disabled(self.busy)
                            .on_change(move |value, _, cx| {
                                this.update(cx, |d, cx| {
                                    d.enabled = value;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label(t("prompt.proxy_settings.address", cx), cx))
                    .child(TextInput::new(&self.server))
                    .child(field_description(
                        t("prompt.proxy_settings.address_description", cx),
                        cx,
                    )),
            )
    }
}
