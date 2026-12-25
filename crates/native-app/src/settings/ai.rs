//! The AI tab (`SettingsAiTab.tsx`: `AssistantSettingsGroup.tsx` and
//! `McpServerSettingsGroup.tsx`): the Social AI default model and analysis
//! mode, the LLM endpoints card (manager dialog and the custom-proxy switch)
//! and the MCP server card (switches, port, status, token, connect guide).
//!
//! Nothing here is a preference: the assistant settings and the MCP server
//! are the backend's own (`AssistantController`, `McpServerController`), read
//! and written through `dialogs::settings_llm_endpoints::assistant_call` and
//! `dialogs::settings_mcp_connect::mcp_call`, the same calls the
//! `app__assistant_*`, `app__llm_endpoint_*` and `app__mcp_server_*` commands
//! make. The MCP server starts from its saved config the first time this tab
//! (or the connect dialog) needs it, as the desktop app does at launch.

use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, AnyView, App, Context, Entity, Subscription, WeakEntity, Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_assistant::{AssistantRuntimeSelection, LlmEndpointDto, PlaybookMode};
use vrcx_0_mcp::McpServerStatus;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{current_locale, t, t_count};
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::panels::{Combobox, ComboboxState};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::fields::{self, card, select_row, switch_row_with, tab_page, Row};
use super::state::Prefs;
use super::TabEnv;
use crate::dialogs::settings_llm_endpoints::{self, assistant_call};
use crate::dialogs::settings_mcp_connect::{self, mcp_call};
use crate::entity::actions::toast;
use crate::revisions::{Seen, Topic, Visit};

const MCP: &str = "view.settings.integrations.mcp_server";

pub fn view(env: &TabEnv, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| AiTab::new(env.clone(), window, cx)).into()
}

/// `PLAYBOOK_MODES`.
const PLAYBOOK_MODES: [(&str, PlaybookMode); 3] = [
    ("auto", PlaybookMode::Auto),
    ("guided", PlaybookMode::Guided),
    ("open", PlaybookMode::Open),
];

fn playbook_value(mode: PlaybookMode) -> &'static str {
    PLAYBOOK_MODES
        .iter()
        .find(|(_, m)| *m == mode)
        .map(|(v, _)| *v)
        .unwrap_or("auto")
}

fn playbook_mode(value: &str) -> PlaybookMode {
    PLAYBOOK_MODES
        .iter()
        .find(|(v, _)| *v == value)
        .map(|(_, m)| *m)
        .unwrap_or(PlaybookMode::Auto)
}

/// What `updateSelection` changes.
enum Patch {
    Runtime(String, String),
    Playbook(PlaybookMode),
}

/// The `app__mcp_server_*` calls that return a status.
#[derive(Clone, Copy)]
enum McpAction {
    Status,
    SetEnabled(bool),
    SetAllowLan(bool),
    SetAllowWrites(bool),
    SetPort(u16),
    RotateToken,
}

/// The result of one MCP call: the status to show (the call's, or the
/// current one after a failure) and the failure message.
struct McpOutcome {
    status: Option<McpServerStatus>,
    error: Option<String>,
}

/// What the first load fetched; each part may be missing (the TSX ignores a
/// failed part).
struct Loaded {
    endpoints: Option<Vec<LlmEndpointDto>>,
    selection: Option<AssistantRuntimeSelection>,
    follow_proxy: Option<bool>,
}

