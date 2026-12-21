//! The Themes page's pure logic: `themeHelpers.ts`, `themeColor.ts`,
//! `themes.ts` (the accent presets), `communityThemeStore.ts`'s control
//! predicates, the catalog entry list of `CommunityThemesSection.tsx`, and
//! the helpers of `BackgroundImageSection.tsx`.

use std::collections::{HashMap, HashSet};

use vrcx_0_application::profile::{
    CommunityThemeInstallMetadata, CommunityThemeManifest, CommunityThemeStatsById,
    CommunityThemeUpdate,
};

/// `links.communityThemesRepository`.
pub const COMMUNITY_THEMES_REPOSITORY_URL: &str =
    "https://github.com/Map1en/VRCX-0-Community-Themes";

/// `ThemeSource`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeSource {
    BuiltIn,
    Background,
    Community,
}

/// `THEME_MODE_OPTIONS`.
pub const THEME_MODE_OPTIONS: [&str; 3] = ["system", "light", "dark"];

/// `resolveActiveThemeSource`.
pub fn resolve_active_source(
    background_image_enabled: bool,
    community_theme_enabled: bool,
    local_preview: bool,
) -> ThemeSource {
    if local_preview || community_theme_enabled {
        ThemeSource::Community
    } else if background_image_enabled {
        ThemeSource::Background
    } else {
        ThemeSource::BuiltIn
    }
}

/// `resolveThemeAuthorUrl`.
pub fn resolve_theme_author_url(author_url: Option<&str>, github: &str) -> String {
    match author_url.map(str::trim) {
        Some(url) if !url.is_empty() => url.to_string(),
        _ => format!("https://github.com/{github}"),
    }
}

/// `themeRepositoryPageUrl`.
pub fn theme_repository_page_url(theme_id: &str) -> String {
    format!("{COMMUNITY_THEMES_REPOSITORY_URL}/tree/master/themes/{theme_id}")
}

// ------------------------------------------------------------ Accent colour

/// `THEME_COLOR_CONFIG`'s presets: key and the swatch (Tailwind's colour
/// the CSS variable names, as sRGB).
pub const THEME_COLORS: [(&str, u32); 8] = [
    ("default", 0x404040),
    ("blue", 0x155dfc),
    ("green", 0x5ea500),
    ("orange", 0xf54a00),
    ("red", 0xe7000b),
    ("rose", 0xec003f),
    ("violet", 0x7f22fe),
    ("yellow", 0xfdc700),
];

pub const DEFAULT_THEME_COLOR_KEY: &str = "default";
/// `DEFAULT_CUSTOM_THEME_COLOR`.
pub const DEFAULT_CUSTOM_THEME_COLOR: &str = "#2563eb";

/// `normalizeCustomThemeColor`: `#rrggbb` (the `#` optional) or `#rgb`.
pub fn normalize_custom_theme_color(value: &str) -> Option<String> {
    let normalized = value.trim().to_lowercase();
    let is_hex = |s: &str| s.bytes().all(|b| b.is_ascii_hexdigit());
    let digits = normalized.strip_prefix('#').unwrap_or(&normalized);
    if digits.len() == 6 && is_hex(digits) {
        return Some(format!("#{digits}"));
    }
    // The short form needs its `#`.
    let short = normalized.strip_prefix('#')?;
    if short.len() == 3 && is_hex(short) {
        let mut out = String::from("#");
        for c in short.chars() {
            out.push(c);
            out.push(c);
        }
        return Some(out);
    }
    None
}

/// `normalizeThemeColor`: a preset key, a custom colour, or `default`.
pub fn normalize_theme_color(value: &str) -> String {
    let normalized = value.trim().to_lowercase();
    if THEME_COLORS.iter().any(|(key, _)| *key == normalized) {
        return normalized;
    }
    normalize_custom_theme_color(&normalized).unwrap_or_else(|| DEFAULT_THEME_COLOR_KEY.to_string())
}

/// `#rrggbb` as a 24-bit value.
pub fn hex_value(hex: &str) -> Option<u32> {
    u32::from_str_radix(hex.strip_prefix('#')?, 16).ok()
}

// ------------------------------------------------------------ Community state

/// `communityThemeControlsAccent`.
pub fn controls_accent(
    enabled: bool,
    installed: Option<&CommunityThemeInstallMetadata>,
    local_preview: Option<&LocalPreview>,
) -> bool {
    if let Some(preview) = local_preview {
        return !preview.accent_mode;
    }
    enabled && installed.is_some_and(|theme| !theme.accent_mode)
}

