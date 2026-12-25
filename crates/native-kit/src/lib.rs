//! VRCX-0's UI kit for a native (GPUI) UI, styled to match the WebView app.
//!
//! Colours come from `assets/vrcx-0-colors.json`, exported from the real
//! components (`/kit-gallery.html` in the web app). Components follow
//! `src/ui/shadcn` class by class. Text editing comes from gpui-component.
//! Run `cargo run -p vrcx-0-native-kit --bin kit-gallery` to see them.

pub mod calendar;
pub mod chat;
pub mod chips_combobox;
pub mod code;
pub mod color_picker;
pub mod components;
pub mod data_table;
pub mod date_range_filter;
pub mod date_time_input;
pub mod date_time_range;
pub mod dates;
pub mod entity_dialog;
pub mod extras;
pub mod fonts;
pub mod forms;
pub mod i18n;
pub mod icons;
pub mod idle;
pub mod images;
pub mod input;
pub mod layout;
pub mod overlay;
pub mod page;
pub mod panels;
pub mod qr;
pub mod scale;
mod scoped;
pub mod sidebar;
pub mod sidebar_list;
pub mod smooth_scroll;
pub mod sortable;
pub mod theme;
pub mod tile;
pub mod timeline;
pub mod virtual_list;

use std::borrow::Cow;

use gpui::{App, AssetSource, SharedString};

pub use theme::{set_mode, theme, KitTheme, Mode, Palette};

/// Icons and anything gpui-component asks for.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(icons::get(path).map(Cow::Borrowed))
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
    overlay::init(cx);
    cx.set_global(KitTheme::load(mode));
    theme::apply_component_theme(None, cx);
}
