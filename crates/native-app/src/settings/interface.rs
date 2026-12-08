//! The Interface tab (`SettingsInterfaceTab.tsx` and its cards:
//! `SettingsInterfaceAppearanceCard`, `...ThemesCard`, `...DisplayCards`,
//! `...ProfileAppearanceCard`, `...UserDialogCard`, `...UserColorsCard`),
//! plus the three dialogs the tab opens (`TablePageSizesDialog`,
//! `TableLimitsDialog`, `CustomFontDialog`).
//!
//! Every setting is stored through [`Prefs`], which also patches the
//! session's preference snapshot, so the ones the native app already reads
//! apply at once: table density, striped tables and reduced motion (feed and
//! decorations), the date and time format, the feed time mode, the nickname
//! / note / memo hiding, instance-id and age-gated display, the profile
//! decorations, and the new-dashboard button in the nav. The language
//! switches the kit's locale. Settings with no native consumer yet (zoom
//! scaling, fonts, accessible status dots, user-name colours, trust colours,
//! ctrl+wheel zoom, table page sizes and entry limits) are persisted in the
//! TSX's config keys and formats, ready for their consumers.

use gpui::{
    div, prelude::*, px, AnyElement, AnyView, App, Context, Entity, FontWeight, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::{json, Value};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::forms::{field_description, field_error, label, NumberField};
use vrcx_0_native_kit::i18n::{set_locale, t, t_with};
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::{DropdownMenu, MenuItem};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::theme::{radius_md, radius_xl, text, theme};

use super::fields::{
    self, button_row, card, multi_toggle_row, section_heading, segmented_row, select_row,
    switch_row, switch_row_inverted, tab_page, Row, ToggleItem,
};
use super::state::Prefs;
use super::TabEnv;
use crate::dialogs::host;
use crate::entity::actions::toast;

pub fn view(env: &TabEnv, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| InterfaceTab::new(env.clone(), window, cx))
        .into()
}

// ------------------------------------------------------------- Constants

/// `MIN_ZOOM_LEVEL` / `MAX_ZOOM_LEVEL` / `DEFAULT_ZOOM_LEVEL`.
const MIN_ZOOM: i64 = 50;
const MAX_ZOOM: i64 = 200;
const DEFAULT_ZOOM: i64 = 100;

/// `APP_FONT_FAMILIES` without `custom` and `system_ui` (the dropdown's).
const WESTERN_FONTS: [&str; 7] = [
    "inter",
    "noto_sans",
    "geist",
    "nunito_sans",
    "ibm_plex_sans",
    "jetbrains_mono",
    "fantasque_sans_mono",
];
/// `APP_CJK_FONT_PACKS`.
const CJK_PACKS: [&str; 3] = ["noto", "puhuiti", "system"];
/// `CONFIGURABLE_CJK_FONT_LOCALES`.
const CJK_LOCALES: [&str; 4] = ["ja", "ko", "zh-CN", "zh-TW"];

