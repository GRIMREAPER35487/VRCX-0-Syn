//! The pure logic of the VRChat log page (`vrchatLogHelpers.ts` and the
//! decisions inside `useVrchatLogController.ts`): the saved viewer
//! preferences, the file label, the highlight matcher, entry merging and the
//! paging and follow rules.

use std::collections::HashMap;

use serde_json::{json, Value};
use vrcx_0_host_desktop::vrchat_log::{VrchatLogEntryOutput, VrchatLogFileOutput};

/// `LOG_LEVELS`.
pub const LOG_LEVELS: [&str; 3] = ["Debug", "Warning", "Error"];
/// `ALL_CATEGORY_VALUE`.
const ALL_CATEGORY_VALUE: &str = "__all__";
/// `PAGE_LIMIT`.
pub const PAGE_LIMIT: u32 = 350;
/// `TAIL_LIMIT`.
pub const TAIL_LIMIT: u32 = 300;
/// `MAX_CLIENT_ENTRIES`.
pub const MAX_CLIENT_ENTRIES: usize = 2500;
/// `FOLLOW_INTERVAL_MS`.
pub const FOLLOW_INTERVAL_MS: u64 = 2000;
/// `LOG_ROW_HEIGHT`.
pub const LOG_ROW_HEIGHT: f32 = 30.;
/// `LOG_HEADER_HEIGHT`.
pub const LOG_HEADER_HEIGHT: f32 = 30.;
/// `LOG_LOAD_OLDER_HEIGHT`.
pub const LOG_LOAD_OLDER_HEIGHT: f32 = 40.;
/// The search settles this long after the last keystroke.
pub const SEARCH_DEBOUNCE_MS: u64 = 250;
/// The config key of `STORAGE_KEYS.vrchatLogViewerPrefs`.
pub const PREFS_KEY: &str = "VRCX_0_VrchatLogViewerPrefs";

/// `normalizePrefs`'s result: the saved viewer state with defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub levels: Vec<String>,
    pub categories: Vec<String>,
    pub search_query: String,
    pub case_sensitive: bool,
    pub regex: bool,
    pub follow_latest: bool,
    pub recent_file_name: String,
}

fn all_levels() -> Vec<String> {
    LOG_LEVELS.iter().map(|l| l.to_string()).collect()
}