/// `communityThemeControlsThemeMode`.
pub fn controls_theme_mode(
    enabled: bool,
    installed: Option<&CommunityThemeInstallMetadata>,
    local_preview: Option<&LocalPreview>,
) -> bool {
    if let Some(preview) = local_preview {
        return !preview.mode_switch;
    }
    enabled && installed.is_some_and(|theme| !theme.mode_switch)
}

/// The parts of `CommunityThemeLocalPreview` the predicates read. The
/// developer tools are not part of this build, so the page never has one;
/// the predicates keep the TSX signature.
#[derive(Clone, Debug, Default)]
pub struct LocalPreview {
    pub accent_mode: bool,
    pub mode_switch: bool,
}

/// `CommunityThemeListEntry`.
#[derive(Clone, Debug)]
pub struct ThemeEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub latest_version: Option<String>,
    pub downloads: Option<u64>,
    pub manifest: Option<CommunityThemeManifest>,
    pub mode_switch: bool,
    pub installed: bool,
    pub active: bool,
}

impl ThemeEntry {
    /// `themeVersionText`.
    pub fn version_text(&self) -> String {
        match &self.latest_version {
            Some(latest) => format!("v{} \u{2192} {latest}", self.version),
            None => format!("v{}", self.version),
        }
    }
}

/// The entries of `CommunityThemesSection`: the catalog first (with the
/// installed version, update and download count), then installed themes the
/// catalog lacks.
pub fn build_entries(
    catalog: &[CommunityThemeManifest],
    installed_themes: &[CommunityThemeInstallMetadata],
    updates: &[CommunityThemeUpdate],
    stats: &CommunityThemeStatsById,
    enabled: bool,
    installed_theme: Option<&CommunityThemeInstallMetadata>,
) -> Vec<ThemeEntry> {
    let installed_by_id: HashMap<&str, &CommunityThemeInstallMetadata> = installed_themes
        .iter()
        .map(|theme| (theme.theme_id.as_str(), theme))
        .collect();
    let update_by_id: HashMap<&str, &CommunityThemeUpdate> = updates
        .iter()
        .map(|update| (update.theme_id.as_str(), update))
        .collect();
    let active_id = installed_theme
        .filter(|_| enabled)
        .map(|theme| theme.theme_id.as_str());
    let catalog_ids: HashSet<&str> = catalog.iter().map(|theme| theme.id.as_str()).collect();

    let mut entries: Vec<ThemeEntry> = catalog
        .iter()
        .map(|manifest| {
            let installed = installed_by_id.get(manifest.id.as_str());
            ThemeEntry {
                id: manifest.id.clone(),
                name: manifest.name.clone(),
                version: installed
                    .map(|theme| theme.version.clone())
                    .unwrap_or_else(|| manifest.version.clone()),
                latest_version: update_by_id
                    .get(manifest.id.as_str())
                    .map(|update| update.latest_version.clone()),
                downloads: Some(stats.get(&manifest.id).map_or(0, |entry| entry.downloads)),
                manifest: Some(manifest.clone()),
                mode_switch: manifest.mode_switch,
                installed: installed.is_some(),
                active: active_id == Some(manifest.id.as_str()),
            }
        })
        .collect();
    entries.extend(
        installed_themes
            .iter()
            .filter(|theme| !catalog_ids.contains(theme.theme_id.as_str()))
            .map(|theme| ThemeEntry {
                id: theme.theme_id.clone(),
                name: theme.theme_name.clone(),
                version: theme.version.clone(),
                latest_version: None,
                downloads: None,
                manifest: None,
                mode_switch: theme.mode_switch,
                installed: true,
                active: active_id == Some(theme.theme_id.as_str()),
            }),
    );
    entries
}

/// `ThemeFilter`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeFilter {
    All,
    Installed,
    Updates,
}