/// `languageCodes` with each language's own name (`getLanguageName`).
const LANGUAGES: [(&str, &str); 11] = [
    ("cs", "Čeština"),
    ("de", "Deutsch"),
    ("en", "English"),
    ("es", "Español"),
    ("fr", "Français"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("pt", "Português"),
    ("ru", "Русский"),
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
];

/// `USER_NAME_COLOUR_STYLES`.
const NAME_COLOUR_STYLES: [&str; 4] = ["classic", "pastel", "warm", "cool"];

/// `TRUST_COLOR_ENTRIES`: key, label key and preset colours.
const TRUST_COLORS: [(&str, &str, &[&str]); 7] = [
    (
        "untrusted",
        "view.settings.appearance.user_colors.trust_levels.visitor",
        &["#CCCCCC"],
    ),
    (
        "basic",
        "view.settings.appearance.user_colors.trust_levels.new_user",
        &["#1778ff"],
    ),
    (
        "known",
        "view.settings.appearance.user_colors.trust_levels.user",
        &["#2bcf5c"],
    ),
    (
        "trusted",
        "view.settings.appearance.user_colors.trust_levels.known_user",
        &["#ff7b42"],
    ),
    (
        "veteran",
        "view.settings.appearance.user_colors.trust_levels.trusted_user",
        &[
            "#b18fff", "#8143e6", "#ff69b4", "#b52626", "#ffd000", "#abcdef",
        ],
    ),
    (
        "vip",
        "view.settings.appearance.user_colors.trust_levels.vrchat_team",
        &["#ff2626"],
    ),
    (
        "troll",
        "view.settings.appearance.user_colors.trust_levels.nuisance",
        &["#782f2f"],
    ),
];
/// `TRUST_COLOR_DEFAULTS`.
const TRUST_DEFAULTS: [&str; 7] = [
    "#CCCCCC", "#1778FF", "#2BCF5C", "#FF7B42", "#B18FFF", "#FF2626", "#782F2F",
];

// -------------------------------------------------------- Value helpers

/// `normalizeZoomLevel`: a whole number in 50..=200, 100 when not a number.
fn normalize_zoom(raw: &str) -> i64 {
    let raw = raw.trim();
    let value = if raw.is_empty() {
        Some(0.)
    } else {
        raw.parse::<f64>().ok().filter(|v| v.is_finite())
    };
    match value {
        Some(v) => (v.trunc() as i64).clamp(MIN_ZOOM, MAX_ZOOM),
        None => DEFAULT_ZOOM,
    }
}

/// `isValidTrustColor`: `#RRGGBB`.
fn is_hex_color(value: &str) -> bool {
    let value = value.trim();
    value.len() == 7 && value.starts_with('#') && value[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// `normalizeTrustColors`: the seven colours of a stored object, each
/// `#RRGGBB` upper case or its default.
fn trust_colors(stored: Option<&Value>) -> Vec<String> {
    TRUST_COLORS
        .iter()
        .zip(TRUST_DEFAULTS)
        .map(|((key, _, _), default)| {
            let color = stored
                .and_then(|v| v.get(*key))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if is_hex_color(color) {
                color.to_uppercase()
            } else {
                default.to_string()
            }
        })
        .collect()
}

fn parse_color(hex: &str) -> gpui::Hsla {
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    gpui::rgb(v).into()
}

/// `normalizeTablePageSizes`.
fn normalize_page_sizes(sizes: &[i64]) -> Vec<i64> {
    let mut values: Vec<i64> = sizes
        .iter()
        .copied()
        .filter(|v| (1..=1000).contains(v))
        .collect();
    values.sort_unstable();
    values.dedup();
    if values.is_empty() {
        vec![10, 15, 20, 25, 50, 100]
    } else {
        values
    }
}

/// `TABLE_PAGE_SIZE_SUGGESTIONS` and the draft, as the dialog lists them
/// (`buildTablePageSizeOptions`).
fn page_size_options(draft: &[i64]) -> Vec<i64> {
    let mut all = vec![5, 10, 15, 20, 25, 30, 50, 75, 100, 150, 200, 250, 500, 1000];
    all.extend_from_slice(draft);
    normalize_page_sizes(&all)
}

/// `resolveTablePageSize`: the current size when allowed, else the nearest.
fn resolve_page_size(current: i64, sizes: &[i64]) -> i64 {
    if sizes.contains(&current) {
        return current;
    }
    sizes
        .iter()
        .copied()
        .min_by_key(|s| (s - current).abs())
        .unwrap_or(20)
}

fn stored_page_sizes(prefs: &Prefs, cx: &App) -> Vec<i64> {
    let stored: Vec<i64> = match prefs.json("tablePageSizes", cx) {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_i64).collect(),
        Some(Value::String(text)) => serde_json::from_str(&text).unwrap_or_default(),
        _ => Vec::new(),
    };
    normalize_page_sizes(&stored)
}

/// `quoteCssFontFamilyName`.
fn quote_font_name(name: &str) -> String {
    const GENERIC: [&str; 13] = [
        "serif",
        "sans-serif",
        "monospace",
        "cursive",
        "fantasy",
        "system-ui",
        "ui-serif",
        "ui-sans-serif",
        "ui-monospace",
        "ui-rounded",
        "emoji",
        "math",
        "fangsong",
    ];
    let name = name.trim();
    if name.is_empty() {
        return String::new();
    }
    if (name.starts_with('\'') && name.ends_with('\''))
        || (name.starts_with('"') && name.ends_with('"'))
        || GENERIC.contains(&name.to_lowercase().as_str())
    {
        return name.to_string();
    }
    format!("'{}'", name.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// `composeCustomFontFamily`.
fn compose_custom_font(primary: &str, secondary: &str, over: &str) -> String {
    let over = over.trim();
    if !over.is_empty() {
        return over.to_string();
    }
    let (primary, secondary) = (primary.trim(), secondary.trim());
    let mut parts = Vec::new();
    if !primary.is_empty() {
        parts.push(quote_font_name(primary));
    }
    if !secondary.is_empty() && !secondary.eq_ignore_ascii_case(primary) {
        parts.push(quote_font_name(secondary));
    }
    if parts.is_empty() {
        return String::new();
    }
    parts.push("system-ui".into());
    parts.join(", ")
}

/// One entry of a font list (`FONT_FAMILY_TOKEN_PATTERN`): a bare name of
/// letters, digits, `_`, `-` and spaces starting with a letter, `_` or `-`,
/// or a quoted string.
fn is_font_token(token: &str) -> bool {
    let token = token.trim();
    let mut chars = token.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if first == '\'' || first == '"' {
        let body: Vec<char> = token.chars().skip(1).collect();
        if body.last() != Some(&first) || body.len() < 2 {
            return false;
        }
        let inner = &body[..body.len() - 1];
        let mut i = 0;
        while i < inner.len() {
            if inner[i] == '\\' {
                i += 2;
                if i > inner.len() {
                    return false;
                }
                continue;
            }
            if inner[i] == first {
                return false;
            }
            i += 1;
        }
        return true;
    }
    (first.is_alphabetic() || first == '-' || first == '_')
        && token
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c.is_whitespace())
}

/// `isValidFontFamilyList`.
fn is_valid_font_list(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 200 {
        return false;
    }
    // A comma inside a quoted name would split wrongly, as in the TSX.
    value.split(',').all(is_font_token)
}

fn reset_to(prefs: &Prefs, key: &'static str) -> impl Fn(&mut Window, &mut App) + 'static {
    let prefs = prefs.clone();
    move |_, cx| prefs.reset(key, cx)
}

fn options(items: &[(&str, &str)], cx: &App) -> Vec<(String, SharedString)> {
    items
        .iter()
        .map(|(value, key)| (value.to_string(), t(key, cx)))
        .collect()
}

// ------------------------------------------------------------------- Tab

struct InterfaceTab {
    env: TabEnv,
    prefs: Prefs,
    zoom: Entity<InputState>,
    /// The seven trust-colour fields.
    trust_inputs: Vec<Entity<InputState>>,
    trust_open: bool,
    _subscriptions: Vec<Subscription>,
}

impl InterfaceTab {
    fn new(env: TabEnv, window: &mut Window, cx: &mut Context<Self>) -> Self {
        env.watch(cx);
        let prefs = env.prefs.clone();
        let zoom_text = normalize_zoom(&env.session.read(cx).zoom_level);
        let zoom_text = if env.session.read(cx).zoom_level.is_empty() {
            DEFAULT_ZOOM
        } else {
            zoom_text
        };
        let zoom = fields::number_state(zoom_text, window, cx);
        let colors = trust_colors(prefs.json("trustColor", cx).as_ref());
        let trust_inputs: Vec<Entity<InputState>> = colors
            .iter()
            .map(|c| fields::text_state("#RRGGBB", c, window, cx))
            .collect();
        let mut subscriptions = vec![fields::on_commit(
            &zoom,
            window,
            cx,
            |this, text, window, cx| {
                this.save_zoom(&text, window, cx);
            },
        )];
        for (ix, input) in trust_inputs.iter().enumerate() {
            subscriptions.push(fields::on_commit(
                input,
                window,
                cx,
                move |this, text, window, cx| {
                    this.save_trust_color(ix, &text, window, cx);
                },
            ));
        }
        Self {
            env,
            prefs,
            zoom,
            trust_inputs,
            trust_open: false,
            _subscriptions: subscriptions,
        }
    }

    /// `saveInterfaceZoomLevel` / `setZoomLevelPreference`: stores
    /// `VRCX_ZoomLevel` (the status bar's zoom reads it). The native UI is
    /// not scaled by it yet (see `shell/status_bar.rs`'s `set_zoom`).
    fn save_zoom(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let level = normalize_zoom(text);
        self.env.session.update(cx, |s, cx| {
            s.zoom_level = level.to_string();
            s.set_config(vec![("VRCX_ZoomLevel", level.to_string())], cx);
            cx.notify();
        });
        self.zoom.update(cx, |input, cx| {
            input.set_value(level.to_string(), window, cx)
        });
    }

    /// `saveTrustColor`: one colour of the `VRCX_trustColor` object.
    fn save_trust_color(
        &mut self,
        ix: usize,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((key, _, _)) = TRUST_COLORS.get(ix) else {
            return;
        };
        let mut colors = trust_colors(self.prefs.json("trustColor", cx).as_ref());
        if !is_hex_color(value) {
            toast(ToastKind::Error, "Invalid color. Use #RRGGBB.", cx);
            let current = colors[ix].clone();
            self.trust_inputs[ix].update(cx, |input, cx| input.set_value(current, window, cx));
            return;
        }
        colors[ix] = value.trim().to_uppercase();
        let _ = key;
        self.write_trust_colors(&colors, cx);
        let shown = colors[ix].clone();
        self.trust_inputs[ix].update(cx, |input, cx| input.set_value(shown, window, cx));
    }

    /// `resetTrustColorsPreference`.
    fn reset_trust_colors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let colors: Vec<String> = TRUST_DEFAULTS.iter().map(|c| c.to_string()).collect();
        self.write_trust_colors(&colors, cx);
        for (input, color) in self.trust_inputs.iter().zip(colors) {
            input.update(cx, |input, cx| input.set_value(color, window, cx));
        }
    }

    fn write_trust_colors(&self, colors: &[String], cx: &mut Context<Self>) {
        let mut object = serde_json::Map::new();
        for ((key, _, _), color) in TRUST_COLORS.iter().zip(colors) {
            object.insert((*key).to_string(), json!(color));
        }
        self.prefs.set_json("trustColor", Value::Object(object), cx);
    }

    // ---- Appearance

    fn appearance_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.prefs;
        let session = self.env.session.clone();
        let locale = vrcx_0_native_kit::i18n::current_locale(cx);
        let language = select_row(
            p,
            "interface.appearance.language",
            t("view.settings.appearance.appearance.language", cx),
            LANGUAGES
                .iter()
                .map(|(code, name)| (code.to_string(), SharedString::from(*name)))
                .collect(),
            locale,
            move |code, _, cx| {
                // `setAppLanguagePreference`: the kit's locale and `appLanguage`.
                set_locale(code, cx);
                session.update(cx, |s, cx| {
                    s.set_config(vec![("appLanguage", code.to_string())], cx);
                    cx.notify();
                });
                cx.refresh_windows();
            },
        );

        let zoom = Row::new(
            p,
            Some("interface.appearance.zoom"),
            t("view.settings.appearance.appearance.zoom", cx),
        )
        .control(
            NumberField::new("interface-zoom", &self.zoom)
                .min(MIN_ZOOM as f64)
                .max(MAX_ZOOM as f64)
                .step(1.)
                .width(144.),
        );

        let density = segmented_row(
            p,
            "interface.appearance.table-density",
            t("view.settings.appearance.appearance.table_density", cx),
            vec![
                (
                    "standard".into(),
                    t(
                        "view.settings.appearance.appearance.table_density_standard",
                        cx,
                    ),
                ),
                (
                    "compact".into(),
                    t(
                        "view.settings.appearance.appearance.table_density_compact",
                        cx,
                    ),
                ),
            ],
            &p.string("tableDensity", cx),
            {
                let p = p.clone();
                move |value, _, cx| p.set_string("tableDensity", value, cx)
            },
        )
        .on_reset(reset_to(p, "tableDensity"));

        let mut card = card(
            "interface.appearance",
            t("view.settings.appearance.appearance.header", cx),
            cx,
        )
        .row(language);
        if !cfg!(target_os = "macos") {
            card = card.row(self.font_row(cx));
        }
        card.row(zoom)
            .row(
                switch_row(
                    p,
                    "interface.appearance.ctrl-wheel-zoom",
                    t("view.settings.appearance.appearance.ctrl_wheel_zoom", cx),
                    "ctrlWheelZoom",
                    cx,
                )
                .description(t(
                    "view.settings.appearance.appearance.ctrl_wheel_zoom_description",
                    cx,
                )),
            )
            .row(density)
            .row(switch_row(
                p,
                "interface.appearance.striped-tables",
                t(
                    "view.settings.appearance.appearance.striped_data_table_mode",
                    cx,
                ),
                "dataTableStriped",
                cx,
            ))
            .row(
                switch_row(
                    p,
                    "interface.appearance.reduced-motion",
                    t(
                        "view.settings.appearance.appearance.reduced_motion_and_blur",
                        cx,
                    ),
                    "reducedMotionAndBlur",
                    cx,
                )
                .description(t(
                    "view.settings.appearance.appearance.reduced_motion_and_blur_description",
                    cx,
                )),
            )
            .row(
                switch_row(
                    p,
                    "interface.appearance.accessible-status",
                    t(
                        "view.settings.appearance.appearance.accessible_status_indicators",
                        cx,
                    ),
                    "accessibleStatusIndicators",
                    cx,
                )
                .description(t(
                    "view.settings.appearance.appearance.accessible_status_indicators_description",
                    cx,
                )),
            )
            .into_any_element()
    }

    /// `FontFamilyPreferenceField`: a dropdown of the preset fonts (and the
    /// CJK packs for the languages that have them) and a Custom button.
    fn font_row(&self, cx: &mut Context<Self>) -> Row {
        let p = &self.prefs;
        let family = p.string("appFontFamily", cx);
        let pack = p.string("appCjkFontPack", cx);
        let custom_active = family == "custom";
        let show_pack = CJK_LOCALES.contains(&vrcx_0_native_kit::i18n::current_locale(cx));

        let font_label = |value: &str, cx: &App| -> SharedString {
            match value {
                "inter" => "Inter".into(),
                "noto_sans" => "Noto Sans".into(),
                "nunito_sans" => "Nunito Sans".into(),
                "ibm_plex_sans" => "IBM Plex Sans".into(),
                "jetbrains_mono" => "JetBrains Mono".into(),
                "fantasque_sans_mono" => "Fantasque Sans Mono".into(),
                "system_ui" => t(
                    "view.settings.appearance.appearance.font_family_system_ui",
                    cx,
                ),
                "custom" => t("view.settings.appearance.appearance.font_family_custom", cx),
                _ => t("view.settings.appearance.appearance.font_family_geist", cx),
            }
        };
        let pack_label = |value: &str, cx: &App| -> SharedString {
            match value {
                "noto" => "Noto Sans CJK".into(),
                "puhuiti" => "PuHuiTi CJK".into(),
                _ => t(
                    "view.settings.appearance.appearance.font_family_system_ui",
                    cx,
                ),
            }
        };

        let shown: SharedString = if custom_active {
            let over = p.string("customFontOverride", cx);
            let primary = p.string("customFontPrimary", cx);
            let secondary = p.string("customFontSecondary", cx);
            let selected: Vec<&str> = [primary.trim(), secondary.trim()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect();
            if !over.trim().is_empty() {
                over.trim().to_string().into()
            } else if !selected.is_empty() {
                selected.join(" / ").into()
            } else if !p.string("customFontFamily", cx).trim().is_empty() {
                p.string("customFontFamily", cx).trim().to_string().into()
            } else {
                font_label("custom", cx)
            }
        } else if show_pack {
            format!("{} / {}", font_label(&family, cx), pack_label(&pack, cx)).into()
        } else {
            font_label(&family, cx)
        };

        let mut menu = DropdownMenu::new(
            "interface-font-menu",
            Button::new("interface-font-trigger", shown)
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon_end("chevron-down"),
        )
        .width(200.);
        for value in WESTERN_FONTS {
            let prefs = p.clone();
            let pack = pack.clone();
            menu = menu.entry(
                MenuItem::new(font_label(value, cx))
                    .checked(!custom_active && family == value)
                    .on_select(move |_, cx| save_fonts(&prefs, value, &pack, cx)),
            );
        }
        if show_pack && !custom_active {
            menu = menu.separator();
            for value in CJK_PACKS {
                let prefs = p.clone();
                let family = family.clone();
                menu = menu.entry(
                    MenuItem::new(pack_label(value, cx))
                        .checked(pack == value)
                        .on_select(move |_, cx| save_fonts(&prefs, &family, value, cx)),
                );
            }
        }

        let prefs = p.clone();
        Row::new(
            p,
            Some("interface.appearance.font-family"),
            t("view.settings.appearance.appearance.font_family", cx),
        )
        .description(t(
            "view.settings.appearance.appearance.font_family_description",
            cx,
        ))
        .control_width(320.)
        .control(
            div().flex().items_center().gap(px(8.)).child(menu).child(
                Button::new(
                    "interface-font-custom",
                    t("view.settings.appearance.appearance.font_family_custom", cx),
                )
                .variant(if custom_active {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Outline
                })
                .size(ButtonSize::Sm)
                .icon("settings-2")
                .on_click(move |_, window, cx| open_custom_font(&prefs, window, cx)),
            ),
        )
    }

    // ---- Themes

    fn themes_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        card("interface.themes", t("view.themes.settings.header", cx), cx)
            .gap(12.)
            .child(field_description(
                t("view.themes.settings.description", cx),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .gap(px(4.))
                    .text_size(px(text::SM))
                    .child(
                        div()
                            .text_color(p.get("muted-foreground"))
                            .child(format!("{}:", t("view.themes.settings.current_source", cx))),
                    )
                    // Community themes and background images are not native yet.
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(t("view.themes.source.built_in", cx)),
                    ),
            )
            .child(
                div().flex().child(
                    Button::new(
                        "interface-open-themes",
                        t("view.themes.action.open_themes", cx),
                    )
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Sm)
                    .icon("palette")
                    .on_click(|_, window, cx| {
                        crate::entity::actions::navigate("themes".to_string(), window, cx)
                    }),
                ),
            )
            .into_any_element()
    }

    // ---- Display, navigation, tables, time and date

    fn display_cards(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = &self.prefs;
        let display = card(
            "interface.display",
            t("view.settings.appearance.display.header", cx),
            cx,
        )
        .row(switch_row(
            p,
            "interface.display.show-instance-id",
            t("view.settings.appearance.appearance.show_instance_id", cx),
            "showInstanceIdInLocation",
            cx,
        ))
        .row(
            switch_row(
                p,
                "interface.display.age-gated-instances",
                t(
                    "view.settings.appearance.appearance.age_gated_instances",
                    cx,
                ),
                "isAgeGatedInstancesVisible",
                cx,
            )
            .description(t(
                "view.settings.appearance.appearance.age_gated_instances_description",
                cx,
            )),
        )
        .into_any_element();

        let navigation = card(
            "interface.navigation",
            t("view.settings.interface.navigation.header", cx),
            cx,
        )
        .row(switch_row(
            p,
            "interface.navigation.new-dashboard-button",
            t(
                "view.settings.interface.navigation.show_new_dashboard_button",
                cx,
            ),
            "showNewDashboardButton",
            cx,
        ))
        .into_any_element();

        let prefs = p.clone();
        let limits_prefs = p.clone();
        let tables = card(
            "interface.tables",
            t("view.settings.interface.lists_tables.header", cx),
            cx,
        )
        .row(button_row(
            p,
            Some("interface.tables.page-sizes"),
            t("view.settings.appearance.appearance.table_page_sizes", cx),
            t("common.actions.configure", cx),
            move |window, cx| open_page_sizes(&prefs, window, cx),
        ))
        .row(
            button_row(
                p,
                Some("interface.tables.entry-limits"),
                t(
                    "view.settings.appearance.appearance.table_entries_settings",
                    cx,
                ),
                t("common.actions.configure", cx),
                move |window, cx| open_table_limits(&limits_prefs, window, cx),
            )
            .description(t(
                "view.settings.appearance.appearance.table_entries_settings_description",
                cx,
            )),
        )
        .into_any_element();

        let hour12 = p.bool("dtHour12", cx);
        let week = p.int("weekStartsOn", cx);
        let feed_mode = p.string("feedTimeDisplayMode", cx);
        let time_date = card(
            "interface.time-date",
            t("view.settings.appearance.timedate.header", cx),
            cx,
        )
        .row(
            select_row(
                p,
                "interface.time-date.time-format",
                t("view.settings.appearance.timedate.time_format", cx),
                options(
                    &[
                        ("12", "view.settings.appearance.timedate.time_format_12"),
                        ("24", "view.settings.appearance.timedate.time_format_24"),
                    ],
                    cx,
                ),
                if hour12 { "12" } else { "24" },
                {
                    let p = p.clone();
                    move |value, _, cx| p.set_bool("dtHour12", value == "12", cx)
                },
            )
            .on_reset(reset_to(p, "dtHour12")),
        )
        .row(switch_row(
            p,
            "interface.time-date.iso-date",
            t(
                "view.settings.appearance.timedate.force_iso_date_format",
                cx,
            ),
            "dtIsoFormat",
            cx,
        ))
        .row(
            select_row(
                p,
                "interface.time-date.week-start",
                t("view.settings.appearance.timedate.week_starts_on", cx),
                options(
                    &[
                        ("1", "common.days.monday"),
                        ("0", "common.days.sunday"),
                        ("6", "common.days.saturday"),
                    ],
                    cx,
                ),
                &week.to_string(),
                {
                    let p = p.clone();
                    move |value, _, cx| {
                        // `setIntConfigPreference` min 0, max 6, fallback 1.
                        let next = value.parse::<i64>().map_or(1, |v| v.clamp(0, 6));
                        p.set_int("weekStartsOn", next, cx);
                    }
                },
            )
            .description(t(
                "view.settings.appearance.timedate.week_starts_on_description",
                cx,
            ))
            .on_reset(reset_to(p, "weekStartsOn")),
        )
        .row(
            segmented_row(
                p,
                "interface.time-date.feed-time-display",
                t("view.settings.appearance.timedate.feed_time_display", cx),
                vec![
                    (
                        "exact".into(),
                        t(
                            "view.settings.appearance.timedate.feed_time_display_exact",
                            cx,
                        ),
                    ),
                    (
                        "relative".into(),
                        t(
                            "view.settings.appearance.timedate.feed_time_display_relative",
                            cx,
                        ),
                    ),
                ],
                &feed_mode,
                {
                    let p = p.clone();
                    move |value, _, cx| {
                        // `normalizeFeedTimeDisplayMode`.
                        let value = if value == "exact" {
                            "exact"
                        } else {
                            "relative"
                        };
                        p.set_string("feedTimeDisplayMode", value, cx);
                    }
                },
            )
            .on_reset(reset_to(p, "feedTimeDisplayMode")),
        )
        .into_any_element();

        vec![
            display,
            self.profile_card(cx),
            self.user_dialog_card(cx),
            navigation,
            tables,
            time_date,
        ]
    }

    // ---- Profile appearance and user dialog

    /// One `ProfileDecorationField`: the toggles are (decoration kind, pref).
    fn decoration_row(
        &self,
        setting_id: &'static str,
        label_text: SharedString,
        toggles: &[(&str, &'static str)],
        cx: &App,
    ) -> Row {
        let items = toggles
            .iter()
            .map(|(kind, key)| {
                let key: &'static str = key;
                let prefs = self.prefs.clone();
                ToggleItem {
                    label: t(
                        match *kind {
                            "profileBackground" => "dialog.inventory.background",
                            "profileEffect" => "dialog.inventory.profile_effect",
                            "avatarFrame" => "dialog.inventory.icon_frame",
                            _ => "dialog.inventory.nameplate_effect",
                        },
                        cx,
                    ),
                    checked: self.prefs.bool(key, cx),
                    on_change: std::rc::Rc::new(move |value, _, cx| prefs.set_bool(key, value, cx)),
                }
            })
            .collect();
        multi_toggle_row(&self.prefs, setting_id, label_text, items)
    }

    fn profile_card(&self, cx: &mut Context<Self>) -> AnyElement {
        card(
            "interface.profile-appearance",
            t("view.settings.appearance.profile_appearance.header", cx),
            cx,
        )
        .gap(20.)
        .row(self.decoration_row(
            "interface.profile-appearance.user-dialog",
            t("view.settings.appearance.user_dialog.header", cx),
            &[
                ("profileBackground", "showUserDialogProfileBackground"),
                ("profileEffect", "showUserDialogProfileEffect"),
                ("avatarFrame", "showUserDialogAvatarFrame"),
                ("nameplate", "showUserDialogNameplateEffect"),
            ],
            cx,
        ))
        .row(self.decoration_row(
            "interface.profile-appearance.hover-card",
            t("view.settings.appearance.profile_appearance.hover_card", cx),
            &[
                ("profileEffect", "showHoverCardProfileEffect"),
                ("avatarFrame", "showHoverCardAvatarFrame"),
                ("nameplate", "showHoverCardNameplate"),
            ],
            cx,
        ))
        .row(self.decoration_row(
            "interface.profile-appearance.sidebar",
            t("view.settings.appearance.profile_appearance.sidebar", cx),
            &[
                ("avatarFrame", "showSidebarAvatarFrame"),
                ("nameplate", "showSidebarNameplate"),
            ],
            cx,
        ))
        .child(section_heading(
            t("app.routes.friend_locations", cx),
            None,
            cx,
        ))
        .row(self.decoration_row(
            "interface.profile-appearance.friends-locations-people",
            t("view.friends_locations.view_people", cx),
            &[
                ("avatarFrame", "showFriendsLocationsPeopleAvatarFrame"),
                ("nameplate", "showFriendsLocationsPeopleNameplate"),
            ],
            cx,
        ))
        .row(self.decoration_row(
            "interface.profile-appearance.friends-locations-worlds",
            t("view.friends_locations.view_worlds", cx),
            &[
                ("avatarFrame", "showFriendsLocationsWorldsAvatarFrame"),
                ("nameplate", "showFriendsLocationsWorldsNameplate"),
            ],
            cx,
        ))
        .child(section_heading(t("view.activity.title", cx), None, cx))
        .row(self.decoration_row(
            "interface.profile-appearance.activity-journey",
            t("view.activity.mode.journey", cx),
            &[
                ("avatarFrame", "showActivityJourneyAvatarFrame"),
                ("nameplate", "showActivityJourneyNameplate"),
            ],
            cx,
        ))
        .into_any_element()
    }

    fn user_dialog_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.prefs;
        card(
            "interface.user-dialog",
            t("view.settings.appearance.user_dialog.header", cx),
            cx,
        )
        .row(
            switch_row_inverted(
                p,
                "interface.user-dialog.nicknames",
                t("view.settings.appearance.appearance.nicknames", cx),
                "hideNicknames",
                cx,
            )
            .description(t(
                "view.settings.appearance.appearance.nicknames_description",
                cx,
            )),
        )
        .row(
            switch_row_inverted(
                p,
                "interface.user-dialog.vrchat-notes",
                t("view.settings.appearance.user_dialog.vrchat_notes", cx),
                "hideUserNotes",
                cx,
            )
            .description(t(
                "view.settings.appearance.user_dialog.vrchat_notes_description",
                cx,
            )),
        )
        .row(
            switch_row_inverted(
                p,
                "interface.user-dialog.memos",
                t("view.settings.appearance.user_dialog.vrcx_memos", cx),
                "hideUserMemos",
                cx,
            )
            .description(t(
                "view.settings.appearance.user_dialog.vrcx_memos_description",
                cx,
            )),
        )
        .into_any_element()
    }

    // ---- User colours

    fn user_colors_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.prefs;
        let random = p.bool("randomUserColours", cx);
        let style = p.string("randomUserColourStyle", cx);
        let colors = trust_colors(p.json("trustColor", cx).as_ref());
        let palette = theme(cx).palette().clone();

        let style_row = segmented_row(
            p,
            "interface.user-colors.random-color-style",
            t(
                "view.settings.appearance.user_colors.random_color_style",
                cx,
            ),
            NAME_COLOUR_STYLES
                .iter()
                .map(|s| {
                    (
                        s.to_string(),
                        t(
                            &format!(
                                "view.settings.appearance.user_colors.random_color_styles.{s}"
                            ),
                            cx,
                        ),
                    )
                })
                .collect(),
            &style,
            {
                let p = p.clone();
                move |value, _, cx| {
                    // `normalizeUserNameColourStyle`.
                    let value = if NAME_COLOUR_STYLES.contains(&value) {
                        value
                    } else {
                        "classic"
                    };
                    p.set_string("randomUserColourStyle", value, cx);
                }
            },
        )
        .control_width(320.)
        .on_reset(reset_to(p, "randomUserColourStyle"));

        let swatches = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .mt(px(4.))
            .children(colors.iter().map(|c| {
                div()
                    .size(px(16.))
                    .rounded_full()
                    .border_1()
                    .border_color(palette.get("border"))
                    .bg(parse_color(c))
            }));
        let open = self.trust_open;
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .p(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .font_weight(FontWeight::MEDIUM)
                            .child(t("view.settings.appearance.user_colors.trust_colors", cx)),
                    )
                    .child(field_description(
                        t(
                            "view.settings.appearance.user_colors.trust_colors_description",
                            cx,
                        ),
                        cx,
                    ))
                    .child(swatches),
            )
            .child(
                Button::new("interface-trust-toggle", t("common.actions.configure", cx))
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon_end(if open { "chevron-up" } else { "chevron-down" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.trust_open = !this.trust_open;
                        cx.notify();
                    })),
            );
        let mut collapsible = div()
            .flex()
            .flex_col()
            .w_full()
            .mt(px(8.))
            .mb(px(4.))
            .rounded(radius_xl())
            .border_1()
            .border_color(palette.get("border"))
            .child(header);
        if open {
            let rows =
                TRUST_COLORS
                    .iter()
                    .enumerate()
                    .map(|(ix, (_, label_key, presets))| {
                        let color = colors[ix].clone();
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .p(px(10.))
                            .rounded(radius_md())
                            .border_1()
                            .border_color(palette.get("border"))
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .size(px(12.))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(palette.get("border"))
                                            .bg(parse_color(&color)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(text::SM))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(parse_color(&color))
                                            .child(t(label_key, cx)),
                                    ),
                            )
                            .child(div().flex().gap(px(4.)).children(
                                presets.iter().enumerate().map(|(pi, preset)| {
                                    let preset = preset.to_string();
                                    div()
                                        .id(SharedString::from(format!("trust-preset-{ix}-{pi}")))
                                        .size(px(24.))
                                        .rounded(radius_md())
                                        .border_1()
                                        .border_color(palette.get("border"))
                                        .cursor_pointer()
                                        .bg(parse_color(&preset))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.save_trust_color(ix, &preset, window, cx);
                                        }))
                                }),
                            ))
                            .child(
                                div()
                                    .w(px(130.))
                                    .child(TextInput::new(&self.trust_inputs[ix]).width(130.)),
                            )
                    });
            collapsible = collapsible.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .p(px(12.))
                    .border_t_1()
                    .border_color(palette.get("border"))
                    .child(
                        div().flex().justify_end().child(
                            Button::new(
                                "interface-trust-reset",
                                t("dialog.shared_feed_filters.reset", cx),
                            )
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.reset_trust_colors(window, cx);
                                },
                            )),
                        ),
                    )
                    .child(div().flex().flex_col().gap(px(8.)).children(rows)),
            );
        }

        card(
            "interface.user-colors",
            t("view.settings.appearance.user_colors.header", cx),
            cx,
        )
        .row(
            switch_row(
                p,
                "interface.user-colors.random-colors",
                t(
                    "view.settings.appearance.user_colors.random_colors_from_user_id",
                    cx,
                ),
                "randomUserColours",
                cx,
            )
            .description(t(
                "view.settings.appearance.user_colors.random_colors_from_user_id_description",
                cx,
            )),
        )
        .row_if(random, || style_row)
        .child(collapsible)
        .into_any_element()
    }
}

