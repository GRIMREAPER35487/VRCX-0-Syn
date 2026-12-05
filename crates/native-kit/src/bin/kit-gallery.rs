//! Native kit gallery: the same specimens as the web app's
//! `/kit-gallery.html`, so the two can be compared side by side.
//!
//!   cargo run -p vrcx-0-native-kit --bin kit-gallery [-- --dark] [--scroll PX]
//!       [--page menus|dialog|alert|forms|layout] [--tab N]
//!
//! `--page` shows overlays held open, laid out like `?page=` on the web page.

use gpui::{
    div, point, prelude::*, px, size, AnyElement, App, Bounds, Context, Entity, FontWeight,
    ScrollHandle, SharedString, TitlebarOptions, Window, WindowBounds, WindowOptions,
};
use gpui_component::input::{InputState, TextareaState};
use gpui_component::Root;
use vrcx_0_native_kit::components::*;
use vrcx_0_native_kit::forms::{
    field, field_description, field_error, field_group, field_row, label, number_field, Slider,
};
use vrcx_0_native_kit::input::{
    addon_icon, addon_text, input_state, text_area, text_input, textarea_state, TextInput,
};
use vrcx_0_native_kit::layout::{Empty, ScrollArea, Table};
use vrcx_0_native_kit::overlay::{
    popover_header, Align, ContextMenu, Dialog, DialogHandle, DropdownMenu, HoverCard, MenuItem,
    Popover, Select, Tooltip,
};
use vrcx_0_native_kit::theme::{text, FONT};
use vrcx_0_native_kit::{set_mode, theme, Assets, Mode};

struct Gallery {
    switches: [bool; 4],
    checks: [bool; 3],
    tab: usize,
    toggle: Option<usize>,
    search: Entity<InputState>,
    filled: Entity<InputState>,
    disabled: Entity<InputState>,
    note: Entity<TextareaState>,
    scroll: ScrollHandle,
    page: Option<String>,
    status: usize,
    dialog: DialogHandle,
    alert: DialogHandle,
    form: [Entity<InputState>; 5],
    start_with_windows: bool,
}

const STATUSES: [&str; 5] = ["Online", "Join me", "Ask me", "Busy", "Offline"];

fn friend_menu(menu: DropdownMenu) -> DropdownMenu {
    menu.width(192.)
        .label("Friend")
        .entry(MenuItem::new("View profile").shortcut("Ctrl P"))
        .entry(MenuItem::new("Invite"))
        .entry(MenuItem::new("Request invite"))
        .entry(MenuItem::new("Favorite").checked(true))
        .entry(MenuItem::new("Join").disabled(true))
        .separator()
        .entry(MenuItem::new("Unfriend").destructive())
}

fn instance_popover(popover: Popover) -> Popover {
    popover.align(Align::Start).content(|close, _, cx| {
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(popover_header("Instance", "Friends+ · 12 / 32 players", cx))
            .child(
                Button::new("join", "Join")
                    .size(ButtonSize::Sm)
                    .on_click(move |_, w, cx| close(w, cx)),
            )
    })
}

fn friend_card(card: HoverCard) -> HoverCard {
    card.content(|_, cx| {
        let p = theme(cx).palette().clone();
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().font_weight(FontWeight::MEDIUM).child("Ayla"))
            .child(
                div()
                    .text_color(p.get("muted-foreground"))
                    .child("In The Great Pug · 4 friends here"),
            )
    })
}

fn edit_note(handle: &DialogHandle) -> Dialog {
    let (cancel, save) = (handle.clone(), handle.clone());
    Dialog::new(handle, "Edit note")
        .description("Notes are stored on this computer only.")
        .body(div().child("Met at the meetup on Saturday."))
        .footer(
            Button::new("cancel", "Cancel")
                .variant(ButtonVariant::Outline)
                .on_click(move |_, w, cx| cancel.close(w, cx)),
        )
        .footer(Button::new("save", "Save").on_click(move |_, w, cx| save.close(w, cx)))
}

