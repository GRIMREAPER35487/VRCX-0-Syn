//! The pure logic of the screenshot metadata page: `screenshotMetadataValues.ts`,
//! `screenshotTimeline.ts`, `screenshotExportToastView.ts`,
//! `screenshotGridPreferences.ts`, `useScreenshotPeopleSections.ts`'
//! `groupScreenshotPeople`, `useScreenshotMetadataNavigation.ts`' targets,
//! `ScreenshotFilmstrip.tsx`' window and the folder tree / grid rows of
//! `ScreenshotGalleryView.tsx` and `useScreenshotGalleryGrid.ts`.

use std::collections::{HashMap, HashSet};

use chrono::{Local, NaiveDate, TimeZone};
use serde_json::Value;
use vrcx_0_core::screenshots::{
    screenshot_captured_at_ms, ScreenshotExternalDirectory, ScreenshotFacet, ScreenshotFilter,
    ScreenshotFolderInfo, ScreenshotFolderTree, ScreenshotLibraryImage, ScreenshotPeopleMatch,
};

// ------------------------------------------------------------ Search scope

/// `ScreenshotSearchScope`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchScope {
    pub people: Vec<String>,
    pub worlds: Vec<String>,
    pub people_match: ScreenshotPeopleMatch,
    pub date_from: String,
    pub date_to: String,
    pub text: String,
}

impl Default for SearchScope {
    /// `EMPTY_SCREENSHOT_SEARCH`.
    fn default() -> Self {
        Self {
            people: Vec::new(),
            worlds: Vec::new(),
            people_match: ScreenshotPeopleMatch::All,
            date_from: String::new(),
            date_to: String::new(),
            text: String::new(),
        }
    }
}

/// `hasScreenshotSearch`.
pub fn has_search(scope: &SearchScope) -> bool {
    !scope.people.is_empty()
        || !scope.worlds.is_empty()
        || !scope.date_from.is_empty()
        || !scope.date_to.is_empty()
        || !scope.text.trim().is_empty()
}

/// `parseDateInput`: the local midnight of a `YYYY-MM-DD` day.
fn parse_date_input(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok()
}

fn local_midnight_ms(day: NaiveDate) -> Option<i64> {
    let naive = day.and_hms_opt(0, 0, 0)?;
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|d| d.timestamp_millis())
}

/// `screenshotFilterFromScope`: the days become a whole-day range.
pub fn filter_from_scope(scope: &SearchScope) -> ScreenshotFilter {
    let from = parse_date_input(&scope.date_from).and_then(local_midnight_ms);
    let to = parse_date_input(&scope.date_to)
        .and_then(|d| d.succ_opt())
        .and_then(local_midnight_ms);
    ScreenshotFilter {
        people: scope.people.clone(),
        people_match: scope.people_match,
        world_ids: scope.worlds.clone(),
        from_ms: from,
        to_ms: to,
        text: scope.text.trim().to_string(),
    }
}