impl Render for InterfaceTab {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut cards = vec![self.appearance_card(cx), self.themes_card(cx)];
        cards.extend(self.display_cards(cx));
        cards.push(self.user_colors_card(cx));
        tab_page("settings-interface", cards)
    }
}

/// `saveFontFamilyPreference` / `selectCjkFontPack`: both keys are written.
fn save_fonts(prefs: &Prefs, family: &str, pack: &str, cx: &mut App) {
    let family = if WESTERN_FONTS.contains(&family) || family == "system_ui" || family == "custom" {
        family
    } else {
        "geist"
    };
    let pack = if CJK_PACKS.contains(&pack) {
        pack
    } else {
        "noto"
    };
    prefs.set_many(
        vec![
            ("appFontFamily", json!(family), family.to_string()),
            ("appCjkFontPack", json!(pack), pack.to_string()),
        ],
        cx,
    );
}

// --------------------------------------------------------------- Dialogs

/// `DialogFooter` on the dialog host's muted band.
fn dialog_footer(buttons: Vec<AnyElement>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
        .children(buttons)
        .into_any_element()
}

/// `DialogHeader`: title and description.
fn dialog_header(title: SharedString, description: SharedString, cx: &App) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(text::BASE))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(field_description(description, cx))
        .into_any_element()
}

fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    512f32.min(f32::from(viewport.width) - 32.)
}

const PAGE_SIZES_DIALOG: &str = "settings-table-page-sizes";
const LIMITS_DIALOG: &str = "settings-table-limits";
const FONT_DIALOG: &str = "settings-custom-font";

// ---- Table page sizes

struct PageSizesDialog {
    prefs: Prefs,
    draft: Vec<i64>,
    input: Entity<InputState>,
    _subscription: Subscription,
}

impl PageSizesDialog {
    /// `persist`: normalizes and stores `VRCX_tablePageSizes`, and moves
    /// `VRCX_tablePageSize` to an allowed size.
    fn persist(&mut self, sizes: &[i64], cx: &mut Context<Self>) {
        let sizes = normalize_page_sizes(sizes);
        self.draft = sizes.clone();
        self.prefs.set_json("tablePageSizes", json!(sizes), cx);
        let current = self.prefs.int("tablePageSize", cx);
        let next = resolve_page_size(current, &sizes);
        if next != current {
            self.prefs.set_int("tablePageSize", next, cx);
        }
        cx.notify();
    }

    /// `addPageSize`: from the input (Enter or the plus button).
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let text = self.input.read(cx).value().to_string();
        let Some(size) = text
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|v| (1..=1000).contains(v))
        else {
            toast(
                ToastKind::Error,
                t(
                    "view.settings.appearance.appearance.table_page_sizes_error",
                    cx,
                ),
                cx,
            );
            return false;
        };
        let mut next = self.draft.clone();
        next.push(size);
        self.persist(&next, cx);
        self.input.update(cx, |i, cx| i.set_value("", window, cx));
        true
    }

    fn toggle(&mut self, size: i64, cx: &mut Context<Self>) {
        let mut next = self.draft.clone();
        if next.contains(&size) {
            next.retain(|s| *s != size);
        } else {
            next.push(size);
        }
        self.persist(&next, cx);
    }
}

