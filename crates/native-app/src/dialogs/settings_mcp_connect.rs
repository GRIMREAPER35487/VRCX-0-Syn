//! `McpConnectDialog` of `McpServerSettingsGroup.tsx`: a guide per AI client
//! with its config snippet and, for the clients that have one, the install
//! link button (`app__mcp_server_open_client_install`).
//!
//! Also the shared access to the MCP server controller ([`mcp_call`]): one
//! `McpServerController` per process, as `AppState::mcp_controller`, started
//! from the saved config the first time it is used.

use std::future::Future;
use std::sync::Arc;

use gpui::{div, prelude::*, App, Context, Entity, FontWeight, Window};
use tokio::sync::OnceCell;
use vrcx_0_mcp::{ClientConfigSnippets, McpCaller, McpInstallClient, McpServerController};
use vrcx_0_native_kit::code::CodeBlock;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::forms::field_description;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::host;
use crate::backend::Backend;
use crate::entity::actions::toast;
use crate::session::Session;

const DIALOG: &str = "settings-mcp-connect";

// ---------------------------------------------------- MCP server runtime

static MCP: OnceCell<Arc<McpServerController>> = OnceCell::const_new();

/// Runs `f` with the process's MCP server controller on the backend
/// runtime. The controller is built (and the server started when the
/// config has it enabled, as the desktop app does at launch) on first use.
pub async fn mcp_call<T, F, Fut>(backend: Option<Backend>, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(Arc<McpServerController>) -> Fut + Send + 'static,
    Fut: Future<Output = Result<T, String>> + Send + 'static,
{
    let Some(backend) = backend else {
        return Err("not signed in".into());
    };
    backend
        .call_async(move |host| async move {
            let controller = MCP
                .get_or_init(|| async {
                    let controller = Arc::new(McpServerController::new(
                        host.mcp_runtime(McpCaller::ExternalServer),
                    ));
                    // A failure is kept in the controller's `last_error`.
                    let _ = controller.start_from_config().await;
                    controller
                })
                .await
                .clone();
            f(controller).await
        })
        .await
        .unwrap_or_else(|| Err("runtime stopped".into()))
}

// -------------------------------------------------------------- Guides

#[derive(Clone, Copy)]
enum Snippet {
    McpRemoteJson,
    ClaudeCodeCommand,
    GenericJson,
    CodexToml,
    OpencodeJson,
}

impl Snippet {
    fn code(self, snippets: &ClientConfigSnippets) -> &str {
        match self {
            Snippet::McpRemoteJson => &snippets.mcp_remote_json,
            Snippet::ClaudeCodeCommand => &snippets.claude_code_command,
            Snippet::GenericJson => &snippets.generic_json,
            Snippet::CodexToml => &snippets.codex_toml,
            Snippet::OpencodeJson => &snippets.opencode_json,
        }
    }
}

struct Guide {
    label: Option<&'static str>,
    label_key: Option<&'static str>,
    guide_key: &'static str,
    install: Option<McpInstallClient>,
    snippet: Option<(Snippet, &'static str)>,
}

/// `MCP_CLIENT_GUIDES`.
const GUIDES: [Guide; 9] = [
    Guide {
        label: Some("Claude Desktop"),
        label_key: None,
        guide_key: "claude_desktop",
        install: None,
        snippet: Some((Snippet::McpRemoteJson, "json")),
    },
    Guide {
        label: Some("Claude Code"),
        label_key: None,
        guide_key: "claude_code",
        install: None,
        snippet: Some((Snippet::ClaudeCodeCommand, "bash")),
    },
    Guide {
        label: Some("Cherry Studio"),
        label_key: None,
        guide_key: "cherry_studio",
        install: Some(McpInstallClient::CherryStudio),
        snippet: None,
    },
    Guide {
        label: Some("Codex"),
        label_key: None,
        guide_key: "codex",
        install: None,
        snippet: Some((Snippet::CodexToml, "toml")),
    },
    Guide {
        label: Some("opencode"),
        label_key: None,
        guide_key: "opencode",
        install: None,
        snippet: Some((Snippet::OpencodeJson, "json")),
    },
    Guide {
        label: Some("Cursor"),
        label_key: None,
        guide_key: "cursor",
        install: Some(McpInstallClient::Cursor),
        snippet: Some((Snippet::GenericJson, "json")),
    },
    Guide {
        label: Some("VS Code"),
        label_key: None,
        guide_key: "vscode",
        install: Some(McpInstallClient::VsCode),
        snippet: None,
    },
    Guide {
        label: Some("LM Studio"),
        label_key: None,
        guide_key: "lm_studio",
        install: Some(McpInstallClient::LmStudio),
        snippet: Some((Snippet::GenericJson, "json")),
    },
    Guide {
        label: None,
        label_key: Some("view.settings.integrations.mcp_server.client_other"),
        guide_key: "other",
        install: None,
        snippet: Some((Snippet::GenericJson, "json")),
    },
];

struct McpConnectDialog {
    session: Entity<Session>,
    snippets: ClientConfigSnippets,
    allow_lan: bool,
    selected: usize,
}

fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    768f32.min(f32::from(viewport.width) - 32.)
}

/// Opens the dialog with the running server's config snippets.
pub fn open(
    session: &Entity<Session>,
    snippets: ClientConfigSnippets,
    allow_lan: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let dialog = cx.new(|_| McpConnectDialog {
        session: session.clone(),
        snippets,
        allow_lan,
        selected: 0,
    });
    host::open(
        DIALOG,
        dialog,
        host::DialogSpec::popover(dialog_width),
        window,
        cx,
    );
}

/// `openMcpClientInstall`.
fn install(session: &Entity<Session>, client: McpInstallClient, cx: &mut App) {
    let backend = session.read(cx).backend.clone();
    cx.spawn(async move |cx| {
        let result = mcp_call(backend, move |c| async move {
            let url = c
                .client_install_url(client)
                .await
                .map_err(|e| e.to_string())?;
            vrcx_0_host_desktop::shell_actions::open_secret_uri(&url).map_err(|e| e.to_string())
        })
        .await;
        if let Err(error) = result {
            cx.update(|cx| toast(ToastKind::Error, error, cx));
        }
    })
    .detach();
}

impl Render for McpConnectDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity().downgrade();
        let prefix = "view.settings.integrations.mcp_server";
        let guide = &GUIDES[self.selected];
        let guide_label = |g: &Guide, cx: &App| match (g.label, g.label_key) {
            (Some(label), _) => label.into(),
            (None, Some(key)) => t(key, cx),
            _ => "".into(),
        };

        let tabs = GUIDES.iter().enumerate().map(|(ix, g)| {
            let this = this.clone();
            let active = ix == self.selected;
            div()
                .id(("mcp-guide-tab", ix))
                .flex()
                .items_center()
                .h(px(32.))
                .px(px(10.))
                .rounded(radius_md())
                .cursor_pointer()
                .text_size(px(text::SM))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if active {
                    p.get("foreground")
                } else {
                    p.get("muted-foreground")
                })
                .when(active, |d| d.bg(p.get("muted")))
                .when(!active, |d| d.hover(|s| s.text_color(p.get("foreground"))))
                .on_click(move |_, _, cx| {
                    let _ = this.update(cx, |d, cx| {
                        d.selected = ix;
                        cx.notify();
                    });
                })
                .child(guide_label(g, cx))
        });

        let install_button = guide.install.map(|client| {
            let session = self.session.clone();
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(4.))
                .child(
                    Button::new(
                        ("mcp-guide-install", self.selected),
                        t_with(
                            &format!("{prefix}.install_in_client"),
                            &[("client", guide_label(guide, cx).to_string())],
                            cx,
                        ),
                    )
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Default)
                    .on_click(move |_, _, cx| install(&session, client, cx)),
                )
                .child(
                    div()
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .child(t(&format!("{prefix}.install_requires_client"), cx)),
                )
        });

        let snippet = guide.snippet.map(|(snippet, language)| {
            CodeBlock::new(
                ("mcp-guide-code", self.selected),
                snippet.code(&self.snippets).to_string(),
                language,
            )
            .small()
            .wrap()
            .max_height(360.)
        });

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
                            .child(t(&format!("{prefix}.connect_client"), cx)),
                    )
                    .child(field_description(
                        t(&format!("{prefix}.connect_dialog_description"), cx),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .w(px(160.))
                            .gap(px(2.))
                            .p(px(2.))
                            .rounded(radius_md())
                            .bg(p.get("state-pressed-surface"))
                            .children(tabs),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(12.))
                            .child(
                                div()
                                    .text_size(px(text::SM))
                                    .text_color(p.get("muted-foreground"))
                                    .child(t(&format!("{prefix}.guide.{}", guide.guide_key), cx)),
                            )
                            .children(install_button)
                            .children(snippet)
                            .children((self.allow_lan && guide.snippet.is_some()).then(|| {
                                div()
                                    .text_size(px(text::XS))
                                    .text_color(p.get("muted-foreground"))
                                    .child(t(&format!("{prefix}.lan_placeholder_note"), cx))
                            })),
                    ),
            )
    }
}
