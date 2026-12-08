//! The app frame: `AppTitleBar` over `AppShellLayout` (the nav sidebar, the
//! workspace card with the routed page and the friends side panel) over
//! `AppStatusBar`.

mod nav;
mod status_bar;
mod title_bar;

use std::collections::HashMap;

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, FontWeight, Hsla, SharedString, Window,
    WindowControlArea,
};
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::overlay::{
    menubar, DropdownMenu, MenuItem as Item, MenubarTrigger, Side, Tooltip,
};
use vrcx_0_native_kit::sidebar::{
    sidebar_folder, sidebar_menu_sub, Sidebar, SidebarMenuButton, SidebarMenuSubButton,
};
use vrcx_0_native_kit::theme::{radius_md, text, theme, Palette};

use crate::nav::{Entry, MenuItem};
use crate::session::Session;

/// `vrcx-0-main-content-gutter*` and `--vrcx-0-main-content-radius`.
const GUTTER: f32 = 12.;
const GUTTER_TOP: f32 = 6.;
const GUTTER_BOTTOM: f32 = 10.;
const GUTTER_COLLAPSED: f32 = 4.;
const CONTENT_RADIUS: f32 = 10.;
/// `ShellSidePanel`'s resizer.
const SIDE_PANEL_RESIZER: f32 = 8.;
/// `links` (`shared/constants/link.ts`).
const LINK_GITHUB: &str = "https://github.com/Map1en/VRCX-0";
const LINK_ISSUES: &str = "https://github.com/Map1en/VRCX-0/issues";
const LINK_DISCORD: &str = "https://discord.gg/fehKP3SVPN";

pub struct Shell {
    session: Entity<Session>,
    /// The routed page (`useLocation().pathname` as a nav key).
    route: SharedString,
    /// `useNavigationCacheStore().folders`: folders opened or closed by hand.
    folders: HashMap<String, bool>,
    main: AnyElementFactory,
    side: AnyElementFactory,
    toaster: Entity<vrcx_0_native_kit::panels::Toaster>,
    /// The side panel resizer is being dragged.
    resizing: bool,
    /// The nav's resize edge is being dragged.
    nav_resizing: bool,
    /// The startup hosts (changelog toast, data-dir cleanup) have run for
    /// this sign-in.
    startup_ran: bool,
    /// The status bar's zoom popover is open.
    zoom_open: bool,
    /// The last zoom shortcut toast (`ZOOM_TOAST_ID`).
    zoom_toast: Option<u64>,
    /// Status bar toggles with a request running (`updating`), one bit each.
    toggles_busy: u8,
    /// `useGameIsolationCardStore().open`.
    isolation_open: bool,
    /// `useGameIsolationAccountPrompt`: the account pair already prompted
    /// for, and its toast.
    isolation_prompted: Option<String>,
    isolation_toast: Option<u64>,
    /// The pointer is on a status bar segment whose tooltip shows a live
    /// timer (`useStatusNowMs`): the 1s tick redraws only then, or while the
    /// realtime retry countdown shows.
    status_hover: bool,
    /// The title bar bell: the unseen count (`vrcNotificationStore`'s
    /// `unseenCount`) and `selectCanMarkAllSeen`.
    unseen: usize,
    can_mark_all: bool,
    /// "Mark all read" is running (`markAllSeenProgress !== null`).
    marking_all: bool,
    /// `windowAlwaysOnTop`.
    always_on_top: bool,
    /// A tool entry picked while the window was out of reach
    /// (`select_entry`): opened on the next render.
    pending_tool: Option<String>,
}

/// Builds the routed page / side panel each frame.
pub type AnyElementFactory = Box<dyn Fn(&SharedString, &mut Window, &mut App) -> AnyElement>;

