//! Makes the saved theme appearance draw natively: the accent colour
//! (`applyThemeColor`), the active community theme's CSS and the user's
//! custom CSS (`syncCommunityStyleLayers`), and the background image with
//! its scrim (`appearanceService.ts`).
//!
//! The web app does this with CSS variables on `<html>`. Here the same
//! cascade is evaluated ([`super::css`]: `globals.css`'s `:root` / `.dark`
//! blocks, then the layers in the order the web app stacks them) and every
//! palette colour whose value changed becomes a kit palette override
//! (`vrcx_0_native_kit::theme::set_overrides`). Colours that do not change
//! keep the exact values of the export.
//!
//! App wiring (shell / main, not this module):
//!
//! * call [`init`] once with the session (it observes the session itself:
//!   it loads the saved appearance when the backend is up and follows the
//!   `communityThemeState` / `backgroundImageState` events);
//! * place [`background_layer`] as the first child of the shell root, after
//!   its `bg(vrcx-0-app-surface)`, so the wallpaper sits behind the content;
//!   [`main_content_background_layer`] likewise inside the routed main
//!   content area (the `--vrcx-0-main-content-wallpaper-*` hooks).

use std::collections::HashMap;
use std::sync::OnceLock;

use gpui::{div, prelude::*, AnyElement, App, Global, Hsla, WeakEntity, Window};
use serde_json::Value;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::theme::{set_mode, set_overrides, theme, Mode, Palette, ThemeOverrides};

use super::css::{cascade, eval_var, parse_number, parse_rules, parse_url, CssReport, Decl, Rule};
use super::logic::{normalize_theme_color, DEFAULT_THEME_COLOR_KEY};
use super::{
    CONFIG_ACCENT_OVERRIDE, CONFIG_DECORATION, CONFIG_SCRIM, CONFIG_THEME_COLOR, CONFIG_THEME_MODE,
};
use crate::session::Session;

/// `globals.css`: the colour variables the palette export came from.
const GLOBALS_CSS: &str = include_str!("../../../../src/styles/globals.css");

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

/// A wallpaper to paint: the image and its opacity.
#[derive(Clone, Debug, PartialEq)]
pub struct WallpaperImage {
    pub url: String,
    pub opacity: f32,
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
    let rule = |is_dark: bool, [primary, foreground, ring]: [String; 3]| Rule {
        light: !is_dark,
        dark: is_dark,
        spec: 300,
        decls: vec![
            decl("--primary", &primary),
            decl("--primary-foreground", &foreground),
            decl("--ring", &ring),
        ],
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

/// The `:root` block of `buildBackgroundImageCss`: the wallpaper hooks and
/// the translucent surfaces over it (the selector rules after it style web
/// elements and have no native counterpart; the card fill is applied in
/// [`compute`]).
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
        ":root {{\n  --vrcx-0-wallpaper-image: url({});\n  --vrcx-0-wallpaper-opacity: 1;{text_tokens}\n  --surface-shell: color-mix(in oklch, var(--background) {content}%, transparent);\n  --surface-panel: color-mix(in oklch, var(--background) 10%, transparent);\n  --surface-raised: color-mix(in oklch, var(--background) 16%, transparent);\n  --vrcx-0-app-surface: var(--background);\n  --vrcx-0-titlebar-surface: {chrome_surface};\n  --vrcx-0-main-surface: transparent;\n  --vrcx-0-main-content-surface: color-mix(in oklch, var(--background) {content}%, transparent);\n  --vrcx-0-sidebar-surface: {chrome_surface};\n  --vrcx-0-sidebar-inset-surface: transparent;\n  --vrcx-0-side-panel-surface: var(--surface-shell);\n  --vrcx-0-statusbar-surface: {chrome_surface};\n  --vrcx-0-table-surface: color-mix(in oklch, var(--background) {}%, transparent);\n  --vrcx-0-table-header-surface: color-mix(in oklch, var(--background) {}%, transparent);\n}}\n",
        css_string(&background.image),
        content + 8,
        content + 14,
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
        match eval_var(themed, name) {
            Some(after) => {
                if before.distance(after) > 0.002 {
                    out.insert(name.to_string(), after.to_hsla());
                }
            }
            None => {
                let var = format!("--{name}");
                if themed.get(&var) != base.get(&var) {
                    let note = format!("{var} (unsupported value)");
                    if !report.ignored_vars.contains(&note) {
                        report.ignored_vars.push(note);
                    }
                }
            }
        }
    }
    out
}

fn wallpaper_of(vars: &HashMap<String, String>, prefix: &str) -> Option<WallpaperImage> {
    let url = parse_url(vars.get(&format!("--{prefix}-image"))?)?;
    let opacity = vars
        .get(&format!("--{prefix}-opacity"))
        .and_then(|v| parse_number(v))
        .unwrap_or(1.)
        .clamp(0., 1.);
    (opacity > 0.).then_some(WallpaperImage { url, opacity })
}

