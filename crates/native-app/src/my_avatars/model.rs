//! The pure half of the `my-avatars` page: `myAvatarsTypes.ts`,
//! `myAvatarsFilters.ts`, `myAvatarsDisplay.ts`, `myAvatarsGrid.ts` and
//! `myAvatarsState.ts` (the sanitizers), plus the sort the table keeps.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use serde_json::{json, Map, Value};

// ------------------------------------------------------------ Types

/// `MyAvatarsViewMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    Grid,
    Table,
}

impl ViewMode {
    pub fn key(self) -> &'static str {
        match self {
            ViewMode::Grid => "grid",
            ViewMode::Table => "table",
        }
    }

    /// The saved `MyAvatarsViewMode`: anything else is the grid.
    pub fn parse(value: &str) -> Self {
        if value == "table" {
            ViewMode::Table
        } else {
            ViewMode::Grid
        }
    }
}

/// `MyAvatarsGridDensity`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    Standard,
    Compact,
    Dense,
}

impl Density {
    pub const ALL: [Density; 3] = [Density::Standard, Density::Compact, Density::Dense];

    pub fn key(self) -> &'static str {
        match self {
            Density::Standard => "standard",
            Density::Compact => "compact",
            Density::Dense => "dense",
        }
    }

    /// `MY_AVATARS_GRID_DENSITY_OPTIONS`' `labelKey`.
    pub fn label_key(self) -> &'static str {
        match self {
            Density::Standard => "view.my_avatars.label.grid_density_standard",
            Density::Compact => "view.my_avatars.label.grid_density_compact",
            Density::Dense => "view.my_avatars.label.grid_density_dense",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|d| *d == self).unwrap_or(0)
    }

    fn from_key(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.key() == value)
    }
}

/// `MyAvatarsReleaseStatusFilter`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseFilter {
    All,
    Public,
    Private,
}

impl ReleaseFilter {
    /// `MY_AVATARS_RELEASE_STATUS_OPTIONS`.
    pub const ALL: [ReleaseFilter; 3] = [
        ReleaseFilter::All,
        ReleaseFilter::Public,
        ReleaseFilter::Private,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|d| *d == self).unwrap_or(0)
    }
}

/// `MyAvatarsPlatformFilter`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformFilter {
    All,
    Pc,
    Android,
    Ios,
}

impl PlatformFilter {
    /// `MY_AVATARS_PLATFORM_OPTIONS`.
    pub const ALL: [PlatformFilter; 4] = [
        PlatformFilter::All,
        PlatformFilter::Pc,
        PlatformFilter::Android,
        PlatformFilter::Ios,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|d| *d == self).unwrap_or(0)
    }
}

/// `MyAvatarsSource`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Own,
    Licensed,
}

/// `MyAvatarAction`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Details,
    Wear,
    ManageTags,
    EditDetails,
    MakePrivate,
    MakePublic,
    ChangeContentTags,
    ChangeImage,
    CreateImpostor,
}

/// `MyAvatarTag`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub tag: String,
    pub color: Option<String>,
}

/// `MyAvatarRow`: the avatar's profile with its local tags and time spent.
#[derive(Clone, Debug, Default)]
pub struct Avatar {
    pub id: String,
    pub name: String,
    pub description: String,
    pub release_status: String,
    pub thumbnail_url: String,
    pub image_url: String,
    pub version: Option<i64>,
    pub updated_at: String,
    pub created_at: String,
    pub tags: Vec<Tag>,
    /// `$timeSpent`, in milliseconds.
    pub time_spent: f64,
    /// `$licensed`.
    pub licensed: bool,
    pub packages: Vec<Value>,
    /// The record as VRChat sent it (the avatar dialog's seed data).
    pub raw: Value,
}

