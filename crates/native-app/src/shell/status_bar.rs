//! `AppStatusBar`: the status bar under the shell, its right-click menu
//! (`StatusBarContextMenuContent`) and the zoom segment (`ZoomSegment`,
//! `useAppZoomShortcuts`).

use std::time::Duration;

use gpui::{
    anchored, deferred, point, Anchor, Animation, AnimationExt, BoxShadow, Div, Keystroke, Stateful,
};
use serde_json::{Map, Value};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{
    format_date_time, format_duration, DateOptions, DatePrefs, MonthStyle, Numeric,
};
use vrcx_0_native_kit::i18n::t_with;
use vrcx_0_native_kit::overlay::{popover_header, ContextMenu, MenuEntry, SubMenu};

use crate::entity::text::date_prefs;
use crate::session::{now_ms, InstanceQueue};
use vrcx_0_native_kit::panels::{ToastKind, ToastOptions};
use vrcx_0_native_kit::theme::radius_lg;

use super::*;

/// `AppStatusBar`'s `DEFAULT_VISIBILITY`.
const DEFAULT_VISIBILITY: [(&str, bool); 10] = [
    ("vrchat", true),
    ("steamvr", true),
    ("proxy", true),
    ("ws", true),
    ("instanceQueue", true),
    ("nowPlaying", true),
    ("uptime", false),
    ("zoom", true),
    ("clocks", true),
    ("servers", true),
];

/// `StatusBarContextMenuContent`'s `VISIBILITY_MENU_ITEMS`.
const VISIBILITY_MENU_ITEMS: [(&str, &str); 8] = [
    ("vrchat", "status_bar.game"),
    ("servers", "status_bar.servers"),
    ("steamvr", "SteamVR"),
    ("instanceQueue", "status_bar.instance_queue"),
    ("ws", "status_bar.realtime_connection"),
    ("uptime", "status_bar.app_uptime_short"),
    ("zoom", "status_bar.zoom"),
    ("nowPlaying", "status_bar.now_playing"),
];

/// `STATUS_BAR_CONFIG_KEYS` and `VRCX_ZoomLevel`.
const VISIBILITY_KEY: &str = "VRCX_statusBarVisibility";
const CLOCK_COUNT_KEY: &str = "VRCX_statusBarClockCount";
const ZOOM_KEY: &str = "VRCX_ZoomLevel";

/// `links.vrchatStatus`.
const LINK_VRCHAT_STATUS: &str = "https://status.vrchat.com/";

/// `shared/constants/themes.ts`.
const DEFAULT_ZOOM_LEVEL: i64 = 100;
const MIN_ZOOM_LEVEL: i64 = 50;
const MAX_ZOOM_LEVEL: i64 = 200;
const ZOOM_STEP: i64 = 5;
/// `useAppZoomShortcuts`'s `ZOOM_TOAST_TIMEOUT_MS`.
const ZOOM_TOAST_TIMEOUT: Duration = Duration::from_millis(1500);

