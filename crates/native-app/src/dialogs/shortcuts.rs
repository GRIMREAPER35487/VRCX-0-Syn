//! The keyboard shortcut surfaces: `KeyboardShortcutsDialog` (the Help menu's
//! "Keyboard Shortcuts" sheet, toggled by Mod+/), `KeyboardShortcut` /
//! `ShortcutKey` (the key caps), `ShortcutHintPanel` (the hold-Mod hints of
//! the collapsed nav) and `shortcutRegistry`'s help groups.
//!
//! The sheet is drawn by [`host`] (the shell renders it once per frame, like
//! `entity::modal::modal_host`); [`toggle`] opens or closes it.

use gpui::{div, prelude::*, AnyElement, App, FontWeight, Global, SharedString, Window};
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::overlay::{ring_shadow_md, DialogHandle};
use vrcx_0_native_kit::panels::Sheet;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, radius_sm, text, text_features, theme};
use vrcx_0_runtime_host_desktop::tray_shortcut::TrayShortcutStatus;

use crate::platform::tray_shortcut;

/// `SHORTCUT_DIGIT_RANGE_KEY`.
const DIGIT_RANGE: &str = "1\u{2013}9";

/// One row of the help sheet (`ShortcutHelpItem`): a label key and the keys
/// (`Mod` stands for the primary modifier).
struct HelpItem {
    label_key: &'static str,
    keys: &'static [&'static str],
}

/// A `ShortcutHelpGroup` of `buildShortcutHelpGroups(SHORTCUT_REGISTRY)`.
struct HelpGroup {
    title_key: &'static str,
    items: &'static [HelpItem],
}

/// `SHORTCUT_GROUPS`, in `SHORTCUT_GROUP_ORDER`.
const GROUPS: &[HelpGroup] = &[
    HelpGroup {
        title_key: "shortcuts.group.general",
        items: &[
            HelpItem {
                label_key: "app_menu.quick_search",
                keys: &["Mod", "K"],
            },
            HelpItem {
                label_key: "app_menu.settings",
                keys: &["Mod", ","],
            },
            HelpItem {
                label_key: "prompt.direct_access_omni.header",
                keys: &["Mod", "D"],
            },
            HelpItem {
                label_key: "app_menu.keyboard_shortcuts",
                keys: &["Mod", "/"],
            },
            HelpItem {
                label_key: "shortcuts.toggle_theme_safe_mode",
                keys: &["Mod", "Alt", "Shift", "T"],
            },
            HelpItem {
                label_key: "shortcuts.hold_for_hints",
                keys: &["Mod"],
            },
        ],
    },
    HelpGroup {
        title_key: "shortcuts.group.layout",
        items: &[
            HelpItem {
                label_key: "shortcuts.navigation_items",
                keys: &["Mod", DIGIT_RANGE],
            },
            HelpItem {
                label_key: "nav_tooltip.collapse_nav",
                keys: &["Mod", "B"],
            },
            HelpItem {
                label_key: "app_menu.hide_friends_sidebar",
                keys: &["Mod", "Shift", "B"],
            },
            HelpItem {
                label_key: "app_menu.zoom_in",
                keys: &["Mod", "="],
            },
            HelpItem {
                label_key: "app_menu.zoom_out",
                keys: &["Mod", "-"],
            },
            HelpItem {
                label_key: "app_menu.reset_zoom",
                keys: &["Mod", "0"],
            },
        ],
    },
    HelpGroup {
        title_key: "shortcuts.group.pagination",
        items: &[
            HelpItem {
                label_key: "table.pagination.previous",
                keys: &["ArrowLeft"],
            },
            HelpItem {
                label_key: "table.pagination.next",
                keys: &["ArrowRight"],
            },
        ],
    },
    HelpGroup {
        title_key: "shortcuts.group.screenshots",
        items: &[
            HelpItem {
                label_key: "message.image.previous",
                keys: &["ArrowLeft"],
            },
            HelpItem {
                label_key: "message.image.next",
                keys: &["ArrowRight"],
            },
            HelpItem {
                label_key: "shortcuts.toggle_details",
                keys: &["I"],
            },
            HelpItem {
                label_key: "dialog.screenshot_metadata.fullscreen",
                keys: &["Space"],
            },
            HelpItem {
                label_key: "shortcuts.toggle_favorite",
                keys: &["F"],
            },
            HelpItem {
                label_key: "dialog.screenshot_metadata.copy_image",
                keys: &["Mod", "C"],
            },
            HelpItem {
                label_key: "dialog.screenshot_metadata.delete_file",
                keys: &["Delete"],
            },
        ],
    },
    HelpGroup {
        title_key: "shortcuts.group.image_viewer",
        items: &[
            HelpItem {
                label_key: "message.image.zoom_in",
                keys: &["+"],
            },
            HelpItem {
                label_key: "message.image.zoom_out",
                keys: &["-"],
            },
            HelpItem {
                label_key: "message.image.rotate_clockwise",
                keys: &["R"],
            },
            HelpItem {
                label_key: "message.image.reset",
                keys: &["0"],
            },
            HelpItem {
                label_key: "message.image.close",
                keys: &["Escape"],
            },
        ],
    },
    HelpGroup {
        title_key: "shortcuts.group.selection",
        items: &[HelpItem {
            label_key: "shortcuts.clear_selection",
            keys: &["Escape"],
        }],
    },
    HelpGroup {
        title_key: "shortcuts.group.gallery_inventory",
        items: &[HelpItem {
            label_key: "dialog.gallery_icons.paste_upload",
            keys: &["Mod", "V"],
        }],
    },
];