/// `toDateInputValue(new Date(ms))`.
fn local_day_value(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .earliest()
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// `screenshotScopeFromFilter`.
pub fn scope_from_filter(filter: &ScreenshotFilter) -> SearchScope {
    SearchScope {
        people: filter.people.clone(),
        worlds: filter.world_ids.clone(),
        people_match: if filter.people_match == ScreenshotPeopleMatch::Any {
            ScreenshotPeopleMatch::Any
        } else {
            ScreenshotPeopleMatch::All
        },
        date_from: filter
            .from_ms
            .filter(|ms| *ms != 0)
            .map(local_day_value)
            .unwrap_or_default(),
        date_to: filter
            .to_ms
            .filter(|ms| *ms != 0)
            .map(|ms| local_day_value(ms - 1))
            .unwrap_or_default(),
        text: filter.text.clone(),
    }
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn finite_number(value: Option<&Value>) -> Option<i64> {
    value.and_then(Value::as_f64).map(|n| n as i64)
}

/// `parseScreenshotFilterParam`: a filter from a link, `None` when it is not
/// a JSON object.
pub fn parse_filter_param(value: &str) -> Option<ScreenshotFilter> {
    let parsed: Value = serde_json::from_str(value).ok()?;
    let object = parsed.as_object()?;
    Some(ScreenshotFilter {
        people: string_list(object.get("people")),
        people_match: if object.get("peopleMatch").and_then(Value::as_str) == Some("any") {
            ScreenshotPeopleMatch::Any
        } else {
            ScreenshotPeopleMatch::All
        },
        world_ids: string_list(object.get("worldIds")),
        from_ms: finite_number(object.get("fromMs")),
        to_ms: finite_number(object.get("toMs")),
        text: object
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    })
}

// ------------------------------------------------------------ Search rows

/// `ScreenshotSearchRow`.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchRow {
    pub file_path: String,
    pub date_ms: Option<i64>,
    pub date_label: String,
    pub world: String,
    pub author: String,
    pub player_count: usize,
    pub resolution: String,
    pub match_text: String,
}

/// `libraryImageSearchRow`; `date_label` formats the capture time.
pub fn library_image_search_row(
    image: &ScreenshotLibraryImage,
    scope: &SearchScope,
    date_label: impl Fn(i64) -> String,
) -> SearchRow {
    let players = image
        .metadata
        .as_ref()
        .map(|m| m.players.as_slice())
        .unwrap_or_default();
    let text = scope.text.trim().to_lowercase();
    let matched: Vec<&str> = players
        .iter()
        .filter(|p| {
            scope.people.contains(&p.id)
                || (!text.is_empty() && p.display_name.to_lowercase().contains(&text))
        })
        .map(|p| p.display_name.as_str())
        .collect();
    let date_ms = (image.captured_at_ms > 0).then_some(image.captured_at_ms);
    let dash = || "\u{2014}".to_string();
    let author = image
        .metadata
        .as_ref()
        .and_then(|m| m.author.display_name.clone())
        .filter(|n| !n.is_empty());
    SearchRow {
        file_path: image.path.clone(),
        date_ms,
        date_label: date_ms.map(&date_label).unwrap_or_else(dash),
        world: image
            .world_name
            .clone()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(dash),
        author: author.unwrap_or_else(dash),
        player_count: players.len(),
        resolution: match (image.width, image.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => format!("{w}x{h}"),
            _ => dash(),
        },
        match_text: if matched.is_empty() {
            dash()
        } else {
            matched.join(", ")
        },
    }
}

/// `ScreenshotSearchSort`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchSort {
    pub key: String,
    pub asc: bool,
}

impl Default for SearchSort {
    /// `DEFAULT_SCREENSHOT_SEARCH_SORT`.
    fn default() -> Self {
        Self {
            key: "dateTime".into(),
            asc: false,
        }
    }
}

impl SearchSort {
    /// `toggleSearchSort`: the same column flips, a new one starts
    /// descending for the date and ascending otherwise.
    pub fn toggled(&self, key: &str) -> Self {
        if self.key == key {
            Self {
                key: self.key.clone(),
                asc: !self.asc,
            }
        } else {
            Self {
                key: key.to_string(),
                asc: key != "dateTime",
            }
        }
    }
}

enum SortValue {
    Number(f64),
    Text(String),
}

fn sort_value(row: &SearchRow, key: &str) -> SortValue {
    match key {
        "dateTime" => SortValue::Number(row.date_ms.unwrap_or(0) as f64),
        "playerCount" => SortValue::Number(row.player_count as f64),
        "world" => SortValue::Text(row.world.to_lowercase()),
        "author" => SortValue::Text(row.author.to_lowercase()),
        "match" => SortValue::Text(row.match_text.to_lowercase()),
        _ => SortValue::Text(String::new()),
    }
}

/// `sortScreenshotSearchRows`: by the column, ties newest first.
pub fn sort_search_rows(rows: &[SearchRow], sort: &SearchSort) -> Vec<SearchRow> {
    let key = if sort.key.is_empty() {
        "dateTime"
    } else {
        sort.key.as_str()
    };
    let mut sorted = rows.to_vec();
    sorted.sort_by(|left, right| {
        let ordering = match (sort_value(left, key), sort_value(right, key)) {
            (SortValue::Number(a), SortValue::Number(b)) => {
                a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
            }
            (SortValue::Text(a), SortValue::Text(b)) => a.cmp(&b),
            _ => std::cmp::Ordering::Equal,
        };
        let ordering = if sort.asc {
            ordering
        } else {
            ordering.reverse()
        };
        ordering.then_with(|| right.date_ms.unwrap_or(0).cmp(&left.date_ms.unwrap_or(0)))
    });
    sorted
}

// ------------------------------------------------------------ Metadata

/// `NormalizedScreenshotMetadata`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NormalizedMetadata {
    pub file_path: String,
    pub file_name: String,
    pub previous_file_path: String,
    pub previous_folder_path: String,
    pub next_file_path: String,
    pub next_folder_path: String,
    pub resolution: String,
    pub file_size_bytes: i64,
    pub date_ms: Option<i64>,
    pub world_id: String,
    pub world_name: String,
    pub world_instance_id: String,
    pub author_id: String,
    pub author_name: String,
    pub players: Vec<(String, String)>,
    /// `inferredFromHistory`: the players came from the game history.
    pub inferred_from_history: bool,
    pub note: String,
    pub application: String,
}