impl Render for PageSizesDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let filter = self.input.read(cx).value().trim().to_string();
        let options: Vec<i64> = page_size_options(&self.draft)
            .into_iter()
            .filter(|s| filter.is_empty() || s.to_string().contains(&filter))
            .collect();
        let chips = self.draft.iter().map(|size| {
            let size = *size;
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(22.))
                .pl(px(8.))
                .pr(px(4.))
                .rounded_full()
                .bg(p.get("secondary"))
                .text_size(px(text::XS))
                .child(size.to_string())
                .child(
                    Button::new(("page-size-remove", size as usize), "")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::IconXs)
                        .icon("x")
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle(size, cx))),
                )
        });
        let list = options.iter().map(|size| {
            let size = *size;
            div()
                .id(("page-size-option", size as usize))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .py(px(6.))
                .rounded(radius_md())
                .cursor_pointer()
                .hover(|s| s.bg(p.get("accent")))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(size, cx)))
                .child(Checkbox::new(
                    ("page-size-check", size as usize),
                    self.draft.contains(&size),
                ))
                .child(div().text_size(px(text::SM)).child(size.to_string()))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(dialog_header(
                t("view.settings.appearance.appearance.table_page_sizes", cx),
                t(
                    "view.settings.appearance.appearance.table_page_sizes_description",
                    cx,
                ),
                cx,
            ))
            .child(div().flex().flex_wrap().gap(px(8.)).children(chips))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label(
                        t("view.settings.appearance.appearance.table_page_sizes", cx),
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                NumberField::new("page-size-input", &self.input)
                                    .min(1.)
                                    .max(1000.)
                                    .width(160.),
                            )
                            .child(
                                Button::new("page-size-add", "")
                                    .variant(ButtonVariant::Outline)
                                    .size(ButtonSize::IconSm)
                                    .icon("plus")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.add(window, cx);
                                    })),
                            ),
                    )
                    .child(field_description("1-1000", cx)),
            )
            .child(
                ScrollArea::new("page-size-list")
                    .max_h(px(256.))
                    .rounded(radius_md())
                    .border_1()
                    .border_color(p.get("border"))
                    .p(px(4.))
                    .child(div().flex().flex_col().children(list)),
            )
    }
}

