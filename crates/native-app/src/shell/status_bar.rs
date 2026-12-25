//! `AppStatusBar`: the status bar under the shell, its right-click menu
//! (`StatusBarContextMenuContent`) and the zoom segment (`ZoomSegment`,
//! `useAppZoomShortcuts`).

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use gpui::{
    anchored, deferred, point, Anchor, Animation, AnimationExt, Div, Keystroke, Stateful,
    WeakEntity,
};
use serde_json::{Map, Value};
use vrcx_0_native_kit::components::{kbd, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{
    format_date_time, format_duration, DateOptions, DatePrefs, MonthStyle, Numeric,
};
use vrcx_0_native_kit::i18n::t_with;
use vrcx_0_native_kit::overlay::{
    popover_header, ring_shadow_md, Align, ContextMenu, DropdownMenu, HoverCard, MenuEntry, SubMenu,
};
use vrcx_0_native_kit::panels::Toaster;
use vrcx_0_runtime_host_desktop::notification::NotificationDoNotDisturbMode;
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use crate::dialogs::tools::profile_backup::profile_backup_error_key as backup_error_key;
use crate::entity::text::date_prefs;
use crate::session::{now_ms, InstanceQueue};
use vrcx_0_native_kit::panels::{ToastKind, ToastOptions, ToastPosition};
use vrcx_0_native_kit::theme::radius_lg;

use super::*;

/// A segment's click handler.
type ClickHandler = Box<dyn Fn(&mut Window, &mut App)>;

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
    pub(super) fn status_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let frost = crate::themes::frost_layer(
            crate::themes::surface::STATUS_BAR,
            gpui::px(0.),
            window,
            cx,
        );
        let p = theme(cx).palette().clone();
        Self::ensure_clocks(&self.session, cx);
        let sidebar = crate::platform::sidebar_mode::sidebar_mode(cx);
        let (vis, zoom_level, clock_n) = {
            let s = self.session.read(cx);
            (
                visibility(&s.status_bar_visibility),
                normalize_zoom(&s.zoom_level),
                clock_count(&s.status_bar_clock_count),
            )
        };
        let shown = |key: &str| is_visible(&vis, key);
        // The sidebar window keeps the connection segments whatever the
        // visibility says (`sidebarWindowMode || visibility.servers`).
        let servers = (sidebar || shown("servers")).then(|| self.servers_segment(cx));
        let realtime = (sidebar || shown("ws")).then(|| self.realtime_segment(cx));
        let toggles = self.status_toggles(sidebar, cx);
        let muted = p.get("muted-foreground");
        if sidebar {
            // `h-8 shrink-0 border-t px-2`.
            return div()
                .flex()
                .flex_none()
                .items_center()
                .relative()
                .h(px(32.))
                .px(px(8.))
                .border_t_1()
                .border_color(p.get("border"))
                .bg(p.get("vrcx-0-statusbar-surface"))
                .children(frost)
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .children(servers)
                .children(realtime)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .ml_auto()
                        .text_color(muted)
                        .children(toggles),
                )
                .into_any_element();
        }
        let zoom = shown("zoom").then(|| self.zoom_segment(zoom_level, cx));
        let clocks = if shown("clocks") {
            self.clock_segments(clock_n, cx)
        } else {
            Vec::new()
        };
        let uptime = shown("uptime").then(|| self.uptime_segment(cx));
        let left = [
            servers,
            realtime,
            shown("vrchat").then(|| self.vrchat_segment(cx)),
            shown("steamvr").then(|| self.steamvr_segment(cx)),
            shown("instanceQueue")
                .then(|| self.instance_queue_segment(cx))
                .flatten(),
            shown("nowPlaying")
                .then(|| self.now_playing_segment(cx))
                .flatten(),
        ];
        let tasks = self.background_task_segments(cx);
        let bar = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .relative()
            .min_h(px(24.))
            .bg(p.get("vrcx-0-statusbar-surface"))
            .children(frost)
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
                    .children(tasks)
                    .children(clocks)
                    .children(zoom)
                    .children(uptime)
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
            .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.zoom_open = !open;
                    cx.notify();
                });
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
    /// `useAppZoomShortcuts`' wheel listener: primary modifier + wheel
    /// steps the zoom once the gesture passes the threshold. Returns whether
    /// the event was taken (the TS `preventDefault`s it).
    pub(super) fn wheel_zoom(&mut self, ev: &gpui::ScrollEvent, cx: &mut Context<Self>) -> bool {
        // `hasPrimaryModifier`: Cmd on macOS, Ctrl elsewhere.
        let primary = if cfg!(target_os = "macos") {
            ev.modifiers.platform
        } else {
            ev.modifiers.control
        };
        if !primary || !self.session.read(cx).pref_bool("ctrlWheelZoom", false) {
            return false;
        }
        // `wheelDeltaPixels`: lines are 40px, pixel deltas are CSS pixels.
        // GPUI's delta is positive scrolling up, the DOM's `deltaY` down.
        let delta = -match ev.delta {
            gpui::ScrollDelta::Lines(lines) => lines.y * 40.,
            gpui::ScrollDelta::Pixels(pixels) => vrcx_0_native_kit::scale::css(pixels.y),
        };
        let now_ms = self.wheel_clock.elapsed().as_millis() as u64;
        if let Some(step) = self.wheel_zoom.feed(delta, now_ms) {
            let level = normalize_zoom(&self.session.read(cx).zoom_level);
            let zoom = set_zoom(&self.session, level + step, cx);
            self.show_zoom_toast(zoom, cx);
        }
        true
    }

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
        let mut options = ToastOptions::new(ToastKind::Plain, title)
            .timeout(Some(ZOOM_TOAST_TIMEOUT))
            // `useAppZoomShortcuts`: `position: 'bottom-center'`.
            .position(ToastPosition::BottomCenter);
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
    let proxy_session = session.clone();
    let mut entries: Vec<MenuEntry> = vec![
        Item::new(t("status_bar.modify_proxy_address", cx))
            .on_select(move |window, cx| open_proxy_editor(&proxy_session, window, cx))
            .into(),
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
        s.set_config_or(
            vec![(VISIBILITY_KEY, json)],
            "component.app_status_bar.toast.failed_to_save_status_bar_visibility",
            cx,
        );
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
        s.set_config_or(
            vec![(CLOCK_COUNT_KEY, count.to_string())],
            "component.app_status_bar.toast.failed_to_save_clock_count",
            cx,
        );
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

/// `setZoomLevelPreference`: stores `VRCX_ZoomLevel` as a string and
/// applies it (`platform::zoom::apply_level`). Returns the level set.
fn set_zoom(session: &Entity<Session>, level: i64, cx: &mut App) -> i64 {
    let level = level.clamp(MIN_ZOOM_LEVEL, MAX_ZOOM_LEVEL);
    session.update(cx, |s, cx| {
        if normalize_zoom(&s.zoom_level) != level || s.zoom_level.is_empty() {
            s.zoom_level = level.to_string();
            cx.notify();
        }
        s.set_config(vec![(ZOOM_KEY, level.to_string())], cx);
    });
    crate::platform::zoom::apply_level(&level.to_string(), cx);
    level
}

/// The popover's `ring-1 ring-foreground/10` and `shadow-md`.
fn popover_shadow(p: &Palette) -> Vec<gpui::BoxShadow> {
    ring_shadow_md(p, true)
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

/// The segment label colour: `content-tertiary`, 55% while not running.
fn running_label_color(running: bool, p: &Palette) -> Hsla {
    if running {
        p.get("content-tertiary")
    } else {
        p.alpha("content-tertiary", 55.)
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
    vrcx_0_native_kit::idle::looping(
        div().flex_none().child(dot),
        SharedString::from(format!("{id}-pulse")),
        Animation::new(Duration::from_secs(2))
            .repeat()
            .with_max_fps(vrcx_0_native_kit::components::SLOW_LOOP_FPS),
        |el, delta| el.opacity((delta * std::f32::consts::TAU).cos() * 0.25 + 0.75),
    )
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
    plain_segment(id, Some(dot), label, label_color, value, clickable, p)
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
    if s.status.interrupted
        && !s.ws_connected
        && s.status.retry_waiting
        && s.status.retry_at_ms > 0.
    {
        return true;
    }
    // `useStatusNowMs`: the uptime and the track position tick every second,
    // the clocks once a minute; the sidebar window has none of them.
    if crate::platform::sidebar_mode::sidebar_mode(cx) {
        return false;
    }
    // The offline record icon's success cycle ends back at idle (one tick
    // past it, so the last render sees the window over).
    if let Some(seen) = SYNC_SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if seen.state == "finished"
            && seen.after_sync
            && now_ms() - seen.at_ms < (SYNC_CYCLE_MS + 1500) as f64
        {
            return true;
        }
    }
    let vis = visibility(&s.status_bar_visibility);
    if is_visible(&vis, "uptime") {
        return true;
    }
    if is_visible(&vis, "nowPlaying") && now_playing_running(&s.ancillary) {
        return true;
    }
    if is_visible(&vis, "clocks") && clock_count(&s.status_bar_clock_count) > 0 {
        let minute = (now_ms() / 60_000.) as i64;
        return LAST_CLOCK_MINUTE.swap(minute, Ordering::Relaxed) != minute;
    }
    false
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
        let label_color = running_label_color(running, &p);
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
                            st.last_game_log_type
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
        segment(
            "sb-steamvr",
            "SteamVR".into(),
            running_label_color(running, &p),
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

/// The saved account `GameIsolationToggle` can switch to, looked up once per
/// opening of its popover (`getCachedAuthSnapshot`).
#[derive(Default)]
struct SwitchTarget {
    /// The signed-in user and the one playing that `target` answers.
    key: Option<(String, String, u64)>,
    target: Option<String>,
}

impl gpui::Global for SwitchTarget {}

/// `switchTarget`: the account playing VRChat, when it is not the signed-in
/// one and its password is saved.
fn switch_target_of(
    current_user: &str,
    game_user: &str,
    saved: impl IntoIterator<Item = (String, bool)>,
) -> Option<String> {
    if game_user.is_empty() || game_user == current_user {
        return None;
    }
    saved
        .into_iter()
        .find(|(id, has_login_credentials)| id == game_user && *has_login_credentials)
        .map(|(id, _)| id)
}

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
    toggle_button_colored(id, name, active, fg, p).when(busy, |el| el.opacity(0.5))
}

/// [`toggle_button`] with its own icon colour (`text-[var(--status-askme)]`);
/// an idle button is always muted.
fn toggle_button_colored(
    id: &'static str,
    name: &str,
    active: bool,
    color: Hsla,
    p: &Palette,
) -> Stateful<Div> {
    let color = if active {
        color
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
        .child(icon(name, 16., color))
}

/// The ancillary state [`Shell::status_toggles`] draws.
const TOGGLE_KEYS: [&str; 6] = [
    "gameProcessSnapshot",
    "desktopWidgetState",
    "chatboxConfig",
    "chatboxState",
    "notificationDoNotDisturbState",
    "gameIsolationState",
];

/// A copy of only `keys` of the ancillary state, which also holds large
/// values the status bar never draws.
fn picked(anc: &Value, keys: &[&str]) -> Value {
    keys.iter()
        .filter_map(|key| Some((key.to_string(), anc.get(key)?.clone())))
        .collect()
}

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
    fn status_toggles(&self, sidebar: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (anc, signed_in) = {
            let s = self.session.read(cx);
            (picked(&s.ancillary, &TOGGLE_KEYS), !s.user_id.is_empty())
        };
        let available = anc
            .get("gameProcessSnapshot")
            .is_some_and(|g| g.is_object());
        let mut out = Vec::new();
        if flag(&anc, "/desktopWidgetState/supported") {
            out.push(self.desktop_widget_toggle(&anc, cx));
        }
        if signed_in && !sidebar {
            out.push(self.offline_record_indicator(cx));
        }
        if !sidebar && self.session.read(cx).pref_bool("proxyEnabled", false) {
            out.push(self.proxy_segment(cx));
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
            let (through_ctx, through_failed) = (ctx, failed);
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

    /// `OfflineRecordIndicator`: the cloud icon follows the recorder's
    /// health probe (`platform::background_tasks::feed_probe`); a click opens
    /// the offline record dialog. The `feedLoggerSync` events (kept in the
    /// session's ancillary state) drive `useOfflineRecordSyncAnimation`
    /// (the blinking sync / success icon) and the "pulling / writing" label.
    fn offline_record_indicator(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let (user_id, sync) = {
            let s = self.session.read(cx);
            (s.user_id.to_string(), offline_sync(&s.ancillary, now_ms()))
        };
        let probe = crate::platform::background_tasks::feed_probe();
        let (mut icon_name, mut level, message) = offline_indicator(probe.as_ref(), &user_id);
        // `syncOutcome === 'failed'` marks the icon as an error (unless the
        // recorder is not in use).
        if icon_name != "cloud-off" && sync.failed {
            icon_name = "cloud-exclamation-point";
            level = HealthLevel::Error;
        }
        match sync.phase {
            SyncPhase::Syncing => icon_name = "cloud-sync",
            SyncPhase::Success => icon_name = "cloud-check",
            SyncPhase::Idle => {}
        }
        let color = if sync.phase != SyncPhase::Idle {
            p.get("foreground")
        } else {
            match level {
                HealthLevel::Ok => p.get("muted-foreground"),
                HealthLevel::Warning => p.get("status-askme"),
                HealthLevel::Error => p.get("status-busy"),
            }
        };
        let progress_label = sync.progress.map(|(key, frames)| {
            t_with(
                &format!("offline_record.status_bar.{key}"),
                &[("count", frames.to_string())],
                cx,
            )
        });
        let mut card = Card::new(icon_name, t("offline_record.header", cx));
        card.description = Some(t("offline_record.tools_description", cx));
        card.click = Some(t("status_bar.card.offline_record_click", cx));
        card.preview = message.map(|key| t(key, cx));
        let session = self.session.clone();
        // `SYNC_BLINK`: `dimBlink(icon, { opacity: .4, halfCycles: 2,
        // halfCycleMs: 600, direction: 'alternate-reverse' })`, over an icon
        // already at `opacity-40`.
        let glyph = div().flex().flex_none().child(icon(icon_name, 16., color));
        let glyph = match sync.phase {
            SyncPhase::Idle => glyph.into_any_element(),
            phase => {
                let id = SharedString::from(format!("sb-offline-sync-{phase:?}"));
                let animation = Animation::new(Duration::from_millis(SYNC_CYCLE_MS));
                let blink = |el: Div, delta: f32| {
                    let half = delta * 2.;
                    let eased = gpui::ease_in_out(if half < 1. { half } else { 2. - half });
                    el.opacity(SYNC_DIM + eased * (1. - SYNC_DIM))
                };
                if phase == SyncPhase::Syncing {
                    vrcx_0_native_kit::idle::looping(
                        glyph,
                        id,
                        animation
                            .repeat()
                            .with_max_fps(vrcx_0_native_kit::components::SLOW_LOOP_FPS),
                        blink,
                    )
                } else {
                    glyph
                        .with_animation(id, animation, blink)
                        .into_any_element()
                }
            }
        };
        let button = div()
            .id("sb-offline")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .when(progress_label.is_none(), |el| el.size(px(24.)))
            .when(progress_label.is_some(), |el| {
                el.h(px(24.)).gap(px(6.)).px(px(8.))
            })
            .cursor_pointer()
            .hover({
                let hover = p.get("muted");
                move |st| st.bg(hover)
            })
            .child(glyph)
            .children(progress_label.map(|label| div().flex_none().text_color(color).child(label)))
            .on_click(move |_, window, cx| {
                crate::dialogs::tools::open_dialog(&session, "offline-record", window, cx);
            });
        status_card("sb-offline-card", button, card, Self::card_labels(cx)).into_any_element()
    }

    /// `ProxySegment`: the network icon (idle, active or warning tone), its
    /// card, and a click that opens the proxy editor.
    fn proxy_segment(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let (enabled, server, issue) = {
            let s = self.session.read(cx);
            (
                s.pref_bool("proxyEnabled", false),
                s.pref_str("proxyServer").to_string(),
                !s.status.vrc_error.is_empty(),
            )
        };
        let state = proxy_indicator(enabled, &server, issue);
        let mut card = Card::new("network", t("status_bar.proxy", cx));
        card.description = Some(match &state.server {
            Some(server) => t_with(state.tooltip_key, &[("proxy", server.clone())], cx),
            None => t(state.tooltip_key, cx),
        });
        card.click = Some(t("status_bar.card.proxy_click", cx));
        let session = self.session.clone();
        let color = if state.warning {
            p.get("status-askme")
        } else {
            p.get("foreground")
        };
        let button = toggle_button_colored("sb-proxy", "network", state.active, color, &p)
            .on_click(move |_, window, cx| open_proxy_editor(&session, window, cx));
        status_card("sb-proxy-card", button, card, Self::card_labels(cx)).into_any_element()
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
        let manual_afk = status.as_ref().is_some_and(|s| flag(s, "/manualAfk"));
        // `ContextMenuContent className="w-64"`.
        ContextMenu::deferred("sb-chatbox-menu", trigger, move |_, cx| {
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
                .map(Vec::as_slice)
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
            entries.push(
                Item::new(t("view.tools.chatbox.afk.go_afk", cx))
                    .checked(manual_afk)
                    .on_select({
                        let session = ctx.session.clone();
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
                        let _ =
                            shell.update(cx, |shell, cx| shell.select_entry("tool-chatbox", cx));
                    })
                    .into(),
            );
            entries
        })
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
        // A closed popover forgets its lookup, so the next one reads the
        // saved accounts again.
        if !open
            && cx
                .try_global::<SwitchTarget>()
                .is_some_and(|c| c.key.is_some())
        {
            cx.default_global::<SwitchTarget>().key = None;
        }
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
            .on_mouse_down(gpui::MouseButton::Right, move |_, _, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.isolation_open = true;
                    cx.notify();
                });
            })
            .on_click(move |_, _, cx| {
                if enabled {
                    set_game_isolation(&ctx, false, failed.clone(), off_toast.clone(), cx);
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

    /// The account id and name the popover's switch button offers
    /// (`switchTarget` of `GameIsolationToggle`). The saved accounts are
    /// read off the UI thread; the button appears when they arrive.
    fn isolation_switch_target(&self, cx: &mut Context<Self>) -> Option<(String, String)> {
        let (current_user, game_user, name, backend) = {
            let s = self.session.read(cx);
            let text = |ptr: &str| {
                s.ancillary
                    .pointer(ptr)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            (
                s.user_id.to_string(),
                text("/gameIsolationState/localGameAccount/userId"),
                text("/gameIsolationState/localGameAccount/displayName"),
                s.backend.clone(),
            )
        };
        if game_user.is_empty() || game_user == current_user {
            return None;
        }
        // Signing in again can have saved or removed the other account.
        let sign_ins = self.session.read(cx).sign_ins;
        let key = (current_user.clone(), game_user.clone(), sign_ins);
        let cache = cx.default_global::<SwitchTarget>();
        if cache.key.as_ref() == Some(&key) {
            return cache.target.clone().map(|id| (id, name));
        }
        cache.key = Some(key.clone());
        cache.target = None;
        let backend = backend?;
        cx.spawn(async move |shell, cx| {
            let saved: Vec<(String, bool)> = backend
                .call(|h| {
                    h.saved_auth_snapshot()
                        .map(|snapshot| {
                            snapshot
                                .saved_credentials_list
                                .into_iter()
                                .map(|c| (c.user.id, c.has_login_credentials))
                                .collect()
                        })
                        .unwrap_or_default()
                })
                .await
                .unwrap_or_default();
            let target = switch_target_of(&current_user, &game_user, saved);
            let _ = shell.update(cx, |_, cx| {
                let cache = cx.default_global::<SwitchTarget>();
                if cache.key.as_ref() == Some(&key) {
                    cache.target = target;
                    cx.notify();
                }
            });
        })
        .detach();
        None
    }

    /// `PopoverContent className="w-80 gap-3"` of `GameIsolationToggle`.
    fn isolation_popover(&self, enabled: bool, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let amber: Hsla = gpui::rgb(0xf59e0b).into();
        let running = self.session.read(cx).game_running;
        let shell = cx.entity().downgrade();
        let ctx = self.update_ctx(cx);
        let switch = self.isolation_switch_target(cx).map(|(user_id, name)| {
            let (shell, session) = (shell.clone(), self.session.clone());
            let label = t_with("game_isolation.switch_to_account", &[("name", name)], cx);
            div().min_w_0().max_w_full().overflow_hidden().child(
                Button::new("sb-isolation-switch", label)
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, window, cx| {
                        let _ = shell.update(cx, |shell, cx| {
                            shell.isolation_open = false;
                            cx.notify();
                        });
                        crate::sidepanel_self::activate_saved_account(
                            &session, &user_id, window, cx,
                        );
                    }),
            )
        });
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
                    .flex_wrap()
                    .justify_end()
                    .gap(px(8.))
                    .children(switch)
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
                        .on_click(move |_, _, cx| {
                            let _ = shell.update(cx, |shell, cx| {
                                shell.isolation_open = false;
                                cx.notify();
                            });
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
        // `useGameIsolationAccountPrompt`: `position: 'bottom-right'`.
        let options = options
            .timeout(None)
            .position(ToastPosition::BottomRight)
            .close_button();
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
                // The platform path, as the tray and the app menu: the
                // runtime switches, then the window goes (Tauri destroys it).
                let ctx = crate::platform::Ctx { backend };
                crate::platform::tray::start_background_then(&ctx, cx, move |result, cx| {
                    let message = match result {
                        Ok(()) => return,
                        Err(message) if !message.is_empty() => SharedString::from(message),
                        Err(_) => failed,
                    };
                    toaster.update(cx, |toaster, cx| {
                        toaster.show(ToastOptions::new(ToastKind::Error, message), cx);
                    });
                });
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

// ---------------------------------------------------------------------------
// Clocks, uptime, now playing, the background tasks and the proxy editor.
// ---------------------------------------------------------------------------

/// The minute the 1s tick last redrew the clocks for.
static LAST_CLOCK_MINUTE: AtomicI64 = AtomicI64::new(0);

/// `appStartedAt`: `useState(Date.now)` of `AppStatusBar`.
fn app_started_ms() -> f64 {
    static STARTED: OnceLock<f64> = OnceLock::new();
    *STARTED.get_or_init(now_ms)
}

/// The three clock timezones (`clocks`), loaded from `VRCX_statusBarClocks`.
struct ClockState {
    loading: bool,
    loaded: bool,
    offsets: Option<[i32; 3]>,
}

static CLOCKS: Mutex<ClockState> = Mutex::new(ClockState {
    loading: false,
    loaded: false,
    offsets: None,
});

const CLOCKS_KEY: &str = "VRCX_statusBarClocks";

/// `HOUR_MS`.
const HOUR_MS: f64 = 3_600_000.;

/// `normalizeUtcHour`: a whole hour in -12..=14 (0 for a non-number).
fn normalize_utc_hour(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    // `Math.round` rounds halves up.
    ((value + 0.5).floor() as i64).clamp(-12, 14) as i32
}

/// `parseClockOffset`: a saved entry is `{ offset }`, `{ timezone }`, a
/// number, an hour string, `UTC+h[:mm]` or a zone name (an old IANA entry),
/// which resolves to its current offset.
fn parse_clock_offset(entry: &Value) -> i32 {
    parse_clock_offset_at(entry, jiff::Timestamp::now())
}

/// The `Intl` `longOffset` branch: the zone's offset at `now` in hours (with
/// minutes as a fraction, then normalized), 0 for an unknown zone.
fn zone_offset_hours(name: &str, now: jiff::Timestamp) -> i32 {
    let Ok(zone) = jiff::tz::TimeZone::get(name) else {
        return 0;
    };
    let seconds = zone.to_offset(now).seconds();
    normalize_utc_hour(f64::from(seconds) / 3600.)
}

/// `parseClockOffset` at a given instant.
fn parse_clock_offset_at(entry: &Value, now: jiff::Timestamp) -> i32 {
    let value = match entry {
        Value::Object(map) => map.get("offset").or_else(|| map.get("timezone")),
        other => Some(other),
    };
    match value {
        Some(Value::Number(n)) => normalize_utc_hour(n.as_f64().unwrap_or(0.)),
        Some(Value::String(text)) => {
            let text = text.trim();
            if let Ok(hours) = text.parse::<i64>() {
                return normalize_utc_hour(hours as f64);
            }
            let upper = text.to_ascii_uppercase();
            let Some(rest) = upper.strip_prefix("UTC") else {
                return zone_offset_hours(text, now);
            };
            let (sign, rest) = match rest.chars().next() {
                Some('+') => (1., &rest[1..]),
                Some('-') => (-1., &rest[1..]),
                _ => return zone_offset_hours(text, now),
            };
            let mut parts = rest.splitn(2, ':');
            let hours = parts.next().and_then(|h| h.parse::<u32>().ok());
            let minutes = parts.next().map_or(Some(0), |m| m.parse::<u32>().ok());
            match (hours, minutes) {
                (Some(h), Some(m)) if rest.len() <= 5 => {
                    normalize_utc_hour(sign * (f64::from(h) + f64::from(m) / 60.))
                }
                _ => zone_offset_hours(text, now),
            }
        }
        _ => 0,
    }
}

/// `formatUtcHour`.
fn format_utc_hour(offset: i32) -> String {
    let hours = normalize_utc_hour(f64::from(offset));
    format!("UTC{}{hours}", if hours >= 0 { "+" } else { "" })
}

/// `formatClock`: `HH:MM UTC+h`.
fn format_clock(now: f64, offset: i32) -> String {
    let shifted = now + f64::from(normalize_utc_hour(f64::from(offset))) * HOUR_MS;
    let hours = (shifted / HOUR_MS).floor().rem_euclid(24.) as i64;
    let minutes = (shifted / 60_000.).floor().rem_euclid(60.) as i64;
    format!("{hours:02}:{minutes:02} {}", format_utc_hour(offset))
}

/// `createDefaultClocks`: the far side of the world, the local zone, UTC.
fn default_clocks(local: i32) -> [i32; 3] {
    [if local >= 0 { -5 } else { 9 }, local, 0]
}

/// JS truthiness of a saved clock entry.
fn entry_present(entry: Option<&Value>) -> bool {
    match entry {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// The saved `VRCX_statusBarClocks` over the defaults.
fn parse_clocks(raw: &str, local: i32) -> [i32; 3] {
    let defaults = default_clocks(local);
    let Ok(Value::Array(saved)) = serde_json::from_str::<Value>(raw) else {
        return defaults;
    };
    if saved.is_empty() {
        return defaults;
    }
    let mut out = defaults;
    for (index, slot) in out.iter_mut().enumerate() {
        if entry_present(saved.get(index)) {
            *slot = parse_clock_offset(&saved[index]);
        }
    }
    out
}

/// `-new Date().getTimezoneOffset() / 60`, normalized.
fn local_utc_hour() -> i32 {
    use chrono::Offset;
    let seconds = chrono::Local::now().offset().fix().local_minus_utc();
    normalize_utc_hour(f64::from(seconds) / 3600.)
}

/// `TIMEZONE_OPTIONS`: UTC-12 to UTC+14.
fn timezone_labels() -> &'static [SharedString] {
    static LABELS: OnceLock<Vec<SharedString>> = OnceLock::new();
    LABELS.get_or_init(|| {
        (-12..=14)
            .map(|hour| format_utc_hour(hour).into())
            .collect()
    })
}

/// `formatAppUptime`: `HH:MM:SS`, the hours not wrapped.
fn format_app_uptime(ms: f64) -> String {
    let total = (ms / 1000.).floor().max(0.) as u64;
    format!(
        "{:02}:{:02}:{:02}",
        total / 3600,
        total % 3600 / 60,
        total % 60
    )
}

/// The proxy button's look and card text (`resolveProxyIndicatorState`).
#[derive(Debug, PartialEq, Eq)]
struct ProxyIndicator {
    /// The `STATUS_BAR_TOGGLE_ACTIVE` look (everything but disabled).
    active: bool,
    /// `status-askme` icon.
    warning: bool,
    tooltip_key: &'static str,
    /// The `{proxy}` value of `status_bar.proxy_enabled_server`.
    server: Option<String>,
}

fn proxy_indicator(enabled: bool, server: &str, network_issue: bool) -> ProxyIndicator {
    let server = server.trim();
    let (active, warning, tooltip_key, server) = if !enabled {
        (false, false, "status_bar.proxy_disabled", None)
    } else if network_issue {
        (true, true, "status_bar.proxy_network_issue", None)
    } else if server.is_empty() {
        (true, false, "status_bar.proxy_enabled_direct", None)
    } else {
        (
            true,
            false,
            "status_bar.proxy_enabled_server",
            Some(server.to_string()),
        )
    };
    ProxyIndicator {
        active,
        warning,
        tooltip_key,
        server,
    }
}

/// `openProxyEditor`: loads the preferences when they are not there, then
/// opens the proxy dialog.
fn open_proxy_editor(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let handle = window.window_handle();
    let open = session.clone();
    Session::ensure_preferences(
        session,
        "component.app_status_bar.toast.failed_to_update_proxy_settings",
        cx,
        move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                crate::dialogs::settings_proxy::open(&open, window, cx)
            });
        },
    );
}

/// `OfflineRecordHealthLevel`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HealthLevel {
    Ok,
    Warning,
    Error,
}

/// `resolveOfflineRecordHealth` over the probe's JSON.
fn offline_health(probe: &Value, user_id: &str) -> Option<(HealthLevel, &'static str)> {
    use HealthLevel::{Error, Ok, Warning};
    let state = probe.get("state")?.as_str()?;
    match state {
        "notConfigured" => return None,
        "unreachable" => return Some((Error, "offline_record.health.unreachable")),
        "unauthorized" => return Some((Error, "offline_record.health.unauthorized")),
        "clientTooOld" => return Some((Error, "offline_record.health.client_too_old")),
        "loggerTooOld" => return Some((Error, "offline_record.health.logger_too_old")),
        "badResponse" => return Some((Warning, "offline_record.health.bad_response")),
        "betaRecorder" => return Some((Error, "offline_record.health.beta_recorder")),
        "connected" => {}
        _ => return None,
    }
    let status = probe.get("status")?;
    let session = status
        .get("session")
        .and_then(|s| s.get("state"))
        .and_then(Value::as_str)?;
    let account = status.get("accountId").and_then(Value::as_str);
    if session != "noCredentials"
        && !user_id.is_empty()
        && account.is_some_and(|id| !id.is_empty() && id != user_id)
    {
        return Some((Warning, "offline_record.health.account_mismatch"));
    }
    Some(match session {
        "recording" => (Ok, "offline_record.health.recording"),
        "loggingIn" => (Warning, "offline_record.health.logging_in"),
        "reconnecting" => (Warning, "offline_record.health.reconnecting"),
        "awaitingTwoFactor" => (Error, "offline_record.health.two_factor"),
        "noCredentials" => (Error, "offline_record.health.no_credentials"),
        "loginFailed" => (Error, "offline_record.health.login_failed"),
        _ => return None,
    })
}

/// `OfflineRecordIndicator`'s icon, level and card message.
fn offline_indicator(
    probe: Option<&Value>,
    user_id: &str,
) -> (&'static str, HealthLevel, Option<&'static str>) {
    let health = probe.and_then(|p| offline_health(p, user_id));
    let state = probe.and_then(|p| p.get("state")).and_then(Value::as_str);
    let inactive = match (probe, state) {
        (None, _) | (_, Some("notConfigured")) => true,
        (Some(p), Some("connected")) => {
            p.pointer("/status/session/state").and_then(Value::as_str) == Some("noCredentials")
        }
        _ => false,
    };
    let message = health.map(|(_, key)| key);
    if inactive {
        return ("cloud-off", HealthLevel::Ok, message);
    }
    let level = health.map_or(HealthLevel::Ok, |(level, _)| level);
    if level == HealthLevel::Ok {
        ("cloud", level, message)
    } else {
        ("cloud-exclamation-point", level, message)
    }
}

/// `useOfflineRecordSyncAnimation`'s `SyncAnimationPhase`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SyncPhase {
    Idle,
    Syncing,
    Success,
}

/// `SYNC_BLINK`: two half cycles of 600 ms, dimming to 40%.
const SYNC_CYCLE_MS: u64 = 1200;
const SYNC_DIM: f32 = 0.4;

/// What the indicator shows of the recorder's sync.
struct OfflineSync {
    phase: SyncPhase,
    /// `syncOutcome === 'failed'`.
    failed: bool,
    /// `syncProgress`: the `offline_record.status_bar.*` key and `frames`.
    progress: Option<(&'static str, u64)>,
}

/// The last `feedLoggerSync` state seen, and when.
struct SyncSeen {
    state: String,
    at_ms: f64,
    /// A sync was running just before `state`.
    after_sync: bool,
}

static SYNC_SEEN: Mutex<Option<SyncSeen>> = Mutex::new(None);

/// A sync event's state that is still running (`syncProgress` set).
fn sync_running(state: &str) -> bool {
    matches!(state, "pulling" | "writing")
}

/// The animation phase: blinking while running; one cycle of the success
/// icon after a run finished (`completeCycle`).
fn sync_phase(state: &str, after_sync: bool, elapsed_ms: f64) -> SyncPhase {
    if sync_running(state) {
        SyncPhase::Syncing
    } else if state == "finished" && after_sync && elapsed_ms < SYNC_CYCLE_MS as f64 {
        SyncPhase::Success
    } else {
        SyncPhase::Idle
    }
}

/// Reads `ancillary.feedLoggerSync` (`useOfflineRecordStore`'s
/// `syncProgress` / `syncOutcome`).
fn offline_sync(anc: &Value, now: f64) -> OfflineSync {
    let event = anc.get("feedLoggerSync");
    let state = event
        .and_then(|e| e.get("state"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let frames = event
        .and_then(|e| e.get("frames"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let mut seen = SYNC_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let changed = seen
        .as_ref()
        .map_or(!state.is_empty(), |s| s.state != state);
    if changed {
        let after_sync = seen.as_ref().is_some_and(|s| sync_running(&s.state));
        *seen = Some(SyncSeen {
            state: state.to_string(),
            at_ms: now,
            after_sync,
        });
    }
    let (after_sync, at_ms) = seen
        .as_ref()
        .map_or((false, now), |s| (s.after_sync, s.at_ms));
    OfflineSync {
        phase: sync_phase(state, after_sync, now - at_ms),
        failed: state == "failed",
        progress: match state {
            "pulling" => Some(("pulling", frames)),
            "writing" => Some(("writing", frames)),
            _ => None,
        },
    }
}

/// `isFriendProfileLoadStatusVisible`.
fn friend_profile_visible(status: &str) -> bool {
    matches!(status, "running" | "cancelling" | "completed" | "cancelled")
}

/// `isMutualGraphSegmentVisible`.
fn mutual_graph_visible(status: &str, owner: &str, current_user: &str) -> bool {
    matches!(
        status,
        "running" | "cancelling" | "completed" | "cancelled" | "error"
    ) && (owner.is_empty() || owner == current_user)
}

/// `MutualGraphRunToasts`' refs: the run seen running, the run toasted.
static MUTUAL_RUN_TOASTS: Mutex<(u64, u64)> = Mutex::new((0, 0));

/// `MutualGraphRunToasts`' effect: the toast a run's status earns, once per
/// run and only for a run seen running or started in this session.
fn mutual_run_toast(
    seen: &mut (u64, u64),
    run_id: u64,
    status: &str,
    last_error: &str,
) -> Option<(ToastKind, Option<&'static str>, String)> {
    if run_id == 0 {
        return None;
    }
    if matches!(status, "running" | "cancelling") {
        seen.0 = run_id;
        return None;
    }
    if (seen.0 != run_id
        && !crate::mutual_graph::context::was_fetch_started_in_this_session(run_id))
        || seen.1 == run_id
    {
        return None;
    }
    let (kind, key) = match status {
        "completed" => (
            ToastKind::Success,
            "view.charts.success.mutual_friends_graph_refreshed",
        ),
        "cancelled" => (
            ToastKind::Warning,
            "view.charts.label.mutual_graph_fetch_cancelled_the_cached_graph_was_not_replaced",
        ),
        "error" => {
            seen.1 = run_id;
            return Some((
                ToastKind::Error,
                (last_error.is_empty())
                    .then_some("view.charts.toast.failed_to_fetch_mutual_friends_graph"),
                last_error.to_string(),
            ));
        }
        _ => return None,
    };
    seen.1 = run_id;
    Some((kind, Some(key), String::new()))
}

/// `MutualGraphSegment`'s `fetching`.
fn mutual_graph_fetching(status: &str, processed: u64, total: u64) -> bool {
    matches!(status, "running" | "cancelling")
        || (status == "completed" && total > 0 && processed >= total)
}

/// `profileBackupPhaseKey`.
fn backup_label_key(status: &crate::platform::background_tasks::BackupStatus) -> &'static str {
    if status.state != "running" {
        return if status.state == "retryable" {
            "profile_backup.retryable_short"
        } else {
            "profile_backup.error_short"
        };
    }
    match (status.phase.as_deref(), status.percent) {
        (Some("deliver"), None) => "profile_backup.phase_finalize",
        (Some("snapshot"), _) => "profile_backup.phase_snapshot",
        (Some("package"), _) => "profile_backup.phase_package",
        (Some("deliver"), _) => "profile_backup.phase_deliver",
        _ if status.kind.as_deref() == Some("auto") => "profile_backup.automatic_running",
        _ => "profile_backup.manual_running",
    }
}

/// `NowPlayingProgress`: `elapsed / length`, the elapsed time counting up
/// from `startedAt` while playing.
fn now_playing_progress(np: &Value, now: f64) -> Option<String> {
    let length = np.get("length").and_then(Value::as_f64).unwrap_or(0.);
    if length <= 0. {
        return None;
    }
    let paused = np.get("paused").and_then(Value::as_bool).unwrap_or(false);
    let started = np
        .get("startedAt")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let started_ms = match started {
        Some(text) if !paused => chrono::DateTime::parse_from_rfc3339(text)
            .ok()
            .map(|d| d.timestamp_millis() as f64),
        _ => None,
    };
    let position = np.get("position").and_then(Value::as_f64).unwrap_or(0.);
    let advanced = started_ms.map_or(0., |s| ((now - s) / 1000.).floor());
    let elapsed = (position + advanced).max(0.).min(length);
    Some(format!(
        "{} / {}",
        format_duration(elapsed * 1000.),
        format_duration(length * 1000.)
    ))
}

/// A track that is playing with a known length: the position advances.
fn now_playing_running(anc: &Value) -> bool {
    let Some(np) = anc.get("nowPlaying") else {
        return false;
    };
    let text = |k: &str| np.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
    text("url").is_some()
        && text("startedAt").is_some()
        && !np.get("paused").and_then(Value::as_bool).unwrap_or(false)
        && np.get("length").and_then(Value::as_f64).unwrap_or(0.) > 0.
}

/// A `StatusSegment` without the dot (`showDot={false}`): label and value,
/// a ghost button when clickable.
fn plain_segment(
    id: &'static str,
    lead: Option<AnyElement>,
    label: SharedString,
    label_color: Hsla,
    value: Option<SharedString>,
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
        .children(lead)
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

impl Shell {
    /// Reads `VRCX_statusBarClocks` once.
    fn ensure_clocks(session: &Entity<Session>, cx: &mut Context<Self>) {
        {
            let mut state = CLOCKS.lock().unwrap_or_else(|e| e.into_inner());
            if state.loaded || state.loading {
                return;
            }
            state.loading = true;
        }
        let Some(backend) = session.read(cx).backend.clone() else {
            CLOCKS.lock().unwrap_or_else(|e| e.into_inner()).loading = false;
            return;
        };
        let session = session.clone();
        cx.spawn(async move |_, cx| {
            let saved = backend
                .call(|h| h.config_string(CLOCKS_KEY, ""))
                .await
                .unwrap_or_default();
            let offsets = parse_clocks(&saved, local_utc_hour());
            {
                let mut state = CLOCKS.lock().unwrap_or_else(|e| e.into_inner());
                // A timezone picked while this loaded wins.
                if state.offsets.is_none() {
                    state.offsets = Some(offsets);
                }
                state.loaded = true;
                state.loading = false;
            }
            cx.update(|cx| session.update(cx, |_, cx| cx.notify()));
        })
        .detach();
    }

    /// `ClocksSegment`: one ghost button per visible clock; a click opens the
    /// timezone list above it.
    fn clock_segments(&self, count: u8, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = theme(cx).palette().clone();
        let offsets = {
            let state = CLOCKS.lock().unwrap_or_else(|e| e.into_inner());
            state
                .offsets
                .unwrap_or_else(|| default_clocks(local_utc_hour()))
        };
        let now = now_ms();
        (0..usize::from(count.min(3)))
            .map(|index| {
                let offset = offsets[index];
                let session = self.session.clone();
                let trigger = Button::new(
                    SharedString::from(format!("sb-clock-{index}")),
                    format_clock(now, offset),
                )
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .icon("clock")
                .geometry(24., 8., 6.)
                .text_color(p.get("muted-foreground"))
                .hover_text_color(p.get("muted-foreground"));
                DropdownMenu::new(
                    SharedString::from(format!("sb-clock-menu-{index}")),
                    trigger,
                )
                .side(Side::Top)
                .align(Align::Center)
                .width(144.)
                .max_height(240.)
                .label(t("status_bar.timezone", cx))
                .radio_group(
                    timezone_labels().iter().cloned(),
                    Some((offset + 12) as usize),
                    move |chosen, _, cx| {
                        set_clock_timezone(&session, index, chosen as i32 - 12, cx)
                    },
                )
                .into_any_element()
            })
            .collect()
    }

    /// `AppUptimeSegment`.
    fn uptime_segment(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let value = format_app_uptime(now_ms() - app_started_ms());
        let seg = plain_segment(
            "sb-uptime",
            None,
            t("status_bar.app_uptime_short", cx),
            p.get("muted-foreground"),
            Some(value.into()),
            false,
            &p,
        );
        let tip = t("status_bar.app_uptime", cx);
        with_tooltip("sb-uptime", seg, move |_, _| {
            tip_column().child(tip.clone()).into_any_element()
        })
    }

    /// `NowPlayingSegment`: the track the world's video player plays
    /// (`ancillary.nowPlaying`); a click opens it, a right click copies the
    /// link. The tooltip shows the track's thumbnail.
    fn now_playing_segment(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = theme(cx).palette().clone();
        let np = self.session.read(cx).ancillary.get("nowPlaying").cloned()?;
        let text = |k: &str| {
            np.get(k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let url = text("url")?;
        let name = text("name");
        let display_name = text("displayName");
        let thumbnail = text("thumbnailUrl");
        let paused = np.get("paused").and_then(Value::as_bool).unwrap_or(false);
        let progress = now_playing_progress(&np, now_ms());
        let lead = icon(
            if paused { "pause" } else { "music" },
            12.,
            p.get("content-tertiary"),
        )
        .into_any_element();
        let value: SharedString = name.clone().unwrap_or_else(|| url.clone()).into();
        let seg = plain_segment(
            "sb-now-playing",
            Some(lead),
            t("status_bar.now_playing", cx),
            p.get("content-tertiary"),
            Some(value),
            true,
            &p,
        )
        .max_w(px(384.))
        .overflow_hidden()
        .children(progress.map(|progress| {
            div()
                .flex_none()
                .text_color(p.get("muted-foreground"))
                .child(progress)
        }))
        .on_click({
            let url = url.clone();
            move |_, _, cx| {
                if let Err(error) = vrcx_0_host_desktop::shell_actions::open_link(&url) {
                    let message = error.to_string();
                    let title = if message.trim().is_empty() {
                        t(
                            "component.app_status_bar.toast.failed_to_open_media_link",
                            cx,
                        )
                        .to_string()
                    } else {
                        message
                    };
                    crate::entity::actions::toast(ToastKind::Error, title, cx);
                }
            }
        })
        .on_mouse_down(gpui::MouseButton::Right, {
            let url = url.clone();
            move |_, _, cx| {
                cx.stop_propagation();
                let done = t("component.app_status_bar.toast.media_link_copied", cx);
                crate::entity::actions::copy_text(&url, done, cx);
            }
        });
        let hint = t("status_bar.now_playing_hint", cx);
        Some(with_tooltip("sb-now-playing", seg, move |_, cx| {
            let muted = theme(cx).palette().get("muted-foreground");
            tip_column()
                // `FadeInImage className="mb-1 aspect-video w-full rounded-sm"`.
                .children(thumbnail.clone().map(|src| {
                    div()
                        .mb(px(4.))
                        .w(px(288.))
                        .h(px(162.))
                        .flex_none()
                        .overflow_hidden()
                        .rounded(px(2.))
                        .child(
                            vrcx_0_native_kit::images::RemoteImage::new(src)
                                .size_hint(288.)
                                .rounded(2.),
                        )
                }))
                .children(
                    name.clone()
                        .filter(|name| *name != url)
                        .map(|name| div().font_weight(FontWeight::MEDIUM).child(name)),
                )
                .children(display_name.clone().map(|n| tip_muted(n, muted)))
                .child(tip_muted(url.clone(), muted))
                .child(tip_muted(hint.clone(), muted))
                .into_any_element()
        }))
    }

    /// `DataDirMigrationSegment`, `ProfileBackupSegment`,
    /// `WorldCollectionImportSegment`, `FriendProfileLoadSegment` and
    /// `MutualGraphSegment`: shown while their task runs or failed.
    fn background_task_segments(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let destructive = p.get("destructive");
        let tasks = crate::platform::background_tasks::snapshot();
        let (anc, user_id) = {
            let s = self.session.read(cx);
            (
                picked(
                    &s.ancillary,
                    &["friendProfileLoadStatus", "mutualGraphFetchStatus"],
                ),
                s.user_id.to_string(),
            )
        };
        let mut out = Vec::new();
        let mut push = |id: &'static str,
                        label: SharedString,
                        color: Hsla,
                        value: Option<SharedString>,
                        tooltip: Option<SharedString>,
                        on_click: Option<ClickHandler>| {
            let clickable = on_click.is_some();
            let mut seg = plain_segment(id, None, label, color, value, clickable, &p);
            if let Some(on_click) = on_click {
                seg = seg.on_click(move |_, window, cx| on_click(window, cx));
            }
            out.push(match tooltip {
                Some(tip) => with_tooltip(id, seg, move |_, _| {
                    tip_column().child(tip.clone()).into_any_element()
                }),
                None => seg.into_any_element(),
            });
        };
        let percent = |value: Option<u64>| value.map(|v| SharedString::from(format!("{v}%")));

        let data_dir = &tasks.data_dir;
        if data_dir.visible() {
            let error = data_dir.state == "error";
            let label = if error {
                t("data_dir_migration.error_short", cx)
            } else {
                t(
                    &format!(
                        "data_dir_migration.phase.{}",
                        data_dir.phase.as_deref().unwrap_or("preparing")
                    ),
                    cx,
                )
            };
            let tooltip = data_dir
                .error_code
                .as_ref()
                .map(|code| t(&format!("data_dir_migration.error.{code}"), cx));
            push(
                "sb-data-dir",
                label,
                if error { destructive } else { muted },
                percent(data_dir.percent),
                tooltip,
                None,
            );
        }

        let backup = &tasks.backup;
        if backup.state != "idle" && !backup.state.is_empty() {
            let failed = backup.failed();
            let value = if backup.state == "running" {
                percent(backup.percent)
            } else {
                None
            };
            let tooltip = backup
                .error_code
                .as_deref()
                .map(|code| t(backup_error_key(code), cx));
            let session = self.session.clone();
            push(
                "sb-profile-backup",
                t(backup_label_key(backup), cx),
                if failed { destructive } else { muted },
                value,
                tooltip,
                failed.then(|| {
                    Box::new(move |window: &mut Window, cx: &mut App| {
                        crate::dialogs::tools::open_dialog(&session, "profile-backup", window, cx);
                    }) as Box<dyn Fn(&mut Window, &mut App)>
                }),
            );
        }

        if tasks.collection.active {
            push(
                "sb-collection-import",
                t_with(
                    "status_bar.world_collection_importing",
                    &[
                        ("progress", tasks.collection.progress.to_string()),
                        ("total", tasks.collection.total.to_string()),
                    ],
                    cx,
                ),
                muted,
                None,
                None,
                None,
            );
        }

        if let Some(load) = anc.get("friendProfileLoadStatus") {
            let status = load.get("status").and_then(Value::as_str).unwrap_or("");
            if friend_profile_visible(status) {
                let n = |k: &str| load.get(k).and_then(Value::as_u64).unwrap_or(0);
                let (processed, total) = (n("processed"), n("total"));
                let (label_key, tip_key) = match status {
                    "cancelling" => (
                        "view.friend_list.description.cancelling",
                        "view.friend_list.description.cancelling",
                    ),
                    "cancelled" => (
                        "view.friend_list.loading.loading_friend_details",
                        "view.friend_list.success.friend_detail_loading_cancelled",
                    ),
                    _ => (
                        "view.friend_list.loading.loading_friend_details",
                        "view.friend_list.loading.loading_friend_details",
                    ),
                };
                push(
                    "sb-friend-load",
                    t(label_key, cx),
                    muted,
                    (total > 0).then(|| format!("{processed}/{total}").into()),
                    Some(t(tip_key, cx)),
                    // The chip opens the load progress dialog.
                    Some(Box::new({
                        let session = self.session.clone();
                        move |window: &mut Window, cx: &mut App| {
                            crate::friend_list::profile_load::open_dialog(&session, window, cx);
                        }
                    })),
                );
            }
        }

        if let Some(graph) = anc.get("mutualGraphFetchStatus") {
            let status = graph.get("status").and_then(Value::as_str).unwrap_or("");
            // `MutualGraphRunToasts`.
            let run_id = graph.get("runId").and_then(Value::as_u64).unwrap_or(0);
            let last_error = graph
                .get("lastError")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let toast = {
                let mut seen = MUTUAL_RUN_TOASTS.lock().unwrap_or_else(|e| e.into_inner());
                mutual_run_toast(&mut seen, run_id, status, &last_error)
            };
            if let Some((kind, key, text)) = toast {
                let title = match key {
                    Some(key) => t(key, cx).to_string(),
                    None => text,
                };
                let toaster = self.toaster.clone();
                cx.defer(move |cx| {
                    toaster.update(cx, |toaster, cx| {
                        toaster.show(ToastOptions::new(kind, title), cx);
                    });
                });
            }
            let owner = graph
                .get("ownerUserId")
                .and_then(Value::as_str)
                .unwrap_or("");
            if mutual_graph_visible(status, owner, &user_id) {
                let n = |k: &str| graph.get(k).and_then(Value::as_u64).unwrap_or(0);
                let (processed, total) = (n("processedFriends"), n("totalFriends"));
                let fetching = mutual_graph_fetching(status, processed, total);
                let tooltip = match status {
                    "error" => graph
                        .get("lastError")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|e| !e.is_empty())
                        .map(|e| SharedString::from(e.to_string()))
                        .unwrap_or_else(|| {
                            t("view.charts.toast.failed_to_fetch_mutual_friends_graph", cx)
                        }),
                    "cancelled" => t(
                        "view.charts.label.mutual_graph_fetch_cancelled_the_cached_graph_was_not_replaced",
                        cx,
                    ),
                    _ => t("status_bar.mutual_graph_progress", cx),
                };
                push(
                    "sb-mutual-graph",
                    t(
                        if fetching {
                            "status_bar.mutual_graph_fetching"
                        } else {
                            "status_bar.mutual_graph"
                        },
                        cx,
                    ),
                    muted,
                    (total > 0).then(|| format!("{processed}/{total}").into()),
                    Some(tooltip),
                    None,
                );
            }
        }
        out
    }
}

/// `updateClockTimezone`: stores one clock's offset and saves all three.
fn set_clock_timezone(session: &Entity<Session>, index: usize, offset: i32, cx: &mut App) {
    let offsets = {
        let mut state = CLOCKS.lock().unwrap_or_else(|e| e.into_inner());
        let mut offsets = state
            .offsets
            .unwrap_or_else(|| default_clocks(local_utc_hour()));
        offsets[index.min(2)] = normalize_utc_hour(f64::from(offset));
        state.offsets = Some(offsets);
        offsets
    };
    let json = Value::Array(
        offsets
            .iter()
            .map(|offset| serde_json::json!({ "offset": offset }))
            .collect(),
    )
    .to_string();
    session.update(cx, |s, cx| {
        s.set_config_or(
            vec![(CLOCKS_KEY, json)],
            "component.app_status_bar.toast.failed_to_save_status_bar_clocks",
            cx,
        );
        cx.notify();
    });
}

#[cfg(test)]
mod segment_tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn switching_is_offered_only_to_a_saved_other_account() {
        let saved = |id: &str, password: bool| vec![(id.to_string(), password)];
        assert_eq!(
            switch_target_of("usr_main", "usr_alt", saved("usr_alt", true)),
            Some("usr_alt".to_string())
        );
        assert_eq!(
            switch_target_of("usr_main", "usr_alt", saved("usr_main", true)),
            None
        );
        assert_eq!(
            switch_target_of("usr_main", "usr_alt", saved("usr_alt", false)),
            None
        );
        assert_eq!(
            switch_target_of("usr_main", "usr_main", saved("usr_main", true)),
            None
        );
    }

    #[test]
    fn the_sync_icon_blinks_then_shows_success_for_one_cycle() {
        assert_eq!(sync_phase("pulling", false, 0.), SyncPhase::Syncing);
        assert_eq!(sync_phase("writing", false, 5000.), SyncPhase::Syncing);
        assert_eq!(sync_phase("finished", true, 100.), SyncPhase::Success);
        assert_eq!(sync_phase("finished", true, 1300.), SyncPhase::Idle);
        // A finish nobody watched start does not animate.
        assert_eq!(sync_phase("finished", false, 0.), SyncPhase::Idle);
        assert_eq!(sync_phase("failed", true, 0.), SyncPhase::Idle);
    }

    #[test]
    fn clock_offsets_parse_like_the_web_app() {
        assert_eq!(parse_clock_offset(&json!({"offset": 9})), 9);
        assert_eq!(parse_clock_offset(&json!({"timezone": "UTC-5"})), -5);
        assert_eq!(parse_clock_offset(&json!("UTC+5:30")), 6);
        assert_eq!(parse_clock_offset(&json!("+3")), 3);
        assert_eq!(parse_clock_offset(&json!(99)), 14);
        assert_eq!(parse_clock_offset(&json!(-40)), -12);
        assert_eq!(parse_clock_offset(&json!("Asia/Tokyo")), 9);
        assert_eq!(parse_clock_offset(&json!("Not/AZone")), 0);
        assert_eq!(parse_clock_offset(&json!(null)), 0);
    }

    #[test]
    fn zone_names_resolve_to_their_current_offset() {
        let winter: jiff::Timestamp = "2024-01-15T12:00:00Z".parse().unwrap();
        let summer: jiff::Timestamp = "2024-07-15T12:00:00Z".parse().unwrap();
        let new_york = json!({"timezone": "America/New_York"});
        // DST aware.
        assert_eq!(parse_clock_offset_at(&new_york, winter), -5);
        assert_eq!(parse_clock_offset_at(&new_york, summer), -4);
        assert_eq!(parse_clock_offset_at(&json!("Europe/London"), winter), 0);
        assert_eq!(parse_clock_offset_at(&json!("Europe/London"), summer), 1);
        // GMT+5:30 rounds half up, like Math.round.
        assert_eq!(parse_clock_offset_at(&json!("Asia/Kolkata"), winter), 6);
        // GMT-3:30 is -3.5, which Math.round takes to -3.
        assert_eq!(
            parse_clock_offset_at(&json!("America/St_Johns"), winter),
            -3
        );
        // Past the clamp.
        assert_eq!(
            parse_clock_offset_at(&json!("Pacific/Kiritimati"), winter),
            14
        );
        assert_eq!(parse_clock_offset_at(&json!("Etc/UTC"), winter), 0);
        assert_eq!(parse_clock_offset_at(&json!("UTC+abc"), winter), 0);
    }

    #[test]
    fn picked_copies_only_the_keys_asked_for() {
        let anc = json!({ "nowPlaying": { "url": "a" }, "large": [1, 2, 3] });
        assert_eq!(
            picked(&anc, &["nowPlaying", "absent"]),
            json!({ "nowPlaying": { "url": "a" } })
        );
        assert_eq!(picked(&anc, &["absent"]), json!({}));
        assert_eq!(
            picked(&Value::Null, &["nowPlaying"]).get("nowPlaying"),
            None
        );
    }

    #[test]
    fn clocks_format_in_their_zone() {
        // 2024-01-01 23:30 UTC.
        let now = 1_704_151_800_000.;
        assert_eq!(format_clock(now, 0), "23:30 UTC+0");
        assert_eq!(format_clock(now, 9), "08:30 UTC+9");
        assert_eq!(format_clock(now, -5), "18:30 UTC-5");
        assert_eq!(format_utc_hour(20), "UTC+14");
        assert_eq!(timezone_labels().len(), 27);
    }

    #[test]
    fn saved_clocks_fill_over_the_defaults() {
        assert_eq!(default_clocks(2), [-5, 2, 0]);
        assert_eq!(default_clocks(-8), [9, -8, 0]);
        assert_eq!(parse_clocks("", 2), [-5, 2, 0]);
        assert_eq!(parse_clocks("[]", 2), [-5, 2, 0]);
        assert_eq!(parse_clocks(r#"[{"offset":3},{"offset":7}]"#, 2), [3, 7, 0]);
        // A saved 0 is falsy in the web app and keeps the default.
        assert_eq!(
            parse_clocks(r#"[0,{"offset":4},{"offset":-3}]"#, 2),
            [-5, 4, -3]
        );
    }

    #[test]
    fn uptime_does_not_wrap_the_hours() {
        assert_eq!(format_app_uptime(0.), "00:00:00");
        assert_eq!(format_app_uptime(3_725_000.), "01:02:05");
        assert_eq!(format_app_uptime(100. * 3_600_000.), "100:00:00");
        assert_eq!(format_app_uptime(-5.), "00:00:00");
    }

    #[test]
    fn the_proxy_indicator_follows_the_settings() {
        let off = proxy_indicator(false, "x", false);
        assert!(!off.active && off.tooltip_key == "status_bar.proxy_disabled");
        let issue = proxy_indicator(true, "x", true);
        assert!(issue.warning && issue.tooltip_key == "status_bar.proxy_network_issue");
        let direct = proxy_indicator(true, "  ", false);
        assert_eq!(direct.tooltip_key, "status_bar.proxy_enabled_direct");
        let server = proxy_indicator(true, " 127.0.0.1:7890 ", false);
        assert_eq!(server.server.as_deref(), Some("127.0.0.1:7890"));
        assert_eq!(server.tooltip_key, "status_bar.proxy_enabled_server");
    }

    #[test]
    fn offline_record_health_levels() {
        let probe = |v: Value| offline_health(&v, "usr_a");
        assert_eq!(probe(json!({"state":"notConfigured"})), None);
        assert_eq!(
            probe(json!({"state":"unreachable","message":"x"})),
            Some((HealthLevel::Error, "offline_record.health.unreachable"))
        );
        assert_eq!(
            probe(json!({"state":"badResponse"})),
            Some((HealthLevel::Warning, "offline_record.health.bad_response"))
        );
        let connected = |session: &str, account: &str| json!({"state":"connected","status":{"session":{"state":session},"accountId":account}});
        assert_eq!(
            probe(connected("recording", "usr_a")),
            Some((HealthLevel::Ok, "offline_record.health.recording"))
        );
        assert_eq!(
            probe(connected("recording", "usr_b")),
            Some((
                HealthLevel::Warning,
                "offline_record.health.account_mismatch"
            ))
        );
        assert_eq!(
            probe(connected("noCredentials", "usr_b")),
            Some((HealthLevel::Error, "offline_record.health.no_credentials"))
        );
    }

    #[test]
    fn the_offline_icon_follows_the_probe() {
        let user = "usr_a";
        assert_eq!(offline_indicator(None, user).0, "cloud-off");
        let none = json!({"state":"notConfigured"});
        assert_eq!(offline_indicator(Some(&none), user).0, "cloud-off");
        let ok = json!({"state":"connected","status":{"session":{"state":"recording"},"accountId":"usr_a"}});
        assert_eq!(offline_indicator(Some(&ok), user).0, "cloud");
        let down = json!({"state":"unreachable","message":""});
        let (icon, level, _) = offline_indicator(Some(&down), user);
        assert_eq!(
            (icon, level),
            ("cloud-exclamation-point", HealthLevel::Error)
        );
        let signed_out =
            json!({"state":"connected","status":{"session":{"state":"noCredentials"}}});
        assert_eq!(offline_indicator(Some(&signed_out), user).0, "cloud-off");
    }

    #[test]
    fn task_segment_visibility() {
        assert!(friend_profile_visible("completed"));
        assert!(!friend_profile_visible("idle"));
        assert!(mutual_graph_visible("error", "", "usr_a"));
        assert!(mutual_graph_visible("running", "usr_a", "usr_a"));
        assert!(!mutual_graph_visible("running", "usr_b", "usr_a"));
        assert!(!mutual_graph_visible("idle", "", "usr_a"));
        assert!(mutual_graph_fetching("completed", 5, 5));
        assert!(!mutual_graph_fetching("completed", 3, 5));
        assert!(mutual_graph_fetching("cancelling", 0, 0));
    }

    #[test]
    fn a_run_seen_running_toasts_once() {
        let mut seen = (0, 0);
        assert!(mutual_run_toast(&mut seen, 0, "completed", "").is_none());
        // Not seen running: no toast.
        assert!(mutual_run_toast(&mut seen, 4, "completed", "").is_none());
        assert!(mutual_run_toast(&mut seen, 5, "running", "").is_none());
        let toast = mutual_run_toast(&mut seen, 5, "completed", "").unwrap();
        assert_eq!(
            toast.1,
            Some("view.charts.success.mutual_friends_graph_refreshed")
        );
        assert!(mutual_run_toast(&mut seen, 5, "completed", "").is_none());
        assert!(mutual_run_toast(&mut seen, 6, "cancelling", "").is_none());
        let error = mutual_run_toast(&mut seen, 6, "error", "boom").unwrap();
        assert_eq!((error.1, error.2.as_str()), (None, "boom"));
    }

    #[test]
    fn backup_labels_follow_the_phase() {
        use crate::platform::background_tasks::BackupStatus;
        let status = |v: Value| BackupStatus::from_value(&v);
        assert_eq!(
            backup_label_key(&status(json!({"state":"running","phase":"deliver"}))),
            "profile_backup.phase_finalize"
        );
        assert_eq!(
            backup_label_key(&status(
                json!({"state":"running","phase":"deliver","percent":3})
            )),
            "profile_backup.phase_deliver"
        );
        assert_eq!(
            backup_label_key(&status(json!({"state":"running","kind":"auto"}))),
            "profile_backup.automatic_running"
        );
        assert_eq!(
            backup_label_key(&status(json!({"state":"retryable"}))),
            "profile_backup.retryable_short"
        );
        assert_eq!(backup_error_key("nope"), "profile_backup.error.unknown");
    }

    #[test]
    fn now_playing_counts_up_while_playing() {
        let np = json!({"length": 200, "position": 10, "paused": false,
            "startedAt": "2024-01-01T00:00:00Z"});
        let start = 1_704_067_200_000.;
        assert_eq!(
            now_playing_progress(&np, start + 5_000.).as_deref(),
            Some("00:15 / 03:20")
        );
        // Clamped to the length.
        assert_eq!(
            now_playing_progress(&np, start + 999_000.).as_deref(),
            Some("03:20 / 03:20")
        );
        let paused = json!({"length": 200, "position": 10, "paused": true,
            "startedAt": "2024-01-01T00:00:00Z"});
        assert_eq!(
            now_playing_progress(&paused, start + 50_000.).as_deref(),
            Some("00:10 / 03:20")
        );
        assert_eq!(now_playing_progress(&json!({"length": 0}), 0.), None);
        assert!(now_playing_running(
            &json!({"nowPlaying": {"url":"u","startedAt":"s","length":9}})
        ));
        assert!(!now_playing_running(
            &json!({"nowPlaying": {"url":"u","length":9}})
        ));
    }
}