fn string_value(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

/// `getFileNameFromPath`.
pub fn file_name_from_path(path: &str) -> String {
    path.split(['\\', '/'])
        .rfind(|part| !part.is_empty())
        .unwrap_or_default()
        .to_string()
}

/// `formatScreenshotBytes`: nothing for an unusable size.
pub fn format_bytes(bytes: f64) -> String {
    if !bytes.is_finite() || bytes <= 0. {
        return String::new();
    }
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes;
    let mut unit = 0;
    while size >= 1024. && unit < units.len() - 1 {
        size /= 1024.;
        unit += 1;
    }
    let precision = if size >= 100. || unit == 0 { 0 } else { 1 };
    format!("{size:.precision$} {}", units[unit])
}

fn parse_rfc3339_ms(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text.trim())
        .ok()
        .map(|d| d.timestamp_millis())
}

/// `resolveScreenshotMetadataDate`: the metadata's timestamp, the file
/// name's, then the file's creation date.
fn resolve_metadata_date(source: &Value, extra: &Value, file_name: &str) -> Option<i64> {
    if let Some(ms) = source
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(parse_rfc3339_ms)
    {
        return Some(ms);
    }
    let from_name = screenshot_captured_at_ms(None, file_name, 0);
    if from_name > 0 {
        return Some(from_name);
    }
    extra
        .get("creationDate")
        .and_then(Value::as_str)
        .and_then(parse_rfc3339_ms)
}