impl Shell {
    pub(super) fn status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let (vis, zoom_level) = {
            let s = self.session.read(cx);
            (
                visibility(&s.status_bar_visibility),
                normalize_zoom(&s.zoom_level),
            )
        };
        let shown = |key: &str| is_visible(&vis, key);
        // Clocks, uptime and the proxy segment are not built yet.
        let zoom = shown("zoom").then(|| self.zoom_segment(zoom_level, cx));
        // Now playing is not built yet.
        let left = [
            shown("servers").then(|| self.servers_segment(cx)),
            shown("ws").then(|| self.realtime_segment(cx)),
            shown("vrchat").then(|| self.vrchat_segment(cx)),
            shown("steamvr").then(|| self.steamvr_segment(cx)),
            shown("instanceQueue")
                .then(|| self.instance_queue_segment(cx))
                .flatten(),
        ];
        let s = self.session.read(cx);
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
        let bar = div()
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
                    .children(left.into_iter().flatten()),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .text_color(muted)
                    .children(zoom)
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
            );
        let session = self.session.clone();
        // `ContextMenuContent className="w-52"`.
        ContextMenu::deferred("status-bar-menu", bar, move |_, cx| {
            menu_entries(&session, cx)
        })
        .width(208.)
        .into_any_element()
    }

    /// `ZoomSegment`: a ghost `sm` button with the zoom level, opening the
    /// zoom popover above it (`side="top" align="end"`).
    fn zoom_segment(&self, zoom: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let open = self.zoom_open;
        let shell = cx.entity().downgrade();
        let hover = p.get("state-hover-surface");
        div()
            .id("sb-zoom")
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h(px(24.))
            .px(px(8.))
            .cursor_pointer()
            .text_color(p.get("muted-foreground"))
            .when(open, |el| el.bg(hover))
            .hover(move |st| st.bg(hover))
            // A press outside the open popover closes it too, so this sets
            // the state the press started from, flipped.
            .on_mouse_down(gpui::MouseButton::Left, {
                let shell = shell.clone();
                move |_, _, cx| {
                    let _ = shell.update(cx, |shell, cx| {
                        shell.zoom_open = !open;
                        cx.notify();
                    });
                }
            })
            .child(t("status_bar.zoom", cx))
            .child(format_zoom(zoom))
            .when(open, |el| {
                el.child(
                    div().absolute().top_0().right_0().child(
                        deferred(
                            anchored()
                                .anchor(Anchor::BottomRight)
                                .offset(point(px(0.), px(-4.)))
                                .snap_to_window_with_margin(px(8.))
                                .child(self.zoom_popover(zoom, cx)),
                        )
                        .with_priority(1),
                    ),
                )
            })
            .into_any_element()
    }

    /// `ZoomSegment`'s `PopoverContent className="w-72"`: the header, then
    /// zoom out, the level with "Reset Zoom", and zoom in.
    fn zoom_popover(&self, zoom: i64, cx: &mut Context<Self>) -> AnyElement {
        let kit = theme(cx);
        let dark = kit.is_dark();
        let p = kit.palette().clone();
        let shell = cx.entity().downgrade();
        let session = self.session.clone();
        let step = |delta: i64| {
            let session = session.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                set_zoom(&session, zoom + delta, cx);
            }
        };
        // `variant="outline"`, as the kit's outline button draws it.
        let (bg, border, hover) = if dark {
            (p.get("input/30"), p.get("input"), p.get("input/50"))
        } else {
            (p.get("background"), p.get("border"), p.get("muted"))
        };
        let reset = div()
            .id("sb-zoom-reset")
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .h(px(40.))
            .px(px(12.))
            .rounded(radius_lg())
            .border_1()
            .border_color(border)
            .bg(bg)
            .cursor_pointer()
            .hover(move |st| st.bg(hover))
            .on_click({
                let session = session.clone();
                move |_, _, cx| {
                    set_zoom(&session, DEFAULT_ZOOM_LEVEL, cx);
                }
            })
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::MEDIUM)
                    .child(format_zoom(zoom)),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(p.get("muted-foreground"))
                    .child(t("app_menu.reset_zoom", cx)),
            );
        let icon_button = |id: &'static str, name: &'static str, disabled: bool| {
            Button::new(id, "")
                .icon(name)
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Icon)
                .geometry(40., 0., 6.)
                .disabled(disabled)
        };
        div()
            .occlude()
            .flex()
            .flex_col()
            .gap(px(10.))
            .w(px(288.))
            .p(px(10.))
            .rounded(radius_lg())
            .bg(p.get("popover"))
            .text_color(p.get("popover-foreground"))
            .text_size(px(text::SM))
            .line_height(px(text::SM_LINE))
            .shadow(popover_shadow(&p))
            .on_mouse_down_out(move |_, _, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.zoom_open = false;
                    cx.notify();
                });
            })
            .child(popover_header(
                t("status_bar.zoom", cx),
                t("status_bar.zoom_tooltip", cx),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        icon_button("sb-zoom-out", "minus", zoom <= MIN_ZOOM_LEVEL)
                            .on_click(step(-ZOOM_STEP)),
                    )
                    .child(reset)
                    .child(
                        icon_button("sb-zoom-in", "plus", zoom >= MAX_ZOOM_LEVEL)
                            .on_click(step(ZOOM_STEP)),
                    ),
            )
            .into_any_element()
    }

    /// The `zoom-in` (Mod+= / Mod++), `zoom-out` (Mod+-) and `zoom-reset`
    /// (Mod+0) shortcuts, and Escape on the open zoom popover. True when
    /// the key was taken.
    pub(super) fn zoom_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let m = &keystroke.modifiers;
        if keystroke.key == "escape" && self.zoom_open {
            self.zoom_open = false;
            cx.notify();
            return true;
        }
        if !(m.control || m.platform) || m.alt {
            return false;
        }
        let level = normalize_zoom(&self.session.read(cx).zoom_level);
        let next = match keystroke.key.as_str() {
            // `ignoredModifiers: ['Shift']`.
            "=" | "+" => level + ZOOM_STEP,
            "-" if !m.shift => level - ZOOM_STEP,
            "0" if !m.shift => DEFAULT_ZOOM_LEVEL,
            _ => return false,
        };
        let zoom = set_zoom(&self.session, next, cx);
        self.show_zoom_toast(zoom, cx);
        true
    }

    /// `showZoomLevel`: one "Zoom: N%" toast (`id: ZOOM_TOAST_ID` replaces
    /// the last one), with "Reset Zoom" when not at 100%.
    fn show_zoom_toast(&mut self, zoom: i64, cx: &mut Context<Self>) {
        let title = t_with(
            "app_menu.messages.zoom_level",
            &[("value", format_zoom(zoom).to_string())],
            cx,
        );
        let mut options =
            ToastOptions::new(ToastKind::Plain, title).timeout(Some(ZOOM_TOAST_TIMEOUT));
        if zoom != DEFAULT_ZOOM_LEVEL {
            let session = self.session.clone();
            options = options.action(t("app_menu.reset_zoom", cx), move |_, cx| {
                set_zoom(&session, DEFAULT_ZOOM_LEVEL, cx);
            });
        }
        let previous = self.zoom_toast.take();
        let id = self.toaster.update(cx, |toaster, cx| {
            if let Some(previous) = previous {
                toaster.dismiss(previous, cx);
            }
            toaster.show(options, cx)
        });
        self.zoom_toast = Some(id);
    }
}