fn open_page_sizes(prefs: &Prefs, window: &mut Window, cx: &mut App) {
    let prefs = prefs.clone();
    let draft = stored_page_sizes(&prefs, cx);
    let input = fields::text_state("", "", window, cx);
    let dialog = cx.new(|cx| {
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this: &mut PageSizesDialog, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.add(window, cx);
                }
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        );
        PageSizesDialog {
            prefs,
            draft,
            input,
            _subscription: subscription,
        }
    });
    let footer_dialog = dialog.clone();
    host::open(
        PAGE_SIZES_DIALOG,
        dialog,
        host::DialogSpec::popover(dialog_width).footer(move |_, cx| {
            let dialog = footer_dialog.clone();
            dialog_footer(
                vec![Button::new("page-sizes-ok", t("dialog.alertdialog.ok", cx))
                    .on_click(move |_, window, cx| {
                        // `save`: a pending input is added first.
                        let pending = !dialog.read(cx).input.read(cx).value().trim().is_empty();
                        if pending {
                            let added = dialog.update(cx, |d, cx| d.add(window, cx));
                            if added {
                                toast(ToastKind::Success, t("common.settings_saved", cx), cx);
                                host::close(PAGE_SIZES_DIALOG, window, cx);
                            }
                        } else {
                            host::close(PAGE_SIZES_DIALOG, window, cx);
                        }
                    })
                    .into_any_element()],
                cx,
            )
        }),
        window,
        cx,
    );
}