fn unfriend(handle: &DialogHandle) -> Dialog {
    let (cancel, ok) = (handle.clone(), handle.clone());
    Dialog::alert(handle, "Unfriend Ayla?")
        .description("You can send a new friend request later.")
        .footer(
            Button::new("a-cancel", "Cancel")
                .variant(ButtonVariant::Outline)
                .on_click(move |_, w, cx| cancel.close(w, cx)),
        )
        .footer(
            Button::new("a-ok", "Unfriend")
                .variant(ButtonVariant::Destructive)
                .on_click(move |_, w, cx| ok.close(w, cx)),
        )
}

const FRIENDS: [&str; 12] = [
    "Ayla", "Bram", "Cyra", "Dax", "Eli", "Fen", "Gus", "Hana", "Ivo", "Juno", "Kai", "Lumi",
];

/// `?page=layout`: scroll area, empty state, table.
fn layout_page() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(32.))
        .child(
            ScrollArea::new("friends")
                .h(px(160.))
                .w(px(320.))
                .rounded(px(10.))
                .border_1()
                .child(
                    div()
                        .p(px(8.))
                        .text_size(px(text::SM))
                        .line_height(px(text::SM_LINE))
                        .children(FRIENDS.map(|name| div().px(px(8.)).py(px(6.)).child(name))),
                ),
        )
        .child(
            Empty::new("No events")
                .icon("calendar")
                .description("This group has no upcoming events.")
                .bordered()
                .w(px(320.))
                .min_h(px(128.)),
        )
        .child(
            Table::new("table", ["Name", "Status", "World"])
                .strong_column(0)
                .row(["Ayla", "Online", "The Great Pug"])
                .row(["Bram", "Join me", "Midnight Rooftop"])
                .row(["Cyra", "Busy", "Private"])
                .row(["Dax", "Offline", ""])
                .selected(Some(1)),
        )
}

fn at(x: f32, y: f32, child: impl IntoElement) -> gpui::Div {
    div().absolute().left(px(x)).top(px(y)).child(child)
}

impl Gallery {
    fn new(page: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dialog = DialogHandle::new(page.as_deref() == Some("dialog"));
        let alert = DialogHandle::new(page.as_deref() == Some("alert"));
        Self {
            page,
            status: 2,
            dialog,
            alert,
            switches: [false, true, true, true],
            checks: [false, true, true],
            tab: 0,
            toggle: Some(1),
            search: input_state("Search friends", "", window, cx),
            filled: input_state("", "VRChat", window, cx),
            disabled: input_state("Disabled", "", window, cx),
            note: textarea_state("Write a note", window, cx),
            scroll: ScrollHandle::new(),
            form: [
                input_state("", "Ayla", window, cx),
                input_state("", "99999", window, cx),
                input_state("Search friends", "", window, cx),
                input_state("", "vrchat.com/home", window, cx),
                input_state("", "4", window, cx),
            ],
            start_with_windows: true,
        }
    }
}

fn section(title: &str, cx: &App) -> gpui::Div {
    let p = theme(cx).palette();
    div().flex().flex_col().gap(px(8.)).child(
        div()
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.get("muted-foreground"))
            .child(SharedString::from(title.to_string())),
    )
}

fn row() -> gpui::Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
}

impl Gallery {
    /// The web page's `?page=` layouts, overlays held open.
    fn page(&self, page: &str, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        match page {
            "forms" => self.forms(window, cx).into_any_element(),
            "layout" => layout_page().into_any_element(),
            "dialog" => edit_note(&self.dialog).into_any_element(),
            "alert" => unfriend(&self.alert).into_any_element(),
            _ => div()
                .relative()
                .h(px(940.))
                .child(at(
                    24.,
                    56.,
                    Tooltip::new(
                        "tip",
                        Button::new("tip-b", "Tooltip").variant(ButtonVariant::Outline),
                        "Copy the world link",
                    )
                    .open(true),
                ))
                .child(at(
                    24.,
                    120.,
                    friend_menu(DropdownMenu::new(
                        "menu",
                        Button::new("menu-b", "Menu").variant(ButtonVariant::Outline),
                    ))
                    .default_open(true),
                ))
                .child(at(
                    300.,
                    120.,
                    Select::new("status", STATUSES, 2, 160.).default_open(true),
                ))
                .child(at(
                    24.,
                    480.,
                    instance_popover(Popover::new(
                        "pop",
                        Button::new("pop-b", "Popover").variant(ButtonVariant::Outline),
                    ))
                    .default_open(true),
                ))
                .child(at(
                    24.,
                    700.,
                    friend_card(HoverCard::new(
                        "card",
                        Button::new("card-b", "Hover card").variant(ButtonVariant::Link),
                    ))
                    .open(true),
                ))
                .into_any_element(),
        }
    }

