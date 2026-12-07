//! `AppTitleBar`: the title bar over the shell.

use super::*;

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
    /// What the quick search does to jump to a page: sets the route.
    pub(super) fn quick_search_navigate(
        &self,
        cx: &mut Context<Self>,
    ) -> crate::dialogs::quick_search::Navigate {
        let shell = cx.entity().downgrade();
        std::rc::Rc::new(move |key: &str, cx: &mut App| {
            let key = key.to_string();
            let _ = shell.update(cx, |shell, cx| {
                shell.route = key.into();
                cx.notify();
            });
        })
    }

    pub(super) fn title_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
            let open_search = self.quick_search_navigate(cx);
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
                .on_click(move |_, window, cx| {
                    crate::dialogs::quick_search::open(open_search.clone(), window, cx)
                })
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
}