// ---- Table limits

/// `TABLE_MAX_SIZE_MIN` / `MAX`, `SEARCH_LIMIT_MIN` / `MAX`.
const TABLE_MAX_SIZE: (i64, i64) = (100, 10_000);
const SEARCH_LIMIT: (i64, i64) = (10_000, 100_000);

struct LimitsDialog {
    max_size: Entity<InputState>,
    search_limit: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl LimitsDialog {
    fn parse(state: &Entity<InputState>, range: (i64, i64), cx: &App) -> Result<i64, ()> {
        state
            .read(cx)
            .value()
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|v| (range.0..=range.1).contains(v))
            .ok_or(())
    }

    fn valid(&self, cx: &App) -> bool {
        Self::parse(&self.max_size, TABLE_MAX_SIZE, cx).is_ok()
            && Self::parse(&self.search_limit, SEARCH_LIMIT, cx).is_ok()
    }
}

impl Render for LimitsDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let range = |(min, max): (i64, i64)| [("min", min.to_string()), ("max", max.to_string())];
        let max_error = Self::parse(&self.max_size, TABLE_MAX_SIZE, cx).is_err();
        let search_error = Self::parse(&self.search_limit, SEARCH_LIMIT, cx).is_err();
        let max_field = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(label(
                t("prompt.table_entries_settings.table_max_entries", cx),
                cx,
            ))
            .child(
                NumberField::new("limits-max", &self.max_size)
                    .min(TABLE_MAX_SIZE.0 as f64)
                    .max(TABLE_MAX_SIZE.1 as f64)
                    .width(200.),
            )
            .child(if max_error {
                field_error(
                    t_with(
                        "prompt.table_entries_settings.table_max_entries_error",
                        &range(TABLE_MAX_SIZE),
                        cx,
                    ),
                    cx,
                )
            } else {
                field_description(
                    t_with(
                        "prompt.table_entries_settings.table_max_entries_hint",
                        &range(TABLE_MAX_SIZE),
                        cx,
                    ),
                    cx,
                )
            });
        let warning = t(
            "prompt.table_entries_settings.search_limit_returns_warning",
            cx,
        );
        let search_field = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(label(
                t("prompt.table_entries_settings.search_limit_returns", cx),
                cx,
            ))
            .child(
                NumberField::new("limits-search", &self.search_limit)
                    .min(SEARCH_LIMIT.0 as f64)
                    .max(SEARCH_LIMIT.1 as f64)
                    .width(200.),
            )
            .child(if search_error {
                field_error(
                    t_with(
                        "prompt.table_entries_settings.search_limit_returns_error",
                        &range(SEARCH_LIMIT),
                        cx,
                    ),
                    cx,
                )
            } else {
                field_description(
                    t_with(
                        "prompt.table_entries_settings.search_limit_returns_hint",
                        &range(SEARCH_LIMIT),
                        cx,
                    ),
                    cx,
                )
            })
            .child(field_description(warning, cx));
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(dialog_header(
                t("prompt.table_entries_settings.header", cx),
                t("prompt.table_entries_settings.description", cx),
                cx,
            ))
            .child(max_field)
            .child(search_field)
    }
}

