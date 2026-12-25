//! VRCX-0's colours, read from `assets/vrcx-0-colors.json`: the exact values
//! the WebView paints, exported from the web gallery (`/kit-gallery.html`,
//! `exportNativeTheme()`).

use std::collections::HashMap;
use std::sync::Arc;

use crate::scale::px;
use gpui::{App, Global, Hsla, Pixels, Window};
use serde::Deserialize;

const COLORS_JSON: &str = include_str!("../assets/vrcx-0-colors.json");

/// `--radius` (0.625rem at 16px): the default of [`radius`].
pub const RADIUS: f32 = 10.;

/// The current `--radius` in CSS pixels, as f32 bits ([`set_radius`]).
static RADIUS_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x4120_0000);

/// `--radius`: [`RADIUS`] unless a theme's CSS sets it (`set_radius`).
pub fn radius() -> f32 {
    f32::from_bits(RADIUS_BITS.load(std::sync::atomic::Ordering::Relaxed))
}

/// `calc(var(--radius) - 4px)`, never below 0.
pub fn radius_sm() -> Pixels {
    px((radius() - 4.).max(0.))
}
/// `calc(var(--radius) - 2px)`.
pub fn radius_md() -> Pixels {
    px((radius() - 2.).max(0.))
}
/// `var(--radius)`.
pub fn radius_lg() -> Pixels {
    px(radius())
}
/// `calc(var(--radius) + 4px)`.
pub fn radius_xl() -> Pixels {
    px(radius() + 4.)
}
/// `calc(var(--radius) * 1.8)`.
pub fn radius_2xl() -> Pixels {
    px(radius() * 1.8)
}
/// `calc(var(--radius) * 2.2)`.
pub fn radius_3xl() -> Pixels {
    px(radius() * 2.2)
}
/// `calc(var(--radius) * 2.6)`.
pub fn radius_4xl() -> Pixels {
    px(radius() * 2.6)
}

/// Sets `--radius` (CSS pixels, from a theme's CSS; [`RADIUS`] restores the
/// default) and repaints with it. Returns whether it changed. Every
/// `radius_*` reads it from then on, so views pick it up on their next
/// render.
pub fn set_radius(value: f32, cx: &mut App) -> bool {
    let value = if value.is_finite() {
        value.max(0.)
    } else {
        RADIUS
    };
    if (radius() - value).abs() < 1e-4 {
        return false;
    }
    RADIUS_BITS.store(value.to_bits(), std::sync::atomic::Ordering::Relaxed);
    if cx.has_global::<KitTheme>() {
        apply_component_theme(None, cx);
    }
    cx.refresh_windows();
    true
}

/// Size variables a theme's CSS sets (`--vrcx-0-table-row-height`,
/// `--vrcx-0-main-content-gutter`, ...), in CSS pixels, by variable name
/// without the leading `--`. Only the ones a theme changed are in it.
static METRICS: std::sync::RwLock<Option<HashMap<String, f32>>> = std::sync::RwLock::new(None);

/// The theme's value for the size variable `name` (`vrcx-0-table-row-height`),
/// or `default` (the `globals.css` value) when it does not set one. In CSS
/// pixels: wrap it in [`px`].
pub fn metric(name: &str, default: f32) -> f32 {
    METRICS
        .read()
        .ok()
        .and_then(|m| m.as_ref().and_then(|m| m.get(name).copied()))
        .unwrap_or(default)
}

