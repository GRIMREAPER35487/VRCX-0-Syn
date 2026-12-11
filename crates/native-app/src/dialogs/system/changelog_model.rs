//! The changelog's pure logic: `services/changelogService.ts` (the release
//! body marker blocks, the sections, the preferred language and the
//! post-update toast state), `shared/utils/releaseVersion.ts` (version
//! parsing and ordering) and `services/update-service/release.ts` (the
//! GitHub release list).

use std::cmp::Ordering;

use serde_json::Value;

pub const CHANGELOG_RELEASE_LIMIT: usize = 10;
pub const CHANGELOG_MAX_PAGES: usize = 3;
/// `GITHUB_RELEASES_PER_PAGE`.
pub const GITHUB_RELEASES_PER_PAGE: usize = 30;
/// `GITHUB_RELEASES_URL`.
pub const GITHUB_RELEASES_URL: &str =
    "https://api.github.com/repos/GRIMREAPER35487/VRCX-0-Syn/releases";
const DEFAULT_CHANGELOG_LANG: &str = "en";
const DEFAULT_CHANGELOG_LABEL: &str = "English";

// ---------------------------------------------------------- Release versions

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseChannel {
    Stable,
    Beta,
}

/// `ReleaseVersionInfo`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub beta: Option<u32>,
    /// `-syn.N`: a VRCX-0-Syn release, stable channel.
    pub syn: Option<u32>,
    pub channel: ReleaseChannel,
    pub canonical: String,
}

const MAX_MAJOR_VERSION: u32 = 99;
const MAX_MINOR_VERSION: u32 = 999;
const MAX_PATCH_VERSION: u32 = 999;
const MAX_BETA_VERSION: u32 = 999_999;

/// A number with no leading zero (`0|[1-9][0-9]*`).
fn plain_number(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if text.len() > 1 && text.starts_with('0') {
        return None;
    }
    text.parse().ok()
}

/// `parseReleaseVersion`: `v?M.m.p`, `v?M.m.p-beta.N` or `v?M.m.p-syn.N`.
pub fn parse_release_version(version: &str) -> Option<ReleaseVersion> {
    let text = version.trim();
    let text = text.strip_prefix('v').unwrap_or(text);
    let (core, beta, syn) = if let Some((core, beta)) = text.split_once("-beta.") {
        (core, Some(beta), None)
    } else if let Some((core, syn)) = text.split_once("-syn.") {
        (core, None, Some(syn))
    } else {
        (text, None, None)
    };
    let mut parts = core.split('.');
    let (major, minor, patch) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let (major, minor, patch) = (
        plain_number(major)?,
        plain_number(minor)?,
        plain_number(patch)?,
    );
    let beta = match beta {
        Some(text) => Some(plain_number(text)?),
        None => None,
    };
    let syn = match syn {
        Some(text) => Some(plain_number(text)?),
        None => None,
    };
    if !(1..=MAX_MAJOR_VERSION).contains(&major)
        || minor > MAX_MINOR_VERSION
        || patch > MAX_PATCH_VERSION
        || beta.is_some_and(|b| !(1..=MAX_BETA_VERSION).contains(&b))
        || syn.is_some_and(|n| !(1..=MAX_BETA_VERSION).contains(&n))
    {
        return None;
    }
    let canonical = match (beta, syn) {
        (Some(beta), _) => format!("{major}.{minor}.{patch}-beta.{beta}"),
        (None, Some(syn)) => format!("{major}.{minor}.{patch}-syn.{syn}"),
        (None, None) => format!("{major}.{minor}.{patch}"),
    };
    Some(ReleaseVersion {
        major,
        minor,
        patch,
        beta,
        syn,
        channel: if beta.is_none() {
            ReleaseChannel::Stable
        } else {
            ReleaseChannel::Beta
        },
        canonical,
    })
}

/// `formatReleaseDisplayVersion`.
pub fn format_release_display_version(version: &str) -> String {
    parse_release_version(version)
        .map(|v| v.canonical)
        .unwrap_or_else(|| version.trim().to_string())
}

/// `releaseChannelForVersion`.
pub fn release_channel_for_version(version: &str) -> Option<ReleaseChannel> {
    parse_release_version(version).map(|v| v.channel)
}