/// `StatusBarContextMenuContent`: "Modify proxy address", a checkbox per
/// segment (they keep the menu open), and the clock count.
fn menu_entries(session: &Entity<Session>, cx: &App) -> Vec<MenuEntry> {
    let s = session.read(cx);
    let vis = visibility(&s.status_bar_visibility);
    let count = clock_count(&s.status_bar_clock_count);
    // The proxy editor (`ProxySegment`) is not built yet.
    let mut entries: Vec<MenuEntry> = vec![
        Item::new(t("status_bar.modify_proxy_address", cx)).into(),
        MenuEntry::Separator,
    ];
    for (key, label) in VISIBILITY_MENU_ITEMS {
        let label = if key == "steamvr" {
            label.into()
        } else {
            t(label, cx)
        };
        let session = session.clone();
        entries.push(
            Item::new(label)
                .checked(is_visible(&vis, key))
                .keep_open()
                .on_select(move |_, cx| toggle_visibility(&session, key, cx))
                .into(),
        );
    }
    entries.push(MenuEntry::Separator);
    // `ContextMenuRadioGroup`: drawn as checked items.
    let clocks: Vec<MenuEntry> = (0..=3u8)
        .map(|n| {
            let label: SharedString = if n == 0 {
                t("status_bar.clocks_none", cx)
            } else {
                let unit = if n == 1 {
                    "status_bar.clock"
                } else {
                    "status_bar.clocks_label"
                };
                format!("{n} {}", t(unit, cx)).into()
            };
            let session = session.clone();
            Item::new(label)
                .checked(n == count)
                .keep_open()
                .on_select(move |_, cx| set_clock_count(&session, n, cx))
                .into()
        })
        .collect();
    // `ContextMenuSubContent className="w-36"`.
    entries.push(
        SubMenu::new(t("status_bar.clocks", cx), clocks)
            .width(144.)
            .into(),
    );
    entries
}

/// `{ ...DEFAULT_VISIBILITY, ...JSON.parse(saved) }`: saved keys win, keys
/// the app does not know are kept.
fn visibility(raw: &str) -> Map<String, Value> {
    let mut map: Map<String, Value> = DEFAULT_VISIBILITY
        .iter()
        .map(|(key, on)| (key.to_string(), Value::Bool(*on)))
        .collect();
    if let Ok(Value::Object(saved)) = serde_json::from_str::<Value>(raw) {
        map.extend(saved);
    }
    map
}

/// `Boolean(visibility[key])`.
fn is_visible(map: &Map<String, Value>, key: &str) -> bool {
    match map.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0. && !n.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
        Some(Value::Null) | None => false,
    }
}

