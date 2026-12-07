//! `AppStatusBar`: the status bar under the shell, its right-click menu
//! (`StatusBarContextMenuContent`) and the zoom segment (`ZoomSegment`,
//! `useAppZoomShortcuts`).

use std::time::Duration;

use gpui::{anchored, deferred, point, Anchor, BoxShadow, Keystroke};
use serde_json::{Map, Value};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t_with;
use vrcx_0_native_kit::overlay::{popover_header, ContextMenu, MenuEntry, SubMenu};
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
        let s = self.session.read(cx);
        let servers_issue = !s.vrc_indicator.is_empty() && s.vrc_indicator != "none";
        let servers_major = matches!(s.vrc_indicator.as_str(), "major" | "critical");
        // Instance queue and now playing are not built yet.
        let left = [
            shown("servers").then(|| {
                segment(
                    "sb-servers",
                    t("status_bar.servers", cx),
                    dot(!servers_issue, servers_issue.then_some(servers_major), &p),
                    &p,
                )
            }),
            shown("ws").then(|| {
                segment(
                    "sb-ws",
                    t("status_bar.realtime_connection", cx),
                    dot(s.ws_connected, None, &p),
                    &p,
                )
            }),
            shown("vrchat").then(|| {
                segment(
                    "sb-vrchat",
                    "VRChat".into(),
                    dot(s.game_running, None, &p),
                    &p,
                )
            }),
            shown("steamvr").then(|| {
                segment(
                    "sb-steamvr",
                    "SteamVR".into(),
                    dot(s.steamvr_running, None, &p),
                    &p,
                )
            }),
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
