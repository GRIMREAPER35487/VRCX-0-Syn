//! VRCX-0's colours, read from `assets/vrcx-0-colors.json`: the exact values
//! the WebView paints, exported from the web gallery (`/kit-gallery.html`,
//! `exportNativeTheme()`).

use std::collections::HashMap;

use gpui::{px, App, Global, Hsla, Pixels, Window};
use serde::Deserialize;

const COLORS_JSON: &str = include_str!("../assets/vrcx-0-colors.json");

/// `--radius` (0.625rem at 16px) and the Tailwind scale built on it.
pub const RADIUS: f32 = 10.;

pub fn radius_sm() -> Pixels {
    px(RADIUS - 4.)
}
pub fn radius_md() -> Pixels {
    px(RADIUS - 2.)
}
pub fn radius_lg() -> Pixels {
    px(RADIUS)
}
pub fn radius_xl() -> Pixels {
    px(RADIUS + 4.)
}

/// Font sizes as the app sets them (`text-xs` is 13px in VRCX-0, not 12px).
pub mod text {
    pub const XS: f32 = 13.;
    pub const XS_LINE: f32 = 18.;
    pub const SM: f32 = 14.;
    pub const SM_LINE: f32 = 20.;
    pub const BASE: f32 = 16.;
    pub const BASE_LINE: f32 = 24.;
}

pub const FONT: &str = "Geist";

/// OpenType features for UI text: kerning (Chrome's default; GPUI's
/// DirectWrite path leaves it off, which makes text 1-3% wider), plus any
/// `extra` such as `tnum`. Set it on the window's root element
/// (`.font_features(text_features(&[]))`) so all text inherits it.
pub fn text_features(extra: &[&str]) -> gpui::FontFeatures {
    let mut list = vec![("kern".to_string(), 1)];
    list.extend(extra.iter().map(|tag| (tag.to_string(), 1)));
    gpui::FontFeatures(std::sync::Arc::new(list))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Light,
    Dark,
}

#[derive(Clone, Debug, Default)]
pub struct Palette(HashMap<String, Hsla>);

impl Palette {
    /// A colour by its CSS variable name without `--` (`"primary"`), or a
    /// derived entry from the export (`"primary/80"`).
    pub fn get(&self, name: &str) -> Hsla {
        match self.0.get(name) {
            Some(color) => *color,
            None => {
                debug_assert!(false, "unknown colour {name}");
                gpui::red()
            }
        }
    }

    /// `name/NN` in Tailwind: the colour at NN% of its own alpha.
    pub fn alpha(&self, name: &str, percent: f32) -> Hsla {
        let mut color = self.get(name);
        color.a *= percent / 100.;
        color
    }
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0., 1.);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1. / 2.4) - 0.055
    }
}

fn to_oklab(color: Hsla) -> [f32; 4] {
    let rgba = gpui::Rgba::from(color);
    let (r, g, b) = (
        srgb_to_linear(rgba.r),
        srgb_to_linear(rgba.g),
        srgb_to_linear(rgba.b),
    );
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
        rgba.a,
    ]
}

fn from_oklab([lightness, a, b, alpha]: [f32; 4]) -> Hsla {
    let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    gpui::Rgba {
        r: linear_to_srgb(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s),
        g: linear_to_srgb(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s),
        b: linear_to_srgb(-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s),
        a: alpha,
    }
    .into()
}

/// `color-mix(in oklch, a percent%, b)`, mixed in OKLab: the same result
/// where `a` is a grey such as `foreground` (its hue is missing, so the mix
/// takes `b`'s), which is how VRCX-0's styles use it.
pub fn mix(a: Hsla, percent: f32, b: Hsla) -> Hsla {
    let (x, y) = (to_oklab(a), to_oklab(b));
    let t = percent / 100.;
    from_oklab(std::array::from_fn(|i| x[i] * t + y[i] * (1. - t)))
}

#[derive(Deserialize)]
struct ColorsFile {
    light: HashMap<String, String>,
    dark: HashMap<String, String>,
}

fn parse_hex(hex: &str) -> Option<Hsla> {
    let digits = hex.strip_prefix('#')?;
    let value = u32::from_str_radix(digits, 16).ok()?;
    let rgba = match digits.len() {
        6 => (value << 8) | 0xff,
        8 => value,
        _ => return None,
    };
    Some(gpui::rgba(rgba).into())
}