fn open_table_limits(prefs: &Prefs, window: &mut Window, cx: &mut App) {
    let prefs = prefs.clone();
    let max = prefs.int("tableLimits.maxTableSize", cx);
    let search = prefs.int("tableLimits.searchLimit", cx);
    let max_size = fields::number_state(max, window, cx);
    let search_limit = fields::number_state(search, window, cx);
    let dialog = cx.new(|cx| {
        let subscriptions = [&max_size, &search_limit]
            .into_iter()
            .map(|state| {
                cx.subscribe_in(
                    state,
                    window,
                    |_: &mut LimitsDialog, _, event: &InputEvent, _, cx| {
                        if matches!(event, InputEvent::Change) {
                            cx.notify();
                        }
                    },
                )
            })
            .collect();
        LimitsDialog {
            max_size,
            search_limit,
            _subscriptions: subscriptions,
        }
    });
    let footer_dialog = dialog.clone();
    host::open(
        LIMITS_DIALOG,
        dialog,
        host::DialogSpec::popover(dialog_width).footer(move |_, cx| {
            let dialog = footer_dialog.clone();
            let valid = dialog.read(cx).valid(cx);
            let prefs = prefs.clone();
            dialog_footer(
                vec![
                    Button::new(
                        "limits-cancel",
                        t("prompt.table_entries_settings.cancel", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .on_click(|_, window, cx| host::close(LIMITS_DIALOG, window, cx))
                    .into_any_element(),
                    Button::new("limits-save", t("prompt.table_entries_settings.save", cx))
                        .disabled(!valid)
                        .on_click(move |_, window, cx| {
                            let d = dialog.read(cx);
                            let (Ok(max), Ok(search)) = (
                                LimitsDialog::parse(&d.max_size, TABLE_MAX_SIZE, cx),
                                LimitsDialog::parse(&d.search_limit, SEARCH_LIMIT, cx),
                            ) else {
                                return;
                            };
                            // `setTableLimitsPreference`.
                            prefs.set_many(
                                vec![
                                    ("tableLimits.maxTableSize", json!(max), max.to_string()),
                                    ("tableLimits.searchLimit", json!(search), search.to_string()),
                                ],
                                cx,
                            );
                            host::close(LIMITS_DIALOG, window, cx);
                        })
                        .into_any_element(),
                ],
                cx,
            )
        }),
        window,
        cx,
    );
}

// ---- Custom font

struct FontDialog {
    primary: Entity<InputState>,
    secondary: Entity<InputState>,
    over: Entity<InputState>,
}

impl Render for FontDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text_of = |s: &Entity<InputState>| s.read(cx).value().trim().to_string();
        let over_active = !text_of(&self.over).is_empty();
        let field =
            |title: &str, description: Option<&str>, state: &Entity<InputState>, cx: &App| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label(t(title, cx), cx))
                    .child(TextInput::new(state).width(440.))
                    .children(description.map(|d| field_description(t(d, cx), cx)))
            };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(dialog_header(
                t(
                    "view.settings.appearance.appearance.font_family_custom_dialog_title",
                    cx,
                ),
                t(
                    "view.settings.appearance.appearance.font_family_custom_dialog_description",
                    cx,
                ),
                cx,
            ))
            .child(field(
                "view.settings.appearance.appearance.font_family_custom_primary",
                Some("view.settings.appearance.appearance.font_family_custom_primary_description"),
                &self.primary,
                cx,
            ))
            .child(field(
                "view.settings.appearance.appearance.font_family_custom_secondary",
                Some(
                    "view.settings.appearance.appearance.font_family_custom_secondary_description",
                ),
                &self.secondary,
                cx,
            ))
            .child(field(
                "view.settings.appearance.appearance.font_family_custom_override",
                Some("view.settings.appearance.appearance.font_family_custom_override_description"),
                &self.over,
                cx,
            ))
            .children(over_active.then(|| {
                field_description(
                    t(
                        "view.settings.appearance.appearance.font_family_custom_override_active",
                        cx,
                    ),
                    cx,
                )
            }))
    }
}

/// `openCustomFontDialog`: installed fonts cannot be listed natively, so the
/// names are typed (the TSX's own fallback when detection is unavailable).
fn open_custom_font(prefs: &Prefs, window: &mut Window, cx: &mut App) {
    let prefs = prefs.clone();
    // `createCustomFontDraftFromPrefs`.
    let mut primary = prefs.string("customFontPrimary", cx).trim().to_string();
    let mut secondary = prefs.string("customFontSecondary", cx).trim().to_string();
    let mut over = prefs.string("customFontOverride", cx).trim().to_string();
    let legacy = prefs.string("customFontFamily", cx).trim().to_string();
    if prefs.string("appFontFamily", cx) == "custom"
        && primary.is_empty()
        && secondary.is_empty()
        && over.is_empty()
        && !legacy.is_empty()
    {
        over = legacy;
    }
    primary.shrink_to_fit();
    secondary.shrink_to_fit();
    let dialog = cx.new(|cx| FontDialog {
        primary: fields::text_state("", &primary, window, cx),
        secondary: fields::text_state("", &secondary, window, cx),
        over: fields::text_state(
            &t(
                "view.settings.appearance.appearance.font_family_custom_override_placeholder",
                cx,
            ),
            &over,
            window,
            cx,
        ),
    });
    let footer_dialog = dialog.clone();
    host::open(
        FONT_DIALOG,
        dialog,
        host::DialogSpec::popover(dialog_width).footer(move |_, cx| {
            let dialog = footer_dialog.clone();
            let prefs = prefs.clone();
            dialog_footer(
                vec![
                    Button::new("font-cancel", t("common.actions.cancel", cx))
                        .variant(ButtonVariant::Outline)
                        .on_click(|_, window, cx| host::close(FONT_DIALOG, window, cx))
                        .into_any_element(),
                    Button::new("font-save", t("prompt.table_entries_settings.save", cx))
                        .on_click(move |_, window, cx| {
                            let d = dialog.read(cx);
                            let read = |s: &Entity<InputState>| s.read(cx).value().trim().to_string();
                            let (primary, secondary, over) =
                                (read(&d.primary), read(&d.secondary), read(&d.over));
                            // `saveCustomFontFamily`.
                            let family = compose_custom_font(&primary, &secondary, &over);
                            if !is_valid_font_list(&family) {
                                toast(
                                    ToastKind::Error,
                                    t(
                                        "view.settings.appearance.appearance.font_family_custom_invalid",
                                        cx,
                                    ),
                                    cx,
                                );
                                return;
                            }
                            prefs.set_many(
                                vec![
                                    ("customFontPrimary", json!(primary), primary.clone()),
                                    ("customFontSecondary", json!(secondary), secondary.clone()),
                                    ("customFontOverride", json!(over), over.clone()),
                                    ("customFontFamily", json!(family), family.clone()),
                                    ("appFontFamily", json!("custom"), "custom".to_string()),
                                ],
                                cx,
                            );
                            host::close(FONT_DIALOG, window, cx);
                        })
                        .into_any_element(),
                ],
                cx,
            )
        }),
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_is_clamped_and_defaults() {
        assert_eq!(normalize_zoom("120"), 120);
        assert_eq!(normalize_zoom("500"), 200);
        assert_eq!(normalize_zoom("1"), 50);
        assert_eq!(normalize_zoom("abc"), 100);
        assert_eq!(normalize_zoom(""), 50);
        assert_eq!(normalize_zoom("99.9"), 99);
    }

    #[test]
    fn trust_colors_normalize() {
        let stored = json!({ "basic": "#abcdef", "vip": "nope" });
        let colors = trust_colors(Some(&stored));
        assert_eq!(colors[1], "#ABCDEF");
        assert_eq!(colors[5], "#FF2626");
        assert_eq!(colors[0], "#CCCCCC");
        assert!(is_hex_color("#a1B2c3"));
        assert!(!is_hex_color("#a1B2c"));
    }

    #[test]
    fn page_sizes_normalize_and_resolve() {
        assert_eq!(normalize_page_sizes(&[50, 10, 10, 0, 2000]), vec![10, 50]);
        assert_eq!(normalize_page_sizes(&[]), vec![10, 15, 20, 25, 50, 100]);
        assert_eq!(resolve_page_size(20, &[10, 50]), 10);
        assert_eq!(resolve_page_size(20, &[10, 20]), 20);
    }

    #[test]
    fn custom_font_composes_and_validates() {
        assert_eq!(
            compose_custom_font("My Font", "Arial", ""),
            "'My Font', 'Arial', system-ui"
        );
        assert_eq!(compose_custom_font("", "", " serif "), "serif");
        assert_eq!(compose_custom_font("", "", ""), "");
        assert!(is_valid_font_list("'My Font', Arial, sans-serif"));
        assert!(!is_valid_font_list("1bad"));
        assert!(!is_valid_font_list(""));
        assert!(!is_valid_font_list("Arial; drop"));
    }
}