/// The entries `CommunityThemesSection` shows for `filter` and the search
/// `query` (name, author name or a tag).
pub fn visible_entries<'a>(
    entries: &'a [ThemeEntry],
    filter: ThemeFilter,
    query: &str,
) -> Vec<&'a ThemeEntry> {
    let query = query.trim().to_lowercase();
    entries
        .iter()
        .filter(|entry| match filter {
            ThemeFilter::Installed if !entry.installed => false,
            ThemeFilter::Updates if entry.latest_version.is_none() => false,
            _ => {
                query.is_empty()
                    || std::iter::once(entry.name.as_str())
                        .chain(entry.manifest.iter().flat_map(|manifest| {
                            std::iter::once(manifest.author.name.as_str())
                                .chain(manifest.tags.iter().map(String::as_str))
                        }))
                        .any(|text| text.to_lowercase().contains(&query))
            }
        })
        .collect()
}

pub use crate::entity::format::group_digits;

// ------------------------------------------------------------ Background image

pub const DEFAULT_ROTATION_INTERVAL_MINUTES: u16 = 60;
pub const MIN_ROTATION_INTERVAL_MINUTES: u32 = 1;
pub const MAX_ROTATION_INTERVAL_MINUTES: u32 = 24 * 60;
/// `ROTATION_PRESETS`.
pub const ROTATION_PRESETS: [u16; 4] = [15, 30, 60, 180];

/// `rotationChoiceFromMinutes`: the preset's index, or `None` for custom.
pub fn rotation_preset_index(minutes: u16) -> Option<usize> {
    ROTATION_PRESETS
        .iter()
        .position(|preset| *preset == minutes)
}

/// `commitRotationIntervalDraft`: a whole number of minutes in range.
pub fn parse_rotation_minutes(draft: &str) -> Option<u16> {
    let value: u32 = draft.trim().parse().ok()?;
    (MIN_ROTATION_INTERVAL_MINUTES..=MAX_ROTATION_INTERVAL_MINUTES)
        .contains(&value)
        .then_some(value as u16)
}

/// `fileNameFromPath`.
pub fn file_name_from_path(path: &str) -> String {
    path.split(['\\', '/'])
        .rfind(|part| !part.is_empty())
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
        .to_string()
}

/// `directoryFromPath`.
pub fn directory_from_path(path: &str) -> String {
    match path.rfind(['\\', '/']) {
        Some(at) if at > 0 => path[..at].to_string(),
        _ => path.to_string(),
    }
}

/// `backgroundImageScrimLevels`.
pub const SCRIM_LEVELS: [&str; 3] = ["subtle", "balanced", "clear"];

/// `profileBackgroundAssetUrl`.
pub const PROFILE_BACKGROUND_ASSET_URL: &str =
    "https://assets.vrchat.com/www/profile_decorations/profile_backgrounds/";

/// `profileBackgroundFileList`.
pub const PROFILE_BACKGROUND_FILES: [(&str, &str); 34] = [
    ("grid", "BG_Grid.png"),
    ("filigree", "BG_Cascade.png"),
    ("bit-mountain", "BG_GRID_BITS.png"),
    ("approach", "BG_Approach.png"),
    ("planet-fall", "BG_PlanetFall.png"),
    ("jungle", "BG_Jungle.png"),
    ("light-streams", "BG_LightStream.png"),
    ("koi", "Koi_Layer.png"),
    ("moonlight", "BG_Cloud.png"),
    ("machine", "TechWallLayer.png"),
    ("topology", "TOPOLOGY.png"),
    ("circuit", "BG_Circuit.png"),
    ("kawaii-cupcakes", "BG_Kawaii_cupcakes.png"),
    ("bokeh", "BG_Bokeh.png"),
    ("hologram", "BG_Shatter.png"),
    ("flow", "BG_Flow_Horizontal.png"),
    ("jelly", "BG_Jelly.png"),
    ("cheese", "BG_Cheese.png"),
    ("alchemy", "BG_Alchemy.png"),
    ("sunset-mountain", "BG_MountainSun.png"),
    ("magic-rocks", "BG_MagicRocks.png"),
    ("city-stillness", "BG_FutureCityStillness.png"),
    ("music", "BG_Music.png"),
    ("wolf-running", "BG_WolfRunning.png"),
    ("dragon-smoke", "BG_DragonSmoke.png"),
    ("night-rain", "BG_NightRain.png"),
    ("butterfly-zero", "BG_ButterFlyZERO.png"),
    ("i-am-speed", "void.png"),
    ("ronin", "BG_Ronin.png"),
    ("abduction", "BG_Abduction.png"),
    ("cat-dream", "BG_CatDream.png"),
    ("virtual-waves", "BG_VirtualWaves.png"),
    ("bolt-and-snail", "BG_BoltNSnail.png"),
    ("escape", "BG_Escape.png"),
];