/// Replaces the theme's size variables and repaints. Returns whether
/// anything changed.
pub fn set_metrics(values: HashMap<String, f32>, cx: &mut App) -> bool {
    let changed = {
        let current = METRICS.read().ok();
        let current = current.as_deref().and_then(Option::as_ref);
        match current {
            Some(old) => *old != values,
            None => !values.is_empty(),
        }
    };
    if !changed {
        return false;
    }
    if let Ok(mut slot) = METRICS.write() {
        *slot = (!values.is_empty()).then_some(values);
    }
    cx.refresh_windows();
    true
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

/// The bundled default font (the `geist` preset). The font in use is a
/// runtime value ([`font_family`], [`app_font`]), set with [`set_font_stack`]
/// from the font preferences; this is only its default.
pub const FONT: &str = "Geist";

/// The UI font and its fallbacks as the font preferences resolved them.
#[derive(Clone, Debug)]
struct FontStack {
    family: gpui::SharedString,
    fallbacks: Vec<String>,
}

static FONT_STACK: std::sync::RwLock<Option<FontStack>> = std::sync::RwLock::new(None);

fn stack() -> FontStack {
    FONT_STACK
        .read()
        .ok()
        .and_then(|s| s.clone())
        .unwrap_or(FontStack {
            family: FONT.into(),
            fallbacks: Vec::new(),
        })
}

/// The UI font family (`--vrcx-app-font-family`'s first usable entry):
/// [`FONT`] unless the font preferences chose another. Use it where the
/// kit used to write `.font_family(FONT)`.
pub fn font_family(_cx: &App) -> gpui::SharedString {
    stack().family
}

/// The fonts tried, in order, for glyphs the family lacks (CJK packs, the
/// system UI font).
pub fn font_fallbacks() -> Option<gpui::FontFallbacks> {
    let stack = stack();
    (!stack.fallbacks.is_empty()).then(|| gpui::FontFallbacks::from_fonts(stack.fallbacks))
}

/// Top margins that line up the baselines of text runs set side by side
/// (CSS `items-baseline`), one per `(font size, line height)` run in logical
/// px. GPUI's `items_baseline` has no text baselines to go on and lines up
/// the boxes' bottoms instead, so a row puts its runs at `items_start` with
/// these margins and each run's line height set explicitly.
pub fn baseline_margins(runs: &[(f32, f32)], cx: &App) -> Vec<f32> {
    let system = cx.text_system();
    let id = system.resolve_font(&gpui::font(font_family(cx)));
    let offsets: Vec<f32> = runs
        .iter()
        .map(|&(size, line)| f32::from(system.baseline_offset(id, gpui::px(size), gpui::px(line))))
        .collect();
    let lowest = offsets.iter().copied().fold(0., f32::max);
    offsets.iter().map(|o| lowest - o).collect()
}

/// The UI font with its fallbacks and kerning, for `.font(app_font(cx))`
/// on a root element (replaces `.font_family(FONT)` +
/// `.font_features(text_features(&[]))`).
pub fn app_font(_cx: &App) -> gpui::Font {
    current_font()
}

/// [`app_font`] without an `App`, for text measuring (`shape_line`).
pub fn current_font() -> gpui::Font {
    let stack = stack();
    let mut f = gpui::font(stack.family);
    f.features = text_features(&[]);
    f.fallbacks =
        (!stack.fallbacks.is_empty()).then(|| gpui::FontFallbacks::from_fonts(stack.fallbacks));
    f
}

/// Sets the UI font and fallbacks, restyles gpui-component and repaints.
/// Returns whether anything changed.
pub fn set_font_stack(family: &str, fallbacks: Vec<String>, cx: &mut App) -> bool {
    let next = FontStack {
        family: family.to_string().into(),
        fallbacks,
    };
    let changed = {
        let current = stack();
        current.family != next.family || current.fallbacks != next.fallbacks
    };
    if !changed {
        return false;
    }
    if let Ok(mut slot) = FONT_STACK.write() {
        *slot = Some(next);
    }
    if cx.has_global::<KitTheme>() {
        apply_component_theme(None, cx);
    }
    cx.refresh_windows();
    true
}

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

/// Nearly every element clones the palette to draw with, so the entries are
/// shared and copied only when one is [`set`](Self::set).
#[derive(Clone, Debug, Default)]
pub struct Palette(Arc<HashMap<String, Hsla>>);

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

    /// Whether `name` is an entry (`get` would not fall back to red).
    pub fn contains(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    /// The entry names, for mapping CSS variables onto the palette.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// Replaces (or adds) one entry.
    pub fn set(&mut self, name: &str, color: Hsla) {
        Arc::make_mut(&mut self.0).insert(name.to_string(), color);
    }
}

/// Colours that replace palette entries at runtime: what an accent colour,
/// a community theme's CSS variables or the background image's scrim set
/// on top of the exported palette. Names are the palette's (a CSS variable
/// without `--`). Entries of the `name/NN` kind follow their base colour
/// (`primary/80` is `primary` at 80% alpha) unless set themselves.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThemeOverrides {
    pub light: HashMap<String, Hsla>,
    pub dark: HashMap<String, Hsla>,
}

