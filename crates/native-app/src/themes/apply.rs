//! Makes the saved theme appearance draw natively: the accent colour
//! (`applyThemeColor`), the active community theme's CSS and the user's
//! custom CSS (`syncCommunityStyleLayers`), and the background image with
//! its scrim and crossfade (`appearanceService.ts`).
//!
//! The web app does this with CSS variables on `<html>`. Here the same
//! cascade is evaluated ([`super::css`]: `globals.css`'s `:root` / `.dark`
//! blocks, then the layers in the order the web app stacks them, `@media`
//! blocks evaluated against the mode and the window's CSS size) and what
//! it decides is applied to the kit:
//!
//! * every palette colour whose value changed becomes a palette override
//!   (`vrcx_0_native_kit::theme::set_overrides`); colours that do not
//!   change keep the exact values of the export. Rules on the app's named
//!   surfaces (`.vrcx-0-titlebar`, `[data-slot='card']`, ...) override the
//!   one colour the surface paints with;
//! * `--radius` becomes the kit's radius scale (`theme::set_radius`), the
//!   size hooks (`--vrcx-0-table-row-height`, `--vrcx-0-main-content-gutter`,
//!   ...) the kit's metrics (`theme::metric`), and a `font-family` (or an
//!   `!important` `--vrcx-app-font-family`, as the web's cascade allows) the
//!   UI font (`fonts::set_theme_font`);
//! * the wallpaper hooks (`--vrcx-0-wallpaper-*`,
//!   `--vrcx-0-main-content-wallpaper-*`: image, opacity, size, filter)
//!   become the wallpaper layers; the filter is applied to the decoded image
//!   ([`super::wallpaper`]) and a changed image crossfades over 280ms like
//!   `transitionToBackgroundImage`.
//!
//! App wiring (shell / main, not this module):
//!
//! * call [`init`] once with the session (it observes the session itself:
//!   it loads the saved appearance when the backend is up and follows the
//!   `communityThemeState` / `backgroundImageState` events);
//! * place [`background_layer`] as the first child of the shell root, after
//!   its `bg(vrcx-0-app-surface)`, so the wallpaper sits behind the content;
//!   [`main_content_background_layer`] likewise inside the routed main
//!   content area (the `--vrcx-0-main-content-wallpaper-*` hooks). Drawing
//!   the app wallpaper also re-evaluates the CSS when the window's size
//!   crosses an `@media` threshold or the mode changes;
//! * a surface a theme gave a `backdrop-filter: blur(..) !important` draws
//!   [`frosted_backdrop`] as its first child.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::{
    div, img, prelude::*, AnyElement, App, Bounds, Global, Hsla, ImageSource, Pixels, RenderImage,
    SharedString, WeakEntity, Window,
};
use serde_json::Value;
use std::sync::Arc;
use vrcx_0_native_kit::fonts;
use vrcx_0_native_kit::scale::css_size;
use vrcx_0_native_kit::theme::{
    set_metrics, set_mode, set_overrides, set_radius, theme, Mode, Palette, ThemeOverrides, RADIUS,
};

use super::css::{
    cascade_in, eval_fraction, eval_length, eval_var, parse_rules, parse_url, substitute_vars,
    surface_unsupported, viewport_signature, Cond, CssReport, Decl, Env, Rule, DEFAULT_VIEWPORT,
    FONT_VAR, FROST_PREFIX,
};
use super::logic::{normalize_theme_color, DEFAULT_THEME_COLOR_KEY};
use super::wallpaper::{position_is_centered, repeat_is_none, wallpaper_pixels, FilterSpec, Fit};
use super::{
    CONFIG_ACCENT_OVERRIDE, CONFIG_DECORATION, CONFIG_SCRIM, CONFIG_THEME_COLOR, CONFIG_THEME_MODE,
};
use crate::session::Session;

/// `globals.css`: the colour variables the palette export came from.
const GLOBALS_CSS: &str = include_str!("../../assets/globals.css");

// ------------------------------------------------------------ Inputs

/// The active community theme: what its CSS and flags say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommunityInput {
    /// `installedCssSnapshot`.
    pub css: String,
    /// `communityThemeControlsAccent`: the theme owns the accent colour.
    pub controls_accent: bool,
    /// `communityThemeControlsThemeMode`: the theme fixes light/dark.
    pub controls_mode: bool,
    /// `resolveCommunityThemeBaseMode`: the fixed mode is dark.
    pub dark_mode: bool,
}

/// The background image (or decoration) being shown.
#[derive(Clone, Debug, PartialEq)]
pub struct BackgroundInput {
    pub image: String,
    pub decoration: bool,
}

/// Everything the appearance depends on.
#[derive(Clone, Debug, Default)]
pub struct ThemeInputs {
    /// A preset key, `#rrggbb`, or `default`.
    pub theme_color: String,
    /// `communityThemeAccentOverride`.
    pub accent_override: bool,
    /// Some while a community theme is enabled and installed.
    pub community: Option<CommunityInput>,
    /// The custom CSS, while it is enabled.
    pub override_css: Option<String>,
    pub background: Option<BackgroundInput>,
    /// `subtle`, `balanced` or `clear`.
    pub scrim: String,
}

/// A wallpaper to paint: the image, its opacity (the hook's, times any
/// `opacity()` of its filter), its size and its filter.
#[derive(Clone, Debug, PartialEq)]
pub struct WallpaperImage {
    pub url: String,
    pub opacity: f32,
    /// `--vrcx-0-wallpaper-filter` (the `opacity()` part is already in
    /// `opacity`).
    pub filter: FilterSpec,
    /// `--vrcx-0-wallpaper-size`.
    pub fit: Fit,
}

/// What the CSS is evaluated against besides the mode.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ComputeEnv {
    /// The window's size in CSS pixels, once known.
    pub viewport: Option<(f32, f32)>,
    /// `reducedMotionAndBlur`: `prefers-reduced-motion: reduce`.
    pub reduce_motion: bool,
    /// The OS colour scheme, once known (`prefers-color-scheme`).
    pub os_dark: Option<bool>,
}

/// `--vrcx-0-wallpaper-*` (whole window) and
/// `--vrcx-0-main-content-wallpaper-*` (behind the routed page).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wallpaper {
    pub app: Option<WallpaperImage>,
    pub main: Option<WallpaperImage>,
}

/// What [`compute`] decides.
#[derive(Clone, Debug)]
pub struct Computed {
    pub overrides: ThemeOverrides,
    /// The mode a community theme or the background image fixes.
    pub forced_mode: Option<Mode>,
    pub wallpaper: Wallpaper,
    /// What the theme CSS had that cannot be drawn natively.
    pub report: CssReport,
    /// The size hooks the theme changed (variable name without `--`, CSS
    /// pixels): see [`METRIC_HOOKS`].
    pub metrics: HashMap<String, f32>,
    /// `--radius` in CSS pixels, when the theme changed it.
    pub radius: Option<f32>,
    /// The font families the theme asks for, when it does.
    pub font: Option<Vec<String>>,
    /// `backdrop-filter`s a theme put on named surfaces, by the palette
    /// colour the surface paints with (`vrcx-0-titlebar-surface`).
    pub frost: HashMap<String, FilterSpec>,
    /// The window-size conditions the CSS has: what a resize can flip.
    pub viewport_conds: Vec<Cond>,
    /// The mode the wallpaper and size hooks were read for.
    pub wallpaper_mode: Mode,
}

/// The size variables `globals.css` defines for themes and the web UI
/// consumes (`var(--...)` in `globals.css` and the components), which have
/// a native consumer through `vrcx_0_native_kit::theme::metric`:
///
/// | variable | native consumer |
/// | --- | --- |
/// | `vrcx-0-table-header-height`, `-row-height`, `-cell-padding-inline`, `-cell-padding-block`, `-control-cell-padding-block` | data tables (`data_table.rs`) |
/// | `vrcx-0-main-content-gutter`, `-gutter-top`, `-gutter-bottom`, `-gutter-collapsed`, `-radius`, `-preferred-min-width` | `shell/mod.rs` (`GUTTER*`, `CONTENT_RADIUS`) |
/// | `vrcx-0-side-panel-min-width`, `-resizer-width` | `shell/mod.rs`, `sidepanel.rs` |
/// | `vrcx-0-overlay-gutter`, `-bottom-radius` | overlay frames |
/// | `vrcx-0-page-pad` | `page_scaffold` |
pub const METRIC_HOOKS: [&str; 16] = [
    "vrcx-0-table-header-height",
    "vrcx-0-table-row-height",
    "vrcx-0-table-cell-padding-inline",
    "vrcx-0-table-cell-padding-block",
    "vrcx-0-table-control-cell-padding-block",
    "vrcx-0-main-content-gutter",
    "vrcx-0-main-content-gutter-top",
    "vrcx-0-main-content-gutter-bottom",
    "vrcx-0-main-content-gutter-collapsed",
    "vrcx-0-main-content-radius",
    "vrcx-0-main-content-preferred-min-width",
    "vrcx-0-side-panel-min-width",
    "vrcx-0-side-panel-resizer-width",
    "vrcx-0-overlay-gutter",
    "vrcx-0-overlay-bottom-radius",
    "vrcx-0-page-pad",
];

/// Variables with a native meaning that are not palette colours: the radius
/// scale, and the UI font.
const MAPPED_VARS: [&str; 3] = ["radius", "vrcx-app-font-family", "font-sans"];

/// The palette colours of the surfaces that can frost, for [`frost_layer`]:
/// the shell surfaces that sit directly over the wallpaper. (A frosted card,
/// table or popover would blur the app content under it, which GPUI cannot
/// read back; their colours still follow the theme.)
pub mod surface {
    pub const TITLEBAR: &str = "vrcx-0-titlebar-surface";
    pub const SIDEBAR: &str = "vrcx-0-sidebar-surface";
    pub const MAIN_SHELL: &str = "vrcx-0-main-surface";
    pub const MAIN_CONTENT: &str = "vrcx-0-main-content-surface";
    pub const SIDE_PANEL: &str = "vrcx-0-side-panel-surface";
    pub const STATUS_BAR: &str = "vrcx-0-statusbar-surface";
}