/// `compareReleaseVersions`: a version that does not parse sorts first.
pub fn compare_release_versions(left: &str, right: &str) -> Ordering {
    match (parse_release_version(left), parse_release_version(right)) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(l), Some(r)) => (l.major, l.minor, l.patch, pre_rank(&l)).cmp(&(
            r.major,
            r.minor,
            r.patch,
            pre_rank(&r),
        )),
    }
}

/// Semver order within one `M.m.p`: `-beta.N` < `-syn.N` < plain.
fn pre_rank(version: &ReleaseVersion) -> (u8, u32) {
    match (version.beta, version.syn) {
        (Some(beta), _) => (0, beta),
        (None, Some(syn)) => (1, syn),
        (None, None) => (2, 0),
    }
}

// -------------------------------------------------------------- GitHub list

/// `NormalizedRelease`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub canonical_version: String,
    pub channel: ReleaseChannel,
    pub html_url: String,
    pub tag_name: String,
    pub published_at: String,
    pub body: String,
}

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn normalize_github_release(release: &Value) -> Option<Release> {
    let version = parse_release_version(&text_of(release, "tag_name"))?;
    let prerelease = release
        .get("prerelease")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if prerelease != (version.channel == ReleaseChannel::Beta) {
        return None;
    }
    Some(Release {
        canonical_version: version.canonical,
        channel: version.channel,
        html_url: text_of(release, "html_url"),
        tag_name: text_of(release, "tag_name"),
        published_at: text_of(release, "published_at"),
        body: text_of(release, "body"),
    })
}

/// `normalizeReleaseList`: the channel's releases, newest first.
pub fn normalize_release_list(channel: ReleaseChannel, releases: &Value) -> Vec<Release> {
    let items: Vec<&Value> = match releases {
        Value::Array(items) => items.iter().collect(),
        other => vec![other],
    };
    let mut list: Vec<Release> = items
        .into_iter()
        .filter_map(normalize_github_release)
        .filter(|r| r.channel == channel)
        .collect();
    list.sort_by(|l, r| compare_release_versions(&r.canonical_version, &l.canonical_version));
    list
}

/// Whether `fetchChangelogReleases` stops after a page: ten releases are
/// collected or GitHub has no more.
pub fn changelog_fetch_done(collected: usize, has_more: bool) -> bool {
    collected >= CHANGELOG_RELEASE_LIMIT || !has_more
}

/// `fetchChangelogReleases`' channel: the one of the version, else stable.
pub fn changelog_channel(version: &str, current_version: &str) -> ReleaseChannel {
    let looked_up = normalize_release_lookup_version(version);
    let version = if looked_up.is_empty() {
        current_version
    } else {
        looked_up.as_str()
    };
    release_channel_for_version(version).unwrap_or(ReleaseChannel::Stable)
}

// ----------------------------------------------------------------- Markers

fn normalize_release_lookup_version(value: &str) -> String {
    let value = value.trim();
    value
        .strip_prefix('v')
        .or_else(|| value.strip_prefix('V'))
        .unwrap_or(value)
        .to_string()
}

fn skip_whitespace(text: &str, mut at: usize) -> usize {
    while let Some(c) = text[at..].chars().next() {
        if !c.is_whitespace() {
            break;
        }
        at += c.len_utf8();
    }
    at
}

/// The text from `at`, if it starts with `prefix` (ASCII case-insensitive).
fn strip_ci<'a>(text: &'a str, at: usize, prefix: &str) -> Option<&'a str> {
    let rest = text.get(at..)?;
    let head = rest.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &rest[prefix.len()..])
}

/// `MARKDOWN_ANCHOR_PATTERN`: a line holding only `<a name="x"></a>` goes,
/// with the whitespace around it.
fn anchor_end(text: &str, line_start: usize) -> Option<usize> {
    let mut at = skip_whitespace(text, line_start);
    at += text
        .get(at..)?
        .get(..2)
        .filter(|h| h.eq_ignore_ascii_case("<a"))?
        .len();
    let after = skip_whitespace(text, at);
    if after == at {
        return None;
    }
    at = after;
    let rest = text.get(at..)?;
    let attr = if rest.get(..5)?.eq_ignore_ascii_case("name=") {
        5
    } else if rest.get(..3)?.eq_ignore_ascii_case("id=") {
        3
    } else {
        return None;
    };
    at += attr;
    text.get(at..)?
        .chars()
        .next()
        .filter(|c| *c == '"' || *c == '\'')?;
    at += 1;
    let value_len = text[at..].find(['"', '\''])?;
    if value_len == 0 {
        return None;
    }
    at += value_len;
    if !text[at..].starts_with(['"', '\'']) {
        return None;
    }
    at += 1;
    at = skip_whitespace(text, at);
    if !text[at..].starts_with('>') {
        return None;
    }
    at += 1;
    strip_ci(text, at, "</a>")?;
    at += 4;
    Some(skip_whitespace(text, at))
}

