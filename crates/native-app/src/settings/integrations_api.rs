//! The Integration API card of the Integrations tab
//! (`IntegrationApiSettingsGroup.tsx`): the server's switch, LAN access,
//! port, status and access token. The state lives in the runtime's
//! `integration_api()`; this view holds the last status it returned.

use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription,
    Window,
};
use gpui_component::input::InputState;
use serde_json::Value;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::forms::NumberField;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::fields::{self, card, Row};
use super::TabEnv;
use crate::dialogs::settings_integration_info;
use crate::entity::actions::{copy_text, toast};
use crate::revisions::Visit;

/// `DEFAULT_INTEGRATION_API_PORT`.
const DEFAULT_PORT: u16 = 8799;

/// `IntegrationApiStatus`.
#[derive(Clone)]
struct Status {
    enabled: bool,
    allow_lan: bool,
    /// `disabled`, `waitingForGame`, `running` or `error`.
    state: String,
    port: u16,
    token: String,
    connections: u64,
    last_error: Option<String>,
}

impl Status {
    fn from_json(value: &Value) -> Self {
        Self {
            enabled: value["enabled"].as_bool().unwrap_or(false),
            allow_lan: value["allowLanConnections"].as_bool().unwrap_or(false),
            state: value["state"].as_str().unwrap_or("disabled").to_string(),
            port: value["port"]
                .as_u64()
                .and_then(|p| u16::try_from(p).ok())
                .unwrap_or(DEFAULT_PORT),
            token: value["token"].as_str().unwrap_or_default().to_string(),
            connections: value["activeConnections"].as_u64().unwrap_or(0),
            last_error: value["lastError"]["message"].as_str().map(str::to_string),
        }
    }
}

/// A command of the runtime's Integration API controller.
#[derive(Clone, Copy)]
enum Op {
    Status,
    SetEnabled(bool),
    SetPort(u16),
    SetAllowLan(bool),
    RotateToken,
}