impl ThemeOverrides {
    pub fn is_empty(&self) -> bool {
        self.light.is_empty() && self.dark.is_empty()
    }

    /// Sets one colour in both modes.
    pub fn set_both(&mut self, name: &str, color: Hsla) {
        self.light.insert(name.to_string(), color);
        self.dark.insert(name.to_string(), color);
    }
}

/// `name/NN` split into the base name and NN as a fraction.
fn derived_alpha(key: &str) -> Option<(&str, f32)> {
    let (base, percent) = key.split_once('/')?;
    Some((base, percent.parse::<f32>().ok()? / 100.))
}

/// `base` with `overrides` on top.
fn layered(base: &Palette, overrides: &HashMap<String, Hsla>) -> Palette {
    let mut palette = base.clone();
    let colors = Arc::make_mut(&mut palette.0);
    for (name, color) in overrides {
        colors.insert(name.clone(), *color);
    }
    // `primary/80` and the like follow an overridden base colour.
    let derived: Vec<(String, Hsla)> = base
        .0
        .keys()
        .filter(|key| !overrides.contains_key(key.as_str()))
        .filter_map(|key| {
            let (name, fraction) = derived_alpha(key)?;
            let mut color = *overrides.get(name)?;
            color.a *= fraction;
            Some((key.clone(), color))
        })
        .collect();
    colors.extend(derived);
    palette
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
    Palette(Arc::new(
        colors
            .iter()
            .filter_map(|(name, hex)| parse_hex(hex).map(|color| (name.clone(), color)))
            .collect(),
    ))
}

pub struct KitTheme {
    pub mode: Mode,
    /// The exported palettes, as loaded.
    base_light: Palette,
    base_dark: Palette,
    /// The palettes in use: the exported ones with `overrides` on top.
    light: Palette,
    dark: Palette,
    overrides: ThemeOverrides,
}

impl Global for KitTheme {}

impl KitTheme {
    pub fn load(mode: Mode) -> Self {
        let file: ColorsFile =
            serde_json::from_str(COLORS_JSON).expect("assets/vrcx-0-colors.json");
        let (light, dark) = (palette(&file.light), palette(&file.dark));
        Self {
            mode,
            base_light: light.clone(),
            base_dark: dark.clone(),
            light,
            dark,
            overrides: ThemeOverrides::default(),
        }
    }

    /// The exported palette of `mode`, without any override (the values
    /// theme CSS is measured against).
    pub fn base_palette(&self, mode: Mode) -> &Palette {
        match mode {
            Mode::Light => &self.base_light,
            Mode::Dark => &self.base_dark,
        }
    }

    /// The overrides in effect.
    pub fn overrides(&self) -> &ThemeOverrides {
        &self.overrides
    }