/// `persistVisibility`.
fn persist_visibility(session: &Entity<Session>, map: Map<String, Value>, cx: &mut App) {
    let json = Value::Object(map).to_string();
    session.update(cx, |s, cx| {
        s.status_bar_visibility = json.clone();
        s.set_config(vec![(VISIBILITY_KEY, json)], cx);
        cx.notify();
    });
}

/// `toggleVisibility`: flips one segment.
fn toggle_visibility(session: &Entity<Session>, key: &str, cx: &mut App) {
    let mut map = visibility(&session.read(cx).status_bar_visibility);
    let checked = !is_visible(&map, key);
    map.insert(key.to_string(), Value::Bool(checked));
    persist_visibility(session, map, cx);
}

/// The saved clock count, 0..=3 (1 until one is saved).
fn clock_count(raw: &str) -> u8 {
    let raw = raw.trim();
    if raw.is_empty() {
        return 1;
    }
    match raw.parse::<f64>() {
        Ok(n) if (0. ..=3.).contains(&n) => n as u8,
        _ => 1,
    }
}

/// `setClockCountValue`: choosing clocks also shows the clocks segment.
fn set_clock_count(session: &Entity<Session>, count: u8, cx: &mut App) {
    let count = count.min(3);
    let map = visibility(&session.read(cx).status_bar_visibility);
    if count > 0 && !is_visible(&map, "clocks") {
        let mut map = map;
        map.insert("clocks".into(), Value::Bool(true));
        persist_visibility(session, map, cx);
    }
    session.update(cx, |s, cx| {
        s.status_bar_clock_count = count.to_string();
        s.set_config(vec![(CLOCK_COUNT_KEY, count.to_string())], cx);
        cx.notify();
    });
}

/// `normalizeZoomLevel`: a whole number in 50..=200, 100 when unset or not
/// a number.
fn normalize_zoom(raw: &str) -> i64 {
    if raw.is_empty() {
        return DEFAULT_ZOOM_LEVEL;
    }
    let raw = raw.trim();
    let value = if raw.is_empty() {
        Some(0.)
    } else {
        raw.parse::<f64>().ok().filter(|v| v.is_finite())
    };
    match value {
        Some(v) => (v.trunc() as i64).clamp(MIN_ZOOM_LEVEL, MAX_ZOOM_LEVEL),
        None => DEFAULT_ZOOM_LEVEL,
    }
}

/// `formatZoomPercentage`.
fn format_zoom(zoom: i64) -> SharedString {
    format!("{zoom}%").into()
}

/// `setZoomLevelPreference`: stores `VRCX_ZoomLevel` as a string. Returns
/// the level set.
///
/// The WebView applies it with `webview.setZoom`; GPUI has no equivalent
/// (its scale factor is the display's, and the kit sizes everything in px,
/// so `rem_size` would not scale it), so the level is stored and shown but
/// the UI is not scaled yet.
fn set_zoom(session: &Entity<Session>, level: i64, cx: &mut App) -> i64 {
    let level = level.clamp(MIN_ZOOM_LEVEL, MAX_ZOOM_LEVEL);
    session.update(cx, |s, cx| {
        if normalize_zoom(&s.zoom_level) != level || s.zoom_level.is_empty() {
            s.zoom_level = level.to_string();
            cx.notify();
        }
        s.set_config(vec![(ZOOM_KEY, level.to_string())], cx);
    });
    level
}

/// The popover's `ring-1 ring-foreground/10` and `shadow-md`.
fn popover_shadow(p: &Palette) -> Vec<BoxShadow> {
    let black = |a: f32| gpui::hsla(0., 0., 0., a);
    vec![
        BoxShadow {
            color: black(0.1),
            offset: point(px(0.), px(4.)),
            blur_radius: px(3.),
            spread_radius: px(-1.),
            inset: false,
        },
        BoxShadow {
            color: black(0.1),
            offset: point(px(0.), px(2.)),
            blur_radius: px(2.),
            spread_radius: px(-2.),
            inset: false,
        },
        BoxShadow {
            color: p.alpha("foreground", 10.),
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(1.),
            inset: false,
        },
    ]
}

/// `ALERT_BLINK`: `dimBlink(dot, { opacity: .15, halfCycles: 6,
/// halfCycleMs: 600 })`, alternating, `ease-in-out`, once per alert state.
const BLINK_OPACITY: f32 = 0.15;
const BLINK_HALF_CYCLES: u32 = 6;
const BLINK_HALF_CYCLE_MS: u64 = 600;