/// The primary modifier's key in the help (`isMacHost ? 'Meta' : 'Mod'`).
fn primary_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "Meta"
    } else {
        "Mod"
    }
}

/// `KEY_LABELS`.
fn key_label(key: &str) -> SharedString {
    let label = match key {
        "ArrowLeft" => "\u{2190}",
        "ArrowRight" => "\u{2192}",
        "ArrowUp" => "\u{2191}",
        "ArrowDown" => "\u{2193}",
        "Meta" => "\u{2318}",
        "Mod" | "Control" => "Ctrl",
        "Escape" => "Esc",
        other => return other.to_string().into(),
    };
    label.into()
}

/// The tray shortcut's keys (with "Not active" unless it is registered), or
/// that there is none.
fn tray_binding(cx: &App) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    let note = |key: &str| {
        div()
            .flex_none()
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .text_color(muted)
            .child(t(key, cx))
    };
    let snapshot = tray_shortcut::snapshot();
    let Some(binding) = snapshot.as_ref().and_then(|s| s.binding.as_ref()) else {
        return note(match snapshot {
            Some(_) => "shortcuts.tray.unset",
            None => "common.loading",
        })
        .into_any_element();
    };
    let keys = tray_shortcut::shortcut_keys(binding);
    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    let active = snapshot
        .as_ref()
        .is_some_and(|s| s.status == TrayShortcutStatus::Active);
    div()
        .flex()
        .flex_col()
        .flex_none()
        .items_end()
        .gap(px(4.))
        .child(keyboard_shortcut(&keys, cx))
        .when(!active, |el| el.child(note("shortcuts.tray.inactive")))
        .into_any_element()
}

/// `KeyboardShortcut`: the keys as `kbd` caps (`h-5 min-w-5 rounded-sm px-1
/// bg-muted text-xs font-medium`) with 4px between them.
fn keyboard_shortcut(keys: &[&str], cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .children(keys.iter().filter(|k| !k.is_empty()).map(|key| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .h(px(20.))
                .min_w(px(20.))
                .px(px(4.))
                .rounded(radius_sm())
                .bg(p.get("muted"))
                .text_color(p.get("muted-foreground"))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .font_weight(FontWeight::MEDIUM)
                .child(key_label(key))
        }))
        .into_any_element()
}

