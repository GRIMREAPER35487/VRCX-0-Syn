//! VRCX-0's UI kit for a native (GPUI) UI, styled to match the WebView app.
//!
//! Colours come from `assets/vrcx-0-colors.json`, exported from the real
//! components (`/kit-gallery.html` in the web app). Components follow
//! `src/ui/shadcn` class by class. Text editing comes from gpui-component.
//! Run `cargo run -p vrcx-0-native-kit --bin kit-gallery` to see them.

pub mod calendar;
pub mod chat;
pub mod code;
pub mod components;
pub mod data_table;
pub mod extras;
pub mod forms;
pub mod input;
pub mod layout;
pub mod overlay;
pub mod panels;
pub mod sidebar;
pub mod theme;

use std::borrow::Cow;

use gpui::{App, AssetSource, SharedString};

pub use theme::{set_mode, theme, KitTheme, Mode, Palette};

/// Icons and anything gpui-component asks for.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let bytes: Option<&'static [u8]> = match path {
            "icons/arrow-down.svg" => Some(include_bytes!("../assets/icons/arrow-down.svg")),
            "icons/arrow-up.svg" => Some(include_bytes!("../assets/icons/arrow-up.svg")),
            "icons/arrow-up-down.svg" => Some(include_bytes!("../assets/icons/arrow-up-down.svg")),
            "icons/chevron-left.svg" => Some(include_bytes!("../assets/icons/chevron-left.svg")),
            "icons/chevron-right.svg" => Some(include_bytes!("../assets/icons/chevron-right.svg")),
            "icons/calendar.svg" => Some(include_bytes!("../assets/icons/calendar.svg")),
            "icons/check.svg" => Some(include_bytes!("../assets/icons/check.svg")),
            "icons/chevron-down.svg" => Some(include_bytes!("../assets/icons/chevron-down.svg")),
            "icons/loader-circle.svg" => Some(include_bytes!("../assets/icons/loader-circle.svg")),
            "icons/grip-vertical.svg" => Some(include_bytes!("../assets/icons/grip-vertical.svg")),
            "icons/copy.svg" => Some(include_bytes!("../assets/icons/copy.svg")),
            "icons/minus.svg" => Some(include_bytes!("../assets/icons/minus.svg")),
            "icons/plus.svg" => Some(include_bytes!("../assets/icons/plus.svg")),
            "icons/search.svg" => Some(include_bytes!("../assets/icons/search.svg")),
            "icons/x.svg" => Some(include_bytes!("../assets/icons/x.svg")),
            "icons/circle-alert.svg" => Some(include_bytes!("../assets/icons/circle-alert.svg")),
            "icons/info.svg" => Some(include_bytes!("../assets/icons/info.svg")),
            "icons/circle-check.svg" => Some(include_bytes!("../assets/icons/circle-check.svg")),
            "icons/triangle-alert.svg" => {
                Some(include_bytes!("../assets/icons/triangle-alert.svg"))
            }
            "icons/ellipsis.svg" => Some(include_bytes!("../assets/icons/ellipsis.svg")),
            "icons/shield-question-mark.svg" => {
                Some(include_bytes!("../assets/icons/shield-question-mark.svg"))
            }
            "icons/calendar-range.svg" => {
                Some(include_bytes!("../assets/icons/calendar-range.svg"))
            }
            "icons/arrow-left.svg" => Some(include_bytes!("../assets/icons/arrow-left.svg")),
            "icons/rss.svg" => Some(include_bytes!("../assets/icons/rss.svg")),
            "icons/map-pin.svg" => Some(include_bytes!("../assets/icons/map-pin.svg")),
            "icons/history.svg" => Some(include_bytes!("../assets/icons/history.svg")),
            "icons/text-search.svg" => Some(include_bytes!("../assets/icons/text-search.svg")),
            "icons/gamepad-2.svg" => Some(include_bytes!("../assets/icons/gamepad-2.svg")),
            "icons/footprints.svg" => Some(include_bytes!("../assets/icons/footprints.svg")),
            "icons/star.svg" => Some(include_bytes!("../assets/icons/star.svg")),
            "icons/user-star.svg" => Some(include_bytes!("../assets/icons/user-star.svg")),
            "icons/users-round.svg" => Some(include_bytes!("../assets/icons/users-round.svg")),
            "icons/map-pinned.svg" => Some(include_bytes!("../assets/icons/map-pinned.svg")),
            "icons/person-standing.svg" => {
                Some(include_bytes!("../assets/icons/person-standing.svg"))
            }
            "icons/contact-round.svg" => Some(include_bytes!("../assets/icons/contact-round.svg")),
            "icons/logs.svg" => Some(include_bytes!("../assets/icons/logs.svg")),
            "icons/user-round-check.svg" => {
                Some(include_bytes!("../assets/icons/user-round-check.svg"))
            }
            "icons/shield-user.svg" => Some(include_bytes!("../assets/icons/shield-user.svg")),
            "icons/bell.svg" => Some(include_bytes!("../assets/icons/bell.svg")),
            "icons/activity.svg" => Some(include_bytes!("../assets/icons/activity.svg")),
            "icons/waypoints.svg" => Some(include_bytes!("../assets/icons/waypoints.svg")),
            "icons/wrench.svg" => Some(include_bytes!("../assets/icons/wrench.svg")),
            "icons/settings.svg" => Some(include_bytes!("../assets/icons/settings.svg")),
            "icons/panel-left.svg" => Some(include_bytes!("../assets/icons/panel-left.svg")),
            "icons/file-code.svg" => Some(include_bytes!("../assets/icons/file-code.svg")),
            "icons/terminal.svg" => Some(include_bytes!("../assets/icons/terminal.svg")),
            _ => None,
        };
        Ok(bytes.map(Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// Loads the fonts and theme. Call once at startup.
pub fn init(mode: Mode, cx: &mut App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/Geist-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Geist-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Geist-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Geist-Bold.ttf")),
    ];
    cx.text_system().add_fonts(fonts).expect("Geist fonts");
    gpui_component::init(cx);
    cx.set_global(KitTheme::load(mode));
    theme::apply_component_theme(None, cx);
}