/// `sanitizeChangelogMarkdown`.
pub fn sanitize_changelog_markdown(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut at = 0;
    while at <= markdown.len() {
        // `^` of the `m` flag: the start of the text or after a newline.
        let line_start = at == 0 || markdown.as_bytes().get(at - 1) == Some(&b'\n');
        if line_start {
            if let Some(end) = anchor_end(markdown, at) {
                if end > at {
                    at = end;
                    continue;
                }
            }
        }
        let Some(c) = markdown[at..].chars().next() else {
            break;
        };
        out.push(c);
        at += c.len_utf8();
    }
    out.trim().to_string()
}

/// `normalizeChangelogLanguage`: `en`, `zh-CN`.
pub fn normalize_changelog_language(language: &str) -> String {
    let language = language.replace('_', "-");
    let mut parts = language.split('-');
    let base = parts.next().unwrap_or("");
    match parts.next().filter(|r| !r.is_empty()) {
        None => base.to_lowercase(),
        Some(region) => format!("{}-{}", base.to_lowercase(), region.to_uppercase()),
    }
}

/// `LANGUAGE_LABELS`.
fn language_label(lang: &str) -> String {
    match lang {
        "en" => "English",
        "ja" => "\u{65e5}\u{672c}\u{8a9e}",
        "ko" => "\u{d55c}\u{ad6d}\u{c5b4}",
        "zh-CN" => "\u{7b80}\u{4f53}\u{4e2d}\u{6587}",
        "zh-TW" => "\u{7e41}\u{9ad4}\u{4e2d}\u{6587}",
        other => other,
    }
    .to_string()
}

fn is_ascii_letters(text: &str, count: usize) -> bool {
    text.len() == count && text.bytes().all(|b| b.is_ascii_alphabetic())
}

/// `vrcx-0-v<digits>-<ll>[-<rr>]` (any case): the language part.
fn tag_language(tag: &str) -> Option<&str> {
    let rest = strip_ci(tag, 0, "vrcx-0-v")?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let rest = rest[digits..].strip_prefix('-')?;
    let valid = match rest.split_once('-') {
        None => is_ascii_letters(rest, 2),
        Some((l, r)) => is_ascii_letters(l, 2) && is_ascii_letters(r, 2),
    };
    valid.then_some(rest)
}

/// `resolveChangelogLanguageFromTag`.
fn language_from_tag(tag: &str) -> (String, String) {
    let lang = normalize_changelog_language(tag_language(tag).unwrap_or(DEFAULT_CHANGELOG_LANG));
    let label = language_label(&lang);
    (lang, label)
}

/// One comment: its inner text and the offset after `-->`.
fn comment_at(source: &str, at: usize) -> Option<(&str, usize)> {
    let inner_start = at + 4;
    let end = source.get(inner_start..)?.find("-->")? + inner_start;
    Some((&source[inner_start..end], end + 3))
}

/// A `start` marker's tag: `vrcx-0-changelog:start tag = <tag>`.
fn start_marker_tag(inner: &str) -> Option<&str> {
    let inner = inner.trim_start();
    let rest = strip_ci(inner, 0, "vrcx-0-changelog:start")?;
    let rest = rest.strip_prefix(char::is_whitespace)?.trim_start();
    let rest = strip_ci(rest, 0, "tag")?.trim_start();
    let tag = rest.strip_prefix('=')?.trim();
    tag_language(tag).map(|_| tag)
}

fn is_end_marker(inner: &str) -> bool {
    strip_ci(inner.trim_start(), 0, "vrcx-0-changelog:end").is_some_and(|r| r.trim().is_empty())
}