    /// Replaces the overrides and rebuilds the palettes. Unknown names are
    /// ignored; an empty set restores the exported palettes.
    pub fn apply_overrides(&mut self, mut overrides: ThemeOverrides) {
        overrides.light.retain(|k, _| self.base_light.contains(k));
        overrides.dark.retain(|k, _| self.base_dark.contains(k));
        self.light = layered(&self.base_light, &overrides.light);
        self.dark = layered(&self.base_dark, &overrides.dark);
        self.overrides = overrides;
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

/// Sets the palette overrides (accent, theme variables, scrim) and repaints
/// with them: every `palette.get` / `alpha` reads them from then on. An empty
/// set removes them. Keeps the current light/dark mode.
pub fn set_overrides(overrides: ThemeOverrides, window: Option<&mut Window>, cx: &mut App) {
    if cx.global::<KitTheme>().overrides() == &overrides {
        return;
    }
    cx.global_mut::<KitTheme>().apply_overrides(overrides);
    apply_component_theme(window, cx);
}

/// Removes every palette override.
pub fn clear_overrides(window: Option<&mut Window>, cx: &mut App) {
    set_overrides(ThemeOverrides::default(), window, cx);
}

/// Overrides one colour in both modes, keeping the other overrides.
pub fn set_color_override(name: &str, color: Hsla, window: Option<&mut Window>, cx: &mut App) {
    let mut overrides = cx.global::<KitTheme>().overrides().clone();
    overrides.set_both(name, color);
    set_overrides(overrides, window, cx);
}

/// A CSS `box-shadow` blur radius as GPUI's: the browser blurs with a
/// Gaussian of half the radius, GPUI takes the deviation itself.
pub(crate) fn css_blur(radius: f32) -> gpui::Pixels {
    px(radius / 2.)
}

pub(crate) fn apply_component_theme(window: Option<&mut Window>, cx: &mut App) {
    let kit = theme(cx);
    let dark = kit.is_dark();
    let p = kit.palette().clone();
    let family = font_family(cx);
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
        t.font_family = family;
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
    fn setting_a_colour_leaves_clones_alone() {
        let kit = KitTheme::load(Mode::Dark);
        let mut changed = kit.palette().clone();
        let blue = parse_hex("#155dfc").unwrap();
        changed.set("primary", blue);
        assert_eq!(changed.get("primary"), blue);
        assert_ne!(kit.palette().get("primary"), blue);
    }

    #[test]
    fn overrides_are_honoured_and_removable() {
        let mut kit = KitTheme::load(Mode::Dark);
        let base = kit.palette().get("primary");
        let blue = parse_hex("#155dfc").unwrap();
        let mut overrides = ThemeOverrides::default();
        overrides.dark.insert("primary".into(), blue);
        overrides.dark.insert("not-a-colour".into(), blue);
        kit.apply_overrides(overrides);
        assert_eq!(kit.palette().get("primary"), blue);
        // `primary/80` follows its base at 80% alpha.
        let derived = kit.palette().get("primary/80");
        assert_eq!((derived.h, derived.s, derived.l), (blue.h, blue.s, blue.l));
        assert!((derived.a - 0.8).abs() < 1e-5);
        assert!((kit.palette().alpha("primary", 50.).a - 0.5).abs() < 1e-5);
        // Light is untouched, the base palette stays, unknown names drop.
        assert_ne!(kit.base_palette(Mode::Light).get("primary"), blue);
        assert_eq!(kit.base_palette(Mode::Dark).get("primary"), base);
        assert!(!kit.overrides().dark.contains_key("not-a-colour"));
        kit.apply_overrides(ThemeOverrides::default());
        assert_eq!(kit.palette().get("primary"), base);
        assert_eq!(
            kit.palette().get("primary/80"),
            kit.base_palette(Mode::Dark).get("primary/80")
        );
    }

    #[test]
    fn an_explicit_derived_override_wins() {
        let mut kit = KitTheme::load(Mode::Dark);
        let (blue, red) = (parse_hex("#155dfc").unwrap(), parse_hex("#ff0000").unwrap());
        let mut overrides = ThemeOverrides::default();
        overrides.dark.insert("primary".into(), blue);
        overrides.dark.insert("primary/80".into(), red);
        kit.apply_overrides(overrides);
        assert_eq!(kit.palette().get("primary/80"), red);
    }

    #[test]
    fn radius_defaults_to_the_export_and_metrics_to_the_callers_default() {
        // Nothing in the tests sets a theme: `--radius` is 0.625rem.
        assert_eq!(radius(), RADIUS);
        assert_eq!(metric("vrcx-0-not-a-variable", 7.), 7.);
    }

    #[test]
    fn hex_with_and_without_alpha() {
        let white = parse_hex("#ffffff").unwrap();
        assert_eq!(white.a, 1.);
        let faint = parse_hex("#0e0e0e12").unwrap();
        assert!((faint.a - 0x12 as f32 / 255.).abs() < 1e-4);
    }
}