/// `ShortcutKey`: a hint key cap (`bg-muted/80 text-foreground h-5 min-w-5
/// rounded px-1 text-[11px] leading-5 tabular-nums`).
pub fn shortcut_key(label: impl Into<SharedString>, cx: &App) -> gpui::Div {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(20.))
        .min_w(px(20.))
        .px(px(4.))
        .rounded(px(4.))
        .bg(p.alpha("muted", 80.))
        .text_color(p.get("foreground"))
        .text_size(px(11.))
        .line_height(px(20.))
        .font_weight(FontWeight::MEDIUM)
        .font_features(text_features(&["tnum"]))
        .child(label.into())
}

/// A `ShortcutHintItem`: an icon (a kit glyph name), its label and keys.
pub struct HintItem {
    pub icon: String,
    pub label: SharedString,
    pub keys: SharedString,
}

/// `ShortcutHintPanel`: a floating `w-64` panel of the groups, a border
/// between them. `None` when every group is empty.
pub fn hint_panel(
    groups: Vec<Vec<HintItem>>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let groups: Vec<Vec<HintItem>> = groups.into_iter().filter(|g| !g.is_empty()).collect();
    if groups.is_empty() {
        return None;
    }
    let p = theme(cx).palette().clone();
    let max_h = (css(window.viewport_size().height) - 64.).max(120.);
    Some(
        div()
            .id("shortcut-hint-panel")
            .w(px(256.))
            .max_h(px(max_h))
            .smooth_scroll_y(window, cx)
            .p(px(6.))
            .rounded(radius_lg())
            .bg(p.alpha("popover", 95.))
            .text_color(p.get("popover-foreground"))
            .shadow(ring_shadow_md(&p, true))
            .children(groups.into_iter().enumerate().map(|(index, group)| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .when(index > 0, |el| {
                        el.mt(px(4.))
                            .pt(px(4.))
                            .border_t_1()
                            .border_color(p.get("border"))
                    })
                    .children(group.into_iter().map(|item| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .min_h(px(28.))
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(radius_md())
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .justify_center()
                                    .size(px(16.))
                                    .child(icon(&item.icon, 14., p.get("muted-foreground"))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(px(text::XS))
                                    .line_height(px(text::XS_LINE))
                                    .child(item.label),
                            )
                            .child(shortcut_key(item.keys, cx))
                    }))
            }))
            .into_any_element(),
    )
}

/// `toggleCommunityThemeLayersSuppressed`'s state: the community theme and
/// custom CSS layers are off for this session (theme safe mode).
#[derive(Default)]
struct ThemeSafeMode(bool);

impl Global for ThemeSafeMode {}

/// Whether theme safe mode is on. The theme applier leaves the community
/// theme and the custom CSS out while it is.
pub fn theme_safe_mode(cx: &App) -> bool {
    cx.try_global::<ThemeSafeMode>().is_some_and(|mode| mode.0)
}

/// The `theme-safe-mode` shortcut (Mod+Alt+Shift+T): flips the mode, shows
/// the toast and returns whether it is on now.
pub fn toggle_theme_safe_mode(cx: &mut App) -> bool {
    let on = !theme_safe_mode(cx);
    cx.set_global(ThemeSafeMode(on));
    let key = if on {
        "shortcuts.theme_safe_mode_on"
    } else {
        "shortcuts.theme_safe_mode_off"
    };
    let title = t(key, cx);
    crate::entity::actions::toast(vrcx_0_native_kit::panels::ToastKind::Info, title, cx);
    crate::themes::apply::reapply(cx);
    cx.refresh_windows();
    on
}

/// The open sheet's handle, while it is open.
#[derive(Default)]
struct SheetHost {
    handle: Option<DialogHandle>,
}