/// The `(tag, body)` of every marker block, in order.
fn marker_blocks(source: &str) -> Vec<(&str, &str)> {
    let mut blocks = Vec::new();
    let mut at = 0;
    while let Some(found) = source[at..].find("<!--") {
        let start = at + found;
        let Some((inner, after)) = comment_at(source, start) else {
            break;
        };
        let Some(tag) = start_marker_tag(inner) else {
            at = start + 4;
            continue;
        };
        // The body runs to the first end marker.
        let mut scan = after;
        let mut closed = None;
        while let Some(found) = source[scan..].find("<!--") {
            let open = scan + found;
            let Some((inner, next)) = comment_at(source, open) else {
                break;
            };
            if is_end_marker(inner) {
                closed = Some((open, next));
                break;
            }
            scan = open + 4;
        }
        match closed {
            Some((body_end, next)) => {
                blocks.push((tag, &source[after..body_end]));
                at = next;
            }
            None => at = start + 4,
        }
    }
    blocks
}

/// The first `vrcx-0-changelog:note` comment's text.
fn note_marker(source: &str) -> String {
    let mut at = 0;
    while let Some(found) = source[at..].find("<!--") {
        let start = at + found;
        let Some((inner, _)) = comment_at(source, start) else {
            break;
        };
        if let Some(rest) = strip_ci(inner.trim_start(), 0, "vrcx-0-changelog:note") {
            return rest.trim_start().to_string();
        }
        at = start + 4;
    }
    String::new()
}

// ------------------------------------------------------------------ Parsing

/// `LocalizedChangelogEntry`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangelogEntry {
    pub lang: String,
    pub label: String,
    pub tag: String,
    pub markdown: String,
}

/// `ParsedLocalizedChangelog`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedChangelog {
    pub note: String,
    pub entries: Vec<ChangelogEntry>,
}

fn english_entry(markdown: String) -> ChangelogEntry {
    ChangelogEntry {
        lang: DEFAULT_CHANGELOG_LANG.into(),
        label: DEFAULT_CHANGELOG_LABEL.into(),
        tag: String::new(),
        markdown,
    }
}

/// `parseChangelog`.
pub fn parse_changelog(body: &str) -> ParsedChangelog {
    let note = sanitize_changelog_markdown(&note_marker(body));
    let mut entries: Vec<ChangelogEntry> = Vec::new();
    for (tag, markdown) in marker_blocks(body) {
        let (lang, label) = language_from_tag(tag);
        let markdown = sanitize_changelog_markdown(markdown);
        if markdown.is_empty() {
            continue;
        }
        match entries.iter_mut().find(|e| e.lang == lang) {
            Some(existing) => existing.markdown = format!("{}\n\n{markdown}", existing.markdown),
            None => entries.push(ChangelogEntry {
                lang,
                label,
                tag: tag.to_string(),
                markdown,
            }),
        }
    }
    if entries.is_empty() {
        entries.push(english_entry(sanitize_changelog_markdown(body)));
    }
    ParsedChangelog { note, entries }
}

/// `parseReleaseChangelog`: a beta release is one English entry.
pub fn parse_release_changelog(release: &Release) -> ParsedChangelog {
    if release.channel != ReleaseChannel::Beta {
        return parse_changelog(&release.body);
    }
    ParsedChangelog {
        note: String::new(),
        entries: vec![english_entry(sanitize_changelog_markdown(&release.body))],
    }
}

/// `ChangelogSection`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangelogSection {
    pub id: String,
    pub release: Release,
    pub note: String,
    pub entries: Vec<ChangelogEntry>,
}

/// `stripLeadingVersionLine`.
fn strip_leading_version_line(markdown: &str, version: &str) -> String {
    let (first, rest) = match markdown.split_once('\n') {
        Some((first, rest)) => (first, Some(rest)),
        None => (markdown, None),
    };
    if normalize_release_lookup_version(first) == version {
        rest.unwrap_or("").trim().to_string()
    } else {
        markdown.to_string()
    }
}

/// `buildChangelogSections`.
pub fn build_changelog_sections(releases: &[Release]) -> Vec<ChangelogSection> {
    releases
        .iter()
        .map(|release| {
            let ParsedChangelog { note, entries } = parse_release_changelog(release);
            ChangelogSection {
                id: release.canonical_version.clone(),
                release: release.clone(),
                note,
                entries: entries
                    .into_iter()
                    .map(|entry| ChangelogEntry {
                        markdown: strip_leading_version_line(
                            &entry.markdown,
                            &release.canonical_version,
                        ),
                        ..entry
                    })
                    .collect(),
            }
        })
        .collect()
}