/// `StatusDot`'s colour: online green when active, `status-active` for
/// `warn`, else `muted-foreground/40`. `override_color` is the
/// `dotClassName` (`bg-[var(--status-busy)]`).
fn dot_color(active: bool, warn: bool, p: &Palette) -> Hsla {
    if warn {
        p.get("status-active")
    } else if active {
        p.get("status-online")
    } else {
        p.alpha("muted-foreground", 40.)
    }
}

/// `StatusDot`: `size-2 rounded-full`. `blink` is the alert state the dim
/// blink restarts on (`useEffect([alertState])`); `pulse` is
/// `motion-safe:animate-pulse` (the Servers dot while refreshing).
fn status_dot(
    id: &'static str,
    color: Hsla,
    blink: Option<&'static str>,
    pulse: bool,
) -> AnyElement {
    let dot = div().flex_none().size(px(8.)).rounded_full().bg(color);
    let dot = match blink {
        Some(state) => dot
            .with_animation(
                SharedString::from(format!("{id}-blink-{state}")),
                Animation::new(Duration::from_millis(
                    BLINK_HALF_CYCLE_MS * u64::from(BLINK_HALF_CYCLES),
                )),
                |el, delta| {
                    let half = (delta * BLINK_HALF_CYCLES as f32).min(BLINK_HALF_CYCLES as f32);
                    let index = (half.floor() as u32).min(BLINK_HALF_CYCLES - 1);
                    let eased = gpui::ease_in_out(half - index as f32);
                    let dim = 1. - BLINK_OPACITY;
                    el.opacity(if index.is_multiple_of(2) {
                        1. - eased * dim
                    } else {
                        BLINK_OPACITY + eased * dim
                    })
                },
            )
            .into_any_element(),
        None => dot.into_any_element(),
    };
    if !pulse {
        return dot;
    }
    div()
        .flex_none()
        .child(dot)
        .with_animation(
            SharedString::from(format!("{id}-pulse")),
            Animation::new(Duration::from_secs(2)).repeat(),
            |el, delta| el.opacity((delta * std::f32::consts::TAU).cos() * 0.25 + 0.75),
        )
        .into_any_element()
}

/// `StatusSegment`: `h-6 px-2 gap-1.5`, the dot, the `content-tertiary`
/// label (55% when dimmed) and the `content-secondary` value. A ghost
/// button (hover, pointer) only when it has an `onClick`.
fn segment(
    id: &'static str,
    label: SharedString,
    label_color: Hsla,
    value: Option<SharedString>,
    dot: AnyElement,
    clickable: bool,
    p: &Palette,
) -> Stateful<Div> {
    let hover = p.get("muted");
    let secondary = p.get("content-secondary");
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(24.))
        .px(px(8.))
        .when(clickable, |el| {
            el.cursor_pointer().hover(move |s| s.bg(hover))
        })
        .child(dot)
        .child(div().flex_none().text_color(label_color).child(label))
        .when_some(value, |el, value| {
            el.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(secondary)
                    .child(value),
            )
        })
}

/// `StatusSegment`'s `Tooltip`/`TooltipContent className="max-w-xs"`.
fn with_tooltip(
    id: &'static str,
    segment: impl IntoElement,
    content: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
) -> AnyElement {
    Tooltip::new(SharedString::from(format!("{id}-tip")), segment, "")
        .content(content)
        .into_any_element()
}

/// The tooltip's `flex flex-col gap-1 text-xs`.
fn tip_column() -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .text_size(px(text::XS))
        .line_height(px(text::XS_LINE))
}

/// `flex justify-between gap-4` with a muted label.
fn tip_row(label: SharedString, value: impl Into<SharedString>, muted: Hsla) -> Div {
    div()
        .flex()
        .justify_between()
        .gap(px(16.))
        .child(div().text_color(muted).child(label))
        .child(div().child(value.into()))
}

/// A `text-muted-foreground` line.
fn tip_muted(text: impl Into<SharedString>, muted: Hsla) -> Div {
    div().text_color(muted).child(text.into())
}

/// `formatStatusDate`: `MM/DD HH:mm`, `-` when unset.
fn status_date(ms: f64, prefs: &DatePrefs) -> String {
    let options = DateOptions::new()
        .month(MonthStyle::TwoDigit)
        .day(Numeric::TwoDigit)
        .hour(Numeric::TwoDigit)
        .minute(Numeric::TwoDigit);
    format_date_time(ms, &options, prefs, None, "-")
}