/// `profileBackgroundTextures`: texture id, label and image URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Texture {
    pub id: &'static str,
    pub label: String,
    pub image_url: String,
}

/// `profileBackgroundTextureLabel`.
pub fn texture_label(texture_id: &str) -> String {
    texture_id
        .split('-')
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn profile_background_textures() -> Vec<Texture> {
    PROFILE_BACKGROUND_FILES
        .iter()
        .map(|(id, file)| Texture {
            id,
            label: texture_label(id),
            image_url: format!("{PROFILE_BACKGROUND_ASSET_URL}{file}"),
        })
        .collect()
}

/// `isBackgroundImageCustomSourceRotating`.
pub fn custom_source_rotating(
    is_folder: bool,
    path_count: usize,
    image_count: Option<u32>,
) -> bool {
    match image_count {
        Some(count) => count > 1,
        None => is_folder || path_count > 1,
    }
}

/// Whether the CSS editor holds nothing unsaved and may take a new saved
/// value. Line endings do not count as an edit.
pub fn editor_follows_saved(draft: &str, saved: &str) -> bool {
    draft.replace("\r\n", "\n") == saved.replace("\r\n", "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_css_editor_keeps_unsaved_text() {
        assert!(editor_follows_saved("", ""));
        assert!(editor_follows_saved("a {}\n", "a {}\r\n"));
        assert!(!editor_follows_saved("a { color: red }", ""));
        assert!(!editor_follows_saved("", "a {}"));
    }
    use vrcx_0_application::profile::{CommunityThemeAuthor, CommunityThemeStatsEntry};

    fn manifest(id: &str, name: &str, author: &str, tags: &[&str]) -> CommunityThemeManifest {
        CommunityThemeManifest {
            id: id.into(),
            name: name.into(),
            version: "1.0.0".into(),
            author: CommunityThemeAuthor {
                name: author.into(),
                github: author.to_lowercase(),
                url: None,
            },
            description: String::new(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            tested_with: String::new(),
            remote_assets: false,
            dark_mode: true,
            accent_mode: false,
            mode_switch: true,
            preview_url: String::new(),
            readme_url: String::new(),
        }
    }

    fn installed(id: &str, version: &str) -> CommunityThemeInstallMetadata {
        CommunityThemeInstallMetadata {
            theme_id: id.into(),
            theme_name: id.to_uppercase(),
            version: version.into(),
            source_url: String::new(),
            sha256: String::new(),
            installed_at: String::new(),
            updated_at: String::new(),
            dark_mode: true,
            accent_mode: false,
            mode_switch: false,
        }
    }

    #[test]
    fn normalizes_presets_and_custom_hex_colors() {
        assert_eq!(normalize_theme_color(" BLUE "), "blue");
        assert_eq!(normalize_theme_color("FF00AA"), "#ff00aa");
        assert_eq!(normalize_theme_color("#0af"), "#00aaff");
        assert_eq!(normalize_custom_theme_color("#12zz34"), None);
        assert_eq!(normalize_theme_color("#12zz34"), "default");
        assert_eq!(normalize_custom_theme_color("0af"), None);
    }

    #[test]
    fn the_active_source_prefers_community_then_background() {
        assert_eq!(
            resolve_active_source(true, true, false),
            ThemeSource::Community
        );
        assert_eq!(
            resolve_active_source(true, false, true),
            ThemeSource::Community
        );
        assert_eq!(
            resolve_active_source(true, false, false),
            ThemeSource::Background
        );
        assert_eq!(
            resolve_active_source(false, false, false),
            ThemeSource::BuiltIn
        );
    }

    #[test]
    fn author_and_repository_links() {
        assert_eq!(
            resolve_theme_author_url(Some("  "), "someone"),
            "https://github.com/someone"
        );
        assert_eq!(
            resolve_theme_author_url(Some(" https://example.com/a "), "someone"),
            "https://example.com/a"
        );
        assert_eq!(
            theme_repository_page_url("neon"),
            "https://github.com/Map1en/VRCX-0-Community-Themes/tree/master/themes/neon"
        );
    }

    #[test]
    fn a_theme_without_mode_switch_controls_the_theme_mode() {
        let fixed = installed("a", "1.0.0");
        assert!(controls_theme_mode(true, Some(&fixed), None));
        assert!(!controls_theme_mode(false, Some(&fixed), None));
        let mut switchable = installed("a", "1.0.0");
        switchable.mode_switch = true;
        assert!(!controls_theme_mode(true, Some(&switchable), None));
        assert!(controls_accent(true, Some(&fixed), None));
        let preview = LocalPreview {
            accent_mode: true,
            mode_switch: true,
        };
        assert!(!controls_accent(false, None, Some(&preview)));
        assert!(!controls_theme_mode(false, None, Some(&preview)));
    }

    #[test]
    fn entries_merge_the_catalog_installs_and_updates() {
        let catalog = vec![
            manifest("neon", "Neon", "Ann", &["dark"]),
            manifest("pastel", "Pastel", "Bob", &[]),
        ];
        let installed_themes = vec![installed("neon", "0.9.0"), installed("gone", "2.0.0")];
        let updates = vec![CommunityThemeUpdate {
            theme_id: "neon".into(),
            installed_version: "0.9.0".into(),
            latest_version: "1.0.0".into(),
        }];
        let mut stats = CommunityThemeStatsById::new();
        stats.insert("neon".into(), CommunityThemeStatsEntry { downloads: 1234 });
        let entries = build_entries(
            &catalog,
            &installed_themes,
            &updates,
            &stats,
            true,
            Some(&installed_themes[0]),
        );
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].version_text(), "v0.9.0 \u{2192} 1.0.0");
        assert!(entries[0].active && entries[0].installed);
        assert_eq!(entries[0].downloads, Some(1234));
        assert_eq!(entries[1].downloads, Some(0));
        assert!(!entries[1].installed);
        assert_eq!(entries[2].id, "gone");
        assert_eq!(entries[2].downloads, None);
        assert!(entries[2].manifest.is_none());

        let names = |filter, query| -> Vec<String> {
            visible_entries(&entries, filter, query)
                .iter()
                .map(|e| e.id.clone())
                .collect()
        };
        assert_eq!(names(ThemeFilter::Installed, ""), ["neon", "gone"]);
        assert_eq!(names(ThemeFilter::Updates, ""), ["neon"]);
        assert_eq!(names(ThemeFilter::All, " BOB "), ["pastel"]);
        assert_eq!(names(ThemeFilter::All, "dark"), ["neon"]);
        assert!(names(ThemeFilter::All, "zzz").is_empty());
    }

    #[test]
    fn download_counts_group_thousands() {
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(999), "999");
        assert_eq!(group_digits(1000), "1,000");
        assert_eq!(group_digits(1234567), "1,234,567");
    }

    #[test]
    fn rotation_minutes_are_whole_numbers_in_range() {
        assert_eq!(rotation_preset_index(30), Some(1));
        assert_eq!(rotation_preset_index(45), None);
        assert_eq!(parse_rotation_minutes("1"), Some(1));
        assert_eq!(parse_rotation_minutes(" 1440 "), Some(1440));
        assert_eq!(parse_rotation_minutes("0"), None);
        assert_eq!(parse_rotation_minutes("1441"), None);
        assert_eq!(parse_rotation_minutes("1.5"), None);
        assert_eq!(parse_rotation_minutes(""), None);
    }

    #[test]
    fn paths_split_on_either_separator() {
        assert_eq!(file_name_from_path("C:\\a\\b\\pic.png"), "pic.png");
        assert_eq!(file_name_from_path("/a/b/"), "b");
        assert_eq!(directory_from_path("C:\\a\\b\\pic.png"), "C:\\a\\b");
        assert_eq!(directory_from_path("pic.png"), "pic.png");
    }

    #[test]
    fn decoration_textures_are_labelled_from_their_ids() {
        let textures = profile_background_textures();
        assert_eq!(textures.len(), 34);
        assert_eq!(textures[2].label, "Bit Mountain");
        assert_eq!(
            textures[0].image_url,
            "https://assets.vrchat.com/www/profile_decorations/profile_backgrounds/BG_Grid.png"
        );
        assert_eq!(textures.last().unwrap().id, "escape");
    }

    #[test]
    fn custom_sources_rotate_with_more_than_one_image() {
        assert!(custom_source_rotating(false, 1, Some(2)));
        assert!(!custom_source_rotating(true, 1, Some(1)));
        assert!(custom_source_rotating(true, 0, None));
        assert!(custom_source_rotating(false, 2, None));
        assert!(!custom_source_rotating(false, 1, None));
    }
}