// ------------------------------------------------------------ Accent

/// `[primary, primaryDark, foreground, foregroundDark, ring, ringDark]` of
/// each `THEME_COLOR_CONFIG` preset (Tailwind's colour variables as sRGB).
const PRESETS: [(&str, [&str; 6]); 7] = [
    (
        "blue",
        [
            "#155dfc", "#3080ff", "#eff6ff", "#eff6ff", "#3080ff", "#51a2ff",
        ],
    ),
    (
        "green",
        [
            "#5ea500", "#7ccf00", "#f7fee7", "#f7fee7", "#7ccf00", "#9ae600",
        ],
    ),
    (
        "orange",
        [
            "#f54a00", "#ff6900", "#fff7ed", "#fff7ed", "#ff6900", "#ff8904",
        ],
    ),
    (
        "red",
        [
            "#e7000b", "#fb2c36", "#fef2f2", "#fef2f2", "#fb2c36", "#ff6467",
        ],
    ),
    (
        "rose",
        [
            "#ec003f", "#ff2056", "#fff1f2", "#fff1f2", "#ff2056", "#ff637e",
        ],
    ),
    (
        "violet",
        [
            "#7f22fe", "#8e51ff", "#f5f3ff", "#f5f3ff", "#8e51ff", "#a684ff",
        ],
    ),
    (
        "yellow",
        [
            "#fdc700", "#ffdf20", "#0a0a0a", "#0a0a0a", "#f0b100", "#fdc700",
        ],
    ),
];

/// `resolveForeground`: black on a light colour, white on a dark one.
fn contrast_foreground(hex: &str) -> &'static str {
    let channel = |range: std::ops::Range<usize>| {
        hex.get(range)
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .unwrap_or(0)
    };
    let (r, g, b) = (channel(1..3), channel(3..5), channel(5..7));
    if (r * 299 + g * 587 + b * 114) / 1000 >= 128 {
        "#000000"
    } else {
        "#ffffff"
    }
}

/// `resolveThemeColorConfig` as `[primary, primaryDark, foreground,
/// foregroundDark, ring, ringDark]`; `None` for `default`.
pub fn accent_colors(theme_color: &str) -> Option<[String; 6]> {
    let key = normalize_theme_color(theme_color);
    if key == DEFAULT_THEME_COLOR_KEY {
        return None;
    }
    if let Some((_, colors)) = PRESETS.iter().find(|(preset, _)| *preset == key) {
        return Some(colors.map(str::to_string));
    }
    let fg = contrast_foreground(&key).to_string();
    Some([key.clone(), key.clone(), fg.clone(), fg, key.clone(), key])
}

fn decl(name: &str, value: &str) -> Decl {
    Decl {
        name: name.to_string(),
        value: value.to_string(),
        important: false,
    }
}

/// The rules `applyThemeColor` and `globals.css`'s
/// `[data-theme-color]` / `[data-vrcx-0-community-theme-accent]` blocks
/// amount to (specificity of three classes: above any `:root.dark`).
fn accent_rules(theme_color: &str, controls_accent: bool, accent_override: bool) -> Vec<Rule> {
    // A community theme that owns the accent wins unless overridden.
    if controls_accent && !accent_override {
        return Vec::new();
    }
    let (light, dark): ([String; 3], [String; 3]) = match accent_colors(theme_color) {
        Some([p, pd, f, fd, r, rd]) => ([p, f, r], [pd, fd, rd]),
        // `override` with the neutral accent.
        None if controls_accent => (
            [
                "oklch(0.205 0 0)".into(),
                "oklch(0.985 0 0)".into(),
                "oklch(0.708 0 0)".into(),
            ],
            [
                "oklch(0.922 0 0)".into(),
                "oklch(0.205 0 0)".into(),
                "oklch(0.556 0 0)".into(),
            ],
        ),
        None => return Vec::new(),
    };
    let rule = |is_dark: bool, [primary, foreground, ring]: [String; 3]| {
        Rule::new(
            !is_dark,
            is_dark,
            300,
            vec![
                decl("--primary", &primary),
                decl("--primary-foreground", &foreground),
                decl("--ring", &ring),
            ],
        )
    };
    vec![rule(false, light), rule(true, dark)]
}

// ------------------------------------------------------------ Scrim

/// `BACKGROUND_IMAGE_SCRIM_LEVELS`: `(chrome, content)` percentages.
fn scrim_level(scrim: &str) -> (u32, u32, bool) {
    match scrim {
        "subtle" => (0, 22, false),
        "clear" => (75, 56, true),
        _ => (40, 42, true),
    }
}

/// `toCssString`.
fn css_string(value: &str) -> String {
    format!(
        "\"{}\"",
        value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\A ")
    )
}

/// `buildBackgroundImageCss`: the `:root` block (the wallpaper hooks and the
/// translucent surfaces over it) and the `[data-slot='card']` fill. The other
/// selector rules after it (`.vrcx-0-workspace` shadows, `tabs-list`, the
/// dialog and popover fills, `.bg-card`, sticky headers) style web elements
/// with no native counterpart or would also tint the menus, which paint with
/// `popover` too; their `backdrop-filter`s are off in the app anyway
/// (`globals.css` ends with `*, *::before, *::after { backdrop-filter: none
/// !important }`).
pub fn scrim_css(background: &BackgroundInput, scrim: &str) -> String {
    let (level_chrome, content, bright) = scrim_level(scrim);
    let chrome = if background.decoration {
        level_chrome.max(content)
    } else {
        level_chrome
    };
    let chrome_surface = if chrome > 0 {
        format!("color-mix(in oklch, var(--background) {chrome}%, transparent)")
    } else {
        "transparent".to_string()
    };
    let text_tokens = if bright {
        "\n  --content-secondary: color-mix(in oklch, var(--foreground) 80%, var(--surface-canvas));\n  --content-tertiary: color-mix(in oklch, var(--foreground) 72%, var(--surface-canvas));"
    } else {
        ""
    };
    format!(
        ":root {{\n  --vrcx-0-wallpaper-image: url({});\n  --vrcx-0-wallpaper-size: cover;\n  --vrcx-0-wallpaper-position: center;\n  --vrcx-0-wallpaper-repeat: no-repeat;\n  --vrcx-0-wallpaper-opacity: 1;\n  --vrcx-0-wallpaper-filter: saturate(1.08) contrast(0.96);{text_tokens}\n  --surface-shell: color-mix(in oklch, var(--background) {content}%, transparent);\n  --surface-panel: color-mix(in oklch, var(--background) 10%, transparent);\n  --surface-raised: color-mix(in oklch, var(--background) 16%, transparent);\n  --vrcx-0-app-surface: var(--background);\n  --vrcx-0-titlebar-surface: {chrome_surface};\n  --vrcx-0-main-surface: transparent;\n  --vrcx-0-main-content-surface: color-mix(in oklch, var(--background) {content}%, transparent);\n  --vrcx-0-sidebar-surface: {chrome_surface};\n  --vrcx-0-sidebar-inset-surface: transparent;\n  --vrcx-0-side-panel-surface: var(--surface-shell);\n  --vrcx-0-statusbar-surface: {chrome_surface};\n  --vrcx-0-table-surface: color-mix(in oklch, var(--background) {}%, transparent);\n  --vrcx-0-table-header-surface: color-mix(in oklch, var(--background) {}%, transparent);\n}}\n\n[data-slot='card'] {{\n  background: color-mix(in oklch, var(--card) {}%, transparent);\n}}\n",
        css_string(&background.image),
        content + 8,
        content + 14,
        content + 8,
    )
}

// ------------------------------------------------------------ Compute

fn globals_rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| parse_rules(GLOBALS_CSS).0)
}

/// The palette colours whose value differs between two cascades.
fn changed_colors(
    palette: &Palette,
    base: &HashMap<String, String>,
    themed: &HashMap<String, String>,
    report: &mut CssReport,
) -> HashMap<String, Hsla> {
    let mut out = HashMap::new();
    for name in palette.names().filter(|name| !name.contains('/')) {
        let Some(before) = eval_var(base, name) else {
            continue;
        };
        if surface_unsupported(themed, name) {
            report.ignore_var(format!("{name} surface colour (unsupported value)"));
        }
        match eval_var(themed, name) {
            Some(after) => {
                if before.distance(after) > 0.002 {
                    out.insert(name.to_string(), after.to_hsla());
                }
            }
            None => {
                let var = format!("--{name}");
                if themed.get(&var) != base.get(&var) {
                    report.ignore_var(format!("{var} (unsupported value)"));
                }
            }
        }
    }
    out
}

/// A hook's value as text, `var()` resolved.
fn hook_text(vars: &HashMap<String, String>, name: &str) -> Option<String> {
    substitute_vars(vars.get(name)?, vars)
}