fn text(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn number(v: Option<&Value>) -> Option<i64> {
    let v = v?;
    v.as_i64()
        .or_else(|| v.as_f64().map(|f| f as i64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// `$tags`' entries.
pub fn parse_tags(value: Option<&Value>) -> Vec<Tag> {
    value
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|row| Tag {
                    tag: text(row, "tag").trim().to_string(),
                    color: Some(text(row, "color").trim().to_string()).filter(|c| !c.is_empty()),
                })
                .filter(|t| !t.tag.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub fn tags_to_value(tags: &[Tag]) -> Value {
    Value::Array(
        tags.iter()
            .map(|t| json!({ "tag": t.tag, "color": t.color }))
            .collect(),
    )
}

impl Avatar {
    /// A row from the loaded record; `None` when it is not an object
    /// (`isRecord`).
    pub fn from_value(value: &Value) -> Option<Self> {
        if !value.is_object() {
            return None;
        }
        Some(Self {
            id: text(value, "id").trim().to_string(),
            name: text(value, "name"),
            description: text(value, "description"),
            release_status: text(value, "releaseStatus"),
            thumbnail_url: text(value, "thumbnailImageUrl"),
            image_url: text(value, "imageUrl"),
            version: number(value.get("version")),
            updated_at: text(value, "updated_at"),
            created_at: text(value, "created_at"),
            tags: parse_tags(value.get("$tags")),
            time_spent: value
                .get("$timeSpent")
                .and_then(Value::as_f64)
                .unwrap_or(0.),
            licensed: value
                .get("$licensed")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            packages: value
                .get("unityPackages")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            raw: value.clone(),
        })
    }

    pub fn is_public(&self) -> bool {
        self.release_status == "public"
    }

    /// `avatar.name || avatar.id`.
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }

    /// `thumbnailImageUrl || imageUrl`.
    pub fn picture(&self) -> &str {
        if self.thumbnail_url.is_empty() {
            &self.image_url
        } else {
            &self.thumbnail_url
        }
    }

    /// `applyAvatarUpdate`: the saved record over the row, keeping the
    /// local tags and time spent.
    pub fn merged(&self, next: &Value) -> Option<Avatar> {
        let next_map = next.as_object()?;
        let mut merged: Map<String, Value> = self.raw.as_object().cloned().unwrap_or_default();
        for (key, value) in next_map {
            merged.insert(key.clone(), value.clone());
        }
        merged.insert("$tags".into(), tags_to_value(&self.tags));
        merged.insert("$timeSpent".into(), json!(self.time_spent));
        merged.insert("$licensed".into(), json!(self.licensed));
        Avatar::from_value(&Value::Object(merged))
    }
}

// ------------------------------------------------------------ Platforms

/// `getAvailablePlatforms`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Platforms {
    pub pc: bool,
    pub quest: bool,
    pub ios: bool,
}

/// The packages `getPlatformInfo` and `getAvailablePlatforms` read:
/// standard and security variants only.
fn standard_packages(packages: &[Value]) -> impl Iterator<Item = &Value> {
    packages.iter().filter(|p| {
        p.is_object()
            && matches!(
                p.get("variant").and_then(Value::as_str).unwrap_or(""),
                "" | "standard" | "security"
            )
    })
}

pub fn available_platforms(packages: &[Value]) -> Platforms {
    let mut out = Platforms::default();
    for package in standard_packages(packages) {
        match package.get("platform").and_then(Value::as_str) {
            Some("standalonewindows") => out.pc = true,
            Some("android") => out.quest = true,
            Some("ios") => out.ios = true,
            _ => {}
        }
    }
    out
}

/// `normalizeRating`.
fn rating_of(package: Option<&Value>) -> String {
    let rating = package
        .and_then(|p| p.get("performanceRating"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if rating == "None" {
        String::new()
    } else {
        rating.to_string()
    }
}

/// `getPlatformInfo(unityPackages)[platform].performanceRating`: the last
/// package of the platform, a rated one kept over an unrated later one.
pub fn performance_rating(packages: &[Value], platform: &str) -> String {
    let mut current: Option<&Value> = None;
    for package in standard_packages(packages) {
        if package.get("platform").and_then(Value::as_str) != Some(platform) {
            continue;
        }
        if rating_of(Some(package)).is_empty() && !rating_of(current).is_empty() {
            continue;
        }
        current = Some(package);
    }
    rating_of(current)
}

/// `resolveMyAvatarPerformanceLabel`.
pub fn performance_label(rating: &str) -> String {
    if rating.is_empty() {
        "-".into()
    } else {
        rating.to_string()
    }
}

/// `resolveMyAvatarActionDisabled`.
pub fn action_disabled(avatar: &Avatar, updating: bool) -> bool {
    updating || avatar.id.is_empty()
}

// ------------------------------------------------------------ Filters

/// `toggleMyAvatarsTagFilter`.
pub fn toggle_tag(current: &BTreeSet<String>, tag: &str) -> BTreeSet<String> {
    let mut next = current.clone();
    if !next.remove(tag) {
        next.insert(tag.to_string());
    }
    next
}

/// `collectMyAvatarTags`: a sorted unique list.
pub fn collect_tags(avatars: &[Avatar]) -> Vec<String> {
    let mut tags: Vec<String> = avatars
        .iter()
        .flat_map(|a| a.tags.iter().map(|t| t.tag.clone()))
        .filter(|t| !t.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    tags.sort_by(|a, b| locale_cmp(a, b));
    tags
}

/// `matchesMyAvatarsPlatformFilter`.
pub fn matches_platform(avatar: &Avatar, filter: PlatformFilter) -> bool {
    if filter == PlatformFilter::All {
        return true;
    }
    let platforms = available_platforms(&avatar.packages);
    (platforms.pc && filter == PlatformFilter::Pc)
        || (platforms.quest && filter == PlatformFilter::Android)
        || (platforms.ios && filter == PlatformFilter::Ios)
}

/// The inputs of `filterMyAvatars`.
pub struct Filters<'a> {
    pub search: &'a str,
    pub platform: PlatformFilter,
    pub release: ReleaseFilter,
    pub tags: &'a BTreeSet<String>,
}

/// `filterMyAvatars`.
pub fn filter_avatars(avatars: &[Avatar], filters: &Filters) -> Vec<Avatar> {
    let search = filters.search.trim().to_lowercase();
    avatars
        .iter()
        .filter(|avatar| {
            match filters.release {
                ReleaseFilter::All => {}
                ReleaseFilter::Public if avatar.release_status != "public" => return false,
                ReleaseFilter::Private if avatar.release_status != "private" => return false,
                _ => {}
            }
            if !matches_platform(avatar, filters.platform) {
                return false;
            }
            if !filters.tags.is_empty()
                && !filters
                    .tags
                    .iter()
                    .any(|tag| avatar.tags.iter().any(|t| &t.tag == tag))
            {
                return false;
            }
            if search.is_empty() {
                return true;
            }
            avatar.name.to_lowercase().contains(&search)
                || avatar.description.to_lowercase().contains(&search)
                || avatar
                    .tags
                    .iter()
                    .any(|t| t.tag.to_lowercase().contains(&search))
        })
        .cloned()
        .collect()
}

/// The count on the filter trigger (`activeFilterCount`).
pub fn active_filter_count(
    release: ReleaseFilter,
    platform: PlatformFilter,
    tags: &BTreeSet<String>,
) -> usize {
    usize::from(release != ReleaseFilter::All)
        + usize::from(platform != PlatformFilter::All)
        + tags.len()
}

// ------------------------------------------------------------ Sorting

/// `localeCompare` for the tag list: case-insensitive, then lowercase first.
fn locale_cmp(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| b.cmp(a))
}

/// TanStack's `alphanumeric` sorting: digit runs compare as numbers, the
/// rest case-insensitively.
pub fn alphanumeric_cmp(a: &str, b: &str) -> Ordering {
    fn chunks(s: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut digits = false;
        for c in s.to_lowercase().chars() {
            let d = c.is_ascii_digit();
            match out.last_mut() {
                Some(last) if d == digits => last.push(c),
                _ => out.push(c.to_string()),
            }
            digits = d;
        }
        out
    }
    let (a, b) = (chunks(a), chunks(b));
    for (x, y) in a.iter().zip(b.iter()) {
        let both_numbers = x.starts_with(|c: char| c.is_ascii_digit())
            && y.starts_with(|c: char| c.is_ascii_digit());
        let ord = if both_numbers {
            let (nx, ny) = (
                x.parse::<f64>().unwrap_or(0.),
                y.parse::<f64>().unwrap_or(0.),
            );
            nx.partial_cmp(&ny).unwrap_or(Ordering::Equal)
        } else {
            x.cmp(y)
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

/// The ids of the columns (`MY_AVATARS_COLUMN_IDS`).
pub const COLUMN_IDS: [&str; 12] = [
    "name",
    "customTags",
    "platforms",
    "visibility",
    "timeSpent",
    "version",
    "pcPerf",
    "androidPerf",
    "iosPerf",
    "updated_at",
    "created_at",
    "actions",
];

/// `SORT_COLUMN_IDS`.
pub const SORT_COLUMN_IDS: [&str; 10] = [
    "name",
    "customTags",
    "visibility",
    "timeSpent",
    "version",
    "pcPerf",
    "androidPerf",
    "iosPerf",
    "updated_at",
    "created_at",
];

/// The tag column's accessor: the tags joined by commas.
pub fn tags_text(avatar: &Avatar) -> String {
    avatar
        .tags
        .iter()
        .map(|t| t.tag.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The column's accessor (`accessorFn`) as a comparison of two rows.
pub fn compare_by(column: &str, a: &Avatar, b: &Avatar) -> Ordering {
    let rating = |avatar: &Avatar, platform: &str| performance_rating(&avatar.packages, platform);
    match column {
        "name" => alphanumeric_cmp(&a.name, &b.name),
        "customTags" => alphanumeric_cmp(&tags_text(a), &tags_text(b)),
        "visibility" => alphanumeric_cmp(&a.release_status, &b.release_status),
        "timeSpent" => a
            .time_spent
            .partial_cmp(&b.time_spent)
            .unwrap_or(Ordering::Equal),
        "version" => a.version.unwrap_or(0).cmp(&b.version.unwrap_or(0)),
        "pcPerf" => alphanumeric_cmp(
            &rating(a, "standalonewindows"),
            &rating(b, "standalonewindows"),
        ),
        "androidPerf" => alphanumeric_cmp(&rating(a, "android"), &rating(b, "android")),
        "iosPerf" => alphanumeric_cmp(&rating(a, "ios"), &rating(b, "ios")),
        "updated_at" => alphanumeric_cmp(&a.updated_at, &b.updated_at),
        "created_at" => alphanumeric_cmp(&a.created_at, &b.created_at),
        _ => Ordering::Equal,
    }
}

/// The rows in the table's sorted order (`table.getSortedRowModel()`),
/// which the grid lays out.
pub fn sorted(avatars: &[Avatar], sorting: Option<(&str, bool)>) -> Vec<Avatar> {
    let mut rows = avatars.to_vec();
    if let Some((column, desc)) = sorting {
        // Stable, like TanStack's.
        rows.sort_by(|a, b| {
            let ord = compare_by(column, a, b);
            if desc {
                ord.reverse()
            } else {
                ord
            }
        });
    }
    rows
}

// ------------------------------------------------------------ State

/// `MY_AVATARS_DEFAULT_PAGE_SIZES`.
pub const DEFAULT_PAGE_SIZES: [usize; 6] = [10, 15, 20, 25, 50, 100];

/// `MY_AVATARS_DB_GRID_DENSITY_KEYS`.
pub const LEGACY_DENSITY_KEYS: [&str; 4] = [
    "VRCX_MyAvatarsGridDensityV2",
    "VRCX_MyAvatarsGridDensity",
    "VRCX_MyAvatarsCardScale",
    "VRCX_MyAvatarsCardSpacing",
];

/// `normalizeMyAvatarsColumnId`: the old ids migrate.
pub fn normalize_column_id(id: &str) -> String {
    match id.trim() {
        "releaseStatus" => "visibility".into(),
        "action" => "actions".into(),
        other => other.to_string(),
    }
}

/// `sanitizeMyAvatarsSorting` for one sort: the saved column and
/// direction, or `updated_at` descending.
pub fn sanitize_sorting(entries: &[(String, bool)]) -> (String, bool) {
    entries
        .iter()
        .map(|(id, desc)| (normalize_column_id(id), *desc))
        .find(|(id, _)| SORT_COLUMN_IDS.contains(&id.as_str()))
        .unwrap_or_else(|| ("updated_at".into(), true))
}

/// `sanitizeMyAvatarsPageSizes`.
pub fn sanitize_page_sizes(values: &[i64]) -> Vec<usize> {
    let mut sizes: Vec<usize> = values
        .iter()
        .filter(|v| **v > 0 && **v <= 1000)
        .map(|v| *v as usize)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if sizes.is_empty() {
        sizes = DEFAULT_PAGE_SIZES.to_vec();
    }
    sizes
}

/// `resolveMyAvatarsPageSize`: the size itself when allowed, else the
/// nearest allowed one (the first on a tie).
pub fn resolve_page_size(candidate: Option<i64>, sizes: &[usize], fallback: usize) -> usize {
    let fallback_size = sizes.first().copied().unwrap_or(DEFAULT_PAGE_SIZES[0]);
    let nearest = |value: i64| {
        sizes
            .iter()
            .copied()
            .reduce(|previous, size| {
                if (size as i64 - value).abs() < (previous as i64 - value).abs() {
                    size
                } else {
                    previous
                }
            })
            .unwrap_or(fallback_size)
    };
    match candidate {
        Some(value) if value > 0 => {
            if sizes.contains(&(value as usize)) {
                value as usize
            } else {
                nearest(value)
            }
        }
        _ => {
            if sizes.contains(&fallback) {
                fallback
            } else {
                nearest(fallback as i64)
            }
        }
    }
}

/// `sanitizeMyAvatarsGridDensity`.
pub fn sanitize_density(value: &str) -> Density {
    Density::from_key(value.trim()).unwrap_or(Density::Standard)
}

/// `resolveMyAvatarsGridDensity`: the saved density, else the old density
/// names, else the old card scale.
pub fn resolve_density(persisted: &str, legacy_density: &str, legacy_scale: &str) -> Density {
    if let Some(density) = Density::from_key(persisted.trim()) {
        return density;
    }
    match legacy_density.trim() {
        "compact" => return Density::Standard,
        "dense" => return Density::Compact,
        "micro" => return Density::Dense,
        _ => {}
    }
    match legacy_scale.trim().parse::<f64>() {
        Ok(scale) if scale.is_finite() && scale <= 0.45 => Density::Dense,
        Ok(scale) if scale.is_finite() && scale <= 0.55 => Density::Compact,
        _ => Density::Standard,
    }
}

/// `MY_AVATARS_DEFAULT_COLUMN_VISIBILITY`: the columns hidden at first.
pub fn default_hidden(column: &str) -> bool {
    matches!(
        column,
        "visibility" | "version" | "pcPerf" | "androidPerf" | "iosPerf" | "created_at"
    )
}

// ------------------------------------------------------------ Grid

/// `MyAvatarsGridDensityConfig`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DensityConfig {
    pub grid_gap: f32,
    pub grid_min_width: f32,
    pub overlay_padding_x: f32,
    pub overlay_padding_y: f32,
    pub overlay_name_only_padding_top: f32,
    pub overlay_gap: f32,
    pub name_font_size: f32,
    pub name_line_height: f32,
    pub tag_font_size: f32,
    pub max_visible_tags: usize,
}

/// `MY_AVATARS_GRID_DENSITY_CONFIGS`.
pub fn density_config(density: Density) -> DensityConfig {
    match density {
        Density::Standard => DensityConfig {
            grid_gap: 8.,
            grid_min_width: 180.,
            overlay_padding_x: 8.,
            overlay_padding_y: 7.,
            overlay_name_only_padding_top: 16.,
            overlay_gap: 4.,
            name_font_size: 13.,
            name_line_height: 1.15,
            tag_font_size: 9.,
            max_visible_tags: 2,
        },
        Density::Compact => DensityConfig {
            grid_gap: 7.,
            grid_min_width: 150.,
            overlay_padding_x: 7.,
            overlay_padding_y: 6.,
            overlay_name_only_padding_top: 14.,
            overlay_gap: 4.,
            name_font_size: 12.,
            name_line_height: 1.12,
            tag_font_size: 8.,
            max_visible_tags: 1,
        },
        Density::Dense => DensityConfig {
            grid_gap: 6.,
            grid_min_width: 125.,
            overlay_padding_x: 6.,
            overlay_padding_y: 5.,
            overlay_name_only_padding_top: 12.,
            overlay_gap: 3.,
            name_font_size: 11.,
            name_line_height: 1.1,
            tag_font_size: 8.,
            max_visible_tags: 0,
        },
    }
}

/// `MY_AVATARS_IMAGE_ASPECT_RATIO`.
const IMAGE_ASPECT_RATIO: f32 = 4. / 3.;
/// `MY_AVATARS_GRID_CARD_PADDING`.
pub const GRID_CARD_PADDING: f32 = 2.;

/// `getMyAvatarsGridMetrics`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridMetrics {
    pub density: DensityConfig,
    pub grid_gap: f32,
    pub grid_min_width: f32,
    pub grid_padding: f32,
    pub column_count: usize,
    pub cell_height: f32,
}

pub fn grid_metrics(density: Density, width: f32) -> GridMetrics {
    let config = density_config(density);
    let padding = GRID_CARD_PADDING;
    let inset = padding * 2.;
    let gap = (config.grid_gap - inset).max(0.);
    let min_width = config.grid_min_width + inset;
    let columns = (((width + gap) / (min_width + gap)).floor() as usize).max(1);
    let column_width = (width - gap * (columns as f32 - 1.)) / columns as f32;
    let card_width = (column_width - inset).max(0.);
    let card_height = (card_width / IMAGE_ASPECT_RATIO).round();
    GridMetrics {
        density: config,
        grid_gap: gap,
        grid_min_width: min_width,
        grid_padding: padding,
        column_count: columns,
        cell_height: card_height + inset,
    }
}

/// `MyAvatarsGridRow`: one row of the virtual list (the native list is
/// uniform, so only the tests lay rows out this way).
#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub struct GridRow {
    pub key: String,
    pub top: f32,
    pub height: f32,
    pub cell_height: f32,
    /// Indices into the sorted rows.
    pub range: std::ops::Range<usize>,
}

/// `buildMyAvatarsGridRows`: the rows and the total height, the last row
/// without a trailing gap.
#[cfg(test)]
pub fn build_grid_rows(
    count: usize,
    cell_height: f32,
    column_count: usize,
    gap: f32,
) -> (Vec<GridRow>, f32) {
    let columns = column_count.max(1);
    let mut rows = Vec::new();
    let mut top = 0.;
    let mut index = 0;
    while index < count {
        let is_last = index + columns >= count;
        let height = cell_height + if is_last { 0. } else { gap };
        rows.push(GridRow {
            key: format!("grid-row:{index}"),
            top,
            height,
            cell_height,
            range: index..(index + columns).min(count),
        });
        top += height;
        index += columns;
    }
    (rows, top)
}

/// `getVisibleMyAvatarsGridRows`: the rows within an overscan of the
/// viewport.
#[cfg(test)]
pub fn visible_grid_rows(rows: &[GridRow], scroll_top: f32, viewport: f32) -> &[GridRow] {
    let overscan = viewport.max(480.);
    let start_y = scroll_top - overscan;
    let end_y = scroll_top + viewport + overscan;
    let first = rows
        .iter()
        .position(|row| row.top + row.height >= start_y)
        .unwrap_or(rows.len());
    let last = rows
        .iter()
        .rposition(|row| row.top <= end_y)
        .map_or(first, |i| i + 1);
    &rows[first..last.max(first)]
}

// ------------------------------------------------------------ Tag colours

/// `TAG_COLORS`: name, label, background and text.
pub const TAG_COLORS: [(&str, &str, &str, &str); 8] = [
    (
        "default",
        "Default",
        "oklch(0.4 0 0 / 0.2)",
        "oklch(0.7 0 0)",
    ),
    (
        "blue",
        "Blue",
        "oklch(0.488 0.243 264 / 0.2)",
        "oklch(0.65 0.2 264)",
    ),
    (
        "green",
        "Green",
        "oklch(0.648 0.2 132 / 0.2)",
        "oklch(0.7 0.18 132)",
    ),
    (
        "orange",
        "Orange",
        "oklch(0.646 0.222 41 / 0.2)",
        "oklch(0.72 0.19 41)",
    ),
    (
        "red",
        "Red",
        "oklch(0.577 0.245 27 / 0.2)",
        "oklch(0.68 0.2 27)",
    ),
    (
        "rose",
        "Rose",
        "oklch(0.586 0.253 18 / 0.2)",
        "oklch(0.7 0.2 18)",
    ),
    (
        "violet",
        "Violet",
        "oklch(0.541 0.281 293 / 0.2)",
        "oklch(0.68 0.22 293)",
    ),
    (
        "yellow",
        "Yellow",
        "oklch(0.852 0.199 92 / 0.2)",
        "oklch(0.82 0.17 92)",
    ),
];

/// `getTagColor`: djb2 over the UTF-16 units, an index into the palette
/// past the grey default.
pub fn tag_color_index(tag: &str) -> usize {
    let mut hash: u32 = 5381;
    for unit in tag.encode_utf16() {
        hash = (hash << 5).wrapping_add(hash).wrapping_add(unit as u32);
    }
    (hash as usize % (TAG_COLORS.len() - 1)) + 1
}

/// `resolveMyAvatarTagBadgeStyle`: the background and text colours of a
/// tag, as CSS colour strings.
pub fn tag_badge_colors(entry: &Tag) -> (String, String) {
    match entry.color.as_deref().filter(|c| !c.is_empty()) {
        Some(color) => (color.to_string(), strip_alpha(color)),
        None => {
            let (_, _, bg, fg) = TAG_COLORS[tag_color_index(&entry.tag)];
            (bg.to_string(), fg.to_string())
        }
    }
}

/// `color.replace(/\/ [\d.]+\)$/, ')')`.
fn strip_alpha(color: &str) -> String {
    if let Some(slash) = color.rfind("/ ") {
        let number = color[slash + 2..].strip_suffix(')');
        if number
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit() || c == '.'))
        {
            return format!("{})", &color[..slash]);
        }
    }
    color.to_string()
}

/// A CSS `oklch(L C H / A)` as sRGB and alpha (each 0..1).
pub fn parse_oklch(css: &str) -> Option<([f32; 3], f32)> {
    let inner = css.trim().strip_prefix("oklch(")?.strip_suffix(')')?;
    let (colour, alpha) = match inner.split_once('/') {
        Some((c, a)) => (c, a.trim().parse::<f32>().ok()?),
        None => (inner, 1.),
    };
    let mut parts = colour.split_whitespace();
    let lightness: f32 = parts.next()?.parse().ok()?;
    let chroma: f32 = parts.next()?.parse().ok()?;
    let hue: f32 = parts.next()?.parse().ok()?;
    let h = hue.to_radians();
    let (a, b) = (chroma * h.cos(), chroma * h.sin());
    let l_ = lightness + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = lightness - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = lightness - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l, m, s) = (l_.powi(3), m_.powi(3), s_.powi(3));
    let linear = [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_93 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ];
    let encode = |c: f32| {
        let c = c.clamp(0., 1.);
        if c <= 0.003_130_8 {
            12.92 * c
        } else {
            1.055 * c.powf(1. / 2.4) - 0.055
        }
    };
    Some((
        [encode(linear[0]), encode(linear[1]), encode(linear[2])],
        alpha,
    ))
}

// ------------------------------------------------------------ Tag editing

/// `normalizeTagEntries` of `ManageAvatarTagsDialog`: trimmed, unique, with
/// blank colours dropped.
pub fn normalize_tag_entries(entries: &[Tag]) -> Vec<Tag> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for entry in entries {
        let tag = entry.tag.trim().to_string();
        if tag.is_empty() || !seen.insert(tag.clone()) {
            continue;
        }
        out.push(Tag {
            tag,
            color: entry
                .color
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(str::to_string),
        });
    }
    out
}

/// `setTagColor`: picking a tag's own default colour clears the override.
pub fn set_tag_color(entries: &mut [Tag], tag: &str, palette_index: usize) {
    let default_index = tag_color_index(tag);
    if let Some(entry) = entries.iter_mut().find(|e| e.tag == tag) {
        entry.color = if default_index == palette_index {
            None
        } else {
            Some(TAG_COLORS[palette_index].2.to_string())
        };
    }
}

/// `updateAvatarTags`' normalisation of the previous and next lists:
/// trimmed names with `color || null`, later duplicates replacing earlier
/// ones in place.
pub fn tag_patch_entries(tags: &[Tag]) -> Vec<Tag> {
    let mut out: Vec<Tag> = Vec::new();
    for entry in tags {
        let tag = entry.tag.trim().to_string();
        if tag.is_empty() {
            continue;
        }
        let color = entry.color.clone().filter(|c| !c.is_empty());
        match out.iter_mut().find(|e| e.tag == tag) {
            Some(existing) => existing.color = color,
            None => out.push(Tag { tag, color }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn avatar(id: &str, platforms: &[&str]) -> Avatar {
        let packages: Vec<Value> = platforms
            .iter()
            .map(|p| json!({ "platform": p, "variant": "standard" }))
            .collect();
        Avatar::from_value(&json!({ "id": id, "unityPackages": packages })).unwrap()
    }

    fn with_tags(id: &str, tags: &[&str]) -> Avatar {
        let tags: Vec<Value> = tags.iter().map(|t| json!({ "tag": t })).collect();
        Avatar::from_value(&json!({ "id": id, "$tags": tags })).unwrap()
    }

    #[test]
    fn tag_filters_toggle_without_touching_the_original() {
        let current: BTreeSet<String> = ["favorite".to_string()].into();
        let added = toggle_tag(&current, "quest");
        assert_eq!(added.iter().collect::<Vec<_>>(), ["favorite", "quest"]);
        assert_eq!(current.len(), 1);
        let removed = toggle_tag(&added, "favorite");
        assert_eq!(removed.iter().collect::<Vec<_>>(), ["quest"]);
    }

    #[test]
    fn the_tag_menu_is_a_sorted_unique_list() {
        let avatars = vec![
            with_tags("1", &["quest", "favorite"]),
            with_tags("2", &["favorite", "public", ""]),
            with_tags("3", &[]),
        ];
        assert_eq!(collect_tags(&avatars), ["favorite", "public", "quest"]);
    }

    #[test]
    fn platform_filter_matches_standard_packages_only() {
        let all = avatar("a", &["standalonewindows", "android", "ios"]);
        assert!(matches_platform(&all, PlatformFilter::All));
        assert!(matches_platform(&all, PlatformFilter::Pc));
        assert!(matches_platform(&all, PlatformFilter::Android));
        assert!(matches_platform(&all, PlatformFilter::Ios));
        assert!(!matches_platform(
            &avatar("b", &["android"]),
            PlatformFilter::Pc
        ));
        let odd = Avatar::from_value(&json!({
            "id": "c",
            "unityPackages": [
                { "platform": "standalonewindows", "variant": "impostor" },
                { "platform": "android", "variant": "security" },
            ]
        }))
        .unwrap();
        assert!(!matches_platform(&odd, PlatformFilter::Pc));
        assert!(matches_platform(&odd, PlatformFilter::Android));
    }

    #[test]
    fn filters_combine_search_visibility_platform_and_tags() {
        let rows = vec![
            Avatar::from_value(&json!({
                "id": "avtr_public_quest", "name": "Neon Fox", "description": "Dance avatar",
                "releaseStatus": "public",
                "$tags": [{ "tag": "favorite" }, { "tag": "quest" }],
                "unityPackages": [{ "platform": "android", "variant": "standard" }]
            }))
            .unwrap(),
            Avatar::from_value(&json!({
                "id": "avtr_private_pc", "name": "Midnight Cat", "description": "Desktop only",
                "releaseStatus": "private", "$tags": [{ "tag": "favorite" }],
                "unityPackages": [{ "platform": "standalonewindows", "variant": "standard" }]
            }))
            .unwrap(),
            Avatar::from_value(&json!({
                "id": "avtr_public_pc", "name": "Studio Bot", "description": "Searchable helper",
                "releaseStatus": "public", "$tags": [{ "tag": "tooling" }],
                "unityPackages": [{ "platform": "standalonewindows", "variant": "standard" }]
            }))
            .unwrap(),
        ];
        let favorite: BTreeSet<String> = ["favorite".to_string()].into();
        let none = BTreeSet::new();
        let ids = |filters: Filters| -> Vec<String> {
            filter_avatars(&rows, &filters)
                .into_iter()
                .map(|a| a.id)
                .collect()
        };
        assert_eq!(
            ids(Filters {
                search: "fox",
                platform: PlatformFilter::Android,
                release: ReleaseFilter::Public,
                tags: &favorite
            }),
            ["avtr_public_quest"]
        );
        assert_eq!(
            ids(Filters {
                search: "helper",
                platform: PlatformFilter::All,
                release: ReleaseFilter::Public,
                tags: &none
            }),
            ["avtr_public_pc"]
        );
        assert_eq!(
            ids(Filters {
                search: "",
                platform: PlatformFilter::Pc,
                release: ReleaseFilter::All,
                tags: &favorite
            }),
            ["avtr_private_pc"]
        );
    }

    #[test]
    fn grid_columns_follow_the_width_and_density() {
        let narrow = grid_metrics(Density::Standard, 320.);
        let wide = grid_metrics(Density::Standard, 980.);
        assert_eq!(narrow.column_count, 1);
        assert!(wide.column_count > narrow.column_count);
        assert_eq!(wide.grid_gap, 4.);
        assert_eq!(wide.grid_min_width, 184.);
        let standard = grid_metrics(Density::Standard, 640.);
        let dense = grid_metrics(Density::Dense, 640.);
        assert!(dense.column_count > standard.column_count);
        assert_eq!(dense.grid_min_width, 129.);
    }

    #[test]
    fn grid_cells_keep_the_four_to_three_ratio() {
        let m = grid_metrics(Density::Standard, 800.);
        let column = (800. - m.grid_gap * (m.column_count as f32 - 1.)) / m.column_count as f32;
        let card = column - m.grid_padding * 2.;
        assert_eq!(
            m.cell_height,
            (card / (4. / 3.)).round() + m.grid_padding * 2.
        );
    }

    #[test]
    fn grid_rows_drop_the_trailing_gap() {
        let (rows, total) = build_grid_rows(5, 240., 2, 8.);
        assert_eq!(rows.len(), 3);
        assert_eq!((rows[0].top, rows[0].height), (0., 248.));
        assert_eq!((rows[1].top, rows[1].height), (248., 248.));
        assert_eq!((rows[2].top, rows[2].height), (496., 240.));
        assert_eq!(rows[2].range, 4..5);
        assert_eq!(rows[1].key, "grid-row:2");
        assert_eq!(total, 736.);
    }

    #[test]
    fn nearby_grid_rows_stay_mounted() {
        let (rows, _) = build_grid_rows(40, 200., 2, 0.);
        let visible = visible_grid_rows(&rows, 800., 400.);
        assert!(visible[0].top <= 400.);
        assert!(visible.last().unwrap().top >= 1400.);
        assert!(visible.len() < rows.len());
        assert!(visible_grid_rows(&[], 0., 400.).is_empty());
    }

    #[test]
    fn saved_sorting_migrates_and_falls_back() {
        assert_eq!(normalize_column_id(" releaseStatus "), "visibility");
        assert_eq!(normalize_column_id("action"), "actions");
        assert_eq!(
            sanitize_sorting(&[("unknown".into(), true), ("releaseStatus".into(), false)]),
            ("visibility".to_string(), false)
        );
        assert_eq!(
            sanitize_sorting(&[("active".into(), true)]),
            ("updated_at".to_string(), true)
        );
    }

    #[test]
    fn page_sizes_and_density_resolve_like_the_web() {
        assert_eq!(sanitize_page_sizes(&[50, 10, 25, 10, 0]), [10, 25, 50]);
        assert_eq!(sanitize_page_sizes(&[0]), DEFAULT_PAGE_SIZES);
        assert_eq!(resolve_page_size(Some(50), &[10, 25, 50], 25), 50);
        assert_eq!(resolve_page_size(Some(999), &[10, 25, 50], 25), 50);
        assert_eq!(resolve_page_size(Some(999), &[10, 50], 25), 50);
        assert_eq!(resolve_page_size(None, &[], 25), 10);
        assert_eq!(sanitize_density("compact"), Density::Compact);
        assert_eq!(sanitize_density("invalid"), Density::Standard);
        assert_eq!(resolve_density("dense", "compact", "0.4"), Density::Dense);
        assert_eq!(resolve_density("", "micro", ""), Density::Dense);
        assert_eq!(resolve_density("", "", "0.5"), Density::Compact);
        assert_eq!(resolve_density("", "", ""), Density::Standard);
    }

    #[test]
    fn performance_ratings_prefer_a_rated_package() {
        let packages = vec![
            json!({ "platform": "standalonewindows", "variant": "standard", "performanceRating": "Good" }),
            json!({ "platform": "standalonewindows", "variant": "standard" }),
            json!({ "platform": "android", "variant": "standard", "performanceRating": "None" }),
        ];
        assert_eq!(performance_rating(&packages, "standalonewindows"), "Good");
        assert_eq!(performance_rating(&packages, "android"), "");
        assert_eq!(performance_label(""), "-");
    }

    #[test]
    fn sorting_is_natural_and_stable() {
        assert_eq!(alphanumeric_cmp("Avatar 2", "avatar 10"), Ordering::Less);
        let rows: Vec<Avatar> = ["b", "a", "c"]
            .iter()
            .map(|n| Avatar::from_value(&json!({ "id": n, "name": n })).unwrap())
            .collect();
        let asc = sorted(&rows, Some(("name", false)));
        assert_eq!(
            asc.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
        let desc = sorted(&rows, Some(("name", true)));
        assert_eq!(desc[0].id, "c");
        assert_eq!(sorted(&rows, None)[0].id, "b");
    }

    #[test]
    fn tag_colours_hash_like_the_web() {
        assert!((1..TAG_COLORS.len()).contains(&tag_color_index("favorite")));
        assert_eq!(tag_color_index(""), 5381 % 7 + 1);
        let (bg, fg) = tag_badge_colors(&Tag {
            tag: "x".into(),
            color: Some("oklch(0.5 0.2 100 / 0.2)".into()),
        });
        assert_eq!(bg, "oklch(0.5 0.2 100 / 0.2)");
        assert_eq!(fg, "oklch(0.5 0.2 100 )");
        let (_, rgb_alpha) = parse_oklch(&bg).unwrap();
        assert!((rgb_alpha - 0.2).abs() < 1e-6);
    }

    #[test]
    fn oklch_white_and_black_convert() {
        let (white, _) = parse_oklch("oklch(1 0 0)").unwrap();
        assert!(white.iter().all(|c| (*c - 1.).abs() < 0.01));
        let (black, _) = parse_oklch("oklch(0 0 0)").unwrap();
        assert!(black.iter().all(|c| c.abs() < 0.01));
        assert!(parse_oklch("red").is_none());
    }

    #[test]
    fn tag_editing_normalises_and_resets_default_colours() {
        let entries = normalize_tag_entries(&[
            Tag {
                tag: " a ".into(),
                color: Some("  ".into()),
            },
            Tag {
                tag: "a".into(),
                color: None,
            },
            Tag {
                tag: "".into(),
                color: None,
            },
        ]);
        assert_eq!(
            entries,
            [Tag {
                tag: "a".into(),
                color: None
            }]
        );
        let mut tags = entries;
        let own = tag_color_index("a");
        let other = if own == 1 { 2 } else { 1 };
        set_tag_color(&mut tags, "a", other);
        assert_eq!(tags[0].color.as_deref(), Some(TAG_COLORS[other].2));
        set_tag_color(&mut tags, "a", own);
        assert_eq!(tags[0].color, None);
    }

    #[test]
    fn a_saved_record_keeps_local_tags_and_time() {
        let row = Avatar::from_value(&json!({
            "id": "avtr_1", "name": "Old", "$tags": [{ "tag": "x" }], "$timeSpent": 500.0
        }))
        .unwrap();
        let next = row
            .merged(&json!({ "id": "avtr_1", "name": "New" }))
            .unwrap();
        assert_eq!(next.name, "New");
        assert_eq!(next.tags.len(), 1);
        assert_eq!(next.time_spent, 500.);
    }

    #[test]
    fn view_mode_falls_back_to_the_grid() {
        assert_eq!(ViewMode::parse("table"), ViewMode::Table);
        assert_eq!(ViewMode::parse("nope"), ViewMode::Grid);
    }
}
