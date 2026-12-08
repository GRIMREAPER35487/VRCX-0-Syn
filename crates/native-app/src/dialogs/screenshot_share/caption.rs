//! `screenshotPrintCaption.ts` (the layout) and
//! `screenshotPrintOptionsStore.ts` (the options): the caption strip of a
//! framed screenshot, as a list of drawing operations that
//! [`super::raster`] paints.

use chrono::{Datelike, Local, TimeZone, Timelike};
use serde::Serialize;
use serde_json::Value;
use vrcx_0_core::screenshots::ScreenshotShareFacts;

/// `PRINT_CAPTION`.
pub const WIDTH: f64 = 2048.;
pub const HEIGHT: u32 = 291;
pub const LEFT: f64 = 64.;
pub const RIGHT: f64 = 1984.;
pub const MIN_GAP: f64 = 64.;
pub const ICON_HEIGHT: f64 = 30.;

const ELLIPSIS: &str = "\u{2026}";
const MIN_TRUNCATED_WIDTH: f64 = 120.;
const MAX_PEOPLE_NAMES: usize = 3;

// ------------------------------------------------------------- Options

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PrintStyle {
    Modern,
    Classic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PrintPeople {
    Off,
    Count,
    Names,
}

/// `ScreenshotPrintOptions`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintOptions {
    pub style: PrintStyle,
    pub people: PrintPeople,
    pub player_count: bool,
    pub stay: bool,
}

/// `DEFAULT_SCREENSHOT_PRINT_OPTIONS`.
pub const DEFAULT_OPTIONS: PrintOptions = PrintOptions {
    style: PrintStyle::Modern,
    people: PrintPeople::Count,
    player_count: true,
    stay: true,
};

impl Default for PrintOptions {
    fn default() -> Self {
        DEFAULT_OPTIONS
    }
}

/// `parseScreenshotPrintOptions`: what is not valid falls back to the
/// default.
pub fn parse_options(raw: &str) -> PrintOptions {
    let Ok(Value::Object(value)) = serde_json::from_str::<Value>(raw) else {
        return DEFAULT_OPTIONS;
    };
    let defaults = DEFAULT_OPTIONS;
    PrintOptions {
        style: match value.get("style").and_then(Value::as_str) {
            Some("classic") => PrintStyle::Classic,
            Some("modern") => PrintStyle::Modern,
            _ => defaults.style,
        },
        people: match value.get("people").and_then(Value::as_str) {
            Some("off") => PrintPeople::Off,
            Some("count") => PrintPeople::Count,
            Some("names") => PrintPeople::Names,
            _ => defaults.people,
        },
        player_count: value
            .get("playerCount")
            .and_then(Value::as_bool)
            .unwrap_or(defaults.player_count),
        stay: value
            .get("stay")
            .and_then(Value::as_bool)
            .unwrap_or(defaults.stay),
    }
}

/// `JSON.stringify(options)`.
pub fn options_json(options: &PrintOptions) -> String {
    serde_json::to_string(options).unwrap_or_default()
}

// -------------------------------------------------------------- Layout

/// `PRINT_FONTS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintFont {
    Caption,
    Extra,
    ClassicNote,
    ModernNote,
    Title,
    Name,
    Meta,
}

impl PrintFont {
    #[allow(dead_code)]
    pub const ALL: [PrintFont; 7] = [
        Self::Caption,
        Self::Extra,
        Self::ClassicNote,
        Self::ModernNote,
        Self::Title,
        Self::Name,
        Self::Meta,
    ];