/// `normalizeScreenshotMetadata`.
pub fn normalize_metadata(metadata: &Value, extra: &Value) -> NormalizedMetadata {
    let empty = Value::Object(Default::default());
    let source = if metadata.is_object() {
        metadata
    } else {
        &empty
    };
    let extra = if extra.is_object() { extra } else { &empty };
    let file_path_source = {
        let from_extra = string_value(extra.get("filePath"));
        if from_extra.is_empty() {
            string_value(source.get("sourceFile"))
        } else {
            from_extra
        }
    };
    let file_name = {
        let named = string_value(extra.get("fileName"));
        if named.is_empty() {
            file_name_from_path(&file_path_source)
        } else {
            named
        }
    };
    let world = source.get("world").filter(|w| w.is_object());
    let author = source.get("author").filter(|a| a.is_object());
    let field = |object: Option<&Value>, key: &str| {
        object.map(|o| string_value(o.get(key))).unwrap_or_default()
    };
    let players = source
        .get("players")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter(|p| p.is_object())
                .map(|p| {
                    (
                        string_value(p.get("id")),
                        string_value(p.get("displayName")),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    NormalizedMetadata {
        date_ms: resolve_metadata_date(source, extra, &file_name),
        file_path: file_path_source,
        file_name,
        previous_file_path: string_value(extra.get("previousFilePath")),
        previous_folder_path: string_value(extra.get("previousFolderPath")),
        next_file_path: string_value(extra.get("nextFilePath")),
        next_folder_path: string_value(extra.get("nextFolderPath")),
        resolution: string_value(extra.get("resolution")),
        file_size_bytes: finite_number(extra.get("fileSizeBytes")).unwrap_or(0),
        world_id: field(world, "id"),
        world_name: field(world, "name"),
        world_instance_id: field(world, "instanceId"),
        author_id: field(author, "id"),
        author_name: field(author, "displayName"),
        players,
        inferred_from_history: source.get("inferredFromHistory").and_then(Value::as_bool)
            == Some(true),
        note: string_value(source.get("note")),
        application: string_value(source.get("application")),
    }
}

/// `resolvePathAfterScreenshotDelete`: the next neighbour, else the
/// previous one: `(file path, folder path)`.
pub fn path_after_delete(metadata: Option<&NormalizedMetadata>) -> Option<(String, String)> {
    let m = metadata?;
    if !m.next_file_path.is_empty() {
        return Some((m.next_file_path.clone(), m.next_folder_path.clone()));
    }
    if !m.previous_file_path.is_empty() {
        return Some((m.previous_file_path.clone(), m.previous_folder_path.clone()));
    }
    None
}

// ------------------------------------------------------------ Folders

pub const FAVORITES_FOLDER: &str = "::favorites";
pub const TIMELINE_FOLDER: &str = "::timeline";
pub const WORLDS_FOLDER: &str = "::worlds";
pub const PEOPLE_FOLDER: &str = "::people";

/// `isScreenshotVirtualFolder`.
pub fn is_virtual_folder(folder: &str) -> bool {
    matches!(
        folder,
        FAVORITES_FOLDER | TIMELINE_FOLDER | WORLDS_FOLDER | PEOPLE_FOLDER
    )
}

/// `resolveGalleryFolder`: the first preferred folder that exists (or is
/// virtual), else the latest folder with images, else the root.
pub fn resolve_gallery_folder(tree: Option<&ScreenshotFolderTree>, preferred: &[&str]) -> String {
    let folders: &[ScreenshotFolderInfo] = tree.map(|t| t.folders.as_slice()).unwrap_or_default();
    for folder in preferred {
        if is_virtual_folder(folder)
            || (!folder.is_empty() && folders.iter().any(|f| f.path == *folder))
        {
            return (*folder).to_string();
        }
    }
    let latest = folders.iter().filter(|f| f.image_count > 0).max_by(|a, b| {
        a.latest_modified_at
            .unwrap_or(0)
            .cmp(&b.latest_modified_at.unwrap_or(0))
            .then_with(|| a.path.cmp(&b.path))
    });
    if let Some(folder) = latest {
        return folder.path.clone();
    }
    tree.map(|t| t.root_path.clone())
        .filter(|p| !p.is_empty())
        .or_else(|| folders.first().map(|f| f.path.clone()))
        .unwrap_or_default()
}

const MAX_SCROLL_POSITIONS: usize = 100;
const MAX_SCROLL_TOP: f64 = 50_000_000.;

/// `normalizeGalleryScrollTop`.
pub fn normalize_scroll_top(value: f64) -> i64 {
    if !value.is_finite() {
        return 0;
    }
    value.round().clamp(0., MAX_SCROLL_TOP) as i64
}

/// `normalizeGalleryScrollPositions`: in insertion order, empty paths
/// dropped, at most 100.
pub fn normalize_scroll_positions(value: &Value) -> Vec<(String, i64)> {
    let mut positions: Vec<(String, i64)> = Vec::new();
    let Some(object) = value.as_object() else {
        return positions;
    };
    for (path, top) in object {
        if path.is_empty() {
            continue;
        }
        let top = normalize_scroll_top(top.as_f64().unwrap_or(f64::NAN));
        match positions.iter_mut().find(|(p, _)| p == path) {
            Some(entry) => entry.1 = top,
            None => positions.push((path.clone(), top)),
        }
        if positions.len() >= MAX_SCROLL_POSITIONS {
            break;
        }
    }
    positions
}

/// `serializeGalleryScrollPositions`: the last 100, normalised.
pub fn serialize_scroll_positions(positions: &[(String, f64)]) -> Value {
    let kept: Vec<&(String, f64)> = positions.iter().filter(|(p, _)| !p.is_empty()).collect();
    let skip = kept.len().saturating_sub(MAX_SCROLL_POSITIONS);
    let mut map = serde_json::Map::new();
    for (path, top) in kept.into_iter().skip(skip) {
        map.insert(path.clone(), Value::from(normalize_scroll_top(*top)));
    }
    Value::Object(map)
}

// ------------------------------------------------------------ Folder tree

/// `FolderTreeNodeModel`.
#[derive(Clone, Debug)]
pub struct FolderNode {
    pub path: String,
    pub name: String,
    pub image_count: u32,
    pub total_image_count: u32,
    pub synthetic: bool,
    /// An external folder that is offline (`offline`).
    pub offline: bool,
    pub children: Vec<FolderNode>,
}

fn is_month_name(name: &str) -> Option<&str> {
    let bytes = name.as_bytes();
    (bytes.len() == 7
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[5..].iter().all(u8::is_ascii_digit))
    .then(|| &name[..4])
}

/// `groupChildrenByYear`: month folders without children are grouped under
/// a year node when that year has more than one.
fn group_children_by_year(parent_path: &str, children: Vec<FolderNode>) -> Vec<FolderNode> {
    let mut months_by_year: Vec<(String, Vec<FolderNode>)> = Vec::new();
    let mut passthrough: Vec<FolderNode> = Vec::new();
    for child in children.iter().cloned() {
        let year = is_month_name(&child.name).map(str::to_string);
        match year {
            Some(year) if child.children.is_empty() => {
                match months_by_year.iter_mut().find(|(y, _)| *y == year) {
                    Some((_, bucket)) => bucket.push(child),
                    None => months_by_year.push((year, vec![child])),
                }
            }
            _ => passthrough.push(child),
        }
    }
    let mut groups: Vec<FolderNode> = Vec::new();
    for (year, mut months) in months_by_year {
        if months.len() < 2 {
            passthrough.extend(months);
            continue;
        }
        months.sort_by(|a, b| b.name.cmp(&a.name));
        groups.push(FolderNode {
            path: format!("{parent_path}::year:{year}"),
            name: year,
            image_count: months.iter().map(|m| m.image_count).sum(),
            total_image_count: months.iter().map(|m| m.total_image_count).sum(),
            synthetic: true,
            offline: false,
            children: months,
        });
    }
    if groups.is_empty() {
        return children;
    }
    groups.sort_by(|a, b| b.name.cmp(&a.name));
    passthrough.sort_by(|a, b| a.name.cmp(&b.name));
    groups.extend(passthrough);
    groups
}

/// `buildFolderTree`: the roots (the VRChat photos folder and every
/// external folder: the folders without a parent) with their sorted,
/// year-grouped children. A folder that is an offline external folder is
/// marked `offline`.
pub fn build_folder_tree(
    tree: Option<&ScreenshotFolderTree>,
    external: &[ScreenshotExternalDirectory],
) -> Vec<FolderNode> {
    let Some(tree) = tree else {
        return Vec::new();
    };
    let root_path = tree.root_path.as_str();
    let mut infos: HashMap<String, &ScreenshotFolderInfo> = HashMap::new();
    for folder in &tree.folders {
        infos.entry(folder.path.clone()).or_insert(folder);
    }
    fn node(
        path: &str,
        infos: &HashMap<String, &ScreenshotFolderInfo>,
        tree: &ScreenshotFolderTree,
        external: &[ScreenshotExternalDirectory],
        seen: &mut HashSet<String>,
    ) -> FolderNode {
        seen.insert(path.to_string());
        let info = infos.get(path);
        let mut children: Vec<FolderNode> = tree
            .folders
            .iter()
            .filter(|f| {
                f.path != tree.root_path
                    && f.parent_path.as_deref() == Some(path)
                    && !seen.contains(&f.path)
            })
            .map(|f| f.path.clone())
            .collect::<Vec<_>>()
            .into_iter()
            .map(|child| node(&child, infos, tree, external, seen))
            .collect();
        children.sort_by(|a, b| a.name.cmp(&b.name));
        FolderNode {
            path: path.to_string(),
            name: info
                .map(|i| i.name.clone())
                .unwrap_or_else(|| path.to_string()),
            image_count: info.map(|i| i.image_count).unwrap_or(0),
            total_image_count: info.map(|i| i.total_image_count).unwrap_or(0),
            synthetic: false,
            offline: external.iter().any(|d| d.path == path && !d.online),
            children: group_children_by_year(path, children),
        }
    }
    let mut roots: Vec<&str> = Vec::new();
    for folder in &tree.folders {
        let is_root = folder.parent_path.as_deref().unwrap_or("").is_empty();
        if is_root && !roots.contains(&folder.path.as_str()) {
            roots.push(folder.path.as_str());
        }
    }
    // The VRChat photos folder without a row of its own.
    if !root_path.is_empty() && !infos.contains_key(root_path) {
        roots.push(root_path);
    }
    let mut seen = HashSet::new();
    roots
        .into_iter()
        .map(|root| node(root, &infos, tree, external, &mut seen))
        .collect()
}

/// `findFolder` across the roots.
pub fn find_folder<'a>(roots: &'a [FolderNode], path: &str) -> Option<&'a FolderNode> {
    fn find<'a>(node: &'a FolderNode, path: &str) -> Option<&'a FolderNode> {
        if node.path == path {
            return Some(node);
        }
        node.children.iter().find_map(|c| find(c, path))
    }
    roots.iter().find_map(|root| find(root, path))
}