/// `localizedError`: the failure's code from its message, and its port.
fn failure_port(message: &str, marker: &str) -> Option<u16> {
    let rest = message.split(marker).nth(1)?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

pub struct ApiCard {
    env: TabEnv,
    status: Option<Status>,
    busy: bool,
    error: Option<String>,
    port: Entity<InputState>,
    /// The server's state and connections change outside the page.
    visit: Visit,
    /// It waits for the game, so it is read again when the game starts or
    /// stops.
    game_running: bool,
    _subscriptions: Vec<Subscription>,
}

pub fn new(env: &TabEnv, window: &mut Window, cx: &mut App) -> Entity<ApiCard> {
    let env = env.clone();
    cx.new(|cx| {
        let port = fields::number_state(DEFAULT_PORT as i64, window, cx);
        let game_running = env.session.read(cx).game_running;
        let mut card = ApiCard {
            visit: Visit::new(Duration::from_secs(60)),
            game_running,
            env,
            status: None,
            busy: false,
            error: None,
            port,
            _subscriptions: Vec::new(),
        };
        card.run(Op::Status, false, cx);
        card
    })
}

impl ApiCard {
    fn apply(&mut self, status: Status, keep_typing: bool, cx: &mut Context<Self>) {
        // A plain status read leaves a half-typed port alone.
        let same_port = keep_typing && self.status.as_ref().is_some_and(|s| s.port == status.port);
        self.error = status.last_error.clone();
        self.status = Some(status);
        if !same_port {
            self.sync_port(cx);
        }
    }

    /// `runCommand`: runs `op`, applies the returned status, and on failure
    /// refreshes the status and shows the localized error.
    fn run(&mut self, op: Op, rotated: bool, cx: &mut Context<Self>) {
        let Some(backend) = self.env.session.read(cx).backend.clone() else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result: Option<Result<Value, String>> = backend
                .call_async(move |h| async move {
                    let api = h.integration_api();
                    let status = match op {
                        Op::Status => api.status().await,
                        Op::SetEnabled(v) => api.set_enabled(v).await,
                        Op::SetPort(p) => api.set_port(p).await,
                        Op::SetAllowLan(v) => api.set_allow_lan_connections(v).await,
                        Op::RotateToken => api.rotate_token().await,
                    };
                    status
                        .map(|s| serde_json::to_value(&s).unwrap_or(Value::Null))
                        .map_err(|e| e.to_string())
                })
                .await;
            // After a failure the status is read again, so the switches show
            // what the server really has.
            let refreshed: Option<Value> = if matches!(result, Some(Err(_))) {
                backend
                    .call_async(|h| async move {
                        h.integration_api()
                            .status()
                            .await
                            .ok()
                            .and_then(|s| serde_json::to_value(&s).ok())
                    })
                    .await
                    .flatten()
            } else {
                None
            };
            let _ = this.update(cx, |card, cx| {
                card.busy = false;
                match result {
                    Some(Ok(value)) => {
                        card.apply(Status::from_json(&value), matches!(op, Op::Status), cx);
                        if rotated {
                            toast(
                                ToastKind::Success,
                                t(
                                    "view.settings.integrations.integration_api.token_rotated",
                                    cx,
                                ),
                                cx,
                            );
                        }
                    }
                    Some(Err(message)) => {
                        if let Some(value) = refreshed {
                            card.apply(Status::from_json(&value), false, cx);
                        }
                        let message = localized_error(&message, cx);
                        card.error = Some(message.clone());
                        toast(ToastKind::Error, message, cx);
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Puts the status's port in the port field.
    fn sync_port(&mut self, cx: &mut Context<Self>) {
        let Some(port) = self.status.as_ref().map(|s| s.port.to_string()) else {
            return;
        };
        let (input, handle) = (self.port.clone(), cx.windows().first().copied());
        if let Some(handle) = handle {
            let _ = handle.update(cx, |_, window, cx| {
                input.update(cx, |i, cx| i.set_value(port, window, cx));
            });
        }
    }

    /// `applyPort`.
    fn apply_port(&mut self, cx: &mut Context<Self>) {
        let text = self.port.read(cx).value().trim().to_string();
        match text.parse::<u32>() {
            Ok(port) if (1024..=65535).contains(&port) => {
                self.run(Op::SetPort(port as u16), false, cx)
            }
            _ => toast(
                ToastKind::Error,
                t(
                    "view.settings.integrations.integration_api.port_invalid",
                    cx,
                ),
                cx,
            ),
        }
    }

    fn state_label(&self, cx: &App) -> SharedString {
        let state = self.status.as_ref().map_or("loading", |s| s.state.as_str());
        t(
            &format!("view.settings.integrations.integration_api.status.{state}"),
            cx,
        )
    }

    /// The card's status badge: a dot and the state.
    fn badge(&self, cx: &App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let state = self.status.as_ref().map(|s| s.state.as_str());
        let dot = match state {
            Some("running") => gpui::rgb(0x10b981).into(),
            Some("error") => p.get("destructive"),
            _ => p.alpha("muted-foreground", 40.),
        };
        div()
            .mt(px(2.))
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(20.))
            .px(px(8.))
            .rounded_full()
            .border_1()
            .border_color(p.get("border"))
            .text_size(px(text::XS))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if state == Some("error") {
                p.get("destructive")
            } else {
                p.get("foreground")
            })
            .child(div().size(px(6.)).rounded_full().bg(dot))
            .child(self.state_label(cx))
            .into_any_element()
    }
}

fn lbl(key: &str, cx: &App) -> SharedString {
    t(
        &format!("view.settings.integrations.integration_api.{key}"),
        cx,
    )
}

/// `localizedError`: the port-in-use and bind failures have their own text.
fn localized_error(message: &str, cx: &App) -> String {
    if let Some(port) =
        failure_port(message, "port ").filter(|_| message.ends_with("is already in use"))
    {
        return t_with(
            "view.settings.integrations.integration_api.port_in_use",
            &[("port", port.to_string())],
            cx,
        )
        .to_string();
    }
    if message.starts_with("failed to bind Integration API port") {
        if let Some(port) = failure_port(message, "port ") {
            return t_with(
                "view.settings.integrations.integration_api.bind_failed",
                &[("port", port.to_string())],
                cx,
            )
            .to_string();
        }
    }
    message.to_string()
}

impl Render for ApiCard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let game_running = self.env.session.read(cx).game_running;
        let reopened = self.visit.reopened();
        if !self.busy && (reopened || game_running != self.game_running) {
            self.game_running = game_running;
            self.run(Op::Status, false, cx);
        }
        let p = theme(cx).palette().clone();
        let prefs = self.env.prefs.clone();
        let this = cx.entity();
        let busy = self.busy;
        let status = self.status.clone();
        let label = lbl;

        let enabled = {
            let this = this.clone();
            fields::switch_row_with(
                &prefs,
                "integrations.api.enabled",
                label("enable", cx),
                status.as_ref().is_some_and(|s| s.enabled),
                move |value, _, cx| {
                    this.update(cx, |c, cx| c.run(Op::SetEnabled(value), false, cx))
                },
            )
            .description(label("enable_description", cx))
            .disabled(busy)
        };

        let info_session = self.env.session.clone();
        let info = fields::button_row(
            &prefs,
            Some("integrations.api.information-types"),
            label("information_types", cx),
            t("common.actions.configure", cx),
            move |window, cx| settings_integration_info::open(&info_session, window, cx),
        )
        .description(label("information_types_description", cx));

        let lan = {
            let this = this.clone();
            fields::switch_row_with(
                &prefs,
                "integrations.api.allow-lan",
                label("allow_lan_connections", cx),
                status.as_ref().is_some_and(|s| s.allow_lan),
                move |value, _, cx| {
                    this.update(cx, |c, cx| c.run(Op::SetAllowLan(value), false, cx))
                },
            )
            .description(label("allow_lan_connections_description", cx))
            .disabled(busy)
        };

        let mut port = Row::new(
            &prefs,
            Some("integrations.api.port"),
            label("port_label", cx),
        )
        .description(label("port_description", cx))
        .disabled(busy)
        .control_width(320.)
        .control(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    NumberField::new("integration-api-port", &self.port)
                        .min(1024.)
                        .max(65535.)
                        .step(1.)
                        .width(160.),
                )
                .child({
                    let this = this.clone();
                    Button::new("integration-api-port-apply", label("port_apply", cx))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .disabled(busy)
                        .on_click(move |_, _, cx| this.update(cx, |c, cx| c.apply_port(cx)))
                }),
        );
        if let Some(error) = self.error.clone() {
            port = port.error(error);
        }

        let (port_number, connections) = status
            .as_ref()
            .map_or((DEFAULT_PORT, 0), |s| (s.port, s.connections));
        let status_row = Row::new(
            &prefs,
            Some("integrations.api.status"),
            label("status_label", cx),
        )
        .description(t_with(
            "view.settings.integrations.integration_api.port_active_connections",
            &[
                ("port", port_number.to_string()),
                ("count", connections.to_string()),
            ],
            cx,
        ))
        .control_width(320.)
        .control(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(text::SM))
                        .text_color(p.get("muted-foreground"))
                        .child(self.state_label(cx)),
                )
                .child({
                    let this = this.clone();
                    Button::new("integration-api-refresh", t("common.actions.refresh", cx))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .icon("refresh-cw")
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            this.update(cx, |c, cx| c.run(Op::Status, false, cx))
                        })
                }),
        );

        let token_text = status.as_ref().map(|s| s.token.clone()).unwrap_or_default();
        let has_token = !token_text.is_empty();
        let token = Row::new(&prefs, Some("integrations.api.token"), label("token", cx))
            .description(label("token_description", cx))
            .control_width(440.)
            .control(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .w(px(256.))
                            .h(px(32.))
                            .px(px(10.))
                            .rounded(radius_md())
                            .border_1()
                            .border_color(p.alpha("input", 100.))
                            .text_size(px(text::SM))
                            .font_family("Consolas")
                            .overflow_hidden()
                            .child(token_text.clone()),
                    )
                    .child({
                        let (text, copied) = (token_text, label("token_copied", cx));
                        Button::new("integration-api-copy", t("common.actions.copy", cx))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .icon("copy")
                            .disabled(busy || !has_token)
                            .on_click(move |_, _, cx| copy_text(&text, copied.clone(), cx))
                    })
                    .child(
                        Button::new("integration-api-rotate", label("rotate_token", cx))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .icon("key-round")
                            .disabled(busy)
                            .on_click(move |_, _, cx| {
                                this.update(cx, |c, cx| c.run(Op::RotateToken, true, cx))
                            }),
                    ),
            );

        card("integrations.api", label("header", cx), cx)
            .description(label("description", cx))
            .action(self.badge(cx))
            .row(enabled)
            .row(info)
            .row(lan)
            .row(port)
            .row(status_row)
            .row(token)
    }
}