/// `wallpaperLayer`: `--{prefix}-image` / `-opacity` / `-size` / `-position`
/// / `-repeat` / `-filter` of `globals.css`'s `.vrcx-0-app-root::before`
/// (prefix `vrcx-0-wallpaper`) and `.vrcx-0-main-content::before` (prefix
/// `vrcx-0-main-content-wallpaper`). Values the layer cannot draw are noted
/// in `report`.
fn wallpaper_of(
    vars: &HashMap<String, String>,
    prefix: &str,
    report: &mut CssReport,
) -> Option<WallpaperImage> {
    let url = parse_url(vars.get(&format!("--{prefix}-image"))?)?;
    let hook = |what: &str| hook_text(vars, &format!("--{prefix}-{what}"));
    let opacity = vars
        .get(&format!("--{prefix}-opacity"))
        .and_then(|v| eval_fraction(v, vars))
        .unwrap_or(1.)
        .clamp(0., 1.);
    let filter = match hook("filter") {
        Some(text) => {
            let parsed = FilterSpec::parse(&text, vars);
            for item in parsed.unsupported {
                report.ignore_var(format!("--{prefix}-filter: {item}"));
            }
            parsed.spec
        }
        None => {
            report.ignore_var(format!("--{prefix}-filter (unsupported value)"));
            FilterSpec::default()
        }
    };
    let fit = match hook("size") {
        Some(text) => Fit::parse(&text).unwrap_or_else(|| {
            report.ignore_var(format!("--{prefix}-size: {text}"));
            Fit::Cover
        }),
        None => Fit::Cover,
    };
    if let Some(text) = hook("position") {
        if !position_is_centered(&text) {
            report.ignore_var(format!("--{prefix}-position: {text}"));
        }
    }
    if let Some(text) = hook("repeat") {
        if !repeat_is_none(&text) {
            report.ignore_var(format!("--{prefix}-repeat: {text}"));
        }
    }
    let opacity = opacity * filter.opacity();
    (opacity > 0.).then_some(WallpaperImage {
        url,
        opacity,
        filter,
        fit,
    })
}

/// A size hook the theme changed, in CSS pixels.
fn changed_length(
    vars: &HashMap<String, String>,
    base: &HashMap<String, String>,
    name: &str,
    viewport: Option<(f32, f32)>,
    report: &mut CssReport,
) -> Option<f32> {
    let key = format!("--{name}");
    let raw = vars.get(&key)?;
    let after = eval_length(raw, vars, viewport);
    let before = base.get(&key).and_then(|r| eval_length(r, base, viewport));
    match (before, after) {
        (_, Some(after)) if before.is_none_or(|b| (b - after).abs() > 1e-3) => Some(after.max(0.)),
        (_, None) if base.get(&key) != Some(raw) => {
            report.ignore_var(format!("{key} (unsupported value)"));
            None
        }
        _ => None,
    }
}

/// The font the theme asks for, as the web resolves it: a `font-family` on a
/// root-like selector (theme CSS is unlayered, so it beats the `@layer base`
/// `body` rule), else `--vrcx-app-font-family` when the theme set it
/// `!important` (the app's inline value wins otherwise). `--font-sans` never
/// applies: `@theme inline` bakes it into the `font-sans` utility.
fn changed_font(
    vars: &HashMap<String, String>,
    base: &HashMap<String, String>,
    app_font_important: bool,
    report: &mut CssReport,
) -> Option<Vec<String>> {
    let keys: &[&str] = if app_font_important {
        &[FONT_VAR, "--vrcx-app-font-family"]
    } else {
        &[FONT_VAR]
    };
    for &key in keys {
        let Some(raw) = vars.get(key) else { continue };
        if base.get(key) == Some(raw) {
            continue;
        }
        let Some(text) = substitute_vars(raw, vars) else {
            report.ignore_var(format!(
                "{} (unsupported value)",
                key.trim_start_matches('-')
            ));
            continue;
        };
        let names = fonts::parse_css_font_list(&text);
        let inherits = |n: &String| {
            matches!(
                n.to_ascii_lowercase().as_str(),
                "inherit" | "initial" | "unset" | "revert" | "revert-layer"
            )
        };
        if !names.is_empty() && !names.iter().all(inherits) {
            return Some(names);
        }
    }
    None
}

/// The palette overrides, forced mode and wallpaper for `inputs`. `light` and
/// `dark` are the exported palettes; `current` is the mode in use (it picks
/// the wallpaper variables when nothing fixes the mode).
#[cfg(test)]
pub fn compute(inputs: &ThemeInputs, light: &Palette, dark: &Palette, current: Mode) -> Computed {
    compute_in(inputs, light, dark, current, ComputeEnv::default())
}

/// [`compute`] for a window of known size and motion preference (`@media`
/// blocks, viewport units).
pub fn compute_in(
    inputs: &ThemeInputs,
    light: &Palette,
    dark: &Palette,
    current: Mode,
    env: ComputeEnv,
) -> Computed {
    let globals = globals_rules();
    let mut theme_rules: Vec<Rule> = Vec::new();
    let mut report = CssReport::default();
    fn add_css(css: &str, report: &mut CssReport, rules: &mut Vec<Rule>) {
        let (parsed, found) = parse_rules(css);
        rules.extend(parsed);
        report.merge(found);
    }
    // The layers in the order the web app stacks them; the installed
    // theme's layers are off while a background image shows.
    if let Some(background) = &inputs.background {
        let mut own = CssReport::default();
        add_css(
            &scrim_css(background, &inputs.scrim),
            &mut own,
            &mut theme_rules,
        );
    } else if let Some(community) = &inputs.community {
        add_css(&community.css, &mut report, &mut theme_rules);
    }
    if let Some(css) = &inputs.override_css {
        add_css(css, &mut report, &mut theme_rules);
    }
    let controls_accent = inputs.community.as_ref().is_some_and(|c| c.controls_accent);
    theme_rules.extend(accent_rules(
        &inputs.theme_color,
        controls_accent,
        inputs.accent_override,
    ));

    // Variables the palette has no colour for and no native meaning (sizes
    // that are not hooks, `--text-xs`, ...).
    for rule in &theme_rules {
        for d in &rule.decls {
            let name = d.name.trim_start_matches("--");
            let known = name.starts_with('@')
                || light.contains(name)
                || name.starts_with("vrcx-0-wallpaper-")
                || name.starts_with("vrcx-0-main-content-wallpaper-")
                || METRIC_HOOKS.contains(&name)
                || MAPPED_VARS.contains(&name);
            if !known {
                report.ignore_var(d.name.clone());
            }
        }
    }
    let mut viewport_conds = Vec::new();
    for rule in &theme_rules {
        for cond in &rule.media {
            cond.viewport_leaves(&mut viewport_conds);
        }
    }

    let forced_mode = if inputs.background.is_some() {
        Some(Mode::Dark)
    } else {
        inputs
            .community
            .as_ref()
            .filter(|c| c.controls_mode)
            .map(|c| if c.dark_mode { Mode::Dark } else { Mode::Light })
    };
    let wallpaper_mode = forced_mode.unwrap_or(current);

    let all: Vec<Rule> = globals.iter().cloned().chain(theme_rules).collect();
    let mut overrides = ThemeOverrides::default();
    let mut wallpaper = Wallpaper::default();
    let mut metrics = HashMap::new();
    let mut radius = None;
    let mut font = None;
    let mut frost = HashMap::new();
    for (is_dark, palette) in [(false, light), (true, dark)] {
        let mode_env = Env {
            dark: is_dark,
            viewport: env.viewport,
            reduce_motion: env.reduce_motion,
            os_dark: env.os_dark,
        };
        let base = cascade_in(globals, &mode_env);
        let vars = cascade_in(&all, &mode_env);
        let changed = changed_colors(palette, &base, &vars, &mut report);
        if is_dark == (wallpaper_mode == Mode::Dark) {
            wallpaper = Wallpaper {
                app: wallpaper_of(&vars, "vrcx-0-wallpaper", &mut report),
                main: wallpaper_of(&vars, "vrcx-0-main-content-wallpaper", &mut report),
            };
            for name in METRIC_HOOKS {
                if let Some(value) = changed_length(&vars, &base, name, env.viewport, &mut report) {
                    metrics.insert(name.to_string(), value);
                }
            }
            radius = changed_length(&vars, &base, "radius", env.viewport, &mut report);
            // The app sets `--vrcx-app-font-family` inline on `<html>`, so a
            // theme's own value wins only with `!important`.
            let app_font_important = all.iter().any(|rule| {
                rule.applies(&mode_env)
                    && rule
                        .decls
                        .iter()
                        .any(|d| d.important && d.name == "--vrcx-app-font-family")
            });
            font = changed_font(&vars, &base, app_font_important, &mut report);
            for (key, raw) in &vars {
                let Some(surface) = key.strip_prefix(FROST_PREFIX) else {
                    continue;
                };
                let Some(text) = substitute_vars(raw, &vars) else {
                    report.ignore_var(format!("backdrop-filter of {surface} (unsupported value)"));
                    continue;
                };
                let parsed = FilterSpec::parse(&text, &vars);
                for item in parsed.unsupported {
                    report.ignore_var(format!("backdrop-filter of {surface}: {item}"));
                }
                if !parsed.spec.is_identity() {
                    frost.insert(surface.to_string(), parsed.spec);
                }
            }
        }
        if is_dark {
            overrides.dark = changed;
        } else {
            overrides.light = changed;
        }
    }
    Computed {
        overrides,
        forced_mode,
        wallpaper,
        report,
        metrics,
        radius,
        font,
        frost,
        viewport_conds,
        wallpaper_mode,
    }
}

// ------------------------------------------------------------ State -> inputs