    /// The canvas font: size in px, weight 500 and italic.
    pub fn spec(self) -> (f32, bool, bool) {
        match self {
            Self::Caption => (35., false, false),
            Self::Extra => (30., false, false),
            Self::ClassicNote => (72., false, true),
            Self::ModernNote => (56., false, true),
            Self::Title => (44., true, false),
            Self::Name => (34., true, false),
            Self::Meta => (28., false, false),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintIcon {
    User,
    Calendar,
    Pin,
}

impl PrintIcon {
    fn width(self) -> f64 {
        match self {
            Self::User => 17.,
            Self::Calendar => 30.,
            Self::Pin => 18.,
        }
    }
}

/// `PRINT_CAPTION` colours.
pub const TEXT_COLOR: [u8; 3] = [0x00, 0x00, 0x00];
pub const MUTED_COLOR: [u8; 3] = [0x76, 0x76, 0x76];

/// `PrintOp`.
#[derive(Clone, Debug, PartialEq)]
pub enum PrintOp {
    Text {
        text: String,
        x: f64,
        y: f64,
        font: PrintFont,
        color: [u8; 3],
        center: bool,
    },
    Icon {
        icon: PrintIcon,
        x: f64,
        y: f64,
        width: f64,
    },
    Line {
        x: f64,
        y0: f64,
        y1: f64,
    },
}

/// `PrintText`: the frame's wording.
#[allow(clippy::type_complexity)]
pub struct PrintText {
    pub captured_by: String,
    pub by_author: Box<dyn Fn(&str) -> String + Send>,
    pub with_names: Box<dyn Fn(&[String], usize) -> String + Send>,
    pub with_count: Box<dyn Fn(usize) -> String + Send>,
    pub in_room: Box<dyn Fn(i64) -> String + Send>,
    pub stayed: Box<dyn Fn(i64) -> String + Send>,
}

/// `PrintContent`: the note and the chosen people (`None`: everyone).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrintContent {
    pub note: String,
    pub people: Option<Vec<String>>,
}

enum Piece {
    Text { text: String, truncatable: bool },
    Icon(PrintIcon),
    Gap(f64),
}

fn text_piece(text: impl Into<String>, truncatable: bool) -> Piece {
    Piece::Text {
        text: text.into(),
        truncatable,
    }
}

type Measure<'a> = &'a dyn Fn(&str, PrintFont) -> f64;

fn local(ms: i64) -> chrono::DateTime<Local> {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .unwrap_or_else(|| Local.timestamp_millis_opt(0).unwrap())
}

/// `officialDate`: `MM/DD/YYYY`.
fn official_date(ms: i64) -> String {
    let d = local(ms);
    format!("{:02}/{:02}/{}", d.month(), d.day(), d.year())
}

/// `watermarkDate`: `YYYY.MM.DD HH:mm`.
fn watermark_date(ms: i64) -> String {
    let d = local(ms);
    format!(
        "{}.{:02}.{:02} {:02}:{:02}",
        d.year(),
        d.month(),
        d.day(),
        d.hour(),
        d.minute()
    )
}

/// `peopleText`.
fn people_text(
    fact: &ScreenshotShareFacts,
    options: &PrintOptions,
    content: &PrintContent,
    text: &PrintText,
) -> String {
    if options.people == PrintPeople::Off || fact.people.is_empty() {
        return String::new();
    }
    if options.people == PrintPeople::Count {
        return (text.with_count)(fact.people.len());
    }
    let names: Vec<String> = match &content.people {
        Some(selected) => fact
            .people
            .iter()
            .filter(|name| selected.contains(name))
            .cloned()
            .collect(),
        None => fact.people.clone(),
    };
    if names.is_empty() {
        String::new()
    } else {
        let shown = &names[..names.len().min(MAX_PEOPLE_NAMES)];
        (text.with_names)(shown, names.len())
    }
}

struct Extras {
    people: String,
    room: String,
    stay: String,
}

fn extras(
    fact: &ScreenshotShareFacts,
    options: &PrintOptions,
    content: &PrintContent,
    text: &PrintText,
) -> Extras {
    Extras {
        people: people_text(fact, options, content, text),
        room: match fact.player_count {
            Some(count) if options.player_count && count != 0 => (text.in_room)(count),
            _ => String::new(),
        },
        stay: match fact.stay {
            Some(stay) if options.stay => (text.stayed)(stay.ms),
            _ => String::new(),
        },
    }
}

fn join_dot(parts: &[&str]) -> String {
    parts
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

/// `Intl.Segmenter` graphemes, approximated: a base character with its
/// combining marks, joiners, variation selectors, skin tones and flag pairs.
fn graphemes(text: &str) -> Vec<String> {
    fn extends(c: char) -> bool {
        matches!(c as u32,
            0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F | 0x200C | 0x3099 | 0x309A
            | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F | 0xE0100..=0xE01EF)
    }
    fn regional(c: char) -> bool {
        matches!(c as u32, 0x1F1E6..=0x1F1FF)
    }
    let mut out: Vec<String> = Vec::new();
    let mut join_next = false;
    let mut flag_open = false;
    for c in text.chars() {
        let attach = join_next || extends(c) || c == '\u{200D}' || (flag_open && regional(c));
        if attach && !out.is_empty() {
            out.last_mut().unwrap().push(c);
            flag_open = false;
        } else {
            out.push(c.to_string());
            flag_open = regional(c);
        }
        join_next = c == '\u{200D}';
    }
    out
}

/// `truncateToWidth`: the longest prefix that fits with an ellipsis.
fn truncate_to_width(text: &str, max_width: f64, width: &dyn Fn(&str) -> f64) -> String {
    if width(text) <= max_width {
        return text.to_string();
    }
    let parts = graphemes(text);
    let (mut low, mut high) = (0usize, parts.len());
    while low < high {
        let mid = (low + high).div_ceil(2);
        let candidate = format!("{}{ELLIPSIS}", parts[..mid].concat());
        if width(&candidate) <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    format!("{}{ELLIPSIS}", parts[..low].concat())
}

fn piece_width(piece: &Piece, measure: Measure, font: PrintFont) -> f64 {
    match piece {
        Piece::Text { text, .. } => measure(text, font),
        Piece::Icon(icon) => icon.width(),
        Piece::Gap(width) => *width,
    }
}

fn row_width(pieces: &[Piece], measure: Measure, font: PrintFont) -> f64 {
    pieces
        .iter()
        .map(|piece| piece_width(piece, measure, font))
        .sum()
}

/// `shrinkRows`: truncates the truncatable texts, last row and piece first,
/// until the rows fit `budget`.
fn shrink_rows(rows: &mut [Vec<Piece>], budget: f64, measure: Measure, font: PrintFont) {
    for row_index in (0..rows.len()).rev() {
        for index in (0..rows[row_index].len()).rev() {
            let total: f64 = rows.iter().map(|r| row_width(r, measure, font)).sum();
            let overflow = total - budget;
            if overflow <= 0. {
                return;
            }
            let Piece::Text {
                text,
                truncatable: true,
            } = &rows[row_index][index]
            else {
                continue;
            };
            let target = (measure(text, font) - overflow).max(MIN_TRUNCATED_WIDTH);
            let shortened = truncate_to_width(text, target, &|value| measure(value, font));
            rows[row_index][index] = Piece::Text {
                text: shortened,
                truncatable: true,
            };
        }
    }
}

fn place_row(
    pieces: &[Piece],
    start_x: f64,
    y: f64,
    font: PrintFont,
    measure: Measure,
) -> Vec<PrintOp> {
    let mut ops = Vec::new();
    let mut x = start_x;
    for piece in pieces {
        let width = piece_width(piece, measure, font);
        match piece {
            Piece::Text { text, .. } => ops.push(PrintOp::Text {
                text: text.clone(),
                x,
                y,
                font,
                color: TEXT_COLOR,
                center: false,
            }),
            Piece::Icon(icon) => ops.push(PrintOp::Icon {
                icon: *icon,
                x,
                y,
                width,
            }),
            Piece::Gap(_) => {}
        }
        x += width;
    }
    ops
}

fn note_ops(note: &str, y: f64, font: PrintFont, measure: Measure) -> Vec<PrintOp> {
    let text = truncate_to_width(note.trim(), RIGHT - LEFT, &|value| measure(value, font));
    if text.is_empty() {
        return Vec::new();
    }
    vec![PrintOp::Text {
        text,
        x: WIDTH / 2.,
        y,
        font,
        color: TEXT_COLOR,
        center: true,
    }]
}

fn layout_classic(
    fact: &ScreenshotShareFacts,
    options: &PrintOptions,
    content: &PrintContent,
    text: &PrintText,
    measure: Measure,
) -> Vec<PrintOp> {
    let baseline = 270.;
    let author = fact.author_name.as_deref().filter(|name| !name.is_empty());
    let left: Vec<Piece> = match author {
        Some(author) => vec![
            text_piece(text.captured_by.clone(), false),
            Piece::Gap(20.),
            Piece::Icon(PrintIcon::User),
            Piece::Gap(13.),
            text_piece(author, true),
        ],
        None => Vec::new(),
    };
    let mut right: Vec<Piece> = Vec::new();
    if fact.captured_at_ms > 0 {
        right.push(Piece::Icon(PrintIcon::Calendar));
        right.push(Piece::Gap(6.));
        right.push(text_piece(official_date(fact.captured_at_ms), false));
    }
    if let Some(world) = fact.world_name.as_deref().filter(|name| !name.is_empty()) {
        if !right.is_empty() {
            right.push(Piece::Gap(11.));
        }
        right.push(Piece::Icon(PrintIcon::Pin));
        right.push(Piece::Gap(11.));
        right.push(text_piece(world, true));
        if let Some(maker) = fact
            .world_author_name
            .as_deref()
            .filter(|name| !name.is_empty())
        {
            right.push(text_piece(" ", false));
            right.push(text_piece((text.by_author)(maker), true));
        }
    }
    let budget = RIGHT - LEFT - MIN_GAP;
    let mut rows = [left, right];
    shrink_rows(&mut rows, budget, measure, PrintFont::Caption);
    let [left, right] = rows;

    let info = extras(fact, options, content, text);
    let extra_right = join_dot(&[&info.room, &info.stay]);
    let extra_y = 214.;
    let mut ops = note_ops(&content.note, 138., PrintFont::ClassicNote, measure);
    ops.extend(place_row(
        &left,
        LEFT,
        baseline,
        PrintFont::Caption,
        measure,
    ));
    ops.extend(place_row(
        &right,
        RIGHT - row_width(&right, measure, PrintFont::Caption),
        baseline,
        PrintFont::Caption,
        measure,
    ));
    let right_width = if extra_right.is_empty() {
        0.
    } else {
        measure(&extra_right, PrintFont::Extra)
    };
    if !info.people.is_empty() {
        ops.push(PrintOp::Text {
            text: truncate_to_width(&info.people, budget - right_width, &|value| {
                measure(value, PrintFont::Extra)
            }),
            x: LEFT,
            y: extra_y,
            font: PrintFont::Extra,
            color: MUTED_COLOR,
            center: false,
        });
    }
    if !extra_right.is_empty() {
        ops.push(PrintOp::Text {
            text: extra_right,
            x: RIGHT - right_width,
            y: extra_y,
            font: PrintFont::Extra,
            color: MUTED_COLOR,
            center: false,
        });
    }
    ops
}

fn layout_watermark(
    fact: &ScreenshotShareFacts,
    options: &PrintOptions,
    content: &PrintContent,
    text: &PrintText,
    measure: Measure,
) -> Vec<PrintOp> {
    let info = extras(fact, options, content, text);
    let date = if fact.captured_at_ms > 0 {
        watermark_date(fact.captured_at_ms)
    } else {
        String::new()
    };
    let world = fact.world_name.as_deref().filter(|name| !name.is_empty());
    let title = world.map(str::to_string).unwrap_or_else(|| date.clone());
    let maker = match (world, fact.world_author_name.as_deref()) {
        (Some(_), Some(maker)) if !maker.is_empty() => (text.by_author)(maker),
        _ => String::new(),
    };
    let meta = join_dot(&[&maker, if world.is_some() { &date } else { "" }, &info.stay]);
    let name = fact.author_name.clone().unwrap_or_default();
    let company = join_dot(&[&info.people, &info.room]);
    let has_note = !content.note.trim().is_empty();
    let title_y = if has_note { 196. } else { 150. };
    let meta_y = title_y + 50.;
    let mut ops = if has_note {
        note_ops(&content.note, 84., PrintFont::ModernNote, measure)
    } else {
        Vec::new()
    };

    let right_width = f64::max(
        if name.is_empty() {
            0.
        } else {
            measure(&name, PrintFont::Name)
        },
        if company.is_empty() {
            0.
        } else {
            measure(&company, PrintFont::Meta)
        },
    );
    let divider_gap = if right_width > 0. { 40. } else { 0. };
    let left_budget = RIGHT - LEFT - right_width - divider_gap * 2.;
    if !title.is_empty() {
        ops.push(PrintOp::Text {
            text: truncate_to_width(&title, left_budget, &|v| measure(v, PrintFont::Title)),
            x: LEFT,
            y: title_y,
            font: PrintFont::Title,
            color: TEXT_COLOR,
            center: false,
        });
    }
    if !meta.is_empty() {
        ops.push(PrintOp::Text {
            text: truncate_to_width(&meta, left_budget, &|v| measure(v, PrintFont::Meta)),
            x: LEFT,
            y: meta_y,
            font: PrintFont::Meta,
            color: MUTED_COLOR,
            center: false,
        });
    }
    if right_width > 0. {
        ops.push(PrintOp::Line {
            x: RIGHT - right_width - divider_gap,
            y0: title_y - 38.,
            y1: meta_y + 10.,
        });
        if !name.is_empty() {
            ops.push(PrintOp::Text {
                x: RIGHT - measure(&name, PrintFont::Name),
                text: name,
                y: title_y,
                font: PrintFont::Name,
                color: TEXT_COLOR,
                center: false,
            });
        }
        if !company.is_empty() {
            ops.push(PrintOp::Text {
                x: RIGHT - measure(&company, PrintFont::Meta),
                text: company,
                y: meta_y,
                font: PrintFont::Meta,
                color: MUTED_COLOR,
                center: false,
            });
        }
    }
    ops
}

/// `layoutPrintCaption`.
pub fn layout(
    fact: &ScreenshotShareFacts,
    options: &PrintOptions,
    content: &PrintContent,
    text: &PrintText,
    measure: Measure,
) -> Vec<PrintOp> {
    match options.style {
        PrintStyle::Classic => layout_classic(fact, options, content, text, measure),
        PrintStyle::Modern => layout_watermark(fact, options, content, text, measure),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrcx_0_core::screenshots::ScreenshotStay;

    fn measure(value: &str, _: PrintFont) -> f64 {
        value.chars().count() as f64 * 10.
    }

    fn text() -> PrintText {
        PrintText {
            captured_by: "Captured by".into(),
            by_author: Box::new(|author| format!("by {author}")),
            with_names: Box::new(|names, total| {
                if total > names.len() {
                    format!("with {} +{}", names.join(", "), total - names.len())
                } else {
                    format!("with {}", names.join(", "))
                }
            }),
            with_count: Box::new(|count| format!("with {count} others")),
            in_room: Box::new(|count| format!("{count} in room")),
            stayed: Box::new(|_| "stayed long".into()),
        }
    }

    fn classic() -> PrintOptions {
        PrintOptions {
            style: PrintStyle::Classic,
            ..DEFAULT_OPTIONS
        }
    }

    fn fact() -> ScreenshotShareFacts {
        ScreenshotShareFacts {
            path: "a.png".into(),
            world_id: Some("wrld_a".into()),
            world_name: Some("World".into()),
            world_author_name: Some("Maker".into()),
            author_name: Some("Me".into()),
            captured_at_ms: Local
                .with_ymd_and_hms(2024, 12, 7, 21, 5, 0)
                .unwrap()
                .timestamp_millis(),
            people: ["Akari", "Momo", "Ren", "Sora"].map(String::from).to_vec(),
            player_count: Some(12),
            stay: None,
        }
    }

    fn run(
        f: &ScreenshotShareFacts,
        options: &PrintOptions,
        content: &PrintContent,
    ) -> Vec<PrintOp> {
        layout(f, options, content, &text(), &measure)
    }

    fn texts(ops: &[PrintOp]) -> Vec<String> {
        ops.iter()
            .map(|op| match op {
                PrintOp::Text { text, .. } => text.clone(),
                PrintOp::Icon { icon, .. } => format!(
                    "[{}]",
                    match icon {
                        PrintIcon::User => "user",
                        PrintIcon::Calendar => "calendar",
                        PrintIcon::Pin => "pin",
                    }
                ),
                PrintOp::Line { .. } => "|".into(),
            })
            .collect()
    }

    fn strs(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    #[test]
    fn classic_keeps_the_official_caption_layout_and_adds_extras_above_it() {
        let ops = run(&fact(), &classic(), &PrintContent::default());
        assert_eq!(
            texts(&ops),
            strs(&[
                "Captured by",
                "[user]",
                "Me",
                "[calendar]",
                "12/07/2024",
                "[pin]",
                "World",
                " ",
                "by Maker",
                "with 4 others",
                "12 in room",
            ])
        );
        assert!(matches!(&ops[0], PrintOp::Text { x, .. } if *x == LEFT));
        let maker = ops
            .iter()
            .find_map(|op| match op {
                PrintOp::Text { text, x, .. } if text == "by Maker" => {
                    Some(x + measure(text, PrintFont::Caption))
                }
                _ => None,
            })
            .unwrap();
        assert_eq!(maker, RIGHT);
    }

    #[test]
    fn classic_centers_the_note() {
        let content = PrintContent {
            note: "Good night".into(),
            people: None,
        };
        let ops = run(&fact(), &classic(), &content);
        assert!(
            matches!(&ops[0], PrintOp::Text { text, x, center: true, .. }
            if text == "Good night" && *x == WIDTH / 2.)
        );
    }

    #[test]
    fn classic_truncates_the_world_name_first_when_the_two_sides_would_collide() {
        let mut f = fact();
        f.world_name = Some("W".repeat(400));
        let ops = run(&f, &classic(), &PrintContent::default());
        let world = ops
            .iter()
            .find_map(|op| match op {
                PrintOp::Text { text, .. } if text.starts_with('W') => Some(text.clone()),
                _ => None,
            })
            .unwrap();
        assert!(world.ends_with('\u{2026}'));
    }

    #[test]
    fn modern_puts_the_world_left_and_the_people_right_of_a_divider() {
        let mut f = fact();
        f.stay = Some(ScreenshotStay {
            ms: 7_800_000,
            ongoing: false,
        });
        let ops = run(&f, &DEFAULT_OPTIONS, &PrintContent::default());
        assert_eq!(
            texts(&ops),
            strs(&[
                "World",
                "by Maker \u{b7} 2024.12.07 21:05 \u{b7} stayed long",
                "|",
                "Me",
                "with 4 others \u{b7} 12 in room",
            ])
        );
        let name = ops
            .iter()
            .find_map(|op| match op {
                PrintOp::Text { text, x, .. } if text == "Me" => {
                    Some(x + measure("Me", PrintFont::Name))
                }
                _ => None,
            })
            .unwrap();
        assert_eq!(name, RIGHT);
    }

    #[test]
    fn modern_falls_back_to_the_date_as_the_title_and_drops_what_is_unknown() {
        let mut f = fact();
        f.world_name = None;
        f.world_author_name = None;
        f.author_name = None;
        f.people = Vec::new();
        f.player_count = None;
        let ops = run(&f, &DEFAULT_OPTIONS, &PrintContent::default());
        assert_eq!(texts(&ops), strs(&["2024.12.07 21:05"]));
    }

    #[test]
    fn modern_names_only_the_chosen_people_and_shows_the_rest_as_a_count() {
        let names = PrintOptions {
            people: PrintPeople::Names,
            ..DEFAULT_OPTIONS
        };
        let chosen = PrintContent {
            note: String::new(),
            people: Some(strs(&["Momo", "Sora"])),
        };
        assert!(texts(&run(&fact(), &names, &chosen))
            .contains(&"with Momo, Sora \u{b7} 12 in room".to_string()));
        assert!(texts(&run(&fact(), &names, &PrintContent::default()))
            .contains(&"with Akari, Momo, Ren +1 \u{b7} 12 in room".to_string()));
        let none = PrintContent {
            note: String::new(),
            people: Some(Vec::new()),
        };
        assert!(texts(&run(&fact(), &names, &none)).contains(&"12 in room".to_string()));
    }

    #[test]
    fn options_parse_like_the_store() {
        let classic_names =
            r#"{"style":"classic","people":"names","playerCount":false,"stay":false}"#;
        assert_eq!(
            parse_options(classic_names),
            PrintOptions {
                style: PrintStyle::Classic,
                people: PrintPeople::Names,
                player_count: false,
                stay: false,
            }
        );
        assert_eq!(parse_options("not json"), DEFAULT_OPTIONS);
        assert_eq!(parse_options("[1]"), DEFAULT_OPTIONS);
        assert_eq!(
            parse_options(r#"{"style":"x","stay":false}"#),
            PrintOptions {
                stay: false,
                ..DEFAULT_OPTIONS
            }
        );
    }

    #[test]
    fn options_save_as_the_store_json() {
        assert_eq!(
            options_json(&classic()),
            r#"{"style":"classic","people":"count","playerCount":true,"stay":true}"#
        );
    }

    #[test]
    fn graphemes_keep_marks_and_joined_emoji_together() {
        assert_eq!(graphemes("e\u{301}a").len(), 2);
        assert_eq!(graphemes("\u{1F468}\u{200D}\u{1F469}x").len(), 2);
        assert_eq!(graphemes("\u{1F1EF}\u{1F1F5}\u{1F1FA}\u{1F1F8}").len(), 2);
    }
}