// ------------------------------------------------------------ External folders

/// `activeScreenshotExternalDirectories`: without the folders that overlap
/// the VRChat photos folder (not in use).
pub fn active_external_directories(
    directories: &[ScreenshotExternalDirectory],
) -> Vec<ScreenshotExternalDirectory> {
    directories
        .iter()
        .filter(|d| !d.overlaps_primary)
        .cloned()
        .collect()
}

/// `screenshotExternalDirectoryForPath`: the external folder `path` is in
/// (Windows paths compared without case and with either slash).
pub fn external_directory_for_path<'a>(
    path: &str,
    directories: &'a [ScreenshotExternalDirectory],
) -> Option<&'a ScreenshotExternalDirectory> {
    directories.iter().find(|directory| {
        let bytes = directory.path.as_bytes();
        let windows = (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/'))
            || directory.path.starts_with("\\\\");
        let normalize = |value: &str| {
            if windows {
                value.replace('\\', "/").to_lowercase()
            } else {
                value.to_string()
            }
        };
        let root = normalize(&directory.path);
        let root = root.trim_end_matches('/');
        let file = normalize(path);
        file == root || file.starts_with(&format!("{root}/"))
    })
}

/// `folderContainsSelected`.
pub fn folder_contains(node: &FolderNode, selected: &str) -> bool {
    if selected.is_empty() {
        return false;
    }
    node.path == selected || node.children.iter().any(|c| folder_contains(c, selected))
}