/// Whether the boolean `key` of a state payload is set.
fn flag_set(state: &Value, key: &str) -> bool {
    state.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// `state.enabled` with an installed theme: the community input.
pub fn community_input(state: &Value) -> Option<CommunityInput> {
    if !flag_set(state, "enabled") {
        return None;
    }
    let installed = state.get("installedTheme").filter(|v| v.is_object())?;
    let flag = |key: &str, default: bool| {
        installed
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(default)
    };
    Some(CommunityInput {
        css: state
            .get("installedCssSnapshot")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        controls_accent: !flag("accentMode", false),
        controls_mode: !flag("modeSwitch", false),
        dark_mode: flag("darkMode", true),
    })
}

/// The custom CSS, while `overrideCssEnabled`.
pub fn override_css_input(state: &Value) -> Option<String> {
    if !flag_set(state, "overrideCssEnabled") {
        return None;
    }
    let css = state.get("overrideCss").and_then(Value::as_str)?;
    (!css.trim().is_empty()).then(|| css.to_string())
}

/// The shown image: a decoration if set, else the enabled projection's
/// snapshot (`imageUrl`, or `imagePath` without one).
pub fn background_input(state: &Value, decoration_url: &str) -> Option<BackgroundInput> {
    let decoration_url = decoration_url.trim();
    if !decoration_url.is_empty() {
        return Some(BackgroundInput {
            image: decoration_url.to_string(),
            decoration: true,
        });
    }
    if !flag_set(state, "enabled") {
        return None;
    }
    let snapshot = state.get("snapshot").filter(|v| v.is_object())?;
    let text = |key: &str| snapshot.get(key).and_then(Value::as_str).unwrap_or("");
    let image = if text("imageUrl").is_empty() {
        text("imagePath")
    } else {
        text("imageUrl")
    };
    (!image.is_empty()).then(|| BackgroundInput {
        image: image.to_string(),
        decoration: false,
    })
}

// ------------------------------------------------------------ Runtime

/// The live appearance state (a global).
#[derive(Default)]
struct ThemeRuntime {
    session: Option<WeakEntity<Session>>,
    loaded: bool,
    loading: bool,
    mode_pref: String,
    theme_color: String,
    accent_override: bool,
    scrim: String,
    decoration: String,
    /// The latest `communityThemeState` / `backgroundImageState` payloads.
    community: Value,
    background: Value,
    community_rev: Option<u64>,
    background_rev: Option<u64>,
    forced: Option<Mode>,
    /// `reducedMotionAndBlur` as the CSS was last evaluated with.
    reduce_motion: bool,
    wallpaper: Wallpaper,
    report: CssReport,
    /// The crossfade from the previous app wallpaper, while one runs.
    fade: Option<Fade>,
    /// `backdrop-filter`s per surface ([`frosted_backdrop`]).
    frost: HashMap<String, FilterSpec>,
    /// The window's CSS size, as last drawn.
    viewport: Option<(f32, f32)>,
    /// The OS colour scheme last seen ([`sync_viewport`]).
    os_dark: Option<bool>,
    /// The window-size conditions of the CSS, and which held when it was
    /// last evaluated.
    viewport_conds: Vec<Cond>,
    viewport_sig: Vec<bool>,
    /// The mode the wallpaper and size hooks were last read for.
    wallpaper_mode: Option<Mode>,
    /// A re-evaluation is queued ([`sync_viewport`]).
    sync_pending: bool,
    /// The window whose appearance is observed ([`sync_viewport`]).
    watched_window: Option<gpui::WindowId>,
}

impl Global for ThemeRuntime {}

/// `transitionToBackgroundImage`: the incoming image fades in over the
/// old one for `BACKGROUND_IMAGE_TRANSITION_DURATION_MS`.
const CROSSFADE: Duration = Duration::from_millis(280);
/// `BACKGROUND_IMAGE_PRELOAD_TIMEOUT_MS`: how long the incoming image may
/// take to load before the old one is dropped without a fade.
const PRELOAD_TIMEOUT: Duration = Duration::from_millis(3000);

/// A running crossfade.
#[derive(Clone, Debug)]
struct Fade {
    from: WallpaperImage,
    created: Instant,
    /// When the incoming image was ready and the 280ms began.
    started: Option<Instant>,
}

fn ensure(cx: &mut App) {
    if !cx.has_global::<ThemeRuntime>() {
        cx.set_global(ThemeRuntime::default());
    }
}

/// `resolveThemeMode` + the OS appearance for `system`.
fn resolve_mode(pref: &str, cx: &App) -> Mode {
    match pref {
        "dark" | "midnight" => Mode::Dark,
        "light" => Mode::Light,
        _ => match cx.window_appearance() {
            gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight => Mode::Light,
            _ => Mode::Dark,
        },
    }
}

/// Whether a saved `ThemeMode` takes the OS appearance.
fn follows_os(pref: &str) -> bool {
    !matches!(pref, "dark" | "midnight" | "light")
}

/// The OS switched light/dark: applies it while the saved mode is `system`
/// and nothing forces a mode.
fn on_os_appearance(cx: &mut App) {
    let rt = cx.global::<ThemeRuntime>();
    if !rt.loaded || rt.forced.is_some() || !follows_os(&rt.mode_pref) {
        return;
    }
    let mode = resolve_mode(&rt.mode_pref, cx);
    set_mode(mode, None, cx);
    cx.refresh_windows();
}

/// Starts following the session: loads the saved appearance once the
/// backend is up and re-applies it when the theme or background events
/// arrive. Call once.
pub fn init(session: &gpui::Entity<Session>, cx: &mut App) {
    ensure(cx);
    cx.global_mut::<ThemeRuntime>().session = Some(session.downgrade());
    cx.observe(session, |session, cx| on_session(&session, cx))
        .detach();
    on_session(session, cx);
}

fn on_session(session: &gpui::Entity<Session>, cx: &mut App) {
    let (has_backend, community_rev, background_rev) = {
        let s = session.read(cx);
        (
            s.backend.is_some(),
            s.ancillary["communityThemeState"]["revision"].as_u64(),
            s.ancillary["backgroundImageState"]["revision"].as_u64(),
        )
    };
    let (loaded, loading, known_community, known_background, known_motion) = {
        let rt = cx.global::<ThemeRuntime>();
        (
            rt.loaded,
            rt.loading,
            rt.community_rev,
            rt.background_rev,
            rt.reduce_motion,
        )
    };
    if !loaded {
        if !loading && has_backend {
            start_load(session, cx);
        }
        return;
    }
    let community_changed = community_rev.is_some() && community_rev != known_community;
    let background_changed = background_rev.is_some() && background_rev != known_background;
    // The CSS's `prefers-reduced-motion` follows the setting.
    let motion_changed = session.read(cx).pref_bool("reducedMotionAndBlur", false) != known_motion;
    if !community_changed && !background_changed && !motion_changed {
        return;
    }
    let (community, background) = {
        let s = session.read(cx);
        (
            community_changed.then(|| s.ancillary["communityThemeState"].clone()),
            background_changed.then(|| s.ancillary["backgroundImageState"].clone()),
        )
    };
    let rt = cx.global_mut::<ThemeRuntime>();
    if let Some(state) = community {
        rt.community = state;
        rt.community_rev = community_rev;
    }
    if let Some(state) = background {
        rt.background = state;
        rt.background_rev = background_rev;
    }
    recompute(cx);
}

/// `loadCommunityThemeAccentOverride`, `applySavedThemeColor`, the scrim and
/// decoration config, and the host's two projections.
fn start_load(session: &gpui::Entity<Session>, cx: &mut App) {
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    cx.global_mut::<ThemeRuntime>().loading = true;
    cx.spawn(async move |cx| {
        let saved = backend
            .call(|h| {
                (
                    h.config_string(CONFIG_THEME_MODE, "system"),
                    h.config_string(CONFIG_THEME_COLOR, "default"),
                    h.config_bool(CONFIG_ACCENT_OVERRIDE, false),
                    h.config_string(CONFIG_SCRIM, "balanced"),
                    h.config_string(CONFIG_DECORATION, ""),
                    serde_json::to_value(h.background_image_projection()).ok(),
                )
            })
            .await;
        let community = backend
            .call_async(|h| async move {
                let projection = h.initialize_community_theme().await.ok()?;
                serde_json::to_value(projection).ok()
            })
            .await
            .flatten();
        cx.update(|cx| {
            let rt = cx.global_mut::<ThemeRuntime>();
            rt.loading = false;
            let Some((mode, color, accent, scrim, decoration, background)) = saved else {
                return;
            };
            rt.mode_pref = mode;
            rt.theme_color = color;
            rt.accent_override = accent;
            rt.scrim = scrim;
            rt.decoration = decoration;
            if let Some(state) = community {
                rt.community_rev = state["revision"].as_u64();
                rt.community = state;
            }
            if let Some(state) = background {
                rt.background_rev = state["revision"].as_u64();
                rt.background = state;
            }
            rt.loaded = true;
            recompute(cx);
        });
    })
    .detach();
}

/// Recomputes the theme now (after theme safe mode flips).
pub fn reapply(cx: &mut App) {
    if cx.has_global::<ThemeRuntime>() {
        recompute(cx);
    }
}

/// Evaluates the appearance and applies it: palette overrides, the forced
/// light/dark mode (and its restore), and the wallpaper.
fn recompute(cx: &mut App) {
    let safe = crate::dialogs::shortcuts::theme_safe_mode(cx);
    let (inputs, was_forced) = {
        let rt = cx.global::<ThemeRuntime>();
        let community_state = &rt.community;
        let inputs = ThemeInputs {
            theme_color: normalize_theme_color(&rt.theme_color),
            accent_override: rt.accent_override,
            // Theme safe mode (Mod+Alt+Shift+T) drops the community and
            // override CSS until it is turned off.
            community: if safe {
                None
            } else {
                community_input(community_state)
            },
            override_css: if safe {
                None
            } else {
                override_css_input(community_state)
            },
            background: background_input(&rt.background, &rt.decoration),
            scrim: if rt.scrim.is_empty() {
                "balanced".to_string()
            } else {
                rt.scrim.clone()
            },
        };
        (inputs, rt.forced.is_some())
    };
    let (light, dark, current) = {
        let kit = theme(cx);
        (
            kit.base_palette(Mode::Light).clone(),
            kit.base_palette(Mode::Dark).clone(),
            kit.mode,
        )
    };
    let (viewport, os_dark) = {
        let rt = cx.global::<ThemeRuntime>();
        (rt.viewport, rt.os_dark)
    };
    let env = ComputeEnv {
        viewport,
        reduce_motion: reduce_motion(cx),
        os_dark,
    };
    let computed = compute_in(&inputs, &light, &dark, current, env);
    set_overrides(computed.overrides, None, cx);
    set_radius(computed.radius.unwrap_or(RADIUS), cx);
    set_metrics(computed.metrics, cx);
    fonts::set_theme_font(computed.font, cx);
    match computed.forced_mode {
        Some(mode) => {
            if current != mode {
                set_mode(mode, None, cx);
            }
        }
        None if was_forced => restore_saved_mode(cx),
        None => {}
    }
    let rt = cx.global_mut::<ThemeRuntime>();
    rt.forced = computed.forced_mode;
    let previous = std::mem::replace(&mut rt.wallpaper, computed.wallpaper);
    // A new image replaces a shown one with a crossfade (not the first one,
    // and not under reduced motion): `appliedImageUrl === null` and
    // `reduceBackgroundImageMotion` commit straight away.
    match (&previous.app, &rt.wallpaper.app) {
        (Some(old), Some(new)) if old.url != new.url && !env.reduce_motion => {
            rt.fade = Some(Fade {
                from: old.clone(),
                created: Instant::now(),
                started: None,
            });
        }
        (_, Some(_)) if !env.reduce_motion => {}
        _ => rt.fade = None,
    }
    rt.frost = computed.frost;
    rt.viewport_sig = viewport_signature(
        &computed.viewport_conds,
        env.viewport.unwrap_or(DEFAULT_VIEWPORT),
    );
    rt.viewport_conds = computed.viewport_conds;
    rt.wallpaper_mode = Some(computed.wallpaper_mode);
    if computed.report != rt.report {
        let r = &computed.report;
        if !r.ignored_selectors.is_empty() || r.ignored_properties > 0 || !r.ignored_vars.is_empty()
        {
            tracing::info!(
                selectors = ?r.ignored_selectors,
                properties = r.ignored_properties,
                vars = ?r.ignored_vars,
                "theme CSS the native app cannot draw"
            );
        }
    }
    rt.report = computed.report;
    rt.reduce_motion = env.reduce_motion;
    cx.refresh_windows();
}

/// `reducedMotionAndBlur`: no crossfade, no frosted backdrops.
fn reduce_motion(cx: &App) -> bool {
    cx.try_global::<ThemeRuntime>()
        .and_then(|rt| rt.session.as_ref()?.upgrade())
        .is_some_and(|session| session.read(cx).pref_bool("reducedMotionAndBlur", false))
}

/// Re-evaluates the CSS when what it depends on moved without a theme event:
/// the window's CSS size crossed an `@media` threshold, or the mode (which
/// picks `prefers-color-scheme` and the wallpaper hooks) changed. Runs from
/// the wallpaper layer, so it follows every frame the window is drawn; the
/// recompute itself is queued, not run inside the render.
fn sync_viewport(window: &Window, cx: &mut App) {
    if !cx.has_global::<ThemeRuntime>() {
        return;
    }
    let id = window.window_handle().window_id();
    if cx.global_mut::<ThemeRuntime>().watched_window.replace(id) != Some(id) {
        window
            .observe_window_appearance(|_, cx| on_os_appearance(cx))
            .detach();
    }
    let viewport = view_css(window);
    let mode = theme(cx).mode;
    let os_dark = matches!(
        window.appearance(),
        gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
    );
    let rt = cx.global_mut::<ThemeRuntime>();
    rt.viewport = Some(viewport);
    let os_changed = rt.os_dark.is_some_and(|d| d != os_dark);
    rt.os_dark = Some(os_dark);
    if !rt.loaded || rt.sync_pending {
        return;
    }
    let expected_mode = rt.forced.unwrap_or(mode);
    let stale = os_changed
        || viewport_signature(&rt.viewport_conds, viewport) != rt.viewport_sig
        || rt.wallpaper_mode.is_some_and(|m| m != expected_mode);
    if stale {
        rt.sync_pending = true;
        cx.defer(|cx| {
            if cx.has_global::<ThemeRuntime>() {
                cx.global_mut::<ThemeRuntime>().sync_pending = false;
                recompute(cx);
            }
        });
    }
}

/// After a background image or a mode-fixing theme goes away: back to the
/// saved `ThemeMode` (`applySavedThemeMode`).
fn restore_saved_mode(cx: &mut App) {
    let fallback = cx.global::<ThemeRuntime>().mode_pref.clone();
    let backend = cx
        .global::<ThemeRuntime>()
        .session
        .as_ref()
        .and_then(WeakEntity::upgrade)
        .and_then(|session| session.read(cx).backend.clone());
    match backend {
        Some(backend) => cx
            .spawn(async move |cx| {
                let saved = backend
                    .call(|h| h.config_string(CONFIG_THEME_MODE, "system"))
                    .await
                    .unwrap_or(fallback);
                cx.update(|cx| apply_saved_mode(&saved, cx));
            })
            .detach(),
        None => apply_saved_mode(&fallback, cx),
    }
}

fn apply_saved_mode(pref: &str, cx: &mut App) {
    let rt = cx.global_mut::<ThemeRuntime>();
    rt.mode_pref = pref.to_string();
    if rt.forced.is_some() {
        return;
    }
    let mode = resolve_mode(pref, cx);
    set_mode(mode, None, cx);
    cx.refresh_windows();
}

// ------------------------------------------------------------ Hooks for the page

fn update_and_apply(cx: &mut App, change: impl FnOnce(&mut ThemeRuntime)) {
    ensure(cx);
    let rt = cx.global_mut::<ThemeRuntime>();
    change(rt);
    if rt.loaded {
        recompute(cx);
    }
}

/// `setThemeColorPreference` took effect.
pub fn set_theme_color(color: &str, cx: &mut App) {
    update_and_apply(cx, |rt| rt.theme_color = color.to_string());
}

/// `setCommunityThemeAccentOverride` took effect.
pub fn set_accent_override(value: bool, cx: &mut App) {
    update_and_apply(cx, |rt| rt.accent_override = value);
}

/// `updateScrim` took effect.
pub fn set_scrim(scrim: &str, cx: &mut App) {
    update_and_apply(cx, |rt| rt.scrim = scrim.to_string());
}

/// The decoration image was set or cleared (`""`).
pub fn set_decoration(url: &str, cx: &mut App) {
    update_and_apply(cx, |rt| rt.decoration = url.trim().to_string());
}

/// `setThemeModePreference`: stores `ThemeMode` / `lastDarkTheme` and the
/// kit's mode follows (the OS appearance for `system`). A community theme
/// that owns the mode leaves everything as is.
pub fn set_theme_mode(
    mode: &str,
    session: &gpui::Entity<Session>,
    window: &mut Window,
    cx: &mut App,
) {
    ensure(cx);
    let safe = crate::dialogs::shortcuts::theme_safe_mode(cx);
    let community_owns_mode = !safe
        && community_input(&cx.global::<ThemeRuntime>().community).is_some_and(|c| c.controls_mode);
    if community_owns_mode {
        return;
    }
    cx.global_mut::<ThemeRuntime>().mode_pref = mode.to_string();
    let mut entries = vec![(CONFIG_THEME_MODE, mode.to_string())];
    if mode != "system" && mode != "light" {
        entries.push(("lastDarkTheme", mode.to_string()));
    }
    session.update(cx, |s, cx| s.set_config(entries, cx));
    // A background image fixes dark: the saved mode comes back with it.
    if !mode_forced(cx) {
        let resolved = resolve_mode(mode, cx);
        set_mode(resolved, Some(window), cx);
    }
    cx.refresh_windows();
}

/// The saved `ThemeMode`, once it is known.
pub fn saved_mode(cx: &App) -> Option<&str> {
    cx.try_global::<ThemeRuntime>()
        .map(|rt| rt.mode_pref.as_str())
        .filter(|mode| !mode.is_empty())
}

/// A community theme or the background image fixes light/dark right now.
pub fn mode_forced(cx: &App) -> bool {
    cx.try_global::<ThemeRuntime>()
        .is_some_and(|rt| rt.forced.is_some())
}

// ------------------------------------------------------------ Wallpaper layers

/// The window's size in CSS pixels.
fn view_css(window: &Window) -> (f32, f32) {
    let size = css_size(window.viewport_size());
    (f32::from(size.width), f32::from(size.height))
}

/// `image`'s pixels, filtered, and the opacity of its arrival fade; `None`
/// while it loads or the filter is applied.
fn wallpaper_ready(
    image: &WallpaperImage,
    window: &mut Window,
    cx: &mut App,
) -> Option<(Arc<RenderImage>, f32)> {
    let size = window.viewport_size();
    let hint = f32::from(size.width).max(f32::from(size.height)).max(1.);
    let source: SharedString = image.url.clone().into();
    wallpaper_pixels(
        &source,
        hint,
        &image.filter,
        image.fit,
        view_css(window),
        window,
        cx,
    )
}

/// One wallpaper layer (`background-image` / `size` / `opacity`) with
/// `extra` times its opacity.
fn wallpaper_div(
    image: &WallpaperImage,
    pixels: Arc<RenderImage>,
    arrival: f32,
    extra: f32,
) -> AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .overflow_hidden()
        .opacity(image.opacity * arrival * extra)
        .child(
            img(ImageSource::Render(pixels))
                .size_full()
                .object_fit(image.fit.object_fit()),
        )
        .into_any_element()
}