struct AiTab {
    env: TabEnv,
    prefs: Prefs,
    endpoints: Vec<LlmEndpointDto>,
    /// `endpointsLoaded`.
    loaded: bool,
    /// The endpoints are also edited from Tools and the translation dialog.
    endpoints_seen: Seen,
    /// The MCP server's state and the stored selection change elsewhere.
    visit: Visit,
    selection: AssistantRuntimeSelection,
    follow_proxy: bool,
    proxy_busy: bool,
    model_select: Entity<ComboboxState>,
    /// The combobox's items as (endpoint id, model).
    model_refs: Vec<(String, String)>,
    /// The language the combobox's placeholder is in.
    locale: &'static str,
    mcp: Option<McpServerStatus>,
    mcp_busy: bool,
    mcp_error: Option<String>,
    port: Entity<InputState>,
    token: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl AiTab {
    fn new(env: TabEnv, window: &mut Window, cx: &mut Context<Self>) -> Self {
        env.watch(cx);
        let prefs = env.prefs.clone();
        let placeholder = t("view.settings.ai.default_model_unset", cx);
        let model_select =
            cx.new(|cx| ComboboxState::new(&placeholder, Vec::new(), None, window, cx));
        let port = fields::text_state("", "", window, cx);
        let token = fields::text_state("", "", window, cx);
        let subscriptions = vec![
            // `onChange`: digits only, five at most; Enter applies.
            cx.subscribe_in(
                &port,
                window,
                |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let raw = input.read(cx).value().to_string();
                        let clean: String =
                            raw.chars().filter(char::is_ascii_digit).take(5).collect();
                        if clean != raw {
                            input.update(cx, |i, cx| i.set_value(clean, window, cx));
                        }
                    }
                    InputEvent::PressEnter { .. } => this.apply_port(window, cx),
                    _ => {}
                },
            ),
            // `readOnly`: an edit puts the token back.
            cx.subscribe_in(
                &token,
                window,
                |this, input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        let shown = this
                            .mcp
                            .as_ref()
                            .map(|s| s.token.clone())
                            .unwrap_or_default();
                        if input.read(cx).value() != shown.as_str() {
                            input.update(cx, |i, cx| i.set_value(shown, window, cx));
                        }
                    }
                },
            ),
        ];
        let mut tab = Self {
            env,
            prefs,
            endpoints: Vec::new(),
            loaded: false,
            endpoints_seen: Seen::new(Topic::LlmEndpoints),
            visit: Visit::new(Duration::from_secs(60)),
            selection: AssistantRuntimeSelection::default(),
            follow_proxy: true,
            proxy_busy: false,
            model_select,
            model_refs: Vec::new(),
            locale: current_locale(cx),
            mcp: None,
            mcp_busy: false,
            mcp_error: None,
            port,
            token,
            _subscriptions: subscriptions,
        };
        tab.load(window, cx);
        tab.mcp_run(McpAction::Status, None, window, cx);
        tab
    }

    fn backend(&self, cx: &App) -> Option<crate::backend::Backend> {
        self.env.session.read(cx).backend.clone()
    }

    // ------------------------------------------------------- Assistant

    /// The effect of `loadLlmEndpoints`, `appAssistantRuntimeStatus` and
    /// `appLlmEndpointFollowCustomProxy`.
    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.backend(cx);
        cx.spawn_in(window, async move |this, cx| {
            let loaded = assistant_call(backend, |a| async move {
                Ok(Loaded {
                    endpoints: a.endpoint_list().ok(),
                    selection: a.runtime_status().ok().map(|s| s.last_selection),
                    follow_proxy: a.follow_custom_proxy().ok(),
                })
            })
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Ok(loaded) = loaded {
                    if let Some(endpoints) = loaded.endpoints {
                        this.endpoints = endpoints;
                    }
                    if let Some(selection) = loaded.selection {
                        this.selection = selection;
                    }
                    if let Some(follow) = loaded.follow_proxy {
                        this.follow_proxy = follow;
                    }
                }
                this.loaded = true;
                this.rebuild_model_select(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `RuntimeModelSelect`: the models of every endpoint that has any. The
    /// kit's combobox has no groups, so with several endpoints each model is
    /// prefixed with its endpoint's name.
    fn rebuild_model_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let usable: Vec<&LlmEndpointDto> = self
            .endpoints
            .iter()
            .filter(|e| !e.models.is_empty())
            .collect();
        let prefix = usable.len() > 1;
        let mut items = Vec::new();
        let mut refs = Vec::new();
        for endpoint in usable {
            for model in &endpoint.models {
                items.push(gpui::SharedString::from(if prefix {
                    format!("{} \u{b7} {model}", endpoint.name)
                } else {
                    model.clone()
                }));
                refs.push((endpoint.id.clone(), model.clone()));
            }
        }
        let selected = self
            .selection
            .endpoint_id
            .as_ref()
            .zip(self.selection.model.as_ref())
            .and_then(|(endpoint, model)| {
                refs.iter().position(|(e, m)| e == endpoint && m == model)
            });
        let placeholder = t("view.settings.ai.default_model_unset", cx);
        let state = cx.new(|cx| ComboboxState::new(&placeholder, items, selected, window, cx));
        let tab: WeakEntity<Self> = cx.entity().downgrade();
        let choices = refs.clone();
        state.update(cx, |s, _| {
            s.on_change(move |ix, window, cx| {
                if let Some((endpoint, model)) = choices.get(ix).cloned() {
                    let _ = tab.update(cx, |t, cx| {
                        t.update_selection(Patch::Runtime(endpoint, model), window, cx)
                    });
                }
            })
        });
        self.model_select = state;
        self.model_refs = refs;
    }

    /// `updateSelection`: the change shows at once; the stored selection
    /// merges it into the last one.
    fn update_selection(&mut self, patch: Patch, window: &mut Window, cx: &mut Context<Self>) {
        match &patch {
            Patch::Runtime(endpoint, model) => {
                self.selection.endpoint_id = Some(endpoint.clone());
                self.selection.model = Some(model.clone());
            }
            Patch::Playbook(mode) => self.selection.playbook_mode = *mode,
        }
        cx.notify();
        let backend = self.backend(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = assistant_call(backend, move |a| async move {
                let last = a
                    .runtime_status()
                    .map_err(|e| e.to_string())?
                    .last_selection;
                let (endpoint, model, mode) = match patch {
                    Patch::Runtime(endpoint, model) => {
                        (Some(endpoint), Some(model), last.playbook_mode)
                    }
                    Patch::Playbook(mode) => (last.endpoint_id, last.model, mode),
                };
                a.set_default_runtime(endpoint, model, mode)
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(selection) => this.selection = selection,
                    Err(error) => {
                        toast(ToastKind::Error, error, cx);
                        // Put the stored selection back.
                        this.load(window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `updateFollowCustomProxy`.
    fn set_follow_proxy(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.proxy_busy = true;
        cx.notify();
        let backend = self.backend(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = assistant_call(backend, move |a| async move {
                a.set_follow_custom_proxy(enabled)
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.proxy_busy = false;
                match result {
                    Ok(value) => this.follow_proxy = value,
                    Err(error) => toast(ToastKind::Error, error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `openLlmEndpointsManager`: the endpoints are read again when it closes.
    fn open_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = cx.entity().downgrade();
        settings_llm_endpoints::open(
            &self.env.session,
            move |window, cx| {
                let _ = tab.update(cx, |t, cx| t.load(window, cx));
            },
            window,
            cx,
        );
    }

    // ------------------------------------------------------------- MCP

    /// `applyMcpStatus`.
    fn apply_mcp_status(
        &mut self,
        status: McpServerStatus,
        keep_typing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mcp_error = status.last_error.clone();
        // A plain status read leaves a half-typed port alone.
        let same_port = keep_typing && self.mcp.as_ref().is_some_and(|s| s.port == status.port);
        if let Some(port) = status.port.filter(|_| !same_port) {
            self.port
                .update(cx, |i, cx| i.set_value(port.to_string(), window, cx));
        }
        let token = status.token.clone();
        self.mcp = Some(status);
        self.token
            .update(cx, |i, cx| i.set_value(token, window, cx));
    }

    /// `runMcpCommand`: the call, then its status. A failure re-reads the
    /// status and keeps the message as its error (a toast for the setters).
    fn mcp_run(
        &mut self,
        action: McpAction,
        success: Option<gpui::SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mcp_busy = true;
        cx.notify();
        let toast_error = !matches!(action, McpAction::Status);
        let backend = self.backend(cx);
        cx.spawn_in(window, async move |this, cx| {
            let outcome = mcp_call(backend, move |c| async move {
                let result = match action {
                    McpAction::Status => c.status().await,
                    McpAction::SetEnabled(v) => c.set_enabled(v).await,
                    McpAction::SetAllowLan(v) => c.set_allow_lan_connections(v).await,
                    McpAction::SetAllowWrites(v) => c.set_allow_vrchat_writes(v).await,
                    McpAction::SetPort(p) => c.set_port(p).await,
                    McpAction::RotateToken => c.rotate_token().await,
                };
                Ok(match result {
                    Ok(status) => McpOutcome {
                        status: Some(status),
                        error: None,
                    },
                    Err(error) => {
                        let message = error.to_string();
                        let status = c.status().await.ok().map(|mut s| {
                            s.last_error = s.last_error.or_else(|| Some(message.clone()));
                            s
                        });
                        McpOutcome {
                            status,
                            error: Some(message),
                        }
                    }
                })
            })
            .await
            .unwrap_or_else(|error| McpOutcome {
                status: None,
                error: Some(error),
            });
            let _ = this.update_in(cx, |this, window, cx| {
                this.mcp_busy = false;
                match outcome.status {
                    Some(status) => this.apply_mcp_status(status, !toast_error, window, cx),
                    None => this.mcp_error = outcome.error.clone(),
                }
                match (&outcome.error, success) {
                    (Some(message), _) if toast_error => {
                        toast(ToastKind::Error, message.clone(), cx)
                    }
                    (None, Some(message)) => toast(ToastKind::Success, message, cx),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `applyMcpPort`.
    fn apply_port(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let port = self
            .port
            .read(cx)
            .value()
            .trim()
            .parse::<u32>()
            .unwrap_or(0);
        if !(1024..=65535).contains(&port) {
            toast(ToastKind::Error, t(&format!("{MCP}.port_invalid"), cx), cx);
            return;
        }
        self.mcp_run(McpAction::SetPort(port as u16), None, window, cx);
    }

    /// Opens the connect guide with the running server's snippets.
    fn open_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(status) = &self.mcp else { return };
        let Some(snippets) = status.client_config.clone() else {
            return;
        };
        settings_mcp_connect::open(
            &self.env.session,
            snippets,
            status.allow_lan_connections,
            window,
            cx,
        );
    }
}

fn outline_button(id: &'static str, label: impl Into<gpui::SharedString>) -> Button {
    Button::new(id, label)
        .variant(ButtonVariant::Outline)
        .size(ButtonSize::Sm)
}

impl Render for AiTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Both, so each is marked as read.
        let reopened = self.visit.reopened();
        if self.endpoints_seen.changed() | reopened {
            self.load(window, cx);
        }
        if reopened && !self.mcp_busy {
            self.mcp_run(McpAction::Status, None, window, cx);
        }
        // The combobox keeps the placeholder it was built with.
        if fields::locale_changed(&mut self.locale, cx) {
            self.rebuild_model_select(window, cx);
        }
        let prefs = &self.prefs;
        let tab: WeakEntity<Self> = cx.entity().downgrade();
        let muted = theme(cx).palette().get("muted-foreground");

        // ---- Social AI
        let manage = {
            let tab = tab.clone();
            outline_button(
                "ai-manage-endpoints",
                t("assistant.runtime.manage_endpoints", cx),
            )
            .on_click(move |_, window, cx| {
                let _ = tab.update(cx, |t, cx| t.open_manager(window, cx));
            })
        };
        let show_setup_gate = self.loaded && !self.endpoints.iter().any(|e| !e.models.is_empty());
        let mut assistant = card("ai.assistant", t("view.settings.ai.header", cx), cx)
            .description(t("view.settings.ai.description", cx));
        if show_setup_gate {
            let add = {
                let tab = tab.clone();
                Button::new("ai-setup-add", t("view.tools.llm_endpoints.add", cx))
                    .size(ButtonSize::Sm)
                    .on_click(move |_, window, cx| {
                        let _ = tab.update(cx, |t, cx| t.open_manager(window, cx));
                    })
            };
            assistant = assistant.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .py(px(24.))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .text_color(muted)
                            .child(t("view.settings.ai.setup_hint", cx)),
                    )
                    .child(add),
            );
        } else {
            let modes: Vec<(String, gpui::SharedString)> = PLAYBOOK_MODES
                .iter()
                .map(|(value, _)| {
                    (
                        value.to_string(),
                        t(&format!("assistant.settings.playbook_mode_{value}"), cx),
                    )
                })
                .collect();
            let on_mode = tab.clone();
            assistant = assistant
                .row(
                    Row::new(
                        prefs,
                        Some("ai.assistant.default-model"),
                        t("view.settings.ai.default_model", cx),
                    )
                    .description(t("view.settings.ai.default_model_description", cx))
                    .control(
                        Combobox::new("ai-default-model", &self.model_select)
                            .width(224.)
                            .empty_text(t("view.settings.ai.default_model_unset", cx)),
                    ),
                )
                .row(
                    select_row(
                        prefs,
                        "ai.assistant.playbook-mode",
                        t("assistant.runtime.playbook_mode", cx),
                        modes,
                        playbook_value(self.selection.playbook_mode),
                        move |value, window, cx| {
                            let _ = on_mode.update(cx, |t, cx| {
                                t.update_selection(
                                    Patch::Playbook(playbook_mode(value)),
                                    window,
                                    cx,
                                )
                            });
                        },
                    )
                    .description(t("view.settings.ai.playbook_mode_description", cx)),
                );
        }

        // ---- LLM endpoints
        let on_proxy = tab.clone();
        let endpoints = card("ai.endpoints", t("view.tools.llm_endpoints.title", cx), cx)
            .description(t("view.tools.llm_endpoints.description", cx))
            .action(manage)
            .row(
                switch_row_with(
                    prefs,
                    "ai.endpoints.follow-custom-proxy",
                    t("view.tools.llm_endpoints.follow_custom_proxy", cx),
                    self.follow_proxy,
                    move |value, window, cx| {
                        let _ = on_proxy.update(cx, |t, cx| t.set_follow_proxy(value, window, cx));
                    },
                )
                .description(t(
                    "view.tools.llm_endpoints.follow_custom_proxy_description",
                    cx,
                ))
                .disabled(self.proxy_busy),
            );

        // ---- MCP server
        let status = self.mcp.as_ref();
        let busy = self.mcp_busy;
        let enabled = status.is_some_and(|s| s.enabled);
        let has_client_config = status.is_some_and(|s| s.client_config.is_some());
        let allow_lan = status.is_some_and(|s| s.allow_lan_connections);
        let allow_writes = status.is_some_and(|s| s.allow_vrchat_writes);
        let has_token = status.is_some_and(|s| !s.token.is_empty());
        let status_label = match status {
            Some(s) => {
                let state = match s.state {
                    vrcx_0_mcp::McpServerState::Disabled => "disabled",
                    vrcx_0_mcp::McpServerState::Running => "running",
                };
                t(&format!("{MCP}.status.{state}"), cx)
            }
            None => t(&format!("{MCP}.status.loading"), cx),
        };
        let status_description = status.and_then(|s| {
            s.port.map(|port| {
                t_count(
                    &format!("{MCP}.port_active_connections"),
                    s.active_connections as i64,
                    &[
                        ("port", port.to_string()),
                        ("count", s.active_connections.to_string()),
                    ],
                    cx,
                )
            })
        });

        let (t_enabled, t_lan, t_writes) = (tab.clone(), tab.clone(), tab.clone());
        let (t_connect, t_apply, t_refresh, t_rotate) =
            (tab.clone(), tab.clone(), tab.clone(), tab);
        let rotated = t(&format!("{MCP}.token_rotated"), cx);

        let mut status_row = Row::new(
            prefs,
            Some("ai.mcp.status"),
            t(&format!("{MCP}.status_label"), cx),
        )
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
                        .text_color(muted)
                        .child(status_label),
                )
                .child(
                    outline_button("ai-mcp-refresh", t("common.actions.refresh", cx))
                        .icon("refresh-cw")
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            let _ = t_refresh
                                .update(cx, |t, cx| t.mcp_run(McpAction::Status, None, window, cx));
                        }),
                ),
        );
        if let Some(description) = status_description {
            status_row = status_row.description(description);
        }
        if let Some(error) = self.mcp_error.clone().filter(|e| !e.is_empty()) {
            status_row = status_row.error(error);
        }

        let mcp = card("ai.mcp", t(&format!("{MCP}.header"), cx), cx)
            .description(t(&format!("{MCP}.description"), cx))
            .row(
                switch_row_with(
                    prefs,
                    "ai.mcp.enabled",
                    t(&format!("{MCP}.enable"), cx),
                    enabled,
                    move |value, window, cx| {
                        let _ = t_enabled.update(cx, |t, cx| {
                            t.mcp_run(McpAction::SetEnabled(value), None, window, cx)
                        });
                    },
                )
                .description(t(&format!("{MCP}.enable_description"), cx))
                .disabled(busy),
            )
            .row(
                Row::new(
                    prefs,
                    Some("ai.mcp.connect"),
                    t(&format!("{MCP}.connect_client"), cx),
                )
                .description(t(&format!("{MCP}.connect_client_description"), cx))
                .disabled(!has_client_config)
                .control(
                    outline_button(
                        "ai-mcp-connect",
                        t(&format!("{MCP}.connect_client_action"), cx),
                    )
                    .icon("cable")
                    .disabled(!has_client_config)
                    .on_click(move |_, window, cx| {
                        let _ = t_connect.update(cx, |t, cx| t.open_connect(window, cx));
                    }),
                ),
            )
            .row(
                switch_row_with(
                    prefs,
                    "ai.mcp.allow-lan",
                    t(&format!("{MCP}.allow_lan_connections"), cx),
                    allow_lan,
                    move |value, window, cx| {
                        let _ = t_lan.update(cx, |t, cx| {
                            t.mcp_run(McpAction::SetAllowLan(value), None, window, cx)
                        });
                    },
                )
                .description(t(&format!("{MCP}.allow_lan_connections_description"), cx))
                .disabled(busy),
            )
            .row(
                switch_row_with(
                    prefs,
                    "ai.mcp.allow-vrchat-writes",
                    t(&format!("{MCP}.allow_vrchat_writes"), cx),
                    allow_writes,
                    move |value, window, cx| {
                        let _ = t_writes.update(cx, |t, cx| {
                            t.mcp_run(McpAction::SetAllowWrites(value), None, window, cx)
                        });
                    },
                )
                .description(t(&format!("{MCP}.allow_vrchat_writes_description"), cx))
                .disabled(busy || !enabled),
            )
            .row(
                Row::new(
                    prefs,
                    Some("ai.mcp.port"),
                    t(&format!("{MCP}.port_label"), cx),
                )
                .description(t(&format!("{MCP}.port_description"), cx))
                .disabled(busy)
                .control(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(TextInput::new(&self.port).width(96.).disabled(busy))
                        .child(
                            outline_button(
                                "ai-mcp-port-apply",
                                t(&format!("{MCP}.port_apply"), cx),
                            )
                            .disabled(busy)
                            .on_click(move |_, window, cx| {
                                let _ = t_apply.update(cx, |t, cx| t.apply_port(window, cx));
                            }),
                        ),
                ),
            )
            .row(status_row)
            .row(
                Row::new(
                    prefs,
                    Some("ai.mcp.token"),
                    t(&format!("{MCP}.token_label"), cx),
                )
                .description(t(&format!("{MCP}.security_note"), cx))
                .disabled(!has_token)
                .control_width(320.)
                .control(TextInput::new(&self.token)),
            )
            .row(
                Row::new(
                    prefs,
                    Some("ai.mcp.rotate-token"),
                    t(&format!("{MCP}.rotate_token"), cx),
                )
                .description(t(&format!("{MCP}.rotate_token_description"), cx))
                .control(
                    outline_button("ai-mcp-rotate", t(&format!("{MCP}.rotate_token"), cx))
                        .icon("key-round")
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            let message = rotated.clone();
                            let _ = t_rotate.update(cx, |t, cx| {
                                t.mcp_run(McpAction::RotateToken, Some(message), window, cx)
                            });
                        }),
                ),
            );

        let cards: Vec<AnyElement> = vec![
            assistant.into_any_element(),
            endpoints.into_any_element(),
            mcp.into_any_element(),
        ];
        tab_page("settings-ai", cards)
    }
}