    /// `?page=forms`: field, input group, number field, slider.
    fn forms(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let view = cx.entity();
        let [name, port, search, url, count] = &self.form;
        let muted = theme(cx).palette().get("muted-foreground");
        div()
            .flex()
            .flex_col()
            .w(px(320.))
            .gap(px(32.))
            .child(
                field_group()
                    .child(
                        field()
                            .child(label("Display name", cx))
                            .child(TextInput::new(name))
                            .child(field_description("Shown to your friends.", cx)),
                    )
                    .child(
                        field()
                            .child(label("Port", cx))
                            .child(TextInput::new(port).invalid(true))
                            .child(field_error("Use a port below 65536.", cx)),
                    )
                    .child(
                        field_row()
                            .child(Switch::new("f-start", self.start_with_windows).on_change(
                                move |on, _, cx| {
                                    view.update(cx, |g, cx| {
                                        g.start_with_windows = on;
                                        cx.notify();
                                    })
                                },
                            ))
                            .child(label("Start with Windows", cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(TextInput::new(search).prefix(addon_icon("search", cx)))
                    .child(
                        TextInput::new(url)
                            .prefix(addon_text("https://", cx))
                            .suffix(
                                Button::new("copy", "")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::IconXs)
                                    .icon("copy")
                                    .text_color(muted),
                            ),
                    ),
            )
            .child(number_field("count", count, 128., window, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(Slider::new("volume", [40.]))
                    .child(Slider::new("range", [20., 80.])),
            )
    }

    /// Overlays to try: hover, click, right-click, keyboard.
    fn overlays(&self, cx: &mut Context<Self>) -> gpui::Div {
        let view = cx.entity();
        let (dialog, alert) = (self.dialog.clone(), self.alert.clone());
        let p = theme(cx).palette().clone();
        section("Overlays (try them)", cx)
            .child(
                row()
                    .child(Tooltip::new(
                        "i-tip",
                        Button::new("i-tip-b", "Tooltip").variant(ButtonVariant::Outline),
                        "Copy the world link",
                    ))
                    .child(friend_menu(DropdownMenu::new(
                        "i-menu",
                        Button::new("i-menu-b", "Menu").variant(ButtonVariant::Outline),
                    )))
                    .child(
                        Select::new("i-status", STATUSES, self.status, 160.).on_change(
                            move |i, _, cx| {
                                view.update(cx, |g, cx| {
                                    g.status = i;
                                    cx.notify();
                                })
                            },
                        ),
                    )
                    .child(instance_popover(Popover::new(
                        "i-pop",
                        Button::new("i-pop-b", "Popover").variant(ButtonVariant::Outline),
                    )))
                    .child(friend_card(HoverCard::new(
                        "i-card",
                        Button::new("i-card-b", "Hover card").variant(ButtonVariant::Link),
                    )))
                    .child(
                        Button::new("i-dialog", "Dialog")
                            .variant(ButtonVariant::Outline)
                            .on_click(move |_, w, cx| dialog.open(w, cx)),
                    )
                    .child(
                        Button::new("i-alert", "Alert dialog")
                            .variant(ButtonVariant::Outline)
                            .on_click(move |_, w, cx| alert.open(w, cx)),
                    ),
            )
            .child(
                ContextMenu::new(
                    "i-context",
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(px(72.))
                        .rounded(px(10.))
                        .border_1()
                        .border_dashed()
                        .border_color(p.get("border"))
                        .text_color(p.get("muted-foreground"))
                        .child("Right-click here"),
                )
                .label("World")
                .entry(MenuItem::new("Copy link").shortcut("Ctrl C"))
                .entry(MenuItem::new("Open in browser"))
                .separator()
                .entry(MenuItem::new("Remove from favorites").destructive()),
            )
            .child(edit_note(&self.dialog))
            .child(unfriend(&self.alert))
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let p = t.palette().clone();
        let _ = &p;
        let dark = t.is_dark();
        let view = cx.entity();

        let mode_bar = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(24.))
            .py(px(10.))
            .border_b_1()
            .border_color(p.get("border"))
            .child(
                Tabs::new("mode", ["Light", "Dark"])
                    .selected(usize::from(dark))
                    .on_select(|index, window, cx| {
                        set_mode(
                            if index == 1 { Mode::Dark } else { Mode::Light },
                            Some(window),
                            cx,
                        );
                    }),
            );

        let v = view.clone();
        let switches = (0..4).map(|i| {
            let v = v.clone();
            Switch::new(("switch", i), self.switches[i])
                .disabled(i == 2)
                .size(if i == 3 {
                    SwitchSize::Sm
                } else {
                    SwitchSize::Default
                })
                .on_change(move |on, _, cx| {
                    v.update(cx, |g, cx| {
                        g.switches[i] = on;
                        cx.notify();
                    })
                })
        });
        let checks = (0..3).map(|i| {
            let v = view.clone();
            Checkbox::new(("check", i), self.checks[i])
                .disabled(i == 2)
                .on_change(move |on, _, cx| {
                    v.update(cx, |g, cx| {
                        g.checks[i] = on;
                        cx.notify();
                    })
                })
        });
        let tab_view = view.clone();
        let toggle_view = view.clone();

        let specimens = div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(
                section("Button", cx).child(
                    row()
                        .child(Button::new("b1", "Default"))
                        .child(Button::new("b2", "Outline").variant(ButtonVariant::Outline))
                        .child(Button::new("b3", "Secondary").variant(ButtonVariant::Secondary))
                        .child(Button::new("b4", "Ghost").variant(ButtonVariant::Ghost))
                        .child(Button::new("b5", "Destructive").variant(ButtonVariant::Destructive))
                        .child(Button::new("b6", "Link").variant(ButtonVariant::Link)),
                ),
            )
            .child(
                section("Button sizes", cx).child(
                    row()
                        .child(Button::new("s1", "Extra small").size(ButtonSize::Xs))
                        .child(Button::new("s2", "Small").size(ButtonSize::Sm))
                        .child(Button::new("s3", "Default"))
                        .child(Button::new("s4", "Large").size(ButtonSize::Lg))
                        .child(Button::new("s5", "Disabled").disabled(true))
                        .child(
                            Button::new("s6", "Disabled")
                                .variant(ButtonVariant::Outline)
                                .disabled(true),
                        ),
                ),
            )
            .child(
                section("Badge", cx).child(
                    row()
                        .child(Badge::new("Default"))
                        .child(Badge::new("Secondary").variant(BadgeVariant::Secondary))
                        .child(Badge::new("Destructive").variant(BadgeVariant::Destructive))
                        .child(Badge::new("Outline").variant(BadgeVariant::Outline)),
                ),
            )
            .child(
                section("Input", cx).child(
                    row()
                        .child(text_input(&self.search, Some(176.), false, window, cx))
                        .child(text_input(&self.filled, Some(176.), false, window, cx))
                        .child(text_input(&self.disabled, Some(176.), true, window, cx)),
                ),
            )
            .child(section("Textarea", cx).child(text_area(&self.note, window, cx)))
            .child(
                section("Switch and checkbox", cx).child(row().children(switches).children(checks)),
            )
            .child(
                section("Select", cx).child(
                    row()
                        .child(SelectTrigger::new("sel1", "Online", 160.))
                        .child(SelectTrigger::new("sel2", "Online", 160.).small()),
                ),
            )
            .child(
                section("Tabs", cx).child(
                    row().child(
                        Tabs::new("tabs", ["Friends", "Worlds", "Avatars"])
                            .selected(self.tab)
                            .on_select(move |i, _, cx| {
                                tab_view.update(cx, |g, cx| {
                                    g.tab = i;
                                    cx.notify();
                                })
                            }),
                    ),
                ),
            )
            .child(
                section("Toggle group", cx).child(
                    row().child(
                        ToggleGroup::new("toggle", ["Day", "Week", "Month"])
                            .selected(self.toggle)
                            .on_select(move |i, _, cx| {
                                toggle_view.update(cx, |g, cx| {
                                    g.toggle = if g.toggle == Some(i) { None } else { Some(i) };
                                    cx.notify();
                                })
                            }),
                    ),
                ),
            )
            .child(
                section("Progress, spinner, skeleton", cx).child(
                    row()
                        .child(progress(40., 160., cx))
                        .child(spinner("spin", cx))
                        .child(skeleton("sk1", 96., 16., false, cx))
                        .child(skeleton("sk2", 32., 32., true, cx)),
                ),
            )
            .child(
                section("Avatar and kbd", cx).child(
                    row()
                        .child(avatar_fallback("AB", AvatarSize::Sm, cx))
                        .child(avatar_fallback("AB", AvatarSize::Default, cx))
                        .child(avatar_fallback("AB", AvatarSize::Lg, cx))
                        .child(
                            div()
                                .flex()
                                .gap(px(4.))
                                .child(kbd("Ctrl", cx))
                                .child(kbd("K", cx)),
                        ),
                ),
            )
            .child(separator(cx))
            .child(section("Card", cx).child(card(
                "Card title",
                "A short description under the title.",
                div().child("Card content goes here."),
                cx,
            )))
            .child(
                section("Alert", cx)
                    .child(alert(
                        "Session restored",
                        "You were signed in again automatically.",
                        AlertVariant::Default,
                        cx,
                    ))
                    .child(alert(
                        "Session expired",
                        "Sign in again to continue.",
                        AlertVariant::Destructive,
                        cx,
                    )),
            )
            .child(self.overlays(cx));

        if let Some(page) = self.page.clone() {
            return div()
                .size_full()
                .font_family(FONT)
                .text_size(px(text::BASE))
                .bg(p.get("background"))
                .text_color(p.get("foreground"))
                .child(
                    div()
                        .w(px(560.))
                        .p(px(24.))
                        .child(self.page(&page, window, cx)),
                )
                .into_any_element();
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .font_family(FONT)
            .text_size(px(text::BASE))
            .bg(p.get("background"))
            .text_color(p.get("foreground"))
            .child(mode_bar)
            .child(
                div()
                    .id("scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(div().w(px(560.)).p(px(24.)).child(specimens)),
            )
            .into_any_element()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = if args.iter().any(|a| a == "--dark") {
        Mode::Dark
    } else {
        Mode::Light
    };
    let scroll: f32 = args
        .iter()
        .position(|a| a == "--scroll")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.);
    let tabs: usize = args
        .iter()
        .position(|a| a == "--tab")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let page = args
        .iter()
        .position(|a| a == "--page")
        .and_then(|i| args.get(i + 1))
        .cloned();
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            vrcx_0_native_kit::init(mode, cx);
            // `--page` matches the web capture's window (820x1000 outside, Chrome).
            let (w, h) = if page.is_some() {
                (806., 962.)
            } else {
                (580., 1000.)
            };
            let bounds = Bounds {
                origin: point(px(80.), px(10.)),
                size: size(px(w), px(h)),
            };
            let window = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        titlebar: Some(TitlebarOptions {
                            title: Some("VRCX-0 kit gallery (native)".into()),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    |window, cx| {
                        let gallery = cx.new(|cx| Gallery::new(page, window, cx));
                        gallery
                            .read(cx)
                            .scroll
                            .set_offset(point(px(0.), px(-scroll)));
                        cx.new(|cx| Root::new(gallery, window, cx))
                    },
                )
                .expect("window");
            // `--tab N`: press Tab N times after the first frame, to see the
            // keyboard focus ring in a screenshot.
            if tabs > 0 {
                cx.spawn(async move |cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(600))
                        .await;
                    // Through the untyped handle: the typed one would hold
                    // the root view, which handles Tab itself.
                    let any: gpui::AnyWindowHandle = window.into();
                    let _ = any.update(cx, |_, window, cx| {
                        for _ in 0..tabs {
                            window.dispatch_keystroke(gpui::Keystroke::parse("tab").unwrap(), cx);
                        }
                    });
                })
                .detach();
            }
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
}