fn wallpaper_layer(
    image: &WallpaperImage,
    extra: f32,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let (pixels, arrival) = wallpaper_ready(image, window, cx)?;
    Some(wallpaper_div(image, pixels, arrival, extra))
}

/// `cubic-bezier(0.23, 1, 0.32, 1)` (`--ease-out-ui`, the crossfade's
/// timing function) at progress `t`.
fn ease_out_ui(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let bezier = |p1: f32, p2: f32, s: f32| {
        3. * (1. - s) * (1. - s) * s * p1 + 3. * (1. - s) * s * s * p2 + s * s * s
    };
    // Solve x(s) = t by bisection, then read y.
    let (mut low, mut high) = (0f32, 1f32);
    for _ in 0..24 {
        let mid = (low + high) / 2.;
        if bezier(0.23, 0.32, mid) < t {
            low = mid;
        } else {
            high = mid;
        }
    }
    bezier(1., 1., (low + high) / 2.)
}

/// The whole-window wallpaper (`.vrcx-0-app-root::before`): the background
/// image, or a community theme's `--vrcx-0-wallpaper-image`, with its
/// `--vrcx-0-wallpaper-filter`; a changed image crossfades in over the old
/// one (`.vrcx-0-background-image-transition-layer`). Place it as the first
/// child of the shell root, over the root's own background and under
/// everything else. `None` when no wallpaper is set (or it is loading).
pub fn background_layer(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    sync_viewport(window, cx);
    let (image, fade) = {
        let rt = cx.try_global::<ThemeRuntime>()?;
        (rt.wallpaper.app.clone()?, rt.fade.clone())
    };
    let Some(fade) = fade else {
        return wallpaper_layer(&image, 1., window, cx);
    };
    let incoming = wallpaper_ready(&image, window, cx);
    let progress = match (&incoming, fade.started) {
        (Some(_), Some(at)) => (at.elapsed().as_secs_f32() / CROSSFADE.as_secs_f32()).min(1.),
        (Some(_), None) => {
            if let Some(f) = cx.global_mut::<ThemeRuntime>().fade.as_mut() {
                f.started = Some(Instant::now());
            }
            0.
        }
        (None, _) => 0.,
    };
    let timed_out = incoming.is_none() && fade.created.elapsed() > PRELOAD_TIMEOUT;
    if progress >= 1. || timed_out {
        cx.global_mut::<ThemeRuntime>().fade = None;
        let (pixels, arrival) = incoming?;
        return Some(wallpaper_div(&image, pixels, arrival, 1.));
    }
    window.request_animation_frame();
    let old = wallpaper_layer(&fade.from, 1., window, cx);
    let new = incoming
        .map(|(pixels, arrival)| wallpaper_div(&image, pixels, arrival, ease_out_ui(progress)));
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .children(old)
            .children(new)
            .into_any_element(),
    )
}