// ------------------------------------------------------------ Timeline

/// `screenshotDayKey`: the local day of a capture time, empty when unknown.
pub fn day_key(time_ms: i64) -> String {
    if time_ms <= 0 {
        return String::new();
    }
    local_day_value(time_ms)
}

/// `resolveScreenshotCapturedTime`.
pub fn captured_time(image: &ScreenshotLibraryImage) -> i64 {
    screenshot_captured_at_ms(
        image.captured_at.as_deref(),
        &image.file_name,
        image.modified_at,
    )
}

/// `findCurrentSection`: the last section header at or above `scroll_top`.
pub fn find_current_section(rows: &[GridRow], scroll_top: f32) -> Option<&GridSection> {
    let mut current = None;
    for row in rows {
        if row.top > scroll_top + 1. {
            break;
        }
        if let GridRowKind::Header(section) = &row.kind {
            current = Some(section);
        }
    }
    current
}

// ------------------------------------------------------------ Grid

/// `SCREENSHOT_GRID_DENSITY_OPTIONS` / `DENSITY_CONFIGS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Density {
    #[default]
    Standard,
    Compact,
    Dense,
}

impl Density {
    pub const ALL: [Density; 3] = [Density::Standard, Density::Compact, Density::Dense];

    /// `sanitizeScreenshotGridDensity`.
    pub fn parse(value: &str) -> Self {
        match value.trim() {
            "compact" => Self::Compact,
            "dense" => Self::Dense,
            _ => Self::Standard,
        }
    }

    pub fn value(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Compact => "compact",
            Self::Dense => "dense",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Standard => "dialog.gallery_icons.density_options.standard",
            Self::Compact => "dialog.gallery_icons.density_options.compact",
            Self::Dense => "dialog.gallery_icons.density_options.dense",
        }
    }

    pub fn card_min_width(self) -> f32 {
        match self {
            Self::Standard => 208.,
            Self::Compact => 150.,
            Self::Dense => 116.,
        }
    }

    pub fn card_height(self) -> f32 {
        match self {
            Self::Standard => 178.,
            _ => 156.,
        }
    }

    pub fn grid_gap(self) -> f32 {
        match self {
            Self::Standard => 12.,
            Self::Compact => 8.,
            Self::Dense => 6.,
        }
    }

    pub fn compact_card(self) -> bool {
        self != Self::Standard
    }
}

/// `ScreenshotGridSort`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GridSort {
    #[default]
    CapturedDesc,
    CapturedAsc,
}

impl GridSort {
    pub const ALL: [GridSort; 2] = [GridSort::CapturedDesc, GridSort::CapturedAsc];

    /// `sanitizeScreenshotGridSort`.
    pub fn parse(value: &str) -> Self {
        if value.trim() == "captured-asc" {
            Self::CapturedAsc
        } else {
            Self::CapturedDesc
        }
    }

    pub fn value(self) -> &'static str {
        match self {
            Self::CapturedDesc => "captured-desc",
            Self::CapturedAsc => "captured-asc",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::CapturedDesc => "dialog.screenshot_metadata.sort_options.captured_desc",
            Self::CapturedAsc => "dialog.screenshot_metadata.sort_options.captured_asc",
        }
    }
}

/// `sortScreenshotGridImages`.
pub fn sort_grid_images(
    images: &[ScreenshotLibraryImage],
    sort: GridSort,
) -> Vec<ScreenshotLibraryImage> {
    let mut sorted = images.to_vec();
    sorted.sort_by_key(captured_time);
    if sort == GridSort::CapturedDesc {
        sorted.reverse();
    }
    sorted
}

/// `ScreenshotGallerySection`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridSection {
    pub key: String,
    pub label: String,
    pub count: usize,
}