impl Global for SheetHost {}

/// `setSystemHostOpen('keyboardShortcutsOpen', !open)`.
pub fn toggle(window: &mut Window, cx: &mut App) {
    let open = cx
        .try_global::<SheetHost>()
        .and_then(|host| host.handle.clone())
        .filter(DialogHandle::is_open);
    match open {
        Some(handle) => handle.close(window, cx),
        None => {
            cx.default_global::<SheetHost>().handle = Some(DialogHandle::new(true));
            window.refresh();
        }
    }
}

/// Closes the sheet if it is open (the harness, between cases).
#[cfg(feature = "harness")]
pub fn close(window: &mut Window, cx: &mut App) {
    if let Some(handle) = cx
        .try_global::<SheetHost>()
        .and_then(|host| host.handle.clone())
        .filter(DialogHandle::is_open)
    {
        handle.close(window, cx);
    }
}

/// `KeyboardShortcutsDialog`'s sheet (a right side sheet, closed by Escape,
/// its close button or a press on the backdrop).
pub fn host(cx: &mut App) -> Option<AnyElement> {
    let handle = cx
        .try_global::<SheetHost>()
        .and_then(|host| host.handle.clone())?;
    if !handle.is_open() {
        cx.default_global::<SheetHost>().handle = None;
        return None;
    }
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let modifier = primary_key();
    let heading = |title: SharedString| {
        div()
            .mb(px(8.))
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .font_weight(FontWeight::MEDIUM)
            .text_color(muted)
            .child(title.to_uppercase())
    };
    let row = |label: SharedString, trailing: AnyElement| {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .min_h(px(32.))
            .py(px(6.))
            .text_size(px(text::SM))
            .line_height(px(text::SM_LINE))
            .child(
                div()
                    .min_w(px(0.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(label),
            )
            .child(trailing)
    };

    let mut sections: Vec<AnyElement> = Vec::new();
    // `platform === 'windows'`: the tray shortcut.
    if cfg!(windows) {
        sections.push(
            div()
                .child(heading(t("shortcuts.tray.global", cx)))
                .child(row(t("shortcuts.tray.title", cx), tray_binding(cx)))
                .into_any_element(),
        );
    }
    for group in GROUPS {
        let rows = group.items.iter().map(|item| {
            let keys: Vec<&str> = item
                .keys
                .iter()
                .map(|key| if *key == "Mod" { modifier } else { *key })
                .collect();
            row(t(item.label_key, cx), keyboard_shortcut(&keys, cx))
        });
        sections.push(
            div()
                .child(heading(t(group.title_key, cx)))
                .child(div().flex().flex_col().children(rows))
                .into_any_element(),
        );
    }
    let body = div().flex().flex_col().gap(px(24.)).children(sections);
    Some(
        Sheet::new(&handle, t("shortcuts.title", cx))
            .inset()
            .body(body)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_groups_match_the_registry() {
        let titles: Vec<&str> = GROUPS.iter().map(|g| g.title_key).collect();
        assert_eq!(
            titles,
            [
                "shortcuts.group.general",
                "shortcuts.group.layout",
                "shortcuts.group.pagination",
                "shortcuts.group.screenshots",
                "shortcuts.group.image_viewer",
                "shortcuts.group.selection",
                "shortcuts.group.gallery_inventory",
            ]
        );
        // The zoom-in "+" alias has no label, so it is not listed.
        assert_eq!(GROUPS[1].items.len(), 6);
        assert_eq!(GROUPS[0].items[3].keys, ["Mod", "/"]);
    }

    #[test]
    fn key_labels() {
        assert_eq!(key_label("Mod"), "Ctrl");
        assert_eq!(key_label("Meta"), "\u{2318}");
        assert_eq!(key_label("Escape"), "Esc");
        assert_eq!(key_label("ArrowLeft"), "\u{2190}");
        assert_eq!(key_label("K"), "K");
    }
}