/// `DurationValue`: the time since `start_ms`, `-` unless active and set.
fn duration_value(active: bool, start_ms: f64, now: f64) -> String {
    if active && start_ms.is_finite() && start_ms > 0. {
        format_duration(now - start_ms)
    } else {
        "-".into()
    }
}

/// `realtimeRecoveryLabel`.
enum Recovery {
    RetryIn(i64),
    RetrySoon,
    Reconnecting,
    Connecting,
}

/// `RETRY_SOON_SECONDS`.
const RETRY_SOON_SECONDS: i64 = 5;

fn realtime_recovery(
    retry_waiting: bool,
    retry_at_ms: f64,
    now: f64,
    reconnecting: bool,
) -> Recovery {
    if retry_waiting && retry_at_ms > 0. {
        let seconds = ((retry_at_ms - now) / 1000.).ceil() as i64;
        return if seconds > RETRY_SOON_SECONDS {
            Recovery::RetryIn(seconds)
        } else {
            Recovery::RetrySoon
        };
    }
    if reconnecting {
        Recovery::Reconnecting
    } else {
        Recovery::Connecting
    }
}

fn recovery_text(recovery: &Recovery, cx: &App) -> SharedString {
    match recovery {
        Recovery::RetryIn(seconds) => t_with(
            "status_bar.realtime_retry_in",
            &[("seconds", seconds.to_string())],
            cx,
        ),
        Recovery::RetrySoon => t("status_bar.realtime_retry_soon", cx),
        Recovery::Reconnecting => t("status_bar.realtime_reconnecting", cx),
        Recovery::Connecting => t("status_bar.realtime_connecting", cx),
    }
}

/// `RealtimeConnectionSegment`'s `showRecovery && retryWaiting` with a
/// retry time: the countdown that needs the 1s tick.
pub(super) fn countdown_active(session: &Entity<Session>, cx: &App) -> bool {
    let s = session.read(cx);
    s.status.interrupted && !s.ws_connected && s.status.retry_waiting && s.status.retry_at_ms > 0.
}

/// `formatInstanceQueueValue`.
fn instance_queue_value(queue: &InstanceQueue, cx: &App) -> SharedString {
    if queue.position > 0 && queue.queue_size > 0 {
        format!("{}/{}", queue.position, queue.queue_size).into()
    } else if queue.position > 0 {
        t_with(
            "status_bar.instance_queue_position",
            &[("position", queue.position.to_string())],
            cx,
        )
    } else {
        t("status_bar.instance_queue_waiting", cx)
    }
}

impl Shell {
    /// `ServersSegment`: the VRChat status dot (alert blink, pulse while
    /// refreshing); clicking refreshes the status and opens the status page.
    fn servers_segment(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let (indicator, refreshing) = {
            let s = self.session.read(cx);
            (s.vrc_indicator.clone(), s.status.vrc_refreshing)
        };
        let issue = !indicator.is_empty() && indicator != "none";
        let major = matches!(indicator.as_str(), "major" | "critical");
        let color = match (issue, major) {
            (true, true) => p.get("status-busy"),
            (true, false) => p.get("status-askme"),
            _ => dot_color(true, false, &p),
        };
        let blink = issue.then_some(if major { "danger" } else { "warn" });
        let session = self.session.clone();
        let seg = segment(
            "sb-servers",
            t("status_bar.servers", cx),
            p.get("content-tertiary"),
            None,
            status_dot("sb-servers", color, blink, refreshing),
            true,
            &p,
        )
        .on_click({
            let session = session.clone();
            move |_, _, cx| open_status_page(&session, cx)
        });
        with_tooltip("sb-servers", seg, move |_, cx| {
            let muted = theme(cx).palette().get("muted-foreground");
            let prefs = date_prefs(session.read(cx));
            let st = session.read(cx).status.clone();
            let headline = [st.vrc_summary.clone(), st.vrc_status.clone()]
                .into_iter()
                .find(|s| !s.is_empty())
                .map(SharedString::from)
                .unwrap_or_else(|| t("status_bar.servers_ok", cx));
            tip_column()
                .child(div().child(headline))
                .when(st.vrc_refreshing, |el| {
                    el.child(tip_muted(t("common.loading", cx), muted))
                })
                .when(!st.vrc_error.is_empty(), |el| {
                    el.child(tip_muted(st.vrc_error.clone(), muted))
                })
                .when(st.vrc_last_fetched_ms > 0., |el| {
                    el.child(tip_muted(
                        status_date(st.vrc_last_fetched_ms, &prefs),
                        muted,
                    ))
                })
                .into_any_element()
        })
    }