/// The wallpaper behind the routed page only (`.vrcx-0-main-content::before`,
/// `--vrcx-0-main-content-wallpaper-image`). Place it as the first child of
/// the main content area (which must be `relative`).
pub fn main_content_background_layer(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let image = cx.try_global::<ThemeRuntime>()?.wallpaper.main.clone()?;
    wallpaper_layer(&image, 1., window, cx)
}

/// `backdrop-filter: blur(..)` for a surface a theme asked it of (with
/// `!important`: `globals.css` turns every backdrop filter off otherwise, and
/// so does `reducedMotionAndBlur`). GPUI has no backdrop filter, so this draws
/// what the filter would see: the app wallpaper with its own filter and the
/// surface's, pre-blurred, positioned in window coordinates and clipped to
/// the surface (`bounds`, in window pixels; the clip is the rectangle, not
/// its rounded corners). Place the result as the first child of the surface
/// (which must be `relative`), under its translucent fill. `surface` is one
/// of [`surface`]'s colours. `None` when the surface has no frost, there is
/// no wallpaper or it is not ready.
pub fn frosted_backdrop(
    surface: &str,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    if reduce_motion(cx) {
        return None;
    }
    let (wallpaper, frost) = {
        let rt = cx.try_global::<ThemeRuntime>()?;
        (rt.wallpaper.app.clone()?, rt.frost.get(surface)?.clone())
    };
    let size = window.viewport_size();
    let hint = f32::from(size.width).max(f32::from(size.height)).max(1.);
    let source: SharedString = wallpaper.url.clone().into();
    let (pixels, arrival) = wallpaper_pixels(
        &source,
        hint,
        &wallpaper.filter.then(&frost),
        wallpaper.fit,
        view_css(window),
        window,
        cx,
    )?;
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .overflow_hidden()
            .opacity(wallpaper.opacity * arrival * frost.opacity())
            .child(
                img(ImageSource::Render(pixels))
                    .absolute()
                    .left(-bounds.origin.x)
                    .top(-bounds.origin.y)
                    .w(size.width)
                    .h(size.height)
                    .object_fit(wallpaper.fit.object_fit()),
            )
            .into_any_element(),
    )
}