/// The palette overrides, forced mode and wallpaper for `inputs`. `light` and
/// `dark` are the exported palettes; `current` is the mode in use (it picks
/// the wallpaper variables when nothing fixes the mode).
pub fn compute(inputs: &ThemeInputs, light: &Palette, dark: &Palette, current: Mode) -> Computed {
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

    // Variables the palette has no colour for (sizes, fonts, ...).
    for rule in &theme_rules {
        for d in &rule.decls {
            let name = d.name.trim_start_matches("--");
            let known = light.contains(name)
                || name.starts_with("vrcx-0-wallpaper-")
                || name.starts_with("vrcx-0-main-content-wallpaper-");
            if !known && !report.ignored_vars.contains(&d.name) && report.ignored_vars.len() < 50 {
                report.ignored_vars.push(d.name.clone());
            }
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
    for (is_dark, palette) in [(false, light), (true, dark)] {
        let base = cascade(globals, is_dark);
        let vars = cascade(&all, is_dark);
        let mut changed = changed_colors(palette, &base, &vars, &mut report);
        if inputs.background.is_some() {
            // `[data-slot='card']`: cards are translucent over the image.
            let (_, content, _) = scrim_level(&inputs.scrim);
            let mut card = changed
                .get("card")
                .copied()
                .unwrap_or_else(|| palette.get("card"));
            card.a *= (content + 8) as f32 / 100.;
            changed.insert("card".to_string(), card);
        }
        if is_dark == (wallpaper_mode == Mode::Dark) {
            wallpaper = Wallpaper {
                app: wallpaper_of(&vars, "vrcx-0-wallpaper"),
                main: wallpaper_of(&vars, "vrcx-0-main-content-wallpaper"),
            };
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
    }
}

// ------------------------------------------------------------ State -> inputs

/// `state.enabled` with an installed theme: the community input.
pub fn community_input(state: &Value) -> Option<CommunityInput> {
    if !state
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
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
    if !state
        .get("overrideCssEnabled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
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
    if !state
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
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
    wallpaper: Wallpaper,
    report: CssReport,
}

impl Global for ThemeRuntime {}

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
    let (loaded, loading, known_community, known_background) = {
        let rt = cx.global::<ThemeRuntime>();
        (rt.loaded, rt.loading, rt.community_rev, rt.background_rev)
    };
    if !loaded {
        if !loading && has_backend {
            start_load(session, cx);
        }
        return;
    }
    let community_changed = community_rev.is_some() && community_rev != known_community;
    let background_changed = background_rev.is_some() && background_rev != known_background;
    if !community_changed && !background_changed {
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

/// Evaluates the appearance and applies it: palette overrides, the forced
/// light/dark mode (and its restore), and the wallpaper.
/// Recomputes the theme now (after theme safe mode flips).
pub fn reapply(cx: &mut App) {
    if cx.has_global::<ThemeRuntime>() {
        recompute(cx);
    }
}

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
    let computed = compute(&inputs, &light, &dark, current);
    set_overrides(computed.overrides, None, cx);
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
    rt.wallpaper = computed.wallpaper;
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
    cx.refresh_windows();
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

/// The saved `ThemeMode` changed (the mode itself is the caller's to set
/// unless [`mode_forced`]).
pub fn set_theme_mode(mode: &str, cx: &mut App) {
    ensure(cx);
    cx.global_mut::<ThemeRuntime>().mode_pref = mode.to_string();
}

/// A community theme or the background image fixes light/dark right now.
pub fn mode_forced(cx: &App) -> bool {
    cx.try_global::<ThemeRuntime>()
        .is_some_and(|rt| rt.forced.is_some())
}

// ------------------------------------------------------------ Wallpaper layers

fn wallpaper_layer(image: &WallpaperImage, window: &Window) -> AnyElement {
    let size = window.viewport_size();
    let hint = f32::from(size.width).max(f32::from(size.height)).max(1.);
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .overflow_hidden()
        .opacity(image.opacity)
        .child(RemoteImage::new(image.url.clone()).size_hint(hint))
        .into_any_element()
}

/// The whole-window wallpaper (`.vrcx-0-app-root::before`): the background
/// image, or a community theme's `--vrcx-0-wallpaper-image`. Place it as the
/// first child of the shell root, over the root's own background and under
/// everything else. `None` when no wallpaper is set.
pub fn background_layer(window: &Window, cx: &App) -> Option<AnyElement> {
    let image = cx.try_global::<ThemeRuntime>()?.wallpaper.app.as_ref()?;
    Some(wallpaper_layer(image, window))
}

/// The wallpaper behind the routed page only (`.vrcx-0-main-content::before`,
/// `--vrcx-0-main-content-wallpaper-image`). Place it as the first child of
/// the main content area (which must be `relative`).
pub fn main_content_background_layer(window: &Window, cx: &App) -> Option<AnyElement> {
    let image = cx.try_global::<ThemeRuntime>()?.wallpaper.main.as_ref()?;
    Some(wallpaper_layer(image, window))
}

#[cfg(test)]
mod tests {
    use super::super::css::Col;
    use super::*;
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
        assert!(computed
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
}