/// `resolvePreferredChangelogLanguage`: the exact locale, its base language,
/// English, else the first.
pub fn resolve_preferred_changelog_language(langs: &[String], locale: &str) -> String {
    let requested = normalize_changelog_language(locale.trim());
    let base = requested.split('-').next().unwrap_or("").to_string();
    if langs.contains(&requested) {
        return requested;
    }
    if !base.is_empty() && langs.contains(&base) {
        return base;
    }
    if langs.iter().any(|l| l == DEFAULT_CHANGELOG_LANG) {
        return DEFAULT_CHANGELOG_LANG.into();
    }
    langs
        .first()
        .cloned()
        .unwrap_or_else(|| DEFAULT_CHANGELOG_LANG.into())
}

/// `findChangelogRelease`: by version or tag.
pub fn find_changelog_release<'a>(releases: &'a [Release], version: &str) -> Option<&'a Release> {
    let target = normalize_release_lookup_version(version);
    if target.is_empty() {
        return None;
    }
    releases.iter().find(|r| {
        normalize_release_lookup_version(&r.canonical_version) == target
            || normalize_release_lookup_version(&r.tag_name) == target
    })
}

/// The soft line breaks of release markdown are line breaks (`remark-breaks`):
/// two spaces end each text line, except in code fences.
pub fn soft_breaks_to_hard(markdown: &str) -> String {
    let mut fenced = false;
    let lines: Vec<&str> = markdown.split('\n').collect();
    let mut out = Vec::with_capacity(lines.len());
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            out.push((*line).to_string());
            continue;
        }
        let next_has_text = lines.get(index + 1).is_some_and(|l| !l.trim().is_empty());
        if !fenced && !line.trim().is_empty() && next_has_text && !line.ends_with("  ") {
            out.push(format!("{line}  "));
        } else {
            out.push((*line).to_string());
        }
    }
    out.join("\n")
}

// ------------------------------------------------------ Post-update toast

/// `resolvePostUpdateChangelogToastState`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PostUpdateState {
    pub current_version: String,
    pub auto_open: bool,
    pub should_show: bool,
    pub should_record_started_version: bool,
}