fn palette(colors: &HashMap<String, String>) -> Palette {
    Palette(
        colors
            .iter()
            .filter_map(|(name, hex)| parse_hex(hex).map(|color| (name.clone(), color)))
            .collect(),
    )
}

pub struct KitTheme {
    pub mode: Mode,
    light: Palette,
    dark: Palette,
}

impl Global for KitTheme {}

impl KitTheme {
    pub fn load(mode: Mode) -> Self {
        let file: ColorsFile =
            serde_json::from_str(COLORS_JSON).expect("assets/vrcx-0-colors.json");
        Self {
            mode,
            light: palette(&file.light),
            dark: palette(&file.dark),
        }
    }

    pub fn palette(&self) -> &Palette {
        match self.mode {
            Mode::Light => &self.light,
            Mode::Dark => &self.dark,
        }
    }

    /// The dark palette whatever the mode: menus and the select list are
    /// always dark in VRCX-0 (`dark` on their popups).
    pub fn dark_palette(&self) -> &Palette {
        &self.dark
    }

    pub fn is_dark(&self) -> bool {
        self.mode == Mode::Dark
    }
}

/// The active theme.
pub fn theme(cx: &App) -> &KitTheme {
    cx.global::<KitTheme>()
}

/// Switches light/dark for the kit and for gpui-component (text inputs).
pub fn set_mode(mode: Mode, window: Option<&mut Window>, cx: &mut App) {
    cx.global_mut::<KitTheme>().mode = mode;
    apply_component_theme(window, cx);
}

/// Points gpui-component's theme at the same colours, for the parts the kit
/// takes from it (text editing: caret, selection, placeholder).
/// A CSS `box-shadow` blur radius as GPUI's: the browser blurs with a
/// Gaussian of half the radius, GPUI takes the deviation itself.
pub(crate) fn css_blur(radius: f32) -> gpui::Pixels {
    px(radius / 2.)
}

pub(crate) fn apply_component_theme(window: Option<&mut Window>, cx: &mut App) {
    let kit = theme(cx);
    let dark = kit.is_dark();
    let p = kit.palette().clone();
    gpui_component::Theme::change(
        if dark {
            gpui_component::ThemeMode::Dark
        } else {
            gpui_component::ThemeMode::Light
        },
        window,
        cx,
    );
    gpui_component::Theme::update(cx, |t| {
        t.font_family = FONT.into();
        // The rem size: gpui-component sizes text in rems, like Tailwind (16px).
        t.font_size = px(text::BASE);
        t.radius = radius_lg();
        t.radius_lg = radius_lg();
        t.shadow = false;
        let c = &mut t.colors;
        c.background = p.get("background");
        c.foreground = p.get("foreground");
        c.border = p.get("border");
        c.input = p.get("input");
        c.ring = p.get("ring");
        c.muted = p.get("muted");
        c.muted_foreground = p.get("muted-foreground");
        c.primary = p.get("primary");
        c.primary_foreground = p.get("primary-foreground");
        c.caret = p.get("foreground");
        // Chrome's own selection colour (the app sets no `::selection`):
        // measured over light and dark fields, `rgba(0, 65, 198, 0.8)`.
        c.selection = gpui::Hsla::from(gpui::Rgba {
            r: 0.,
            g: 65. / 255.,
            b: 198. / 255.,
            a: 0.8,
        });
        c.popover = p.get("popover");
        c.popover_foreground = p.get("popover-foreground");
        c.accent = p.get("accent");
        c.accent_foreground = p.get("accent-foreground");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_colour_in_the_export_parses() {
        let file: ColorsFile = serde_json::from_str(COLORS_JSON).unwrap();
        for (name, hex) in file.light.iter().chain(file.dark.iter()) {
            assert!(parse_hex(hex).is_some(), "{name} = {hex}");
        }
        assert_eq!(file.light.len(), file.dark.len());
    }

    #[test]
    fn hex_with_and_without_alpha() {
        let white = parse_hex("#ffffff").unwrap();
        assert_eq!(white.a, 1.);
        let faint = parse_hex("#0e0e0e12").unwrap();
        assert!((faint.a - 0x12 as f32 / 255.).abs() < 1e-4);
    }
}