impl Shell {
    pub fn new(
        session: Entity<Session>,
        main: AnyElementFactory,
        side: AnyElementFactory,
        cx: &mut Context<Self>,
    ) -> Self {
        sync_table_density(&session, cx);
        crate::themes::apply::init(&session, cx);
        cx.observe(&session, |shell, session, cx| {
            sync_table_density(&session, cx);
            // `CommunityThemeUpdateToastHost` follows the theme state.
            crate::themes::update::sync_update_toast(&session, cx);
            shell.sync_isolation_prompt(cx);
            cx.notify()
        })
        .detach();
        let toaster = cx.new(|_| vrcx_0_native_kit::panels::Toaster::new());
        cx.set_global(crate::entity::AppSession(session.clone()));
        let modals = cx.new(|_| crate::entity::modal::Modals::default());
        cx.observe(&modals, |_, _, cx| cx.notify()).detach();
        cx.set_global(crate::entity::modal::ModalHost(modals));
        let mut actions = crate::entity::actions::EntityActions {
            toaster: Some(toaster.clone()),
            ..Default::default()
        };
        crate::dialogs::register(&mut actions);
        // Route changes from anywhere (dialog buttons): `navigate(key)`.
        let shell = cx.weak_entity();
        actions.navigate = Some(std::rc::Rc::new(move |key: String, _, cx| {
            let _ = shell.update(cx, |shell: &mut Shell, cx| {
                shell.select_entry(&key, cx);
                cx.notify();
            });
        }));
        cx.set_global(actions);
        // `statusBarTicker`: one 1s tick for every live timer.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(1))
                .await;
            let alive = this.update(cx, |shell, cx| {
                if shell.status_hover || status_bar::countdown_active(&shell.session, cx) {
                    cx.notify();
                }
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();
        Self::spawn_notification_poll(cx);
        Self {
            startup_ran: false,
            toaster,
            session,
            status_hover: false,
            unseen: 0,
            can_mark_all: false,
            marking_all: false,
            always_on_top: false,
            pending_tool: None,
            route: "feed".into(),
            folders: HashMap::new(),
            main,
            side,
            resizing: false,
            nav_resizing: false,
            zoom_open: false,
            zoom_toast: None,
            toggles_busy: 0,
            isolation_open: false,
            isolation_prompted: None,
            isolation_toast: None,
        }
    }
}

/// `tableDensity`: every kit table reads the `TableDensity` global.
fn sync_table_density(session: &Entity<Session>, cx: &mut App) {
    let compact = session.read(cx).pref_str("tableDensity") == "compact";
    let current = cx
        .try_global::<vrcx_0_native_kit::data_table::TableDensity>()
        .map(|d| d.compact);
    if current != Some(compact) {
        cx.set_global(vrcx_0_native_kit::data_table::TableDensity { compact });
    }
}

fn label(entry: &Entry, cx: &App) -> SharedString {
    if entry.custom_label {
        entry.label.clone().into()
    } else {
        t(&entry.label, cx)
    }
}

impl Shell {
    fn toggle_right_sidebar(&mut self, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| {
            s.right_sidebar_open = !s.right_sidebar_open;
            s.set_config(
                vec![("rightSidebarOpen", s.right_sidebar_open.to_string())],
                cx,
            );
            cx.notify();
        });
    }

    /// `setSidePanelWidth`: clamped, stored when the drag ends.
    fn set_side_width(&mut self, width: f32, save: bool, cx: &mut Context<Self>) {
        let width = crate::session::clamp_side_panel_width(Some(width.round()));
        self.session.update(cx, |s, cx| {
            if s.right_sidebar_width != width {
                s.right_sidebar_width = width;
                cx.notify();
            }
            if save {
                s.set_config(vec![("rightSidebarWidth", width.to_string())], cx);
            }
        });
        cx.notify();
    }

    fn toggle_nav(&mut self, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| {
            s.nav_collapsed = !s.nav_collapsed;
            s.set_config(vec![("navIsCollapsed", s.nav_collapsed.to_string())], cx);
            cx.notify();
        });
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The startup hosts, once the runtime snapshot is in.
        let ready = self.session.read(cx).ready();
        if ready && !self.startup_ran {
            self.startup_ran = true;
            let session = self.session.clone();
            cx.defer_in(window, move |_, window, cx| {
                crate::dialogs::system::on_startup(&session, window, cx);
            });
        } else if !ready {
            self.startup_ran = false;
        }
        let p = theme(cx).palette().clone();
        let (collapsed, right_open, side_width) = {
            let s = self.session.read(cx);
            // Before the config loads: the default width.
            let width = if s.right_sidebar_width >= 240. {
                s.right_sidebar_width
            } else {
                320.
            };
            (s.nav_collapsed, s.right_sidebar_open, width)
        };
        if let Some(key) = self.pending_tool.take() {
            let session = self.session.clone();
            window.defer(cx, move |window, cx| {
                crate::dialogs::tools::open_tool(&session, &key, window, cx)
            });
        }
        let resizing = self.resizing;
        let shell_for_resize = cx.entity().downgrade();
        let main = (self.main)(&self.route, window, cx);
        let side = right_open.then(|| (self.side)(&self.route, window, cx));
        let workspace = div()
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .mt(px(GUTTER_TOP))
            .mb(px(GUTTER_BOTTOM))
            .mr(px(GUTTER))
            .ml(px(if collapsed { GUTTER_COLLAPSED } else { GUTTER }))
            .rounded(px(CONTENT_RADIUS))
            .bg(p.get("vrcx-0-main-content-surface"))
            // `inset 0 1px 0 highlight, 0 0 0 1px edge, lift`.
            .shadow(vec![
                gpui::BoxShadow {
                    color: gpui::hsla(0., 0., 0., 0.65),
                    offset: gpui::point(px(0.), px(8.)),
                    blur_radius: px(20.),
                    spread_radius: px(-10.),
                    inset: false,
                },
                gpui::BoxShadow {
                    color: p.get("vrcx-0-main-content-edge"),
                    offset: gpui::point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(1.),
                    inset: false,
                },
                gpui::BoxShadow {
                    color: p.get("vrcx-0-main-content-highlight"),
                    offset: gpui::point(px(0.), px(1.)),
                    blur_radius: px(0.),
                    spread_radius: px(0.),
                    inset: true,
                },
            ])
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .child(main),
            )
            .when_some(side, |el, side| {
                el.child(
                    div()
                        .id("side-panel-resizer")
                        .group("side-panel-resizer")
                        .relative()
                        .flex_none()
                        .w(px(SIDE_PANEL_RESIZER))
                        .h_full()
                        .cursor_col_resize()
                        .on_mouse_down(gpui::MouseButton::Left, {
                            let shell = shell_for_resize.clone();
                            move |_, _, cx| {
                                let _ = shell.update(cx, |shell, cx| {
                                    shell.resizing = true;
                                    cx.notify();
                                });
                                cx.stop_propagation();
                            }
                        })
                        // Double click: back to the default width.
                        .on_click({
                            let shell = shell_for_resize.clone();
                            move |ev, _, cx| {
                                if ev.click_count() == 2 {
                                    let _ = shell.update(cx, |shell, cx| {
                                        shell.set_side_width(320., true, cx)
                                    });
                                }
                            }
                        })
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(px(SIDE_PANEL_RESIZER / 2.))
                                .w(px(1.))
                                .bg(if resizing {
                                    p.get("ring")
                                } else {
                                    p.get("vrcx-0-workspace-divider")
                                })
                                .group_hover("side-panel-resizer", |s| s.bg(p.get("ring"))),
                        ),
                )
                .child(div().flex_none().w(px(side_width)).h_full().child(side))
            });
        let nav_resizer = self.nav_resizer(cx);
        let shell = cx.entity().downgrade();
        let drag = shell.clone();
        let drop = shell.clone();
        let nav_drag = shell.clone();
        let nav_drop = shell.clone();
        div()
            .size_full()
            // The side panel resizer's drag: the panel ends at the window's
            // right gutter, so its width follows the pointer.
            .when(self.resizing, |el| {
                el.cursor_col_resize()
                    .on_mouse_move(move |ev: &gpui::MouseMoveEvent, window, cx| {
                        let right = f32::from(window.viewport_size().width) - GUTTER;
                        let width = right - f32::from(ev.position.x) - SIDE_PANEL_RESIZER / 2.;
                        let _ = drag.update(cx, |shell, cx| shell.set_side_width(width, false, cx));
                    })
                    .on_mouse_up(gpui::MouseButton::Left, move |_, _, cx| {
                        let _ = drop.update(cx, |shell, cx| {
                            shell.resizing = false;
                            let width = shell.session.read(cx).right_sidebar_width;
                            shell.set_side_width(width, true, cx);
                        });
                    })
            })
            // The nav resize edge's drag: the sidebar ends at the pointer.
            .when(self.nav_resizing, |el| {
                el.cursor_col_resize()
                    .on_mouse_move(move |ev: &gpui::MouseMoveEvent, _, cx| {
                        let width = f32::from(ev.position.x);
                        let _ =
                            nav_drag.update(cx, |shell, cx| shell.set_nav_width(width, false, cx));
                    })
                    .on_mouse_up(gpui::MouseButton::Left, move |_, _, cx| {
                        let _ = nav_drop.update(cx, |shell, cx| {
                            shell.nav_resizing = false;
                            let width = shell.session.read(cx).nav_width;
                            shell.set_nav_width(width, true, cx);
                        });
                    })
            })
            // `collapse-nav`: Ctrl+B (Cmd+B on macOS).
            .on_key_down(move |ev: &gpui::KeyDownEvent, window, cx| {
                let m = &ev.keystroke.modifiers;
                // Quick search: Ctrl+K; direct access: Ctrl+D (Cmd on macOS).
                if (ev.keystroke.key == "k" || ev.keystroke.key == "d")
                    && (m.control || m.platform)
                    && !m.shift
                    && !m.alt
                {
                    let navigate = shell.update(cx, |shell, cx| shell.quick_search_navigate(cx));
                    if let Ok(navigate) = navigate {
                        if ev.keystroke.key == "k" {
                            crate::dialogs::quick_search::open(navigate, window, cx);
                        } else {
                            crate::dialogs::quick_search::direct_access_from_clipboard(
                                navigate, window, cx,
                            );
                        }
                    }
                    cx.stop_propagation();
                }
                if ev.keystroke.key == "b" && (m.control || m.platform) && !m.shift && !m.alt {
                    let _ = shell.update(cx, |shell, cx| shell.toggle_nav(cx));
                    cx.stop_propagation();
                }
                // `nav-position`: Ctrl+1..9 (Cmd on macOS).
                // `allowInTextEntry: false`: not while a text field has focus.
                let in_text_entry = window
                    .context_stack()
                    .iter()
                    .any(|c| c.contains(vrcx_0_native_kit::input::TEXT_ENTRY_CONTEXT));
                if (m.control || m.platform) && !m.shift && !m.alt && !in_text_entry {
                    if let Some(position) = ev
                        .keystroke
                        .key
                        .parse::<usize>()
                        .ok()
                        .filter(|n| (1..=9).contains(n))
                    {
                        let _ = shell.update(cx, |shell, cx| shell.nav_shortcut(position, cx));
                        cx.stop_propagation();
                    }
                }
                // Zoom shortcuts (`useAppZoomShortcuts`).
                if shell
                    .update(cx, |shell, cx| shell.zoom_key(&ev.keystroke, cx))
                    .unwrap_or(false)
                {
                    cx.stop_propagation();
                }
            })
            .relative()
            .flex()
            .flex_col()
            .font_family(vrcx_0_native_kit::theme::FONT)
            .font_features(vrcx_0_native_kit::theme::text_features(&[]))
            .bg(p.get("vrcx-0-app-surface"))
            .text_color(p.get("foreground"))
            .children(crate::themes::background_layer(window, cx))
            .child(self.title_bar(window, cx))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(self.nav(cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .relative()
                            .bg(p.get("vrcx-0-main-surface"))
                            .children(crate::themes::main_content_background_layer(window, cx))
                            .child(workspace),
                    )
                    .children(nav_resizer),
            )
            .child(self.status_bar(cx))
            .children(crate::privacy_lock::overlay(&self.session, window, cx))
            .children(crate::dialogs::host::host(window, cx))
            .children(crate::entity::modal::modal_host(window, cx))
            .child(vrcx_0_native_kit::panels::Toasts::new(&self.toaster))
    }
}
