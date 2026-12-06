//! VRCX-0's UI kit for a native (GPUI) UI, styled to match the WebView app.
//!
//! Colours come from `assets/vrcx-0-colors.json`, exported from the real
//! components (`/kit-gallery.html` in the web app). Components follow
//! `src/ui/shadcn` class by class. Text editing comes from gpui-component.
//! Run `cargo run -p vrcx-0-native-kit --bin kit-gallery` to see them.

pub mod components;
pub mod data_table;
pub mod forms;
pub mod input;
pub mod layout;
pub mod overlay;
pub mod panels;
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
