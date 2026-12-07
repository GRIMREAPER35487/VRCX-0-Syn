//! The app frame: `AppTitleBar` over `AppShellLayout` (the nav sidebar, the
//! workspace card with the routed page and the friends side panel) over
//! `AppStatusBar`.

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
        cx.observe(&session, |_, session, cx| {
            sync_table_density(&session, cx);
            cx.notify()
        })
        .detach();
        let toaster = cx.new(|_| vrcx_0_native_kit::panels::Toaster::new());
        cx.set_global(crate::entity::AppSession(session.clone()));
        let modals = cx.new(|_| crate::entity::modal::Modals::default());
        cx.observe(&modals, |_, _, cx| cx.notify()).detach();
        cx.set_global(crate::entity::modal::ModalHost(modals));
        cx.set_global(crate::entity::actions::EntityActions {
            toaster: Some(toaster.clone()),
            ..Default::default()
        });
        Self {
            toaster,
            session,
            route: "feed".into(),
            folders: HashMap::new(),
            main,
            side,
            resizing: false,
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

// ---------------------------------------------------------------- Title bar

/// `TitleBarButton` / `TITLE_BAR_ICON_BUTTON_CLASS`: a ghost `icon-sm`
/// (`size-7 rounded-md`), muted until hovered, with its tooltip below.
fn title_icon(id: &'static str, name: &str, tip: SharedString, p: &Palette) -> AnyElement {
    let (rest, on) = (p.get("muted-foreground"), p.get("foreground"));
    let hover = p.get("state-hover-surface");
    let button = div()
        .id(id)
        .group(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(radius_md())
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(icon(name, 16., rest).group_hover(id, move |s| s.text_color(on)));
    Tooltip::new(id, button, tip)
        .side(Side::Bottom)
        .into_any_element()
}

/// The title bar's `KeyboardShortcut` keys (`SHORTCUT_KBD_CLASS`): `h-3.5
/// min-w-3.5 rounded-[3px] px-1 text-[9px] bg-background/45`.
fn title_kbd(label: &'static str, p: &Palette) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(14.))
        .min_w(px(14.))
        .px(px(4.))
        .rounded(px(3.))
        .bg(p.alpha("background", 45.))
        .text_size(px(9.))
        .line_height(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.get("muted-foreground"))
        .child(label)
        .into_any_element()
}

fn window_button(
    id: &'static str,
    name: &str,
    size: f32,
    area: WindowControlArea,
    close: bool,
    p: &Palette,
) -> AnyElement {
    let rest = p.get("muted-foreground");
    let (hover_bg, hover_fg) = if close {
        (p.get("destructive"), p.get("destructive-foreground"))
    } else {
        (p.get("state-hover-surface"), p.get("foreground"))
    };
    div()
        .id(id)
        .group(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(36.))
        .h_full()
        .window_control_area(area)
        .hover(move |s| s.bg(hover_bg))
        .child(icon(name, size, rest).group_hover(id, move |s| s.text_color(hover_fg)))
        .into_any_element()
}

impl Shell {
    fn title_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let s = self.session.read(cx);
        let ready = s.ready();
        let right_open = s.right_sidebar_open;
        let notification_center = s.pref_str("notificationLayout") == "notification-center";

        let go = |route: &'static str| {
            let shell = cx.entity().downgrade();
            move |_: &mut Window, cx: &mut App| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.route = route.into();
                    cx.notify();
                });
            }
        };
        let link = |url: &'static str| move |_: &mut Window, cx: &mut App| cx.open_url(url);
        let menus = ready.then(|| {
            let app = DropdownMenu::new("menu-app", MenubarTrigger::new("menu-app-t", "VRCX-0"))
                .menubar()
                .entry(Item::new(t("app_menu.settings", cx)).on_select(go("settings")))
                .entry(Item::new(t("app.routes.themes", cx)).on_select(go("themes")))
                .entry(Item::new(t("app_menu.check_updates", cx)))
                // `runRestartApplication`: a new copy, then quit.
                .entry(Item::new(t("app_menu.restart", cx)).on_select(|_, cx| {
                    if let Ok(exe) = std::env::current_exe() {
                        if std::process::Command::new(exe).spawn().is_ok() {
                            cx.quit();
                        }
                    }
                }))
                .entry(Item::new(t("app_menu.start_background_mode", cx)))
                .separator()
                .entry(Item::new(t("app_menu.logout", cx)).destructive())
                .entry(Item::new(t("app_menu.quit", cx)).on_select(|_, cx| cx.quit()));
            let help = DropdownMenu::new(
                "menu-help",
                MenubarTrigger::new("menu-help-t", t("app_menu.help", cx)).narrow(),
            )
            .menubar()
            .width(232.)
            .entry(Item::new(t("nav_menu.changelog", cx)))
            .entry(Item::new(t("app_menu.keyboard_shortcuts", cx)))
            .separator()
            .entry(Item::new(t("app_menu.send_feedback", cx)).on_select(go("settings")))
            .entry(Item::new(t("app_menu.report_issue", cx)).on_select(link(LINK_ISSUES)))
            .separator()
            .label(t("app_menu.community", cx))
            .entry(Item::new("GitHub").on_select(link(LINK_GITHUB)))
            .entry(Item::new("Discord").on_select(link(LINK_DISCORD)))
            .separator()
            .entry(Item::new(t("app_menu.about", cx)).shortcut(env!("CARGO_PKG_VERSION")));
            div()
                .h_full()
                .flex_none()
                .child(menubar([app.into_any_element(), help.into_any_element()]))
        });

        let entity = cx.entity();
        let actions = ready.then(|| {
            let control = p.get("vrcx-0-toolbar-control-surface");
            let control_hover = p.get("vrcx-0-toolbar-control-hover-surface");
            let vw = f32::from(window.viewport_size().width);
            let quick_search = div()
                .id("quick-search")
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.))
                .h(px(24.))
                // `min-[640px]:w-44 min-[960px]:w-56`; narrower, just the icon
                // (`min-w-7 px-2`).
                .map(|el| match vw {
                    w if w >= 960. => el.w(px(224.)).pl(px(6.)).pr(px(8.)),
                    w if w >= 640. => el.w(px(176.)).pl(px(6.)).pr(px(8.)),
                    _ => el.min_w(px(28.)).px(px(8.)),
                })
                .rounded(radius_md())
                .bg(control)
                .hover(move |s| s.bg(control_hover))
                .cursor_pointer()
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("content-primary"))
                .child(icon("search", 12., p.get("content-primary")))
                .when(vw >= 640., |el| {
                    el.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(t("app_menu.quick_search", cx)),
                    )
                })
                // `hidden min-[760px]:inline-flex`.
                .when(vw >= 760., |el| {
                    el.child(
                        div()
                            .ml_auto()
                            .flex()
                            .gap(px(2.))
                            .child(title_kbd("Ctrl", &p))
                            .child(title_kbd("K", &p)),
                    )
                });
            let toggle = entity.clone();
            div()
                .flex()
                .flex_none()
                .h_full()
                .items_center()
                .gap(px(4.))
                .px(px(4.))
                .child(quick_search)
                .when(notification_center, |el| {
                    el.child(title_icon(
                        "t-bell",
                        "bell",
                        t("side_panel.notification_center.title", cx),
                        &p,
                    ))
                })
                .child(title_icon(
                    "t-assistant",
                    "sparkles",
                    t("assistant.title", cx),
                    &p,
                ))
                .child(title_icon(
                    "t-theme",
                    "sun",
                    t("nav_tooltip.toggle_theme", cx),
                    &p,
                ))
                .child(title_icon(
                    "t-pin",
                    "pin",
                    t("app_menu.always_on_top", cx),
                    &p,
                ))
                .child(title_icon(
                    "t-sidebar-mode",
                    "fold-horizontal",
                    t("app_menu.enter_sidebar_mode", cx),
                    &p,
                ))
                .child(div().mx(px(2.)).w(px(1.)).h(px(16.)).bg(p.get("border")))
                .child(
                    div()
                        .id("t-right-sidebar-wrap")
                        .on_click(move |_, _, cx| {
                            toggle.update(cx, |shell, cx| shell.toggle_right_sidebar(cx));
                        })
                        .child(title_icon(
                            "t-right-sidebar",
                            if right_open {
                                "panel-right"
                            } else {
                                "panel-right-open"
                            },
                            t(
                                if right_open {
                                    "app_menu.hide_friends_sidebar"
                                } else {
                                    "app_menu.show_friends_sidebar"
                                },
                                cx,
                            ),
                            &p,
                        )),
                )
        });

        let maximized = window.is_maximized();
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(32.))
            .bg(p.get("vrcx-0-titlebar-surface"))
            .text_color(p.get("foreground"))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .gap(px(8.))
                    .pr(px(12.))
                    .children(menus)
                    .child(
                        div()
                            .id("drag")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .window_control_area(WindowControlArea::Drag),
                    ),
            )
            .children(actions)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h_full()
                    .items_center()
                    .pl(px(8.))
                    .child(window_button(
                        "w-min",
                        "minus",
                        16.,
                        WindowControlArea::Min,
                        false,
                        &p,
                    ))
                    .child(window_button(
                        "w-max",
                        if maximized { "copy" } else { "square" },
                        12.,
                        WindowControlArea::Max,
                        false,
                        &p,
                    ))
                    .child(window_button(
                        "w-close",
                        "x",
                        16.,
                        WindowControlArea::Close,
                        true,
                        &p,
                    )),
            )
            .into_any_element()
    }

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

    // ------------------------------------------------------------ Nav

    fn nav(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.session.read(cx);
        let collapsed = s.nav_collapsed;
        let show_create = s.pref_bool("showNewDashboardButton", true);
        let items = s.nav.clone();
        let entity = cx.entity();
        let route = self.route.clone();

        let select = |key: String| {
            let e = entity.clone();
            move |_: &mut Window, cx: &mut App| {
                let key = key.clone();
                e.update(cx, |shell, cx| {
                    shell.route = key.into();
                    cx.notify();
                })
            }
        };

        let mut content: Vec<AnyElement> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            match item {
                MenuItem::Entry(entry) => content.push(
                    SidebarMenuButton::new(("nav", i), entry.icon.clone(), label(entry, cx))
                        .active(route.as_ref() == entry.key)
                        .collapsed(collapsed)
                        .on_click(select(entry.key.clone()))
                        .into_any_element(),
                ),
                MenuItem::Folder {
                    id,
                    icon,
                    title,
                    children,
                } => {
                    let owns = children.iter().any(|c| route.as_ref() == c.key);
                    let open = self.folders.get(id).copied().unwrap_or(owns);
                    let e = entity.clone();
                    let folder_id = id.clone();
                    let button =
                        SidebarMenuButton::new(("nav-folder", i), icon.clone(), title.clone())
                            .folder(open)
                            .active(owns)
                            .collapsed(collapsed)
                            .on_click(move |_, cx| {
                                let folder_id = folder_id.clone();
                                e.update(cx, |shell, cx| {
                                    shell.folders.insert(folder_id, !open);
                                    cx.notify();
                                })
                            });
                    let sub = (open && !collapsed).then(|| {
                        let subs = children.iter().enumerate().map(|(j, child)| {
                            SidebarMenuSubButton::new(
                                ("nav-sub", i * 100 + j),
                                child.icon.clone(),
                                label(child, cx),
                            )
                            .active(route.as_ref() == child.key)
                            .on_click(select(child.key.clone()))
                            .into_any_element()
                        });
                        sidebar_menu_sub(subs, cx)
                    });
                    content.push(sidebar_folder(button, sub));
                }
            }
        }

        let header = show_create.then(|| {
            SidebarMenuButton::new(
                "nav-new-dashboard",
                "plus",
                t("dashboard.new_dashboard", cx),
            )
            .dashed(true)
            .collapsed(collapsed)
            .into_any_element()
        });
        let toggle = entity.clone();
        let footer = [
            SidebarMenuButton::new("nav-settings", "settings", t("nav_tooltip.settings", cx))
                .active(route.as_ref() == "settings")
                .collapsed(collapsed)
                .on_click(select("settings".into()))
                .into_any_element(),
            SidebarMenuButton::new(
                "nav-toggle",
                if collapsed {
                    "panel-left-open"
                } else {
                    "panel-left"
                },
                t(
                    if collapsed {
                        "nav_tooltip.expand_nav"
                    } else {
                        "nav_tooltip.collapse_nav"
                    },
                    cx,
                ),
            )
            .collapsed(collapsed)
            .on_click(move |_, cx| toggle.update(cx, |shell, cx| shell.toggle_nav(cx)))
            .into_any_element(),
        ];
        Sidebar::new("nav")
            .collapsed(collapsed)
            .header(header)
            .content(content)
            .footer(footer)
            .into_any_element()
    }

    // ------------------------------------------------------------ Status bar

    fn status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let s = self.session.read(cx);
        let servers_issue = !s.vrc_indicator.is_empty() && s.vrc_indicator != "none";
        let servers_major = matches!(s.vrc_indicator.as_str(), "major" | "critical");
        let left = [
            segment(
                "sb-servers",
                t("status_bar.servers", cx),
                dot(!servers_issue, servers_issue.then_some(servers_major), &p),
                &p,
            ),
            segment(
                "sb-ws",
                t("status_bar.realtime_connection", cx),
                dot(s.ws_connected, None, &p),
                &p,
            ),
            segment(
                "sb-vrchat",
                "VRChat".into(),
                dot(s.game_running, None, &p),
                &p,
            ),
            segment(
                "sb-steamvr",
                "SteamVR".into(),
                dot(s.steamvr_running, None, &p),
                &p,
            ),
        ];
        let toggle = |id: &'static str, name: &str, active: bool| -> AnyElement {
            let fg = if active {
                p.get("foreground")
            } else {
                p.get("muted-foreground")
            };
            let hover = if active {
                p.get("state-selected-hover-surface")
            } else {
                p.get("muted")
            };
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(24.))
                .cursor_pointer()
                .when(active, |el| el.bg(p.get("state-selected-surface")))
                .hover(move |st| st.bg(hover))
                .child(icon(name, 16., fg))
                .into_any_element()
        };
        let anc = &s.ancillary;
        let flag = |ptr: &str| {
            anc.pointer(ptr)
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false)
        };
        let widget = flag("/desktopWidgetState/enabled");
        let dnd = flag("/notificationDoNotDisturbState/active");
        let isolation = flag("/gameIsolationState/enabled");
        let muted = p.get("muted-foreground");
        let zoom = div()
            .id("sb-zoom")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h(px(24.))
            .px(px(8.))
            .cursor_pointer()
            .hover(|st| st.bg(p.get("muted")))
            .text_color(muted)
            .child(t("status_bar.zoom", cx))
            .child("100%");
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .min_h(px(24.))
            .bg(p.get("vrcx-0-statusbar-surface"))
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(4.))
                    .overflow_hidden()
                    .children(left),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .text_color(muted)
                    .child(zoom)
                    .child(toggle("sb-widget", "picture-in-picture-2", widget))
                    .child(toggle("sb-offline", "cloud-off", false))
                    .child(toggle("sb-chatbox", "message-square", false))
                    .child(toggle(
                        "sb-dnd",
                        if dnd { "bell-off" } else { "bell-minus" },
                        dnd,
                    ))
                    .child(toggle("sb-isolation", "unlink", isolation))
                    .child(toggle("sb-background", "minimize-2", false)),
            )
            .into_any_element()
    }
}