pub fn resolve_post_update_state(
    current_version: &str,
    last_started_version: &str,
    seen_version: &str,
    auto_open: bool,
) -> PostUpdateState {
    let (current, last, seen) = (
        current_version.trim(),
        last_started_version.trim(),
        seen_version.trim(),
    );
    let version_changed = !last.is_empty() && last != current;
    PostUpdateState {
        current_version: current.to_string(),
        auto_open,
        should_show: !current.is_empty() && version_changed && seen != current,
        should_record_started_version: !current.is_empty() && last != current,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn stable(version: &str, body: &str) -> Release {
        Release {
            canonical_version: version.into(),
            channel: ReleaseChannel::Stable,
            html_url: format!("https://example.test/v{version}"),
            tag_name: format!("v{version}"),
            published_at: "2026-10-26T00:00:00Z".into(),
            body: body.into(),
        }
    }

    #[test]
    fn fetching_stops_at_ten_releases_or_the_last_page() {
        assert!(!changelog_fetch_done(6, true));
        assert!(changelog_fetch_done(10, true));
        assert!(changelog_fetch_done(0, false));
        assert_eq!(CHANGELOG_MAX_PAGES, 3);
    }

    #[test]
    fn the_channel_follows_the_version_asked_for() {
        assert_eq!(changelog_channel("2.40.0", "9.9.9"), ReleaseChannel::Stable);
        assert_eq!(
            changelog_channel("v2.34.0-beta.3", "9.9.9"),
            ReleaseChannel::Beta
        );
        assert_eq!(changelog_channel("", "2.34.0-beta.3"), ReleaseChannel::Beta);
        assert_eq!(changelog_channel("", "junk"), ReleaseChannel::Stable);
    }

    #[test]
    fn finds_the_target_release_by_version_or_tag() {
        let releases = [stable("2.33.0", ""), stable("2.32.0", "")];
        assert_eq!(
            find_changelog_release(&releases, "v2.32.0"),
            Some(&releases[1])
        );
        assert_eq!(find_changelog_release(&releases, "2.31.0"), None);
        assert_eq!(find_changelog_release(&releases, ""), None);
    }

    #[test]
    fn drops_the_leading_version_line_that_repeats_the_section_heading() {
        let body = "<!-- vrcx-0-changelog:start tag=vrcx-0-v2320-en -->\nv2.32.0\n**What's New:**\n<!-- vrcx-0-changelog:end -->";
        let sections = build_changelog_sections(&[stable("2.32.0", body)]);
        assert_eq!(sections[0].id, "2.32.0");
        assert_eq!(sections[0].entries[0].markdown, "**What's New:**");
    }

    #[test]
    fn parses_localized_marker_blocks_and_the_global_note() {
        let body = "\n<!-- vrcx-0-changelog:note\nThis release focuses on the changelog page.\n-->\n\n<!-- vrcx-0-changelog:start tag=vrcx-0-v240-en -->\n### English\n- Added the changelog dialog.\n<!-- vrcx-0-changelog:end -->\n\n<!-- vrcx-0-changelog:start tag=vrcx-0-v240-zh-CN -->\n### \u{7b80}\u{4f53}\u{4e2d}\u{6587}\n- \u{65b0}\u{589e}\u{3002}\n<!-- vrcx-0-changelog:end -->\n";
        let parsed = parse_changelog(body);
        assert_eq!(parsed.note, "This release focuses on the changelog page.");
        assert_eq!(
            parsed.entries,
            vec![
                ChangelogEntry {
                    lang: "en".into(),
                    label: "English".into(),
                    tag: "vrcx-0-v240-en".into(),
                    markdown: "### English\n- Added the changelog dialog.".into(),
                },
                ChangelogEntry {
                    lang: "zh-CN".into(),
                    label: "\u{7b80}\u{4f53}\u{4e2d}\u{6587}".into(),
                    tag: "vrcx-0-v240-zh-CN".into(),
                    markdown: "### \u{7b80}\u{4f53}\u{4e2d}\u{6587}\n- \u{65b0}\u{589e}\u{3002}"
                        .into(),
                },
            ]
        );
    }

    #[test]
    fn falls_back_to_the_full_body_when_marker_blocks_are_absent() {
        let body = "### Changes\n\n- Fixed updater flow.";
        assert_eq!(
            parse_changelog(body).entries,
            vec![ChangelogEntry {
                lang: "en".into(),
                label: "English".into(),
                tag: String::new(),
                markdown: body.into(),
            }]
        );
    }

    #[test]
    fn a_beta_release_is_one_english_changelog() {
        let body =
            "<!-- vrcx-0-changelog:note hidden -->\n### Beta changes\n\n- Fixed the updater.";
        let release = Release {
            canonical_version: "2.8.0-beta.1".into(),
            channel: ReleaseChannel::Beta,
            html_url: String::new(),
            tag_name: "v2.8.0-beta.1".into(),
            published_at: String::new(),
            body: body.into(),
        };
        let parsed = parse_release_changelog(&release);
        assert_eq!(parsed.note, "");
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].markdown, body);
    }

    #[test]
    fn merges_duplicate_language_blocks_into_one_entry() {
        let body = "\n<!-- vrcx-0-changelog:start tag=vrcx-0-v240-en -->\nFirst English section.\n<!-- vrcx-0-changelog:end -->\n<!-- vrcx-0-changelog:start tag=vrcx-0-v241-EN -->\nSecond English section.\n<!-- vrcx-0-changelog:end -->\n";
        let entries = parse_changelog(body).entries;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].tag, "vrcx-0-v240-en");
        assert_eq!(
            entries[0].markdown,
            "First English section.\n\nSecond English section."
        );
    }

    #[test]
    fn prefers_the_exact_locale_then_the_base_language_then_english() {
        let langs = vec!["en".to_string(), "zh-CN".to_string()];
        for locale in ["zh-CN", "zh-cn", "zh_CN"] {
            assert_eq!(
                resolve_preferred_changelog_language(&langs, locale),
                "zh-CN"
            );
        }
        assert_eq!(resolve_preferred_changelog_language(&langs, "en-US"), "en");
        assert_eq!(resolve_preferred_changelog_language(&langs, "ja"), "en");
        assert_eq!(
            resolve_preferred_changelog_language(&["ja".to_string()], "fr"),
            "ja"
        );
    }

    #[test]
    fn anchors_are_dropped_from_the_markdown() {
        assert_eq!(
            sanitize_changelog_markdown("<a name=\"x\"></a>\n# Title\n<A ID='y'></A>\ntext"),
            "# Title\ntext"
        );
        assert_eq!(
            sanitize_changelog_markdown("  keep <a name=\"x\"></a>"),
            "keep <a name=\"x\"></a>"
        );
    }

    #[test]
    fn the_post_update_changelog_shows_once_for_an_upgraded_version() {
        assert_eq!(
            resolve_post_update_state("2026.06.02", "2026.05.30", "", true),
            PostUpdateState {
                current_version: "2026.06.02".into(),
                auto_open: true,
                should_show: true,
                should_record_started_version: true,
            }
        );
        assert!(
            !resolve_post_update_state("2026.06.02", "2026.05.30", "2026.06.02", true).should_show
        );
        let manual = resolve_post_update_state("2026.06.02", "2026.05.30", "", false);
        assert!(!manual.auto_open && manual.should_show);
        assert!(!resolve_post_update_state("2026.06.02", "", "", true).should_show);
    }

    #[test]
    fn release_versions_parse_and_order() {
        let v = parse_release_version("v2.8.0-beta.1").unwrap();
        assert_eq!((v.major, v.minor, v.patch, v.beta), (2, 8, 0, Some(1)));
        assert_eq!(v.channel, ReleaseChannel::Beta);
        assert_eq!(v.canonical, "2.8.0-beta.1");
        assert!(parse_release_version("0.1.0").is_none());
        assert!(parse_release_version("2.08.0").is_none());
        assert!(parse_release_version("2.1").is_none());
        assert!(parse_release_version("2.1.0-beta.0").is_none());
        assert_eq!(format_release_display_version(" v2.1.0 "), "2.1.0");
        assert_eq!(format_release_display_version(" junk "), "junk");
        assert_eq!(
            compare_release_versions("2.1.0", "2.1.0-beta.4"),
            Ordering::Greater
        );
        assert_eq!(
            compare_release_versions("2.1.0-beta.2", "2.1.0-beta.4"),
            Ordering::Less
        );
        assert_eq!(compare_release_versions("junk", "2.1.0"), Ordering::Less);
        assert_eq!(compare_release_versions("junk", "other"), Ordering::Equal);
        assert_eq!(
            release_channel_for_version("2.1.0"),
            Some(ReleaseChannel::Stable)
        );
        let syn = parse_release_version("v2.36.0-syn.3").unwrap();
        assert_eq!((syn.beta, syn.syn), (None, Some(3)));
        assert_eq!(syn.channel, ReleaseChannel::Stable);
        assert_eq!(syn.canonical, "2.36.0-syn.3");
        assert!(parse_release_version("2.36.0-syn.0").is_none());
        for (left, right) in [
            ("2.36.0-syn.2", "2.36.0-syn.1"),
            ("2.36.0-syn.1", "2.36.0-beta.9"),
            ("2.36.0", "2.36.0-syn.9"),
            ("2.37.0-syn.1", "2.36.0-syn.9"),
        ] {
            assert_eq!(compare_release_versions(left, right), Ordering::Greater);
        }
    }

    #[test]
    fn the_release_list_keeps_the_channel_and_sorts_newest_first() {
        let raw = json!([
            {"tag_name": "v2.1.0", "prerelease": false, "body": "a"},
            {"tag_name": "v2.3.0", "prerelease": false, "body": "b"},
            {"tag_name": "v2.4.0-beta.1", "prerelease": true},
            {"tag_name": "v2.2.0", "prerelease": true},
            {"tag_name": "nightly", "prerelease": false}
        ]);
        let stable_list = normalize_release_list(ReleaseChannel::Stable, &raw);
        let versions: Vec<_> = stable_list
            .iter()
            .map(|r| r.canonical_version.as_str())
            .collect();
        assert_eq!(versions, ["2.3.0", "2.1.0"]);
        let beta = normalize_release_list(ReleaseChannel::Beta, &raw);
        assert_eq!(beta.len(), 1);
        assert_eq!(beta[0].tag_name, "v2.4.0-beta.1");
        assert!(
            normalize_release_list(ReleaseChannel::Stable, &json!({"message": "x"})).is_empty()
        );
    }

    #[test]
    fn soft_line_breaks_become_line_breaks_outside_code() {
        assert_eq!(
            soft_breaks_to_hard("v2.24.3\n**new**"),
            "v2.24.3  \n**new**"
        );
        assert_eq!(soft_breaks_to_hard("a\n\nb"), "a\n\nb");
        assert_eq!(soft_breaks_to_hard("```\nx\ny\n```"), "```\nx\ny\n```");
    }
}
