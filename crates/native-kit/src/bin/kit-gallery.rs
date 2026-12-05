//! Native kit gallery: the same specimens as the web app's
//! `/kit-gallery.html`, so the two can be compared side by side.
//!
//!   cargo run -p vrcx-0-native-kit --bin kit-gallery [-- --dark] [--scroll PX]

use gpui::{
    div, point, prelude::*, px, size, App, Bounds, Context, Entity, FontWeight, ScrollHandle,
    SharedString, TitlebarOptions, Window, WindowBounds, WindowOptions,
};
use gpui_component::input::{InputState, TextareaState};
use gpui_component::Root;
use vrcx_0_native_kit::components::*;
use vrcx_0_native_kit::input::{input_state, text_area, text_input, textarea_state};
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
}

impl Gallery {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            switches: [false, true, true, true],
            checks: [false, true, true],
            tab: 0,
            toggle: Some(1),
            search: input_state("Search friends", "", window, cx),
            filled: input_state("", "VRChat", window, cx),
            disabled: input_state("Disabled", "", window, cx),
            note: textarea_state("Write a note", window, cx),
            scroll: ScrollHandle::new(),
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

impl Render for Gallery {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let p = t.palette().clone();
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
                        .child(text_input(&self.search, Some(176.), false, cx))
                        .child(text_input(&self.filled, Some(176.), false, cx))
                        .child(text_input(&self.disabled, Some(176.), true, cx)),
                ),
            )
            .child(section("Textarea", cx).child(text_area(&self.note, cx)))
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
            );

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
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            vrcx_0_native_kit::init(mode, cx);
            let bounds = Bounds {
                origin: point(px(80.), px(10.)),
                size: size(px(580.), px(1000.)),
            };
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("VRCX-0 kit gallery (native)".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    let gallery = cx.new(|cx| Gallery::new(window, cx));
                    gallery
                        .read(cx)
                        .scroll
                        .set_offset(point(px(0.), px(-scroll)));
                    cx.new(|cx| Root::new(gallery, window, cx))
                },
            )
            .expect("window");
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
}