/// `StatusDot`: `size-2 rounded-full`, online green when active, the
/// "active" amber (warn) or destructive (danger) for an alert, else
/// `muted-foreground/40`.
fn dot(active: bool, alert_major: Option<bool>, p: &Palette) -> Hsla {
    match alert_major {
        Some(true) => p.get("destructive"),
        Some(false) => p.get("status-active"),
        None if active => p.get("status-online"),
        None => p.alpha("muted-foreground", 40.),
    }
}

/// `StatusSegment` as a ghost `sm` button: `h-6 px-2 gap-1.5`, the dot and
/// the `content-tertiary` label.
fn segment(id: &'static str, text: SharedString, dot: Hsla, p: &Palette) -> AnyElement {
    let hover = p.get("muted");
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(24.))
        .px(px(8.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(div().flex_none().size(px(8.)).rounded_full().bg(dot))
        .child(
            div()
                .flex_none()
                .text_color(p.get("content-tertiary"))
                .child(text),
        )
        .into_any_element()
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let shell = cx.entity().downgrade();
        let drag = shell.clone();
        let drop = shell.clone();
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
            // `collapse-nav`: Ctrl+B (Cmd+B on macOS).
            .on_key_down(move |ev: &gpui::KeyDownEvent, _, cx| {
                let m = &ev.keystroke.modifiers;
                if ev.keystroke.key == "b" && (m.control || m.platform) && !m.shift && !m.alt {
                    let _ = shell.update(cx, |shell, cx| shell.toggle_nav(cx));
                    cx.stop_propagation();
                }
            })
            .flex()
            .flex_col()
            .font_family(vrcx_0_native_kit::theme::FONT)
            .font_features(vrcx_0_native_kit::theme::text_features(&[]))
            .bg(p.get("vrcx-0-app-surface"))
            .text_color(p.get("foreground"))
            .child(self.title_bar(window, cx))
            .child(
                div()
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
                            .bg(p.get("vrcx-0-main-surface"))
                            .child(workspace),
                    ),
            )
            .child(self.status_bar(cx))
            .children(crate::entity::modal::modal_host(window, cx))
            .child(vrcx_0_native_kit::panels::Toasts::new(&self.toaster))
    }
}