/// `normalizePrefs(readVrchatLogViewerPrefs())`: `value` is the parsed JSON.
pub fn normalize_prefs(value: Option<&Value>) -> Prefs {
    let object = value.filter(|v| v.is_object());
    let field = |name: &str| object.and_then(|o| o.get(name));
    let strings = |v: &Value| -> Vec<String> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let levels = match field("levels") {
        Some(v) if v.is_array() => strings(v)
            .into_iter()
            .filter(|l| LOG_LEVELS.contains(&l.as_str()))
            .collect(),
        _ => all_levels(),
    };
    let categories = match field("categories") {
        Some(v) if v.is_array() => strings(v).into_iter().filter(|c| !c.is_empty()).collect(),
        _ => match field("category").and_then(Value::as_str) {
            Some(c) if !c.is_empty() && c != ALL_CATEGORY_VALUE => vec![c.to_string()],
            _ => Vec::new(),
        },
    };
    let text = |name: &str| {
        field(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let flag = |name: &str, default: bool| field(name).and_then(Value::as_bool).unwrap_or(default);
    Prefs {
        levels: if levels.is_empty() {
            all_levels()
        } else {
            levels
        },
        categories,
        search_query: text("searchQuery"),
        case_sensitive: flag("searchCaseSensitive", false),
        regex: flag("searchRegex", false),
        follow_latest: flag("followLatest", true),
        recent_file_name: text("recentFileName"),
    }
}

/// The JSON `writeVrchatLogViewerPrefs` stores.
pub fn prefs_json(prefs: &Prefs) -> String {
    json!({
        "levels": prefs.levels,
        "categories": prefs.categories,
        "searchQuery": prefs.search_query,
        "searchCaseSensitive": prefs.case_sensitive,
        "searchRegex": prefs.regex,
        "followLatest": prefs.follow_latest,
        "recentFileName": prefs.recent_file_name,
    })
    .to_string()
}

/// JavaScript's `toFixed`: the nearest value, ties to the larger.
fn to_fixed(value: f64, digits: i32) -> String {
    let scale = 10f64.powi(digits);
    let rounded = (value * scale + 0.5).floor() / scale;
    format!("{:.*}", digits as usize, rounded)
}

/// `formatBytes`.
pub fn format_bytes(value: u64) -> String {
    if value == 0 {
        return "0 B".into();
    }
    let units = ["B", "KB", "MB", "GB"];
    let mut size = value as f64;
    let mut unit = 0;
    while size >= 1024. && unit < units.len() - 1 {
        size /= 1024.;
        unit += 1;
    }
    let digits = if size >= 10. || unit == 0 { 0 } else { 1 };
    format!("{} {}", to_fixed(size, digits), units[unit])
}

/// `fileLabel`.
pub fn file_label(file: &VrchatLogFileOutput, latest_label: &str) -> String {
    let size = format_bytes(file.size);
    if file.latest {
        format!("{} ({size}, {latest_label})", file.file_name)
    } else {
        format!("{} ({size})", file.file_name)
    }
}

/// `levelClassName` / `levelChipClassName`'s colours as `(background,
/// text)` RGB: red for Error, amber for Warning, sky for the rest.
pub fn level_colors(level: &str, dark: bool) -> (u32, u32) {
    match (level, dark) {
        ("Error", false) => (0xfef2f2, 0xb91c1c),
        ("Error", true) => (0x450a0a, 0xfca5a5),
        ("Warning", false) => (0xfffbeb, 0xb45309),
        ("Warning", true) => (0x451a03, 0xfcd34d),
        (_, false) => (0xf0f9ff, 0x0369a1),
        (_, true) => (0x082f49, 0x7dd3fc),
    }
}

/// One piece of a highlighted line (`splitLogHighlight`).
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub text: String,
    pub matched: bool,
}

/// `buildLogHighlightMatcher`: the search as a regular expression (the
/// query escaped unless regex mode is on), case-insensitive unless asked.
/// A pattern that does not compile highlights nothing, as in the TS.
#[derive(Clone, Debug)]
pub struct Matcher(regex::Regex);

/// `buildLogHighlightMatcher(query, { caseSensitive, useRegex })`.
pub fn build_matcher(query: &str, case_sensitive: bool, use_regex: bool) -> Option<Matcher> {
    let pattern = query.trim();
    if pattern.is_empty() {
        return None;
    }
    let source = if use_regex {
        pattern.to_string()
    } else {
        regex::escape(pattern)
    };
    regex::RegexBuilder::new(&source)
        .case_insensitive(!case_sensitive)
        .build()
        .ok()
        .map(Matcher)
}

/// `splitLogHighlight`: empty matches are skipped.
pub fn split_highlight(text: &str, matcher: Option<&Matcher>) -> Vec<Segment> {
    let whole = || {
        vec![Segment {
            text: text.to_string(),
            matched: false,
        }]
    };
    let Some(Matcher(re)) = matcher.filter(|_| !text.is_empty()) else {
        return whole();
    };
    let mut segments = Vec::new();
    let mut cursor = 0;
    for found in re.find_iter(text).filter(|m| !m.is_empty()) {
        if found.start() > cursor {
            segments.push(Segment {
                text: text[cursor..found.start()].to_string(),
                matched: false,
            });
        }
        segments.push(Segment {
            text: found.as_str().to_string(),
            matched: true,
        });
        cursor = found.end();
    }
    if cursor < text.len() {
        segments.push(Segment {
            text: text[cursor..].to_string(),
            matched: false,
        });
    }
    if segments.is_empty() {
        whole()
    } else {
        segments
    }
}

/// `entryKey`.
pub fn entry_key(entry: &VrchatLogEntryOutput) -> String {
    format!("{}:{}", entry.file_name, entry.line_number)
}

/// `mergeEntries`: by key (the incoming entry wins), oldest line first;
/// `trim_to_newest` keeps the newest `MAX_CLIENT_ENTRIES`.
pub fn merge_entries(
    current: &[VrchatLogEntryOutput],
    incoming: &[VrchatLogEntryOutput],
    trim_to_newest: bool,
) -> Vec<VrchatLogEntryOutput> {
    let mut by_key: HashMap<String, &VrchatLogEntryOutput> = HashMap::new();
    for entry in current.iter().chain(incoming) {
        by_key.insert(entry_key(entry), entry);
    }
    let mut sorted: Vec<VrchatLogEntryOutput> = by_key.into_values().cloned().collect();
    sorted.sort_by_key(|e| e.line_number);
    if trim_to_newest && sorted.len() > MAX_CLIENT_ENTRIES {
        sorted.drain(..sorted.len() - MAX_CLIENT_ENTRIES);
    }
    sorted
}

/// `mergeLogCategories`: the known categories and the incoming entries',
/// sorted.
pub fn merge_categories(current: &[String], incoming: &[VrchatLogEntryOutput]) -> Vec<String> {
    let mut categories: Vec<String> = current.to_vec();
    for category in incoming.iter().filter_map(|e| e.category.as_deref()) {
        if !category.is_empty() && !categories.iter().any(|c| c == category) {
            categories.push(category.to_string());
        }
    }
    categories.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then(a.cmp(b)));
    categories
}

