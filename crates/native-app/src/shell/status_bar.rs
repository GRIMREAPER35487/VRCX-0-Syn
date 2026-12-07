//! `AppStatusBar`: the status bar under the shell, its right-click menu
//! (`StatusBarContextMenuContent`) and the zoom segment (`ZoomSegment`,
//! `useAppZoomShortcuts`).

use std::time::Duration;

use gpui::{
    anchored, deferred, point, Anchor, Animation, AnimationExt, BoxShadow, Div, Keystroke,
    Stateful, WeakEntity,
};
use serde_json::{Map, Value};
use vrcx_0_native_kit::components::{kbd, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{
    format_date_time, format_duration, DateOptions, DatePrefs, MonthStyle, Numeric,
};
use vrcx_0_native_kit::i18n::t_with;
use vrcx_0_native_kit::overlay::{
    popover_header, Align, ContextMenu, HoverCard, MenuEntry, SubMenu,
};
use vrcx_0_native_kit::panels::Toaster;
use vrcx_0_runtime_host_desktop::notification::NotificationDoNotDisturbMode;
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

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
        let toggles = self.status_toggles(cx);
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
                    .children(toggles),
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
        if keystroke.key == "escape" && self.isolation_open {
            self.isolation_open = false;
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

// ------------------------------------------------------- Icon toggles

/// `updating` per toggle.
const BUSY_WIDGET: u8 = 1;
const BUSY_CHATBOX: u8 = 2;
const BUSY_DND: u8 = 4;
const BUSY_ISOLATION: u8 = 8;

/// `GameIsolationToggle`'s `EFFECT_KEYS`.
const ISOLATION_EFFECTS: [&str; 4] = [
    "game_isolation.effect_game_log",
    "game_isolation.effect_presence",
    "game_isolation.effect_vr",
    "game_isolation.effect_automation",
];

/// What an update request needs once it finishes.
#[derive(Clone)]
struct UpdateCtx {
    shell: WeakEntity<Shell>,
    session: Entity<Session>,
    toaster: Entity<Toaster>,
}

/// The shared `update(request)` of the toggles: marks the toggle busy, runs
/// `call` on the runtime, stores the returned snapshot under `key` in the
/// session's ancillary state, and toasts the error (or `success`).
#[allow(clippy::too_many_arguments)]
fn run_update<T, E>(
    ctx: &UpdateCtx,
    bit: u8,
    key: &'static str,
    failed: SharedString,
    success: Option<SharedString>,
    close_isolation: bool,
    call: impl FnOnce(&DesktopRuntimeHostState) -> Result<T, E> + Send + 'static,
    cx: &mut App,
) where
    T: serde::Serialize + Send + 'static,
    E: std::fmt::Display + Send + 'static,
{
    let Some(backend) = ctx.session.read(cx).backend.clone() else {
        return;
    };
    let started = ctx
        .shell
        .update(cx, |shell, cx| {
            if shell.toggles_busy & bit != 0 {
                return false;
            }
            shell.toggles_busy |= bit;
            cx.notify();
            true
        })
        .unwrap_or(false);
    if !started {
        return;
    }
    let ctx = ctx.clone();
    cx.spawn(async move |cx| {
        let outcome: Result<Option<Value>, Option<String>> = match backend.call(call).await {
            Some(Ok(value)) => Ok(serde_json::to_value(&value).ok()),
            Some(Err(error)) => Err(Some(error.to_string())),
            None => Err(None),
        };
        let ok = outcome.is_ok();
        let _ = ctx.shell.update(cx, |shell, cx| {
            shell.toggles_busy &= !bit;
            if ok && close_isolation {
                shell.isolation_open = false;
            }
            cx.notify();
        });
        match outcome {
            Ok(value) => {
                if let Some(value) = value {
                    ctx.session.update(cx, |s, cx| {
                        s.set_ancillary(key, &value);
                        cx.notify();
                    });
                }
                if let Some(title) = success {
                    ctx.toaster.update(cx, |toaster, cx| {
                        toaster.show(ToastOptions::new(ToastKind::Success, title), cx);
                    });
                }
            }
            Err(message) => {
                let title = message
                    .filter(|m| !m.is_empty())
                    .map_or(failed, SharedString::from);
                ctx.toaster.update(cx, |toaster, cx| {
                    toaster.show(ToastOptions::new(ToastKind::Error, title), cx);
                });
            }
        }
    })
    .detach();
}

/// The content of one `StatusBarHoverCard`.
struct Card {
    icon: &'static str,
    title: SharedString,
    state: Option<SharedString>,
    description: Option<SharedString>,
    click: Option<SharedString>,
    right_click: Option<SharedString>,
    /// `children`: the Chatbox preview.
    preview: Option<SharedString>,
}

impl Card {
    fn new(icon: &'static str, title: SharedString) -> Self {
        Self {
            icon,
            title,
            state: None,
            description: None,
            click: None,
            right_click: None,
            preview: None,
        }
    }
}

/// `StatusBarHoverCard`: `delay={400} closeDelay={100}`, `side="top"
/// align="end"`, `w-72`. `labels` are the `Click` / `Right-click` keys.
fn status_card(
    id: &'static str,
    trigger: impl IntoElement,
    card: Card,
    labels: (SharedString, SharedString),
) -> HoverCard {
    HoverCard::new(id, trigger)
        .side(Side::Top)
        .align(Align::End)
        .width(288.)
        .delays(Duration::from_millis(400), Duration::from_millis(100))
        .content(move |_, cx| {
            let p = theme(cx).palette().clone();
            let muted = p.get("muted-foreground");
            let hint = |key: SharedString, text: SharedString| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(kbd(key, cx))
                    .child(div().text_color(muted).child(text))
            };
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(icon(card.icon, 16., muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(text::SM))
                                .line_height(px(text::SM_LINE))
                                .font_weight(FontWeight::MEDIUM)
                                .child(card.title.clone()),
                        )
                        .children(
                            card.state
                                .clone()
                                .map(|state| div().flex_none().text_color(muted).child(state)),
                        ),
                )
                .children(
                    card.description
                        .clone()
                        .map(|text| div().text_color(muted).child(text)),
                )
                .children(card.preview.clone().map(|preview| {
                    div()
                        .rounded(radius_md())
                        .bg(p.alpha("muted", 50.))
                        .px(px(8.))
                        .py(px(6.))
                        .child(preview)
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .pt(px(8.))
                        .border_t_1()
                        .border_color(p.get("border"))
                        .children(card.click.clone().map(|text| hint(labels.0.clone(), text)))
                        .children(
                            card.right_click
                                .clone()
                                .map(|text| hint(labels.1.clone(), text)),
                        ),
                )
        })
}

/// The icon button of a toggle: `size-6 rounded-none`, `state-selected-*`
/// when `active`, half opacity while `busy`.
fn toggle_button(
    id: &'static str,
    name: &str,
    active: bool,
    busy: bool,
    p: &Palette,
) -> Stateful<Div> {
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
        .when(busy, |el| el.opacity(0.5))
        .hover(move |st| st.bg(hover))
        .child(icon(name, 16., fg))
}

/// `ancillary` as a bool.
fn flag(anc: &Value, pointer: &str) -> bool {
    anc.pointer(pointer)
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// `chatboxStatusLabelKey`.
fn chatbox_status_key(status: &Value) -> &'static str {
    match status.get("pauseReason").and_then(Value::as_str) {
        Some("disabled") => return "view.tools.chatbox.status.off",
        Some("isolated") => return "view.tools.chatbox.status.isolated",
        Some("gameNotRunning") => return "view.tools.chatbox.status.game_not_running",
        _ => {}
    }
    match status.get("activity").and_then(Value::as_str) {
        Some("status") => "view.tools.chatbox.status.showing",
        Some("manual") => "view.tools.chatbox.status.manual",
        Some("afk") => "view.tools.chatbox.status.afk",
        _ => "view.tools.chatbox.status.off",
    }
}

/// A page's lines as the menu shows them: whitespace collapsed, `" / "`
/// between lines (the web truncates by width; this cuts at 24 chars).
fn page_summary(page: &Value) -> String {
    let joined = page
        .get("lines")
        .and_then(Value::as_array)
        .map(|lines| {
            lines
                .iter()
                .filter_map(|line| line.get("template").and_then(Value::as_str))
                .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join(" / ")
        })
        .unwrap_or_default();
    const MAX: usize = 24;
    if joined.chars().count() > MAX {
        let cut: String = joined.chars().take(MAX).collect();
        format!("{cut}\u{2026}")
    } else {
        joined
    }
}

impl Shell {
    fn update_ctx(&self, cx: &mut Context<Self>) -> UpdateCtx {
        UpdateCtx {
            shell: cx.entity().downgrade(),
            session: self.session.clone(),
            toaster: self.toaster.clone(),
        }
    }

    fn card_labels(cx: &App) -> (SharedString, SharedString) {
        (
            t("status_bar.card.click", cx),
            t("status_bar.card.right_click", cx),
        )
    }

    /// The icon buttons at the right end: `DesktopWidgetToggle`,
    /// `OfflineRecordIndicator`, `ChatboxToggle`, `DoNotDisturbMenu`,
    /// `GameIsolationToggle` and `BackgroundModeButton`.
    fn status_toggles(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (anc, signed_in) = {
            let s = self.session.read(cx);
            (s.ancillary.clone(), !s.user_id.is_empty())
        };
        let available = anc
            .get("gameProcessSnapshot")
            .is_some_and(|g| g.is_object());
        let mut out = Vec::new();
        if flag(&anc, "/desktopWidgetState/supported") {
            out.push(self.desktop_widget_toggle(&anc, cx));
        }
        if signed_in {
            out.push(self.offline_record_indicator(cx));
        }
        if available && anc.get("chatboxConfig").is_some_and(|c| c.is_object()) {
            out.push(self.chatbox_toggle(&anc, cx));
        }
        out.push(self.do_not_disturb_menu(&anc, cx));
        if available {
            out.push(self.game_isolation_toggle(&anc, cx));
        }
        out.push(self.background_mode_button(cx));
        out
    }

    /// `DesktopWidgetToggle`.
    fn desktop_widget_toggle(&self, anc: &Value, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let enabled = flag(anc, "/desktopWidgetState/enabled");
        let pinned = flag(anc, "/desktopWidgetState/pinned");
        let click_through = flag(anc, "/desktopWidgetState/clickThrough");
        let busy = self.toggles_busy & BUSY_WIDGET != 0;
        let ctx = self.update_ctx(cx);
        let failed = t("status_bar.desktop_widget_failed", cx);
        let set_enabled = {
            let (ctx, failed) = (ctx.clone(), failed.clone());
            move |next: bool, cx: &mut App| {
                run_update(
                    &ctx,
                    BUSY_WIDGET,
                    "desktopWidgetState",
                    failed.clone(),
                    None,
                    false,
                    move |h| h.desktop_widget().set_enabled(next),
                    cx,
                )
            }
        };
        let state = match (enabled, click_through) {
            (false, _) => t("status_bar.card.off", cx),
            (true, true) => t("status_bar.card.on_click_through", cx),
            (true, false) => t("status_bar.card.on", cx),
        };
        let mut card = Card::new("picture-in-picture-2", t("desktop_widget.title", cx));
        card.state = Some(state);
        card.description = Some(t(
            "view.settings.notifications.notifications.desktop_widget.description",
            cx,
        ));
        card.click = Some(if enabled {
            t("status_bar.card.turn_off", cx)
        } else {
            t("status_bar.card.turn_on", cx)
        });
        card.right_click = Some(t("status_bar.card.desktop_widget_right_click", cx));
        let button = toggle_button("sb-widget", "picture-in-picture-2", enabled, busy, &p)
            .on_click({
                let set_enabled = set_enabled.clone();
                move |_, _, cx| set_enabled(!enabled, cx)
            });
        let trigger = status_card("sb-widget-card", button, card, Self::card_labels(cx));
        let entries: Vec<MenuEntry> = if enabled {
            let session = self.session.clone();
            let (pin_ctx, pin_failed) = (ctx.clone(), failed.clone());
            let (through_ctx, through_failed) = (ctx.clone(), failed.clone());
            vec![
                Item::new(t("desktop_widget.tray.show", cx))
                    .on_select(move |_, cx| {
                        if let Some(backend) = session.read(cx).backend.clone() {
                            cx.spawn(async move |_| {
                                let _ = backend.call(|h| h.desktop_widget().bring_to_front()).await;
                            })
                            .detach();
                        }
                    })
                    .into(),
                Item::new(t("desktop_widget.menu.pin", cx))
                    .checked(pinned)
                    .disabled(busy)
                    .on_select(move |_, cx| {
                        run_update(
                            &pin_ctx,
                            BUSY_WIDGET,
                            "desktopWidgetState",
                            pin_failed.clone(),
                            None,
                            false,
                            |h| h.desktop_widget().toggle_pinned(),
                            cx,
                        )
                    })
                    .into(),
                Item::new(t("desktop_widget.menu.click_through", cx))
                    .checked(click_through)
                    .disabled(busy)
                    .on_select(move |_, cx| {
                        run_update(
                            &through_ctx,
                            BUSY_WIDGET,
                            "desktopWidgetState",
                            through_failed.clone(),
                            None,
                            false,
                            |h| h.desktop_widget().toggle_click_through(),
                            cx,
                        )
                    })
                    .into(),
                MenuEntry::Separator,
                Item::new(t("desktop_widget.menu.close", cx))
                    .disabled(busy)
                    .on_select({
                        let set_enabled = set_enabled.clone();
                        move |_, cx| set_enabled(false, cx)
                    })
                    .into(),
            ]
        } else {
            vec![Item::new(t("desktop_widget.tray.turn_on", cx))
                .disabled(busy)
                .on_select(move |_, cx| set_enabled(true, cx))
                .into()]
        };
        // `ContextMenuContent className="w-48"`.
        ContextMenu::new("sb-widget-menu", trigger)
            .entries(entries)
            .width(192.)
            .into_any_element()
    }

    /// `OfflineRecordIndicator`. The recorder's health probe and sync
    /// progress (`useOfflineRecordStore`) have no native source yet, so it
    /// shows the inactive cloud (`CloudOffIcon`, level `ok`); the click
    /// (`setSystemHostOpen('offlineRecordOpen')`) has no native dialog.
    fn offline_record_indicator(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let mut card = Card::new("cloud-off", t("offline_record.header", cx));
        card.description = Some(t("offline_record.tools_description", cx));
        card.click = Some(t("status_bar.card.offline_record_click", cx));
        let button = toggle_button("sb-offline", "cloud-off", false, false, &p);
        status_card("sb-offline-card", button, card, Self::card_labels(cx)).into_any_element()
    }

    /// `ChatboxToggle`.
    fn chatbox_toggle(&self, anc: &Value, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let config = anc.get("chatboxConfig").cloned().unwrap_or(Value::Null);
        let status = anc.get("chatboxState").filter(|s| s.is_object()).cloned();
        let busy = self.toggles_busy & BUSY_CHATBOX != 0;
        let enabled = flag(&config, "/enabled");
        let status_enabled = flag(&config, "/statusEnabled");
        let paused = status
            .as_ref()
            .and_then(|s| s.get("pauseReason"))
            .is_some_and(|r| !r.is_null());
        let icon_name = match (enabled, paused) {
            (true, true) => "message-square-dashed",
            (true, false) => "message-square-text",
            _ => "message-square",
        };
        let state_label = match &status {
            Some(status) => t(chatbox_status_key(status), cx),
            None if enabled => t("view.tools.chatbox.status.showing", cx),
            None => t("view.tools.chatbox.status.off", cx),
        };
        let ctx = self.update_ctx(cx);
        let failed = t("view.tools.chatbox.save_failed", cx);
        let mut card = Card::new(icon_name, t("view.tools.chatbox.title", cx));
        card.state = Some(state_label);
        card.description = Some(t("view.tools.chatbox.description", cx));
        card.click = Some(t("status_bar.card.chatbox_click", cx));
        card.right_click = Some(t("status_bar.card.chatbox_right_click", cx));
        card.preview = status
            .as_ref()
            .and_then(|s| s.get("preview"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|s| SharedString::from(s.to_string()));
        let button = toggle_button("sb-chatbox", icon_name, enabled, busy, &p).on_click({
            let (ctx, failed) = (ctx.clone(), failed.clone());
            move |_, _, cx| {
                run_update(
                    &ctx,
                    BUSY_CHATBOX,
                    "chatboxConfig",
                    failed.clone(),
                    None,
                    false,
                    move |h| h.chatbox().set_enabled(!enabled),
                    cx,
                )
            }
        });
        let trigger = status_card("sb-chatbox-card", button, card, Self::card_labels(cx));
        let mut entries: Vec<MenuEntry> =
            vec![Item::new(t("view.tools.chatbox.pages.enabled", cx))
                .checked(status_enabled)
                .disabled(busy)
                .on_select({
                    let (ctx, failed) = (ctx.clone(), failed.clone());
                    move |_, cx| {
                        run_update(
                            &ctx,
                            BUSY_CHATBOX,
                            "chatboxConfig",
                            failed.clone(),
                            None,
                            false,
                            move |h| h.chatbox().set_status_enabled(!status_enabled),
                            cx,
                        )
                    }
                })
                .into()];
        let pages = config
            .get("pages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if !pages.is_empty() {
            entries.push(MenuEntry::Separator);
            entries.push(MenuEntry::Label(t("status_bar.chatbox_pages", cx)));
            for (index, page) in pages.iter().enumerate() {
                let id = page
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let page_enabled = flag(page, "/enabled");
                let (ctx, failed) = (ctx.clone(), failed.clone());
                let summary = page_summary(page);
                let mut item = Item::new(t_with(
                    "view.tools.chatbox.pages.page",
                    &[("index", (index + 1).to_string())],
                    cx,
                ))
                .checked(page_enabled)
                .disabled(busy || !status_enabled)
                .on_select(move |_, cx| {
                    let id = id.clone();
                    run_update(
                        &ctx,
                        BUSY_CHATBOX,
                        "chatboxConfig",
                        failed.clone(),
                        None,
                        false,
                        move |h| h.chatbox().set_page_enabled(&id, !page_enabled),
                        cx,
                    )
                });
                if !summary.is_empty() {
                    item = item.trailing_text(summary);
                }
                entries.push(item.into());
            }
        }
        entries.push(MenuEntry::Separator);
        let manual_afk = status.as_ref().is_some_and(|s| flag(s, "/manualAfk"));
        entries.push(
            Item::new(t("view.tools.chatbox.afk.go_afk", cx))
                .checked(manual_afk)
                .on_select({
                    let session = self.session.clone();
                    move |_, cx| {
                        if let Some(backend) = session.read(cx).backend.clone() {
                            cx.spawn(async move |_| {
                                let _ = backend
                                    .call(move |h| h.chatbox().set_manual_afk(!manual_afk))
                                    .await;
                            })
                            .detach();
                        }
                    }
                })
                .into(),
        );
        entries.push(MenuEntry::Separator);
        let shell = ctx.shell.clone();
        entries.push(
            Item::new(t("status_bar.chatbox_open", cx))
                .on_select(move |_, cx| {
                    let _ = shell.update(cx, |shell, cx| shell.select_entry("tool-chatbox", cx));
                })
                .into(),
        );
        // `ContextMenuContent className="w-64"`.
        ContextMenu::new("sb-chatbox-menu", trigger)
            .entries(entries)
            .width(256.)
            .into_any_element()
    }

    /// `DoNotDisturbMenu`: the mode dropdown (the web opens it above the
    /// button, `side="top" align="end"`).
    fn do_not_disturb_menu(&self, anc: &Value, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let mode = anc
            .pointer("/notificationDoNotDisturbState/mode")
            .and_then(Value::as_str)
            .unwrap_or("off")
            .to_string();
        let ends_at = anc
            .pointer("/notificationDoNotDisturbState/endsAt")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let busy = self.toggles_busy & BUSY_DND != 0;
        let active = mode != "off";
        let icon_name = if active { "bell-off" } else { "bell-minus" };
        let mut state = if active {
            t("status_bar.card.on", cx)
        } else {
            t("status_bar.card.off", cx)
        };
        if let Some(ends_at) = ends_at.filter(|_| mode != "untilStopped") {
            let options = DateOptions::new()
                .hour(Numeric::TwoDigit)
                .minute(Numeric::TwoDigit);
            let prefs = date_prefs(self.session.read(cx));
            let time = format_date_time(ends_at.as_str(), &options, &prefs, None, "-");
            state = t_with("status_bar.do_not_disturb_until", &[("time", time)], cx);
        }
        let ctx = self.update_ctx(cx);
        let failed = t("status_bar.do_not_disturb_failed", cx);
        let set_mode = move |next: NotificationDoNotDisturbMode| {
            let (ctx, failed) = (ctx.clone(), failed.clone());
            move |_: &mut Window, cx: &mut App| {
                run_update(
                    &ctx,
                    BUSY_DND,
                    "notificationDoNotDisturbState",
                    failed.clone(),
                    None,
                    false,
                    move |h| h.set_notification_do_not_disturb_mode(next),
                    cx,
                )
            }
        };
        let modes = [
            (
                "oneHour",
                "status_bar.do_not_disturb_one_hour",
                NotificationDoNotDisturbMode::OneHour,
            ),
            (
                "threeHours",
                "status_bar.do_not_disturb_three_hours",
                NotificationDoNotDisturbMode::ThreeHours,
            ),
            (
                "untilStopped",
                "status_bar.do_not_disturb_until_stopped",
                NotificationDoNotDisturbMode::UntilStopped,
            ),
        ];
        let mut entries: Vec<MenuEntry> = modes
            .into_iter()
            .map(|(name, label, next)| {
                Item::new(t(label, cx))
                    .checked(mode == name)
                    .on_select(set_mode(next))
                    .into()
            })
            .collect();
        if active {
            entries.push(MenuEntry::Separator);
            entries.push(
                Item::new(t("status_bar.do_not_disturb_turn_off", cx))
                    .on_select(set_mode(NotificationDoNotDisturbMode::Off))
                    .into(),
            );
        }
        let fg = if active {
            p.get("foreground")
        } else {
            p.get("muted-foreground")
        };
        let trigger = Button::new("sb-dnd", "")
            .icon(icon_name)
            .icon_size(16.)
            .variant(if active {
                ButtonVariant::ToolbarActive
            } else {
                ButtonVariant::Ghost
            })
            .size(ButtonSize::IconXs)
            .text_color(fg)
            .hover_text_color(fg)
            .disabled(busy);
        // `DropdownMenuContent className="w-44"`.
        let menu = DropdownMenu::new("sb-dnd-menu", trigger)
            .entries(entries)
            .align(Align::End)
            .width(176.);
        let mut card = Card::new(icon_name, t("status_bar.do_not_disturb", cx));
        card.state = Some(state);
        card.description = Some(t(
            "view.settings.notifications.notifications.do_not_disturb.description",
            cx,
        ));
        card.click = Some(t("status_bar.card.do_not_disturb_click", cx));
        status_card("sb-dnd-card", menu, card, Self::card_labels(cx)).into_any_element()
    }

    /// `GameIsolationToggle`: click turns it off, or opens the confirm
    /// popover to turn it on; right click opens the popover either way.
    fn game_isolation_toggle(&self, anc: &Value, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let enabled = flag(anc, "/gameIsolationState/enabled");
        let busy = self.toggles_busy & BUSY_ISOLATION != 0;
        let open = self.isolation_open;
        let shell = cx.entity().downgrade();
        let ctx = self.update_ctx(cx);
        let mut card = Card::new("unlink", t("status_bar.game_isolation", cx));
        card.state = Some(if enabled {
            t("status_bar.card.on", cx)
        } else {
            t("status_bar.card.off", cx)
        });
        card.description = Some(t("status_bar.card.game_isolation_description", cx));
        card.click = Some(if enabled {
            t("status_bar.card.turn_off", cx)
        } else {
            t("status_bar.card.game_isolation_click", cx)
        });
        card.right_click = Some(t("status_bar.card.game_isolation_right_click", cx));
        let failed = t("game_isolation.failed", cx);
        let off_toast = self.isolation_off_toast(cx);
        let button = toggle_button("sb-isolation", "unlink", enabled, busy, &p)
            // A press outside the open popover closes it too, so this sets
            // the state the press started from, flipped.
            .on_mouse_down(gpui::MouseButton::Left, {
                let shell = shell.clone();
                move |_, _, cx| {
                    if enabled || busy {
                        return;
                    }
                    let _ = shell.update(cx, |shell, cx| {
                        shell.isolation_open = !open;
                        cx.notify();
                    });
                }
            })
            .on_mouse_down(gpui::MouseButton::Right, {
                let shell = shell.clone();
                move |_, _, cx| {
                    let _ = shell.update(cx, |shell, cx| {
                        shell.isolation_open = true;
                        cx.notify();
                    });
                }
            })
            .on_click({
                let ctx = ctx.clone();
                move |_, _, cx| {
                    if enabled {
                        set_game_isolation(&ctx, false, failed.clone(), off_toast.clone(), cx);
                    }
                }
            });
        let card = status_card("sb-isolation-card", button, card, Self::card_labels(cx));
        div()
            .relative()
            .flex()
            .flex_none()
            .h(px(24.))
            .child(card)
            .when(open, |el| {
                el.child(
                    div().absolute().top_0().right_0().child(
                        deferred(
                            anchored()
                                .anchor(Anchor::BottomRight)
                                .offset(point(px(0.), px(-4.)))
                                .snap_to_window_with_margin(px(8.))
                                .child(self.isolation_popover(enabled, busy, cx)),
                        )
                        .with_priority(1),
                    ),
                )
            })
            .into_any_element()
    }

    /// The success toast for turning isolation off.
    fn isolation_off_toast(&self, cx: &App) -> SharedString {
        if self.session.read(cx).game_running {
            t("game_isolation.toast_off_running", cx)
        } else {
            t("game_isolation.toast_off", cx)
        }
    }

    /// `PopoverContent className="w-80 gap-3"` of `GameIsolationToggle`.
    fn isolation_popover(&self, enabled: bool, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let amber: Hsla = gpui::rgb(0xf59e0b).into();
        let running = self.session.read(cx).game_running;
        let shell = cx.entity().downgrade();
        let ctx = self.update_ctx(cx);
        let hint = if !running {
            t("game_isolation.hint_before_launch", cx)
        } else if enabled {
            t("game_isolation.hint_running_active", cx)
        } else {
            t("game_isolation.hint_running_enable", cx)
        };
        let failed = t("game_isolation.failed", cx);
        let toast = if enabled {
            self.isolation_off_toast(cx)
        } else {
            t("game_isolation.toast_on", cx)
        };
        let small = |id: &'static str, label: SharedString, variant: ButtonVariant| {
            Button::new(id, label).variant(variant).size(ButtonSize::Sm)
        };
        let title = if enabled {
            t("game_isolation.active_title", cx)
        } else {
            t("game_isolation.confirm_title", cx)
        };
        let effects: Vec<AnyElement> = ISOLATION_EFFECTS
            .iter()
            .map(|key| {
                div()
                    .flex()
                    .gap(px(6.))
                    .child("\u{2022}")
                    .child(div().flex_1().min_w_0().child(t(key, cx)))
                    .into_any_element()
            })
            .collect();
        div()
            .occlude()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w(px(320.))
            .p(px(10.))
            .rounded(radius_lg())
            .bg(p.get("popover"))
            .text_color(p.get("popover-foreground"))
            .text_size(px(text::SM))
            .line_height(px(text::SM_LINE))
            .shadow(popover_shadow(&p))
            .on_mouse_down_out({
                let shell = shell.clone();
                move |_, _, cx| {
                    let _ = shell.update(cx, |shell, cx| {
                        shell.isolation_open = false;
                        cx.notify();
                    });
                }
            })
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .mt(px(2.))
                            .flex_none()
                            .child(icon("triangle-alert", 16., amber)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(6.))
                            .child(div().font_weight(FontWeight::MEDIUM).child(title))
                            .child(div().child(t("game_isolation.summary", cx)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .text_size(px(text::XS))
                                    .line_height(px(text::XS_LINE))
                                    .text_color(muted)
                                    .children(effects),
                            )
                            .child(
                                div()
                                    .text_size(px(text::XS))
                                    .line_height(px(text::XS_LINE))
                                    .text_color(muted)
                                    .child(t("game_isolation.unchanged", cx)),
                            )
                            .child(
                                div()
                                    .text_size(px(text::XS))
                                    .line_height(px(text::XS_LINE))
                                    .text_color(if running { amber } else { muted })
                                    .child(hint),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        small(
                            "sb-isolation-cancel",
                            if enabled {
                                t("game_isolation.close", cx)
                            } else {
                                t("game_isolation.cancel", cx)
                            },
                            ButtonVariant::Ghost,
                        )
                        .on_click({
                            let shell = shell.clone();
                            move |_, _, cx| {
                                let _ = shell.update(cx, |shell, cx| {
                                    shell.isolation_open = false;
                                    cx.notify();
                                });
                            }
                        }),
                    )
                    .child(
                        small(
                            "sb-isolation-confirm",
                            if enabled {
                                t("game_isolation.turn_off", cx)
                            } else {
                                t("game_isolation.confirm", cx)
                            },
                            ButtonVariant::Default,
                        )
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            set_game_isolation(&ctx, !enabled, failed.clone(), toast.clone(), cx);
                        }),
                    ),
            )
            .into_any_element()
    }

    /// `useGameIsolationAccountPrompt`: a toast while the account playing on
    /// this PC and the signed-in one disagree with the isolation state.
    pub(super) fn sync_isolation_prompt(&mut self, cx: &mut Context<Self>) {
        let (available, user, game_user, name, enabled) = {
            let s = self.session.read(cx);
            let anc = &s.ancillary;
            let text = |ptr: &str| {
                anc.pointer(ptr)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            (
                anc.get("gameProcessSnapshot")
                    .is_some_and(|g| g.is_object()),
                s.user_id.to_string(),
                text("/gameIsolationState/localGameAccount/userId"),
                text("/gameIsolationState/localGameAccount/displayName"),
                flag(anc, "/gameIsolationState/enabled"),
            )
        };
        let close = |this: &mut Self, cx: &mut Context<Self>| {
            if let Some(id) = this.isolation_toast.take() {
                this.toaster
                    .update(cx, |toaster, cx| toaster.dismiss(id, cx));
            }
        };
        if !available || user.is_empty() || game_user.is_empty() {
            self.isolation_prompted = None;
            close(self, cx);
            return;
        }
        let other = game_user != user;
        if other == enabled {
            close(self, cx);
            return;
        }
        let key = format!("{user}:{game_user}");
        if self.isolation_prompted.as_deref() == Some(key.as_str()) {
            return;
        }
        self.isolation_prompted = Some(key);
        close(self, cx);
        let shell = cx.entity().downgrade();
        let ctx = self.update_ctx(cx);
        let options = if other {
            ToastOptions::new(
                ToastKind::Warning,
                t_with(
                    "game_isolation.prompt_other_account_title",
                    &[("name", name)],
                    cx,
                ),
            )
            .description(t("game_isolation.prompt_other_account_description", cx))
            .action(t("game_isolation.menu_item", cx), move |_, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.isolation_open = true;
                    cx.notify();
                });
            })
        } else {
            let failed = t("game_isolation.failed", cx);
            let done = self.isolation_off_toast(cx);
            ToastOptions::new(
                ToastKind::Warning,
                t("game_isolation.prompt_own_account_title", cx),
            )
            .description(t("game_isolation.prompt_own_account_description", cx))
            .action(t("game_isolation.turn_off", cx), move |_, cx| {
                set_game_isolation(&ctx, false, failed.clone(), done.clone(), cx);
            })
        };
        let options = options.timeout(None).close_button();
        let id = self
            .toaster
            .update(cx, |toaster, cx| toaster.show(options, cx));
        self.isolation_toast = Some(id);
    }

    /// `BackgroundModeButton`: `startBackgroundModeForCurrentSession`.
    fn background_mode_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let mut card = Card::new("minimize-2", t("status_bar.card.background_mode", cx));
        card.description = Some(t("status_bar.card.background_mode_description", cx));
        card.click = Some(t("status_bar.start_background_mode", cx));
        let session = self.session.clone();
        let toaster = self.toaster.clone();
        let failed = t(
            "component.app_status_bar.toast.failed_to_start_background_mode",
            cx,
        );
        let button = toggle_button("sb-background", "minimize-2", false, false, &p).on_click(
            move |_, _, cx| {
                let Some(backend) = session.read(cx).backend.clone() else {
                    return;
                };
                let (toaster, failed) = (toaster.clone(), failed.clone());
                cx.spawn(async move |cx| {
                    let result = backend
                        .call_async(|h| async move {
                            h.start_gui_backend_runtime(
                                vrcx_0_application_core::GuiRuntimeMode::Background,
                            )
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                        })
                        .await;
                    let message = match result {
                        Some(Ok(())) => return,
                        Some(Err(message)) if !message.is_empty() => SharedString::from(message),
                        _ => failed,
                    };
                    toaster.update(cx, |toaster, cx| {
                        toaster.show(ToastOptions::new(ToastKind::Error, message), cx);
                    });
                })
                .detach();
            },
        );
        status_card("sb-background-card", button, card, Self::card_labels(cx)).into_any_element()
    }
}

/// `setEnabled` of `GameIsolationToggle`: the request, then the popover
/// closes and `success` toasts.
fn set_game_isolation(
    ctx: &UpdateCtx,
    next: bool,
    failed: SharedString,
    success: SharedString,
    cx: &mut App,
) {
    run_update(
        ctx,
        BUSY_ISOLATION,
        "gameIsolationState",
        failed,
        Some(success),
        true,
        move |h| h.set_game_isolation_enabled(next),
        cx,
    );
}