/// Where each frosted surface was last laid out, in window pixels.
#[derive(Default)]
struct FrostBounds(HashMap<&'static str, Bounds<Pixels>>);

impl Global for FrostBounds {}

/// A frosted surface's backdrop, for a surface that does not know its own
/// bounds: place it as the first child of the surface (which must be
/// `relative`). It paints what `backdrop-filter` shows under the surface's
/// translucent background: the app surface, the blurred wallpaper
/// ([`frosted_backdrop`]), then the surface's own fill on top, so the
/// surface's `bg` (painted beneath its children) is covered exactly once.
/// `radius` rounds the fills like the surface (the blurred image itself is
/// clipped to the surface's rectangle: GPUI clips to rectangles). It
/// measures where it is laid out; a move shows on the next frame, which it
/// asks for. `None` (nothing added) when the theme gives the surface no
/// frost.
pub fn frost_layer(
    surface: &'static str,
    radius: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    cx.try_global::<ThemeRuntime>()?.frost.get(surface)?;
    let last = cx
        .try_global::<FrostBounds>()
        .and_then(|b| b.0.get(surface).copied());
    let backdrop = last.and_then(|bounds| frosted_backdrop(surface, bounds, window, cx));
    let p = theme(cx).palette().clone();
    let fill = |color: Hsla| {
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .rounded(radius)
            .bg(color)
    };
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .when_some(backdrop, |el, backdrop| {
                el.child(fill(p.get("vrcx-0-app-surface")))
                    .child(backdrop)
                    .child(fill(p.get(surface)))
            })
            .child(
                gpui::canvas(
                    move |bounds, window, cx| {
                        let store = cx.default_global::<FrostBounds>();
                        if store.0.insert(surface, bounds) != Some(bounds) {
                            window.refresh();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::super::css::{cascade, Col};
    use super::*;

    #[test]
    fn only_the_system_mode_follows_the_os() {
        assert!(follows_os("system"));
        assert!(follows_os(""));
        assert!(!follows_os("light"));
        assert!(!follows_os("dark"));
        assert!(!follows_os("midnight"));
    }
    use serde_json::json;
    use vrcx_0_native_kit::theme::KitTheme;

    fn bases() -> (Palette, Palette) {
        let kit = KitTheme::load(Mode::Dark);
        (
            kit.base_palette(Mode::Light).clone(),
            kit.base_palette(Mode::Dark).clone(),
        )
    }

    fn inputs() -> ThemeInputs {
        ThemeInputs {
            theme_color: "default".into(),
            scrim: "balanced".into(),
            ..Default::default()
        }
    }

    fn rgb(color: Hsla) -> (u8, u8, u8) {
        let c = gpui::Rgba::from(color);
        let byte = |v: f32| (v * 255.).round() as u8;
        (byte(c.r), byte(c.g), byte(c.b))
    }

    #[test]
    fn globals_evaluate_to_the_exported_palette() {
        // The engine reproduces the export for most variables; this is what
        // lets unchanged colours keep their exact values.
        let kit = KitTheme::load(Mode::Dark);
        let rules = globals_rules();
        let mut checked = 0;
        let mut off = Vec::new();
        for (is_dark, mode) in [(false, Mode::Light), (true, Mode::Dark)] {
            let vars = cascade(rules, is_dark);
            let palette = kit.base_palette(mode);
            for name in palette.names().filter(|n| !n.contains('/')) {
                let Some(col) = eval_var(&vars, name) else {
                    continue;
                };
                checked += 1;
                let exported = Col::from_hsla(palette.get(name));
                if col.distance(exported) > 0.04 {
                    off.push(format!("{mode:?} {name}"));
                }
            }
        }
        assert!(checked > 150, "only {checked} variables evaluated");
        assert!(off.len() * 10 < checked, "too far from the export: {off:?}");
    }

    #[test]
    fn plain_appearance_overrides_nothing() {
        let (light, dark) = bases();
        let computed = compute(&inputs(), &light, &dark, Mode::Dark);
        assert!(computed.overrides.is_empty());
        assert_eq!(computed.forced_mode, None);
        assert_eq!(computed.wallpaper, Wallpaper::default());
    }

    #[test]
    fn accent_presets_and_custom_colours() {
        assert_eq!(accent_colors("default"), None);
        assert_eq!(accent_colors("not-a-colour"), None);
        let blue = accent_colors("Blue").unwrap();
        assert_eq!((blue[0].as_str(), blue[1].as_str()), ("#155dfc", "#3080ff"));
        let custom = accent_colors("#FFD000").unwrap();
        assert_eq!(custom[0], "#ffd000");
        assert_eq!(custom[2], "#000000");
        assert_eq!(accent_colors("#102030").unwrap()[2], "#ffffff");
        assert_eq!(accent_colors("#abc").unwrap()[0], "#aabbcc");
    }

    #[test]
    fn accent_sets_primary_ring_and_what_derives_from_them() {
        let (light, dark) = bases();
        let computed = compute(
            &ThemeInputs {
                theme_color: "blue".into(),
                ..inputs()
            },
            &light,
            &dark,
            Mode::Dark,
        );
        // Dark mode uses the `-dark` shade (blue-500).
        assert_eq!(rgb(computed.overrides.dark["primary"]), (0x30, 0x80, 0xff));
        assert_eq!(rgb(computed.overrides.light["primary"]), (0x15, 0x5d, 0xfc));
        assert_eq!(rgb(computed.overrides.dark["ring"]), (0x51, 0xa2, 0xff));
        assert_eq!(
            rgb(computed.overrides.dark["primary-foreground"]),
            (0xef, 0xf6, 0xff)
        );
        // `--state-selected-surface` is `color-mix(primary 10%, transparent)`.
        let selected = computed.overrides.dark["state-selected-surface"];
        assert!((selected.a - 0.1).abs() < 0.01, "{}", selected.a);
        assert_eq!(
            rgb(computed.overrides.dark["object-selected-border"]),
            (0x30, 0x80, 0xff)
        );
        assert!(computed.overrides.dark.contains_key("vrcx-0-resize-accent"));
    }

    #[test]
    fn a_theme_that_owns_the_accent_blocks_the_users_colour() {
        let (light, dark) = bases();
        let community = CommunityInput {
            css: ":root { --primary: #ff00ff; }".into(),
            controls_accent: true,
            controls_mode: false,
            dark_mode: true,
        };
        let mut input = ThemeInputs {
            theme_color: "blue".into(),
            community: Some(community),
            ..inputs()
        };
        let computed = compute(&input, &light, &dark, Mode::Dark);
        assert_eq!(rgb(computed.overrides.dark["primary"]), (255, 0, 255));
        // With the override on, the users colour wins again.
        input.accent_override = true;
        let computed = compute(&input, &light, &dark, Mode::Dark);
        assert_eq!(rgb(computed.overrides.dark["primary"]), (0x30, 0x80, 0xff));
        // The neutral accent over a theme restores the defaults.
        input.theme_color = "default".into();
        let computed = compute(&input, &light, &dark, Mode::Dark);
        // The neutral dark primary is the export's own colour: unchanged
        // (or within rounding of it).
        if let Some(color) = computed.overrides.dark.get("primary") {
            let primary = rgb(*color);
            assert!(
                primary.0 > 200 && primary.0.abs_diff(primary.1) <= 1,
                "{primary:?}"
            );
        }
    }

    #[test]
    fn community_css_variables_map_to_the_palette_per_mode() {
        let (light, dark) = bases();
        let community = CommunityInput {
            css: r#"
                :root { --background: #ffffff; --radius: 1rem; }
                .dark { --background: #102030; --foreground: #f0e0d0 }
                .sidebar { --x: 1 }
            "#
            .into(),
            controls_accent: false,
            controls_mode: true,
            dark_mode: true,
        };
        let computed = compute(
            &ThemeInputs {
                community: Some(community),
                ..inputs()
            },
            &light,
            &dark,
            Mode::Light,
        );
        assert_eq!(
            rgb(computed.overrides.dark["background"]),
            (0x10, 0x20, 0x30)
        );
        assert_eq!(
            rgb(computed.overrides.dark["foreground"]),
            (0xf0, 0xe0, 0xd0)
        );
        // Variables derived from `--background` follow it.
        assert!(computed.overrides.dark.contains_key("surface-canvas"));
        assert!(computed
            .overrides
            .dark
            .contains_key("vrcx-0-main-content-surface"));
        // Light mode keeps its white background (the export's value).
        assert!(!computed.overrides.light.contains_key("background"));
        assert_eq!(computed.forced_mode, Some(Mode::Dark));
        // `--radius` is mapped, not reported.
        assert_eq!(computed.radius, Some(16.));
        assert!(!computed
            .report
            .ignored_vars
            .contains(&"--radius".to_string()));
        assert!(computed
            .report
            .ignored_selectors
            .contains(&".sidebar".to_string()));
    }

    #[test]
    fn unsupported_values_are_reported_not_applied() {
        let (light, dark) = bases();
        let input = ThemeInputs {
            override_css: Some(":root { --background: calc(1 + 1); --muted: #123456 }".into()),
            ..inputs()
        };
        let computed = compute(&input, &light, &dark, Mode::Dark);
        assert!(!computed.overrides.dark.contains_key("background"));
        assert_eq!(rgb(computed.overrides.dark["muted"]), (0x12, 0x34, 0x56));
        assert!(computed
            .report
            .ignored_vars
            .iter()
            .any(|v| v.starts_with("--background")));
    }

    #[test]
    fn the_background_image_dims_the_surfaces_and_fixes_dark() {
        let (light, dark) = bases();
        let input = ThemeInputs {
            background: Some(BackgroundInput {
                image: "https://example.com/a \"b\".jpg".into(),
                decoration: false,
            }),
            ..inputs()
        };
        let computed = compute(&input, &light, &dark, Mode::Light);
        assert_eq!(computed.forced_mode, Some(Mode::Dark));
        let wallpaper = computed.wallpaper.app.unwrap();
        assert_eq!(wallpaper.url, "https://example.com/a \"b\".jpg");
        assert_eq!(wallpaper.opacity, 1.);
        let o = &computed.overrides.dark;
        // `balanced`: content 42%, chrome 40%.
        assert!(o["vrcx-0-main-surface"].a < 0.001);
        assert!((o["vrcx-0-main-content-surface"].a - 0.42).abs() < 0.01);
        assert!((o["vrcx-0-titlebar-surface"].a - 0.40).abs() < 0.01);
        assert!((o["vrcx-0-table-surface"].a - 0.50).abs() < 0.01);
        assert!((o["card"].a - 0.50).abs() < 0.01);
        // The app surface stays opaque (the image paints over it).
        assert!(o.get("vrcx-0-app-surface").is_none_or(|c| c.a > 0.99));
    }

    #[test]
    fn scrim_levels() {
        let bg = |decoration| BackgroundInput {
            image: "x".into(),
            decoration,
        };
        let subtle = scrim_css(&bg(false), "subtle");
        assert!(subtle.contains("--vrcx-0-titlebar-surface: transparent;"));
        assert!(subtle.contains("var(--background) 22%"));
        assert!(!subtle.contains("--content-secondary"));
        let clear = scrim_css(&bg(false), "clear");
        assert!(
            clear.contains("--vrcx-0-titlebar-surface: color-mix(in oklch, var(--background) 75%")
        );
        assert!(clear.contains("--content-tertiary"));
        // A decoration never has a chrome lighter than the content.
        assert!(scrim_css(&bg(true), "subtle")
            .contains("--vrcx-0-titlebar-surface: color-mix(in oklch, var(--background) 22%"));
        // Unknown levels are `balanced`.
        assert_eq!(
            scrim_css(&bg(false), "?"),
            scrim_css(&bg(false), "balanced")
        );
    }

    #[test]
    fn wallpaper_hooks_from_theme_css() {
        let (light, dark) = bases();
        let input = ThemeInputs {
            override_css: Some(
                ":root { --vrcx-0-wallpaper-image: url('https://x/y.png'); --vrcx-0-wallpaper-opacity: 0.5; --vrcx-0-main-content-wallpaper-image: url(https://x/z.png) }"
                    .into(),
            ),
            ..inputs()
        };
        let computed = compute(&input, &light, &dark, Mode::Dark);
        let app = computed.wallpaper.app.unwrap();
        assert_eq!((app.url.as_str(), app.opacity), ("https://x/y.png", 0.5));
        assert_eq!(computed.wallpaper.main.unwrap().url, "https://x/z.png");
        // Not reported as unsupported.
        assert!(computed.report.ignored_vars.is_empty());
    }

    #[test]
    fn state_json_to_inputs() {
        let state = json!({
            "enabled": true,
            "installedTheme": {
                "themeId": "a", "accentMode": false, "modeSwitch": true, "darkMode": false
            },
            "installedCssSnapshot": ":root{}",
            "overrideCss": "  ",
            "overrideCssEnabled": true,
        });
        let community = community_input(&state).unwrap();
        assert!(community.controls_accent);
        assert!(!community.controls_mode);
        assert!(!community.dark_mode);
        assert_eq!(community.css, ":root{}");
        assert_eq!(override_css_input(&state), None);
        let off = json!({ "enabled": false, "installedTheme": { "themeId": "a" } });
        assert_eq!(community_input(&off), None);
        let none_installed = json!({ "enabled": true, "installedTheme": null });
        assert_eq!(community_input(&none_installed), None);
        let with_css = json!({ "overrideCss": ":root{}", "overrideCssEnabled": true });
        assert_eq!(override_css_input(&with_css).as_deref(), Some(":root{}"));

        let bg = json!({
            "enabled": true,
            "snapshot": { "imageUrl": "", "imagePath": "C:\\a.png" }
        });
        let found = background_input(&bg, "").unwrap();
        assert_eq!(
            (found.image.as_str(), found.decoration),
            ("C:\\a.png", false)
        );
        assert_eq!(background_input(&json!({ "enabled": false }), ""), None);
        let decoration = background_input(&json!(null), " https://x/d.png ").unwrap();
        assert_eq!(
            (decoration.image.as_str(), decoration.decoration),
            ("https://x/d.png", true)
        );
    }

    // ---- radius, sizes, fonts

    fn with_css(css: &str) -> ThemeInputs {
        ThemeInputs {
            override_css: Some(css.into()),
            ..inputs()
        }
    }

    fn compute_css(css: &str, env: ComputeEnv) -> Computed {
        let (light, dark) = bases();
        compute_in(&with_css(css), &light, &dark, Mode::Dark, env)
    }

    #[test]
    fn radius_follows_the_variable_and_calc() {
        let none = ComputeEnv::default();
        assert_eq!(
            compute_css(":root { --radius: 0.5rem }", none).radius,
            Some(8.)
        );
        assert_eq!(
            compute_css(":root { --radius: calc(0.5rem + 4px) }", none).radius,
            Some(12.)
        );
        assert_eq!(compute_css(":root { --radius: 0 }", none).radius, Some(0.));
        // Unchanged (the globals value), or not a length: no override.
        assert_eq!(
            compute_css(":root { --radius: 0.625rem }", none).radius,
            None
        );
        let bad = compute_css(":root { --radius: wide }", none);
        assert_eq!(bad.radius, None);
        assert!(bad
            .report
            .ignored_vars
            .contains(&"--radius (unsupported value)".to_string()));
        assert_eq!(compute_css(":root { --x: 1 }", none).radius, None);
    }

    #[test]
    fn size_hooks_map_to_metrics() {
        let css = ":root { --vrcx-0-table-row-height: 3rem; --vrcx-0-main-content-gutter: calc(0.25rem * 2); --vrcx-0-page-pad: 0; --text-xs: 1rem; --vrcx-0-side-panel-min-width: 15rem }";
        let computed = compute_css(css, ComputeEnv::default());
        assert_eq!(computed.metrics["vrcx-0-table-row-height"], 48.);
        assert_eq!(computed.metrics["vrcx-0-main-content-gutter"], 8.);
        assert_eq!(computed.metrics["vrcx-0-page-pad"], 0.);
        // 15rem is `globals.css`'s own value: not an override.
        assert!(!computed.metrics.contains_key("vrcx-0-side-panel-min-width"));
        // `--text-xs` has no native hook: a size that is not mapped.
        assert!(computed
            .report
            .ignored_vars
            .contains(&"--text-xs".to_string()));
        assert!(!computed
            .report
            .ignored_vars
            .iter()
            .any(|v| v.contains("table-row-height")));
    }

    #[test]
    fn fonts_follow_the_web_cascade() {
        let none = ComputeEnv::default();
        let family = |css: &str| compute_css(css, none).font;
        assert_eq!(
            family("body { font-family: 'Inter', sans-serif }"),
            Some(vec!["Inter".to_string(), "sans-serif".to_string()])
        );
        // The app's inline `--vrcx-app-font-family` wins unless `!important`.
        assert_eq!(
            family(":root { --vrcx-app-font-family: Georgia, serif }"),
            None
        );
        assert_eq!(
            family(":root { --vrcx-app-font-family: Georgia, serif !important }"),
            Some(vec!["Georgia".to_string(), "serif".to_string()])
        );
        // `--font-sans` is baked into the utility by `@theme inline`.
        assert_eq!(family(":root { --font-sans: Georgia }"), None);
        // A property beats the variables; inherit changes nothing.
        assert_eq!(
            family("* { font-family: Arial } :root { --vrcx-app-font-family: Georgia !important }"),
            Some(vec!["Arial".to_string()])
        );
        assert_eq!(family("body { font-family: inherit }"), None);
        assert_eq!(family(":root { --a: #fff }"), None);
    }

    // ---- @media

    #[test]
    fn media_blocks_follow_the_mode_and_the_window() {
        let css = "@media (prefers-color-scheme: dark) { :root { --background: #101010 } } @media (max-width: 500px) { :root { --vrcx-0-page-pad: 4px } }";
        let narrow = ComputeEnv {
            viewport: Some((400., 700.)),
            reduce_motion: false,
            os_dark: None,
        };
        let wide = ComputeEnv {
            viewport: Some((900., 700.)),
            reduce_motion: false,
            os_dark: None,
        };
        let computed = compute_css(css, narrow);
        // Dark sees `dark`, light does not.
        assert_eq!(
            rgb(computed.overrides.dark["background"]),
            (0x10, 0x10, 0x10)
        );
        assert!(!computed.overrides.light.contains_key("background"));
        assert_eq!(computed.metrics["vrcx-0-page-pad"], 4.);
        assert_eq!(computed.viewport_conds.len(), 1);
        assert!(compute_css(css, wide).metrics.is_empty());
        // Nothing here is unsupported.
        assert!(computed.report.ignored_selectors.is_empty());
    }

    // ---- surfaces

    #[test]
    fn surface_selectors_override_the_colour_the_surface_paints() {
        let css = r#"
            .vrcx-0-titlebar { background: #102030 }
            .dark [data-slot='card'] { background: color-mix(in oklch, var(--card) 30%, transparent); color: #eeeeee }
            body { background: #111111 }
            .vrcx-0-main-content { background: url(a.png) }
            .some-class { background: red }
        "#;
        let computed = compute_css(css, ComputeEnv::default());
        let dark = &computed.overrides.dark;
        assert_eq!(rgb(dark["vrcx-0-titlebar-surface"]), (0x10, 0x20, 0x30));
        assert!((dark["card"].a - 0.3).abs() < 0.01);
        assert_eq!(rgb(dark["card-foreground"]), (0xee, 0xee, 0xee));
        assert_eq!(rgb(dark["background"]), (0x11, 0x11, 0x11));
        // `.dark [data-slot=card]` leaves light mode alone.
        assert!(!computed.overrides.light.contains_key("card"));
        // The titlebar is not a root variable: what derives from
        // `--background` is untouched.
        assert!(!dark.contains_key("surface-canvas"));
        assert!(computed
            .report
            .ignored_selectors
            .contains(&".some-class".to_string()));
        // The image background has no native counterpart.
        assert_eq!(computed.report.ignored_properties, 2);
    }

    #[test]
    fn backdrop_filters_are_kept_per_surface_only_with_important() {
        let css = ".vrcx-0-statusbar { backdrop-filter: blur(12px) saturate(1.2) !important } .vrcx-0-titlebar { backdrop-filter: blur(8px) } [data-slot='card'] { backdrop-filter: drop-shadow(0 0 1px red) !important }";
        let computed = compute_css(css, ComputeEnv::default());
        let status = &computed.frost["vrcx-0-statusbar-surface"];
        assert_eq!(
            status.ops,
            vec![
                super::super::wallpaper::FilterOp::Blur(12.),
                super::super::wallpaper::FilterOp::Saturate(1.2),
            ]
        );
        assert!(!computed.frost.contains_key("vrcx-0-titlebar-surface"));
        assert!(!computed.frost.contains_key("card"));
        assert!(computed
            .report
            .ignored_vars
            .iter()
            .any(|v| v.contains("drop-shadow")));
    }

    // ---- wallpaper filter, size

    #[test]
    fn the_background_image_carries_the_webs_wallpaper_filter() {
        let (light, dark) = bases();
        let input = ThemeInputs {
            background: Some(BackgroundInput {
                image: "a.png".into(),
                decoration: false,
            }),
            ..inputs()
        };
        let computed = compute(&input, &light, &dark, Mode::Dark);
        let wallpaper = computed.wallpaper.app.unwrap();
        assert_eq!(
            wallpaper.filter.ops,
            vec![
                super::super::wallpaper::FilterOp::Saturate(1.08),
                super::super::wallpaper::FilterOp::Contrast(0.96),
            ]
        );
        assert_eq!(wallpaper.fit, Fit::Cover);
    }

    #[test]
    fn wallpaper_hooks_set_filter_opacity_size_and_note_the_rest() {
        let css = ":root { --vrcx-0-wallpaper-image: url(a.png); --vrcx-0-wallpaper-filter: blur(6px) opacity(50%); --vrcx-0-wallpaper-opacity: 0.8; --vrcx-0-wallpaper-size: contain; --vrcx-0-wallpaper-position: top left; --vrcx-0-wallpaper-repeat: repeat }";
        let computed = compute_css(css, ComputeEnv::default());
        let app = computed.wallpaper.app.unwrap();
        // The hook's opacity times the filter's.
        assert!((app.opacity - 0.4).abs() < 1e-5);
        assert_eq!(app.fit, Fit::Contain);
        assert_eq!(
            app.filter.ops[0],
            super::super::wallpaper::FilterOp::Blur(6.)
        );
        let notes = &computed.report.ignored_vars;
        assert!(notes
            .iter()
            .any(|n| n.starts_with("--vrcx-0-wallpaper-position")));
        assert!(notes
            .iter()
            .any(|n| n.starts_with("--vrcx-0-wallpaper-repeat")));
        assert!(!notes
            .iter()
            .any(|n| n.starts_with("--vrcx-0-wallpaper-size")));
        // A fully transparent wallpaper is none.
        let gone = compute_css(
            ":root { --vrcx-0-wallpaper-image: url(a.png); --vrcx-0-wallpaper-filter: opacity(0) }",
            ComputeEnv::default(),
        );
        assert_eq!(gone.wallpaper.app, None);
        // A size with no native equivalent is reported and covers.
        let odd = compute_css(
            ":root { --vrcx-0-wallpaper-image: url(a.png); --vrcx-0-wallpaper-size: 300px 200px }",
            ComputeEnv::default(),
        );
        assert_eq!(odd.wallpaper.app.unwrap().fit, Fit::Cover);
        assert!(odd
            .report
            .ignored_vars
            .iter()
            .any(|n| n.starts_with("--vrcx-0-wallpaper-size")));
    }

    #[test]
    fn the_scrim_fills_cards_through_a_surface_rule() {
        let css = scrim_css(
            &BackgroundInput {
                image: "x".into(),
                decoration: false,
            },
            "balanced",
        );
        assert!(css.contains("--vrcx-0-wallpaper-filter: saturate(1.08) contrast(0.96);"));
        assert!(
            css.contains("[data-slot='card'] {\n  background: color-mix(in oklch, var(--card) 50%")
        );
    }

    #[test]
    fn the_crossfade_easing_is_the_apps_ease_out() {
        assert!(ease_out_ui(0.).abs() < 1e-3);
        assert!((ease_out_ui(1.) - 1.).abs() < 1e-3);
        // `cubic-bezier(0.23, 1, 0.32, 1)` is steep first: well past the
        // linear value early on, and monotonic.
        assert!(ease_out_ui(0.1) > 0.3);
        let mut last = 0.;
        for i in 1..=20 {
            let v = ease_out_ui(i as f32 / 20.);
            assert!(v >= last, "{v} < {last}");
            last = v;
        }
    }
}