/// The category filter's options: the known ones and any selected one the
/// loaded entries lack, first.
pub fn category_options(known: &[String], selected: &[String]) -> Vec<String> {
    let mut options = known.to_vec();
    for category in selected {
        if !category.is_empty() && !options.contains(category) {
            options.insert(0, category.clone());
        }
    }
    options
}

/// `entryToText`: the raw line (or a rebuilt one) and its continuation lines.
pub fn entry_to_text(entry: &VrchatLogEntryOutput) -> String {
    let first = if entry.raw.is_empty() {
        format!("{} {} - {}", entry.timestamp, entry.level, entry.message)
    } else {
        entry.raw.clone()
    };
    std::iter::once(first)
        .chain(entry.continuation_lines.iter().cloned())
        .collect::<Vec<_>>()
        .join("\n")
}

/// `entryMessageText`.
pub fn entry_message_text(entry: &VrchatLogEntryOutput) -> String {
    std::iter::once(entry.message.clone())
        .chain(entry.continuation_lines.iter().cloned())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Where the first page of a (re)load starts: the newest `PAGE_LIMIT`.
pub fn newest_page_start(total_entries: u32) -> u32 {
    total_entries.saturating_sub(PAGE_LIMIT)
}

/// The older page `loadEntries({ reset: false, offset })` reads: its offset
/// and size, or `None` when nothing is older.
pub fn older_page(offset: u32) -> Option<(u32, u32)> {
    let page_offset = offset.saturating_sub(PAGE_LIMIT);
    let limit = offset - page_offset;
    (limit > 0).then_some((page_offset, limit))
}

/// `setOlderOffset(pageOffset > 0 ? pageOffset : null)`.
pub fn older_offset_after(page_offset: u32) -> Option<u32> {
    (page_offset > 0).then_some(page_offset)
}

/// What a follow tick does after listing the files.
#[derive(Clone, Debug, PartialEq)]
pub enum TailPlan {
    /// Every file is gone: clear the view.
    NoFiles,
    /// A newer file took over: switch to it.
    SwitchTo(String),
    /// Nothing to read.
    Idle,
    /// Read what was appended.
    Read,
}

/// The follow effect's decisions in `useVrchatLogController`.
pub fn tail_plan(
    files: &[VrchatLogFileOutput],
    selected: &str,
    last_size: u64,
    last_modified: Option<&str>,
) -> TailPlan {
    let Some(latest) = files.iter().find(|f| f.latest).or_else(|| files.first()) else {
        return TailPlan::NoFiles;
    };
    if !latest.file_name.is_empty() && latest.file_name != selected {
        return TailPlan::SwitchTo(latest.file_name.clone());
    }
    let selected_is_latest = files
        .iter()
        .find(|f| f.file_name == selected)
        .is_some_and(|f| f.latest);
    if !selected_is_latest {
        return TailPlan::Idle;
    }
    if latest.size == last_size && latest.modified_at.as_deref() == last_modified {
        return TailPlan::Idle;
    }
    TailPlan::Read
}

/// `toggleCategory(category, checked)`: kept sorted.
pub fn toggle_category(current: &[String], category: &str, checked: bool) -> Vec<String> {
    if checked {
        if current.iter().any(|c| c == category) {
            return current.to_vec();
        }
        let mut next = current.to_vec();
        next.push(category.to_string());
        next.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then(a.cmp(b)));
        next
    } else {
        current
            .iter()
            .filter(|c| c.as_str() != category)
            .cloned()
            .collect()
    }
}