    /// `RealtimeConnectionSegment`: the WebSocket dot with the recovery
    /// countdown; clicking while a retry is waiting retries now.
    fn realtime_segment(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let session = self.session.clone();
        let (connected, show_recovery, retry_waiting, retry_at, reconnecting) = {
            let s = session.read(cx);
            (
                s.ws_connected,
                s.status.interrupted && !s.ws_connected,
                s.status.retry_waiting,
                s.status.retry_at_ms,
                s.status.outage_started_ms > 0.,
            )
        };
        let can_retry = show_recovery && retry_waiting;
        let recovery = show_recovery
            .then(|| realtime_recovery(retry_waiting, retry_at, now_ms(), reconnecting));
        let value = recovery
            .as_ref()
            .map(|r| SharedString::from(format!("\u{b7} {}", recovery_text(r, cx))));
        let mut seg = segment(
            "sb-ws",
            t("status_bar.realtime_connection", cx),
            p.get("content-tertiary"),
            value,
            status_dot("sb-ws", dot_color(connected, false, &p), None, false),
            can_retry,
            &p,
        );
        if can_retry {
            let session = session.clone();
            seg = seg.on_click(move |_, _, cx| {
                let backend = session.read(cx).backend.clone();
                if let Some(backend) = backend {
                    cx.spawn(async move |_| {
                        let _ = backend.call(|h| h.retry_realtime_now()).await;
                    })
                    .detach();
                }
            });
        }
        with_tooltip("sb-ws", seg, move |_, cx| {
            let muted = theme(cx).palette().get("muted-foreground");
            let prefs = date_prefs(session.read(cx));
            let (connected, st) = {
                let s = session.read(cx);
                (s.ws_connected, s.status.clone())
            };
            let show_recovery = st.interrupted && !connected;
            let can_retry = show_recovery && st.retry_waiting;
            let recovery = show_recovery.then(|| {
                recovery_text(
                    &realtime_recovery(
                        st.retry_waiting,
                        st.retry_at_ms,
                        now_ms(),
                        st.outage_started_ms > 0.,
                    ),
                    cx,
                )
            });
            let state = if connected {
                t("status_bar.ws_connected", cx)
            } else {
                t("status_bar.ws_disconnected", cx)
            };
            tip_column()
                .child(div().child(format!("WebSocket {state}")))
                .children(recovery.map(|text| div().child(text)))
                .when(show_recovery && st.outage_started_ms > 0., |el| {
                    el.child(tip_muted(
                        t_with(
                            "status_bar.realtime_disconnected_since",
                            &[("time", status_date(st.outage_started_ms, &prefs))],
                            cx,
                        ),
                        muted,
                    ))
                })
                .when(st.last_connected_ms > 0., |el| {
                    el.child(tip_muted(
                        t_with(
                            "status_bar.realtime_last_connected",
                            &[("time", status_date(st.last_connected_ms, &prefs))],
                            cx,
                        ),
                        muted,
                    ))
                })
                .when(show_recovery && !st.last_error.is_empty(), |el| {
                    el.child(tip_muted(
                        t_with(
                            "status_bar.realtime_reason",
                            &[("reason", st.last_error.clone())],
                            cx,
                        ),
                        muted,
                    ))
                })
                .when(can_retry, |el| {
                    el.child(tip_muted(t("status_bar.realtime_retry_now", cx), muted))
                })
                .into_any_element()
        })
    }