/// A row of the grid: a section header or a run of cards (indexes into the
/// items).
#[derive(Clone, Debug, PartialEq)]
pub enum GridRowKind {
    Header(GridSection),
    Cards { start: usize, end: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub struct GridRow {
    pub key: String,
    pub top: f32,
    pub height: f32,
    pub kind: GridRowKind,
}

/// `GALLERY_GRID_SECTION_HEADER_HEIGHT`.
pub const SECTION_HEADER_HEIGHT: f32 = 40.;
/// `GALLERY_GRID_HORIZONTAL_INSET`.
pub const GRID_HORIZONTAL_INSET: f32 = 8.;

/// `buildGalleryGridRows`: the positioned rows and the total height.
/// `section_of` gives an item's section `(key, label)`.
pub fn build_grid_rows(
    item_count: usize,
    columns: usize,
    card_height: f32,
    gap: f32,
    section_of: Option<&dyn Fn(usize) -> (String, String)>,
) -> (Vec<GridRow>, f32) {
    let columns = columns.max(1);
    // Group the items into runs of one section.
    let mut groups: Vec<(Option<GridSection>, usize, usize)> = Vec::new();
    match section_of {
        Some(section_of) => {
            for index in 0..item_count {
                let (key, label) = section_of(index);
                match groups.last_mut() {
                    Some((Some(section), _, end)) if section.key == key => {
                        section.count += 1;
                        *end = index + 1;
                    }
                    _ => groups.push((
                        Some(GridSection {
                            key,
                            label,
                            count: 1,
                        }),
                        index,
                        index + 1,
                    )),
                }
            }
        }
        None => groups.push((None, 0, item_count)),
    }
    let mut rows: Vec<GridRow> = Vec::new();
    let mut top = 0.;
    let last_group = groups.len().saturating_sub(1);
    for (group_index, (section, start, end)) in groups.into_iter().enumerate() {
        if let Some(section) = section {
            rows.push(GridRow {
                key: format!("screenshot-gallery-section:{}", section.key),
                top,
                height: SECTION_HEADER_HEIGHT,
                kind: GridRowKind::Header(section),
            });
            top += SECTION_HEADER_HEIGHT;
        }
        let mut index = start;
        while index < end {
            let row_end = (index + columns).min(end);
            let is_last_row = group_index == last_group && index + columns >= end;
            let height = card_height + if is_last_row { 0. } else { gap };
            rows.push(GridRow {
                key: format!("screenshot-gallery-row:{group_index}:{index}"),
                top,
                height,
                kind: GridRowKind::Cards {
                    start: index,
                    end: row_end,
                },
            });
            top += height;
            index = row_end;
        }
    }
    (rows, top)
}

/// `auto-fill` columns of `GALLERY_GRID`: as many as fit the width.
pub fn grid_columns(width: f32, min_width: f32, gap: f32) -> usize {
    let safe = (width - GRID_HORIZONTAL_INSET).max(0.);
    crate::entity::table_prefs::grid_column_count(safe, min_width, gap)
}

// ------------------------------------------------------------ Selection

/// `computeSelectionRangeKeys`.
pub fn selection_range_keys(keys: &[String], from: usize, to: usize) -> Vec<String> {
    if keys.is_empty() {
        return Vec::new();
    }
    let start = from.min(to);
    let end = keys.len().saturating_sub(1).min(from.max(to));
    if start > end {
        return Vec::new();
    }
    keys[start..=end].to_vec()
}

// ------------------------------------------------------------ People

/// `groupScreenshotPeople`: friends, former friends and others, without the
/// current user, as indices into `facets`.
pub fn group_people(
    facets: &[ScreenshotFacet],
    current_user_id: &str,
    is_friend: impl Fn(&str) -> bool,
    unfriended_ids: &HashSet<String>,
) -> [Vec<usize>; 3] {
    let mut groups: [Vec<usize>; 3] = Default::default();
    for (index, facet) in facets.iter().enumerate() {
        if facet.id == current_user_id {
            continue;
        }
        let slot = if is_friend(&facet.id) {
            0
        } else if unfriended_ids.contains(&facet.id) {
            1
        } else {
            2
        };
        groups[slot].push(index);
    }
    groups
}

// ------------------------------------------------------------ Navigation

/// `NavigationTarget`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavTarget {
    pub path: String,
    pub folder_path: String,
    pub in_list: bool,
}

fn metadata_target(m: Option<&NormalizedMetadata>, previous: bool) -> Option<NavTarget> {
    let m = m?;
    let (path, folder) = if previous {
        (&m.previous_file_path, &m.previous_folder_path)
    } else {
        (&m.next_file_path, &m.next_folder_path)
    };
    (!path.is_empty()).then(|| NavTarget {
        path: path.clone(),
        folder_path: folder.clone(),
        in_list: false,
    })
}

fn list_target(path: Option<&String>) -> Option<NavTarget> {
    path.filter(|p| !p.is_empty()).map(|p| NavTarget {
        path: p.clone(),
        folder_path: String::new(),
        in_list: true,
    })
}

/// Where the viewer goes when `deleted` is removed: the next target, else the
/// previous. Both are `deleted` itself when it was the only search result.
pub fn neighbor_after_delete(
    prev: Option<NavTarget>,
    next: Option<NavTarget>,
    deleted: &str,
) -> Option<NavTarget> {
    next.into_iter()
        .chain(prev)
        .find(|target| target.path != deleted)
}

/// `useScreenshotMetadataNavigation`'s previous and next targets.
pub fn navigation_targets(
    browse_paths: &[String],
    cross_folder_at_edges: bool,
    metadata: Option<&NormalizedMetadata>,
    reverse_metadata_order: bool,
    search_paths: &[String],
    selected_path: &str,
) -> (Option<NavTarget>, Option<NavTarget>) {
    let search_index = search_paths.iter().position(|p| p == selected_path);
    if let Some(index) = search_index {
        let last = search_paths.len() - 1;
        let prev = search_paths.get(if index > 0 { index - 1 } else { last });
        let next = search_paths.get(if index < last { index + 1 } else { 0 });
        return (list_target(prev), list_target(next));
    }
    let metadata_prev = metadata_target(metadata, !reverse_metadata_order);
    let metadata_next = metadata_target(metadata, reverse_metadata_order);
    let outside_list = |target: Option<NavTarget>| {
        target.filter(|t| t.path != selected_path && !browse_paths.contains(&t.path))
    };
    match browse_paths.iter().position(|p| p == selected_path) {
        None => {
            if cross_folder_at_edges {
                (metadata_prev, metadata_next)
            } else {
                (None, None)
            }
        }
        Some(index) => {
            let prev = if index > 0 {
                list_target(browse_paths.get(index - 1))
            } else if cross_folder_at_edges {
                outside_list(metadata_prev)
            } else {
                None
            };
            let next = if index + 1 < browse_paths.len() {
                list_target(browse_paths.get(index + 1))
            } else if cross_folder_at_edges {
                outside_list(metadata_next)
            } else {
                None
            };
            (prev, next)
        }
    }
}

// ------------------------------------------------------------ Filmstrip

const FILMSTRIP_CHUNK_SIZE: usize = 40;
/// A thumbnail's width, the gap between two and the strip's side padding.
pub const FILM_WIDTH: f32 = 100.;
pub const FILM_GAP: f32 = 6.;
pub const FILM_PADDING: f32 = 12.;

/// How far the strip of `count` thumbnails scrolls to centre the one at
/// `index`, as far as its ends allow.
pub fn centred_offset(index: usize, count: usize, viewport: f32) -> f32 {
    let left = |index: usize| FILM_PADDING + index as f32 * (FILM_WIDTH + FILM_GAP);
    let end = left(count) - FILM_GAP + FILM_PADDING;
    (left(index) + (FILM_WIDTH - viewport) / 2.).clamp(0., (end - viewport).max(0.))
}

/// `resolveFilmstripWindow`: the chunk of the current image and the ones
/// around it.
pub fn filmstrip_window(index: usize, total: usize) -> (usize, usize) {
    let chunk_start = index / FILMSTRIP_CHUNK_SIZE * FILMSTRIP_CHUNK_SIZE;
    (
        chunk_start.saturating_sub(FILMSTRIP_CHUNK_SIZE),
        total.min(chunk_start + FILMSTRIP_CHUNK_SIZE * 2),
    )
}

// ------------------------------------------------------------ Export toast

/// `SCREENSHOT_EXPORT_SPINNER_DELAY_MS`.
pub const EXPORT_SPINNER_DELAY_MS: u64 = 600;

/// `ScreenshotExportToastView`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportToastView {
    Progress { percent: u32, written_files: u32 },
    Spinner { written_files: u32 },
}

fn clamp_percent(value: f64) -> u32 {
    if !value.is_finite() {
        return 0;
    }
    value.round().clamp(0., 100.) as u32
}

/// `resolveScreenshotExportToastView`.
pub fn export_toast_view(
    progress: &vrcx_0_core::screenshots::ScreenshotExportProgress,
    finalizing_elapsed_ms: u64,
) -> ExportToastView {
    let percent = if progress.total_bytes > 0 {
        clamp_percent(progress.written_bytes as f64 / progress.total_bytes as f64 * 100.)
    } else if progress.total_files > 0 {
        clamp_percent(progress.written_files as f64 / progress.total_files as f64 * 100.)
    } else {
        0
    };
    if progress.finalizing && finalizing_elapsed_ms >= EXPORT_SPINNER_DELAY_MS {
        return ExportToastView::Spinner {
            written_files: progress.written_files,
        };
    }
    ExportToastView::Progress {
        percent,
        written_files: progress.written_files,
    }
}

#[cfg(test)]
mod tests;