/// `toggleLevel(level, checked)`: always in `LOG_LEVELS` order.
pub fn toggle_level(current: &[String], level: &str, checked: bool) -> Vec<String> {
    LOG_LEVELS
        .iter()
        .filter(|l| {
            if **l == level {
                checked
            } else {
                current.iter().any(|c| c == **l)
            }
        })
        .map(|l| l.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(line: u32, category: Option<&str>) -> VrchatLogEntryOutput {
        VrchatLogEntryOutput {
            timestamp: "2026-11-10 12:00:00".into(),
            level: "Debug".into(),
            category: category.map(str::to_string),
            message: format!("message {line}"),
            raw: String::new(),
            line_number: line,
            end_line_number: line,
            file_name: "output_log.txt".into(),
            continuation_lines: Vec::new(),
        }
    }

    fn file(name: &str, size: u64, latest: bool) -> VrchatLogFileOutput {
        VrchatLogFileOutput {
            file_name: name.into(),
            modified_at: Some("2026-11-10T12:00:00Z".into()),
            size,
            latest,
        }
    }

    #[test]
    fn missing_prefs_default() {
        let prefs = normalize_prefs(None);
        assert_eq!(prefs.levels, all_levels());
        assert!(prefs.categories.is_empty());
        assert_eq!(prefs.search_query, "");
        assert!(!prefs.case_sensitive && !prefs.regex);
        assert!(prefs.follow_latest);
        assert_eq!(prefs.recent_file_name, "");
    }

    #[test]
    fn prefs_keep_valid_levels_and_fall_back_when_none_remain() {
        let kept = normalize_prefs(Some(&json!({ "levels": ["Error", "Nope", "Debug"] })));
        assert_eq!(kept.levels, vec!["Error".to_string(), "Debug".to_string()]);
        let none = normalize_prefs(Some(&json!({ "levels": ["Nope"] })));
        assert_eq!(none.levels, all_levels());
        let empty = normalize_prefs(Some(&json!({ "levels": [] })));
        assert_eq!(empty.levels, all_levels());
    }

    #[test]
    fn prefs_read_the_legacy_single_category() {
        let single = normalize_prefs(Some(&json!({ "category": "Network" })));
        assert_eq!(single.categories, vec!["Network".to_string()]);
        let all = normalize_prefs(Some(&json!({ "category": "__all__" })));
        assert!(all.categories.is_empty());
        let list = normalize_prefs(Some(
            &json!({ "categories": ["A", "", "B"], "category": "C" }),
        ));
        assert_eq!(list.categories, vec!["A".to_string(), "B".to_string()]);
    }

    #[test]
    fn prefs_round_trip() {
        let prefs = Prefs {
            levels: vec!["Warning".into()],
            categories: vec!["Network".into()],
            search_query: "join".into(),
            case_sensitive: true,
            regex: true,
            follow_latest: false,
            recent_file_name: "output_log_1.txt".into(),
        };
        let parsed: Value = serde_json::from_str(&prefs_json(&prefs)).unwrap();
        assert_eq!(normalize_prefs(Some(&parsed)), prefs);
        let saved_follow = normalize_prefs(Some(&json!({ "followLatest": false })));
        assert!(!saved_follow.follow_latest);
    }

    #[test]
    fn bytes_read_like_the_web() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(10 * 1024), "10 KB");
        assert_eq!(format_bytes(1024 * 1024 * 3 / 2), "1.5 MB");
        assert_eq!(format_bytes(5 * 1024 * 1024 * 1024), "5.0 GB");
        assert_eq!(format_bytes(2048 * 1024 * 1024 * 1024), "2048 GB");
    }

    #[test]
    fn file_labels_mark_the_latest() {
        assert_eq!(
            file_label(&file("a.txt", 2048, true), "latest"),
            "a.txt (2.0 KB, latest)"
        );
        assert_eq!(
            file_label(&file("a.txt", 100, false), "latest"),
            "a.txt (100 B)"
        );
    }

    #[test]
    fn levels_pick_their_colours() {
        assert_eq!(level_colors("Error", false), (0xfef2f2, 0xb91c1c));
        assert_eq!(level_colors("Warning", true), (0x451a03, 0xfcd34d));
        assert_eq!(level_colors("Debug", false), level_colors("Other", false));
    }

    #[test]
    fn no_matcher_for_blank_queries_or_bad_patterns() {
        assert!(build_matcher("   ", false, false).is_none());
        assert!(build_matcher("a(", false, true).is_none());
        assert!(build_matcher(" a ", false, false).is_some());
        assert!(build_matcher("a(", false, false).is_some());
    }

    #[test]
    fn regex_mode_highlights_pattern_matches() {
        let matcher = build_matcher(r"user\d+", false, true);
        let shown: Vec<(String, bool)> = split_highlight("USER12 met user3.", matcher.as_ref())
            .into_iter()
            .map(|s| (s.text, s.matched))
            .collect();
        assert_eq!(
            shown,
            vec![
                ("USER12".into(), true),
                (" met ".into(), false),
                ("user3".into(), true),
                (".".into(), false),
            ]
        );
        // A literal search escapes the pattern; empty matches are skipped.
        let literal = build_matcher("a.c", false, false);
        assert_eq!(split_highlight("abc a.c", literal.as_ref()).len(), 2);
        let empty = build_matcher("x*", false, true);
        assert_eq!(split_highlight("abc", empty.as_ref()).len(), 1);
    }

    #[test]
    fn highlight_splits_around_matches() {
        let matcher = build_matcher("join", false, false);
        let segments = split_highlight("Player JOINED, join again", matcher.as_ref());
        let shown: Vec<(&str, bool)> = segments
            .iter()
            .map(|s| (s.text.as_str(), s.matched))
            .collect();
        assert_eq!(
            shown,
            vec![
                ("Player ", false),
                ("JOIN", true),
                ("ED, ", false),
                ("join", true),
                (" again", false),
            ]
        );
    }

    #[test]
    fn highlight_honours_case_and_leaves_the_rest_alone() {
        let exact = build_matcher("Join", true, false);
        let segments = split_highlight("join Join", exact.as_ref());
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].text, "join ");
        assert!(!segments[0].matched);
        assert!(segments[1].matched);
        let none = split_highlight("nothing here", build_matcher("zzz", false, false).as_ref());
        assert_eq!(
            none,
            vec![Segment {
                text: "nothing here".into(),
                matched: false
            }]
        );
        assert_eq!(
            split_highlight("", build_matcher("a", false, false).as_ref()).len(),
            1
        );
        assert_eq!(split_highlight("x", None).len(), 1);
    }

    #[test]
    fn highlight_counts_characters_not_bytes() {
        let matcher = build_matcher("é", false, false);
        let segments = split_highlight("aÉb", matcher.as_ref());
        let shown: Vec<(&str, bool)> = segments
            .iter()
            .map(|s| (s.text.as_str(), s.matched))
            .collect();
        assert_eq!(shown, vec![("a", false), ("É", true), ("b", false)]);
    }

    #[test]
    fn merging_dedupes_by_line_and_sorts() {
        let current = vec![entry(5, None), entry(3, None)];
        let mut newer = entry(5, Some("Net"));
        newer.message = "replaced".into();
        let merged = merge_entries(&current, &[entry(9, None), newer], false);
        let lines: Vec<u32> = merged.iter().map(|e| e.line_number).collect();
        assert_eq!(lines, vec![3, 5, 9]);
        assert_eq!(merged[1].message, "replaced");
    }

    #[test]
    fn merging_trims_to_the_newest() {
        let many: Vec<VrchatLogEntryOutput> = (1..=MAX_CLIENT_ENTRIES as u32 + 10)
            .map(|n| entry(n, None))
            .collect();
        let trimmed = merge_entries(&many, &[], true);
        assert_eq!(trimmed.len(), MAX_CLIENT_ENTRIES);
        assert_eq!(trimmed[0].line_number, 11);
        assert_eq!(merge_entries(&many, &[], false).len(), many.len());
    }

    #[test]
    fn categories_merge_sorted_without_blanks() {
        let merged = merge_categories(
            &["Zeta".to_string()],
            &[
                entry(1, Some("alpha")),
                entry(2, Some("")),
                entry(3, None),
                entry(4, Some("Zeta")),
            ],
        );
        assert_eq!(merged, vec!["alpha".to_string(), "Zeta".to_string()]);
    }

    #[test]
    fn selected_categories_stay_in_the_options() {
        let options = category_options(
            &["A".to_string(), "B".to_string()],
            &["Gone".to_string(), "B".to_string()],
        );
        assert_eq!(
            options,
            vec!["Gone".to_string(), "A".to_string(), "B".to_string()]
        );
    }

    #[test]
    fn entry_text_rebuilds_a_missing_raw_line() {
        let mut e = entry(1, None);
        assert_eq!(entry_to_text(&e), "2026-11-10 12:00:00 Debug - message 1");
        e.raw = "raw line".into();
        e.continuation_lines = vec!["more".into(), "again".into()];
        assert_eq!(entry_to_text(&e), "raw line\nmore\nagain");
        assert_eq!(entry_message_text(&e), "message 1\nmore\nagain");
    }

    #[test]
    fn paging_starts_at_the_newest_page() {
        assert_eq!(newest_page_start(0), 0);
        assert_eq!(newest_page_start(100), 0);
        assert_eq!(newest_page_start(1000), 650);
    }

    #[test]
    fn older_pages_walk_back() {
        assert_eq!(older_page(650), Some((300, 350)));
        assert_eq!(older_page(300), Some((0, 300)));
        assert_eq!(older_page(0), None);
        assert_eq!(older_offset_after(300), Some(300));
        assert_eq!(older_offset_after(0), None);
    }

    #[test]
    fn follow_reads_only_a_changed_latest_file() {
        let mut f = file("a.txt", 100, true);
        let modified = f.modified_at.clone();
        assert_eq!(tail_plan(&[], "a.txt", 0, None), TailPlan::NoFiles);
        assert_eq!(
            tail_plan(&[f.clone()], "a.txt", 100, modified.as_deref()),
            TailPlan::Idle
        );
        assert_eq!(
            tail_plan(&[f.clone()], "a.txt", 90, modified.as_deref()),
            TailPlan::Read
        );
        assert_eq!(tail_plan(&[f.clone()], "a.txt", 100, None), TailPlan::Read);
        f.size = 101;
        assert_eq!(
            tail_plan(&[f.clone()], "a.txt", 100, modified.as_deref()),
            TailPlan::Read
        );
    }

    #[test]
    fn follow_switches_to_a_newer_file() {
        let files = [file("new.txt", 10, true), file("old.txt", 10, false)];
        assert_eq!(
            tail_plan(&files, "old.txt", 10, None),
            TailPlan::SwitchTo("new.txt".into())
        );
        let none_latest = [file("a.txt", 10, false)];
        assert_eq!(tail_plan(&none_latest, "a.txt", 0, None), TailPlan::Idle);
    }

    #[test]
    fn levels_toggle_in_order() {
        let all = all_levels();
        assert_eq!(
            toggle_level(&all, "Warning", false),
            vec!["Debug".to_string(), "Error".to_string()]
        );
        assert_eq!(
            toggle_level(&["Error".to_string()], "Debug", true),
            vec!["Debug".to_string(), "Error".to_string()]
        );
    }

    #[test]
    fn categories_toggle_sorted() {
        let two = toggle_category(&["B".to_string()], "A", true);
        assert_eq!(two, vec!["A".to_string(), "B".to_string()]);
        assert_eq!(toggle_category(&two, "A", true), two);
        assert_eq!(toggle_category(&two, "B", false), vec!["A".to_string()]);
    }
}