    /// `VrchatSegment`: dimmed while the game is not running, a tooltip with
    /// the live session and instance timers and the world name (or the last
    /// game event once it stopped).
    fn vrchat_segment(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let running = self.session.read(cx).game_running;
        let label_color = if running {
            p.get("content-tertiary")
        } else {
            p.alpha("content-tertiary", 55.)
        };
        let shell = cx.entity().downgrade();
        let session = self.session.clone();
        let seg = segment(
            "sb-vrchat",
            "VRChat".into(),
            label_color,
            None,
            status_dot("sb-vrchat", dot_color(running, false, &p), None, false),
            false,
            &p,
        )
        // The tooltip's timers redraw once a second only while it can show.
        .on_hover(move |hovered, _, cx| {
            let hovered = *hovered;
            let _ = shell.update(cx, |shell, cx| {
                if shell.status_hover != hovered {
                    shell.status_hover = hovered;
                    cx.notify();
                }
            });
        });
        with_tooltip("sb-vrchat", seg, move |_, cx| {
            let muted = theme(cx).palette().get("muted-foreground");
            let prefs = date_prefs(session.read(cx));
            let (running, st) = {
                let s = session.read(cx);
                (s.game_running, s.status.clone())
            };
            let now = now_ms();
            let column = tip_column();
            if !running {
                return column
                    .child(tip_row(
                        t("app_menu.label.last_game_event", cx),
                        status_date(st.last_game_log_ms, &prefs),
                        muted,
                    ))
                    .child(tip_row(
                        t("app_menu.label.last_event_type", cx),
                        if st.last_game_log_type.is_empty() {
                            "-".to_string()
                        } else {
                            st.last_game_log_type.clone()
                        },
                        muted,
                    ))
                    .into_any_element();
            }
            let world = [st.world_name.clone(), st.world_id.clone()]
                .into_iter()
                .find(|s| !s.is_empty());
            column
                .child(tip_row(
                    t("app_menu.label.started_at", cx),
                    status_date(st.game_started_ms, &prefs),
                    muted,
                ))
                .child(tip_row(
                    t("app_menu.label.session_duration", cx),
                    duration_value(true, st.game_started_ms, now),
                    muted,
                ))
                .child(tip_row(
                    t("app_menu.label.instance_duration", cx),
                    duration_value(true, st.location_started_ms, now),
                    muted,
                ))
                .children(world.map(|world| tip_muted(world, muted).max_w(px(256.)).truncate()))
                .into_any_element()
        })
    }

    /// `SteamVrSegment`: dimmed while SteamVR is not running, no tooltip.
    fn steamvr_segment(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let running = self.session.read(cx).steamvr_running;
        let label_color = if running {
            p.get("content-tertiary")
        } else {
            p.alpha("content-tertiary", 55.)
        };
        segment(
            "sb-steamvr",
            "SteamVR".into(),
            label_color,
            None,
            status_dot("sb-steamvr", dot_color(running, false, &p), None, false),
            false,
            &p,
        )
        .into_any_element()
    }

    /// `InstanceQueueSegment`: a warn dot with `position/size` while a queue
    /// is active.
    fn instance_queue_segment(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = theme(cx).palette().clone();
        let queue = self.session.read(cx).status.queue.clone();
        if !queue.active || queue.instance_location.is_empty() {
            return None;
        }
        let session = self.session.clone();
        let seg = segment(
            "sb-queue",
            t("status_bar.instance_queue", cx),
            p.get("content-tertiary"),
            Some(instance_queue_value(&queue, cx)),
            status_dot("sb-queue", dot_color(true, true, &p), Some("warn"), false),
            false,
            &p,
        );
        Some(with_tooltip("sb-queue", seg, move |_, cx| {
            let muted = theme(cx).palette().get("muted-foreground");
            let prefs = date_prefs(session.read(cx));
            let queue = session.read(cx).status.queue.clone();
            tip_column()
                .when(!queue.label.is_empty(), |el| {
                    el.child(
                        tip_muted(queue.label.clone(), muted)
                            .max_w(px(256.))
                            .truncate(),
                    )
                })
                .child(tip_row(
                    t("status_bar.instance_queue_position_label", cx),
                    instance_queue_value(&queue, cx),
                    muted,
                ))
                .child(tip_row(
                    t("app_menu.label.last_game_event", cx),
                    status_date(queue.updated_ms, &prefs),
                    muted,
                ))
                .into_any_element()
        }))
    }
}

/// `openStatusPage`: refreshes the VRChat status in the background and
/// opens the status page.
fn open_status_page(session: &Entity<Session>, cx: &mut App) {
    if let Some(backend) = session.read(cx).backend.clone() {
        let session = session.downgrade();
        cx.spawn(async move |cx| {
            let snapshot = backend
                .call_async(|h| async move { h.refresh_vrc_status().await })
                .await;
            if let Some(Ok(snapshot)) = snapshot {
                if let Ok(value) = serde_json::to_value(&snapshot) {
                    let _ = session.update(cx, |s, cx| {
                        s.apply_vrc_status(&value);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }
    cx.open_url(LINK_VRCHAT_STATUS);
}
