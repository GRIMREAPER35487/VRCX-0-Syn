//! Dates, times and numbers formatted the way the web app formats them
//! (`shared/utils/dateTime.ts`, `dateTimeFormatters.ts`, `lib/dateTime.ts`,
//! the status-bar clocks and date-fns in the group calendar):
//!
//! - `Intl.DateTimeFormat` for every option set the app uses, in the app's
//!   locales, with `hour12`: [`format_date_time`], [`format_date_filter`]
//!   (`formatDateFilter`'s long / short / time / date / weekdayDate),
//!   [`format_clock`];
//! - the "system locale" calls (`toLocaleTimeString()`, `toLocaleString()`,
//!   `toLocaleTimeString([], {2-digit})`): [`format_system`];
//! - `Intl.RelativeTimeFormat` ([`format_relative_time`]), durations
//!   ([`time_to_text`], [`format_duration`]);
//! - `Intl.NumberFormat`: plain, compact and GB/MB ([`format_number`]);
//! - date-fns `format` with the calendar's en-US / ja / zh-CN locales
//!   ([`format_pattern`]);
//! - time zones: the system zone, a day in a named zone, the status-bar
//!   clocks' UTC offsets.
//!
//! The patterns and names are data read from V8's Intl and date-fns by
//! `scripts/export-date-formats.mjs` (`data/date-formats.json`); the ignored
//! `matches_intl_reference` test replays its reference cases.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;

use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::Timestamp;
use serde::Deserialize;

use crate::i18n::{normalize_locale, plural_category};

#[derive(Deserialize)]
struct Data {
    intl: HashMap<String, HashMap<String, Pattern>>,
    system: HashMap<String, HashMap<String, Pattern>>,
    relative: HashMap<String, HashMap<String, HashMap<String, Relative>>>,
    numbers: HashMap<String, Numbers>,
    #[serde(rename = "dateFns")]
    date_fns: HashMap<String, FnsNames>,
}

/// One option set in one locale: field tokens and `=literal`s.
#[derive(Deserialize)]
struct Pattern {
    p: Vec<String>,
    hc: Option<String>,
    #[serde(rename = "M")]
    months: Option<Vec<String>>,
    #[serde(rename = "E")]
    weekdays: Option<Vec<String>>,
    /// am / pm, or one name per hour.
    a: Option<Vec<String>>,
    /// The digits 0-9 when not Latin.
    nu: Option<String>,
    /// Added to the year (th: the Buddhist era).
    yo: Option<i32>,
}

#[derive(Deserialize)]
struct Relative {
    special: HashMap<String, String>,
    future: HashMap<String, String>,
    past: HashMap<String, String>,
}

#[derive(Deserialize)]
struct Numbers {
    g: String,
    d: String,
    gs: [usize; 2],
    mg: usize,
    neg: String,
    compact: Option<Vec<Compact>>,
    unit: Option<HashMap<String, String>>,
}

#[derive(Deserialize)]
struct Compact {
    div: usize,
    t: String,
}

#[derive(Deserialize)]
#[allow(non_snake_case)]
struct FnsNames {
    MMM: Vec<String>,
    MMMM: Vec<String>,
    LLLL: Vec<String>,
    EEE: Vec<String>,
    EEEE: Vec<String>,
    cccccc: Vec<String>,
    QQQ: Vec<String>,
    a: Vec<String>,
    #[serde(rename = "do")]
    ordinal: Vec<String>,
    PPPP: String,
}

fn data() -> &'static Data {
    static DATA: OnceLock<Data> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("../data/date-formats.json")).expect("date-formats.json")
    })
}

/// The key of `map` for `locale`: itself (any case), else the app locale it
/// normalizes to.
fn locale_key<'a, V>(map: &'a HashMap<String, V>, locale: &str) -> &'a str {
    let locale = locale.trim().replace('_', "-");
    if let Some((key, _)) = map.iter().find(|(k, _)| k.eq_ignore_ascii_case(&locale)) {
        return key;
    }
    let normalized = normalize_locale(&locale);
    map.get_key_value(normalized)
        .or_else(|| map.get_key_value("en"))
        .map(|(k, _)| k.as_str())
        .expect("en")
}

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

/// What the web's helpers accept: a number of milliseconds, a date string
/// (`new Date(text)`) or an instant. `0`, `NaN` and `""` count as empty, as
/// the helpers' `!value` checks do.
#[derive(Clone, Copy, Debug)]
pub enum DateValue<'a> {
    Millis(f64),
    Text(&'a str),
    Instant(Timestamp),
}

impl From<f64> for DateValue<'_> {
    fn from(ms: f64) -> Self {
        Self::Millis(ms)
    }
}

impl From<i64> for DateValue<'_> {
    fn from(ms: i64) -> Self {
        Self::Millis(ms as f64)
    }
}

impl<'a> From<&'a str> for DateValue<'a> {
    fn from(text: &'a str) -> Self {
        Self::Text(text)
    }
}

impl<'a> From<&'a String> for DateValue<'a> {
    fn from(text: &'a String) -> Self {
        Self::Text(text)
    }
}

impl From<Timestamp> for DateValue<'_> {
    fn from(ts: Timestamp) -> Self {
        Self::Instant(ts)
    }
}

impl DateValue<'_> {
    fn is_empty(&self) -> bool {
        match self {
            Self::Millis(ms) => *ms == 0.0 || ms.is_nan(),
            Self::Text(text) => text.is_empty(),
            Self::Instant(_) => false,
        }
    }

    /// The instant, if valid (`new Date(value)`).
    pub fn timestamp(&self) -> Option<Timestamp> {
        match self {
            Self::Millis(ms) => millis_timestamp(*ms),
            Self::Text(text) => parse_date(text),
            Self::Instant(ts) => Some(*ts),
        }
    }

    /// The instant, unless empty or invalid.
    fn present(&self) -> Option<Timestamp> {
        if self.is_empty() {
            return None;
        }
        self.timestamp()
    }
}

fn millis_timestamp(ms: f64) -> Option<Timestamp> {
    if !ms.is_finite() || ms.abs() > 8.64e15 {
        return None;
    }
    Timestamp::from_millisecond(ms.trunc() as i64).ok()
}

/// `new Date(text)` for the forms the app stores: ISO 8601 (`YYYY`,
/// `YYYY-MM`, `YYYY-MM-DD` are UTC; a time without a zone is local; `Z` or
/// `±HH:MM`), with `T` or a space, and `YYYY/MM/DD[ HH:MM[:SS]]` (local).
pub fn parse_date(text: &str) -> Option<Timestamp> {
    let s = text.trim();
    let b = s.as_bytes();
    let mut i = 0;
    let num = |i: &mut usize, min: usize, max: usize| -> Option<i64> {
        let start = *i;
        while *i < b.len() && b[*i].is_ascii_digit() && *i - start < max {
            *i += 1;
        }
        if *i - start < min {
            return None;
        }
        s[start..*i].parse().ok()
    };
    let sign = match b.first() {
        Some(b'+') => {
            i += 1;
            1
        }
        Some(b'-') => {
            i += 1;
            -1
        }
        _ => 1,
    };
    let year = if sign == 1 && i == 0 {
        num(&mut i, 4, 4)?
    } else {
        sign * num(&mut i, 6, 6)?
    };
    let slash = b.get(i) == Some(&b'/');
    let sep = if slash { b'/' } else { b'-' };
    let (mut month, mut day) = (1, 1);
    let mut date_only_parts = 1;
    if b.get(i) == Some(&sep) {
        i += 1;
        month = num(&mut i, if slash { 1 } else { 2 }, 2)?;
        date_only_parts = 2;
        if b.get(i) == Some(&sep) {
            i += 1;
            day = num(&mut i, if slash { 1 } else { 2 }, 2)?;
            date_only_parts = 3;
        }
    }
    if slash && date_only_parts < 3 {
        return None;
    }
    let (mut hour, mut minute, mut second, mut nanos) = (0, 0, 0, 0i64);
    let mut has_time = false;
    if matches!(b.get(i), Some(b'T') | Some(b't') | Some(b' ')) && i + 1 < b.len() {
        i += 1;
        has_time = true;
        hour = num(&mut i, 2, 2)?;
        if b.get(i) != Some(&b':') {
            return None;
        }
        i += 1;
        minute = num(&mut i, 2, 2)?;
        if b.get(i) == Some(&b':') {
            i += 1;
            second = num(&mut i, 2, 2)?;
            if matches!(b.get(i), Some(b'.') | Some(b',')) {
                i += 1;
                let start = i;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                let frac = &s[start..i];
                if frac.is_empty() {
                    return None;
                }
                let ms: String = frac.chars().chain("000".chars()).take(3).collect();
                nanos = ms.parse::<i64>().ok()? * 1_000_000;
            }
        }
    }
    // A zone: Z or ±HH[:]MM.
    let mut offset: Option<i64> = None;
    match b.get(i) {
        Some(b'Z') | Some(b'z') if !slash => {
            offset = Some(0);
            i += 1;
        }
        Some(&c @ (b'+' | b'-')) if has_time && !slash => {
            i += 1;
            let h = num(&mut i, 2, 2)?;
            if b.get(i) == Some(&b':') {
                i += 1;
            }
            let m = num(&mut i, 2, 2)?;
            let total = h * 3600 + m * 60;
            offset = Some(if c == b'-' { -total } else { total });
        }
        _ => {}
    }
    if i != b.len()
        || !(1..=12).contains(&month)
        || day < 1
        || hour > 24
        || minute > 59
        || second > 59
    {
        return None;
    }
    // 24:00 is the next day's midnight.
    let next_day = hour == 24;
    if next_day && (minute != 0 || second != 0 || nanos != 0) {
        return None;
    }
    let date = Date::new(i16::try_from(year).ok()?, month as i8, day as i8).ok()?;
    let dt = date
        .at(
            if next_day { 0 } else { hour as i8 },
            minute as i8,
            second as i8,
            nanos as i32,
        )
        .checked_add(jiff::Span::new().days(i64::from(next_day)))
        .ok()?;
    let ts = match offset {
        Some(seconds) => TimeZone::fixed(jiff::tz::Offset::from_seconds(seconds as i32).ok()?)
            .to_ambiguous_timestamp(dt)
            .compatible()
            .ok()?,
        // Date-only ISO forms are UTC; the rest are local.
        None if !has_time && !slash => {
            TimeZone::UTC.to_ambiguous_timestamp(dt).compatible().ok()?
        }
        None => TimeZone::system()
            .to_ambiguous_timestamp(dt)
            .compatible()
            .ok()?,
    };
    Some(ts)
}

/// The wall time of an instant in the system time zone.
pub fn local(ts: Timestamp) -> DateTime {
    TimeZone::system().to_datetime(ts)
}

// ---------------------------------------------------------------------------
// Intl.DateTimeFormat
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Numeric {
    Numeric,
    TwoDigit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonthStyle {
    Numeric,
    TwoDigit,
    Short,
    Long,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextStyle {
    Short,
    Long,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatStyle {
    Short,
    Medium,
    Long,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HourCycle {
    H12,
    H23,
}

/// `Intl.DateTimeFormatOptions`, as far as the app uses them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DateOptions {
    pub weekday: Option<TextStyle>,
    pub year: Option<Numeric>,
    pub month: Option<MonthStyle>,
    pub day: Option<Numeric>,
    pub hour: Option<Numeric>,
    pub minute: Option<Numeric>,
    pub second: Option<Numeric>,
    pub date_style: Option<FormatStyle>,
    pub time_style: Option<FormatStyle>,
    pub hour_cycle: Option<HourCycle>,
    pub hour12: Option<bool>,
}

impl DateOptions {
    pub const fn new() -> Self {
        Self {
            weekday: None,
            year: None,
            month: None,
            day: None,
            hour: None,
            minute: None,
            second: None,
            date_style: None,
            time_style: None,
            hour_cycle: None,
            hour12: None,
        }
    }
    pub const fn weekday(mut self, v: TextStyle) -> Self {
        self.weekday = Some(v);
        self
    }
    pub const fn year(mut self, v: Numeric) -> Self {
        self.year = Some(v);
        self
    }
    pub const fn month(mut self, v: MonthStyle) -> Self {
        self.month = Some(v);
        self
    }
    pub const fn day(mut self, v: Numeric) -> Self {
        self.day = Some(v);
        self
    }
    pub const fn hour(mut self, v: Numeric) -> Self {
        self.hour = Some(v);
        self
    }
    pub const fn minute(mut self, v: Numeric) -> Self {
        self.minute = Some(v);
        self
    }
    pub const fn second(mut self, v: Numeric) -> Self {
        self.second = Some(v);
        self
    }
    pub const fn date_style(mut self, v: FormatStyle) -> Self {
        self.date_style = Some(v);
        self
    }
    pub const fn time_style(mut self, v: FormatStyle) -> Self {
        self.time_style = Some(v);
        self
    }
    pub const fn hour_cycle(mut self, v: HourCycle) -> Self {
        self.hour_cycle = Some(v);
        self
    }
    pub const fn hour12(mut self, v: bool) -> Self {
        self.hour12 = Some(v);
        self
    }

    /// Whether a time field is set (`formatDateTime` then adds `hour12`).
    pub fn has_time(&self) -> bool {
        self.hour.is_some()
            || self.minute.is_some()
            || self.second.is_some()
            || self.time_style.is_some()
    }

    /// The data key: `name=value` in a fixed order (see the export script).
    pub fn key(&self) -> String {
        fn num(v: Numeric) -> &'static str {
            match v {
                Numeric::Numeric => "numeric",
                Numeric::TwoDigit => "2-digit",
            }
        }
        fn style(v: FormatStyle) -> &'static str {
            match v {
                FormatStyle::Short => "short",
                FormatStyle::Medium => "medium",
                FormatStyle::Long => "long",
                FormatStyle::Full => "full",
            }
        }
        let mut parts: Vec<String> = Vec::new();
        let mut push = |name: &str, value: Option<&str>| {
            if let Some(value) = value {
                parts.push(format!("{name}={value}"));
            }
        };
        push(
            "weekday",
            self.weekday.map(|v| match v {
                TextStyle::Short => "short",
                TextStyle::Long => "long",
            }),
        );
        push("year", self.year.map(num));
        push(
            "month",
            self.month.map(|v| match v {
                MonthStyle::Numeric => "numeric",
                MonthStyle::TwoDigit => "2-digit",
                MonthStyle::Short => "short",
                MonthStyle::Long => "long",
            }),
        );
        push("day", self.day.map(num));
        push("hour", self.hour.map(num));
        push("minute", self.minute.map(num));
        push("second", self.second.map(num));
        push("dateStyle", self.date_style.map(style));
        push("timeStyle", self.time_style.map(style));
        push(
            "hourCycle",
            self.hour_cycle.map(|v| match v {
                HourCycle::H12 => "h12",
                HourCycle::H23 => "h23",
            }),
        );
        push(
            "hour12",
            self.hour12.map(|v| if v { "true" } else { "false" }),
        );
        parts.join(",")
    }

    /// The options a [`key`](Self::key) names.
    pub fn from_key(key: &str) -> Option<Self> {
        let mut o = Self::new();
        for part in key.split(',').filter(|p| !p.is_empty()) {
            let (name, value) = part.split_once('=')?;
            let num = || match value {
                "numeric" => Some(Numeric::Numeric),
                "2-digit" => Some(Numeric::TwoDigit),
                _ => None,
            };
            let style = || match value {
                "short" => Some(FormatStyle::Short),
                "medium" => Some(FormatStyle::Medium),
                "long" => Some(FormatStyle::Long),
                "full" => Some(FormatStyle::Full),
                _ => None,
            };
            match name {
                "weekday" => {
                    o.weekday = Some(match value {
                        "short" => TextStyle::Short,
                        "long" => TextStyle::Long,
                        _ => return None,
                    })
                }
                "year" => o.year = Some(num()?),
                "month" => {
                    o.month = Some(match value {
                        "numeric" => MonthStyle::Numeric,
                        "2-digit" => MonthStyle::TwoDigit,
                        "short" => MonthStyle::Short,
                        "long" => MonthStyle::Long,
                        _ => return None,
                    })
                }
                "day" => o.day = Some(num()?),
                "hour" => o.hour = Some(num()?),
                "minute" => o.minute = Some(num()?),
                "second" => o.second = Some(num()?),
                "dateStyle" => o.date_style = Some(style()?),
                "timeStyle" => o.time_style = Some(style()?),
                "hourCycle" => {
                    o.hour_cycle = Some(match value {
                        "h12" => HourCycle::H12,
                        "h23" => HourCycle::H23,
                        _ => return None,
                    })
                }
                "hour12" => o.hour12 = Some(value == "true"),
                _ => return None,
            }
        }
        Some(o)
    }
}

fn fill(p: &Pattern, dt: DateTime) -> String {
    let digits: Option<Vec<char>> = p.nu.as_ref().map(|nu| nu.chars().collect());
    let nu = |text: String| match &digits {
        Some(d) => text
            .chars()
            .map(|c| c.to_digit(10).map_or(c, |n| d[n as usize]))
            .collect(),
        None => text,
    };
    let pad = |n: i32, w: &str| {
        nu(if w == "2" {
            format!("{n:02}")
        } else {
            n.to_string()
        })
    };
    let h24 = i32::from(dt.hour());
    let hour = match p.hc.as_deref() {
        Some("h12") => (h24 + 11) % 12 + 1,
        Some("h11") => h24 % 12,
        Some("h24") if h24 == 0 => 24,
        _ => h24,
    };
    let mut out = String::new();
    for t in &p.p {
        if let Some(literal) = t.strip_prefix('=') {
            out.push_str(literal);
            continue;
        }
        let (field, width) = t.split_at(1);
        match field {
            "y" => out.push_str(&nu((i32::from(dt.year()) + p.yo.unwrap_or(0)).to_string())),
            "M" if width == "n" => {
                out.push_str(&p.months.as_ref().expect("months")[dt.month() as usize - 1])
            }
            "M" => out.push_str(&pad(dt.month().into(), width)),
            "d" => out.push_str(&pad(dt.day().into(), width)),
            "E" => out.push_str(
                &p.weekdays.as_ref().expect("weekdays")
                    [dt.weekday().to_sunday_zero_offset() as usize],
            ),
            "h" => out.push_str(&pad(hour, width)),
            "m" => out.push_str(&pad(dt.minute().into(), width)),
            "s" => out.push_str(&pad(dt.second().into(), width)),
            "a" => {
                let names = p.a.as_ref().expect("day periods");
                let i = if names.len() == 24 {
                    h24 as usize
                } else {
                    usize::from(h24 >= 12)
                };
                out.push_str(&names[i]);
            }
            _ => {}
        }
    }
    out
}

/// `new Intl.DateTimeFormat(locale, options).format(date)` for a wall time
/// (the zone already applied). `None` for an option set the app never uses
/// (not in the data).
pub fn format_wall_time(dt: DateTime, options: &DateOptions, locale: &str) -> Option<String> {
    pattern(options, locale).map(|p| fill(p, dt))
}

/// The most option sets [`pattern`] remembers.
const PATTERNS_KEPT: usize = 32;

/// The pattern of an option set in a locale. The data never changes, so the
/// ones in use are remembered: every row of a log looks the same few up on
/// each frame, and the keys are built from strings.
fn pattern(options: &DateOptions, locale: &str) -> Option<&'static Pattern> {
    type Found = (DateOptions, String, Option<&'static Pattern>);
    thread_local! {
        static FOUND: RefCell<Vec<Found>> = const { RefCell::new(Vec::new()) };
    }
    FOUND.with_borrow_mut(|found| {
        if let Some((_, _, p)) = found.iter().find(|(o, l, _)| o == options && l == locale) {
            return *p;
        }
        let intl = &data().intl;
        let p = intl[locale_key(intl, locale)].get(&options.key());
        if found.len() == PATTERNS_KEPT {
            found.clear();
        }
        found.push((*options, locale.to_string(), p));
        p
    })
}

/// `formatDateTimeValue(value, options, { locale, fallback })` in the
/// system time zone.
pub fn format_date_time_value<'v>(
    value: impl Into<DateValue<'v>>,
    options: &DateOptions,
    locale: &str,
    fallback: &str,
) -> String {
    let value: DateValue = value.into();
    value
        .timestamp()
        .and_then(|ts| format_wall_time(local(ts), options, &normalize_date_locale(locale)))
        .unwrap_or_else(|| fallback.to_string())
}

/// `normalizeDateLocale`: `_` to `-`, `en-gb` when empty.
pub fn normalize_date_locale(locale: &str) -> String {
    let locale = locale.replace('_', "-").trim().to_string();
    if locale.is_empty() {
        "en-gb".into()
    } else {
        locale
    }
}

/// The shell store's date preferences.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DatePrefs {
    pub app_locale: String,
    pub date_culture: String,
    /// `dateIsoFormat`: `long` as `YYYY-MM-DD HH:mm:ss`.
    pub iso: bool,
    /// `dateHour12`.
    pub hour12: bool,
}

impl DatePrefs {
    pub fn new(app_locale: impl Into<String>) -> Self {
        Self {
            app_locale: app_locale.into(),
            ..Self::default()
        }
    }

    /// `normalizeDateLocale(appLocale || dateCulture)`.
    pub fn locale(&self) -> String {
        normalize_date_locale(if self.app_locale.is_empty() {
            &self.date_culture
        } else {
            &self.app_locale
        })
    }
}

/// `formatDateFilter`'s formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateFilter {
    Long,
    Short,
    Time,
    Date,
    WeekdayDate,
}

/// `formatDateFilter(value, format)`: `-` when empty or invalid.
pub fn format_date_filter<'v>(
    value: impl Into<DateValue<'v>>,
    format: DateFilter,
    prefs: &DatePrefs,
) -> String {
    let value: DateValue = value.into();
    let Some(ts) = value.present() else {
        return "-".into();
    };
    if prefs.iso && format == DateFilter::Long {
        return format_iso_date_time(ts);
    }
    format_filter_wall_time(local(ts), format, &prefs.locale(), prefs.hour12)
}

/// [`format_date_filter`] for a wall time (not `long` with ISO).
pub fn format_filter_wall_time(
    dt: DateTime,
    format: DateFilter,
    locale: &str,
    hour12: bool,
) -> String {
    let cycle = if hour12 {
        HourCycle::H12
    } else {
        HourCycle::H23
    };
    let o = DateOptions::new();
    let options = match format {
        DateFilter::Long => o
            .month(MonthStyle::Long)
            .day(Numeric::Numeric)
            .year(Numeric::Numeric)
            .hour(Numeric::Numeric)
            .minute(Numeric::TwoDigit)
            .hour_cycle(cycle),
        DateFilter::Short => o
            .month(MonthStyle::Short)
            .day(Numeric::Numeric)
            .hour(Numeric::Numeric)
            .minute(Numeric::TwoDigit)
            .hour_cycle(cycle),
        DateFilter::Time => o
            .hour(Numeric::Numeric)
            .minute(Numeric::TwoDigit)
            .hour_cycle(cycle),
        DateFilter::Date => o
            .month(MonthStyle::Long)
            .day(Numeric::Numeric)
            .year(Numeric::Numeric),
        DateFilter::WeekdayDate => o
            .weekday(TextStyle::Long)
            .month(MonthStyle::Long)
            .day(Numeric::Numeric)
            .year(Numeric::Numeric),
    };
    let text = format_wall_time(dt, &options, locale).unwrap_or_else(|| "-".into());
    if format == DateFilter::Short {
        // `.replace(' AM', 'am').replace(' PM', 'pm').replace(',', '')`
        text.replacen(" AM", "am", 1)
            .replacen(" PM", "pm", 1)
            .replacen(',', "", 1)
    } else {
        text
    }
}

/// `formatDateTime(value, options)` (`formatDateTimeWithPreferences`):
/// `hour12` (the override, else the preference) joins time options.
pub fn format_date_time<'v>(
    value: impl Into<DateValue<'v>>,
    options: &DateOptions,
    prefs: &DatePrefs,
    hour12: Option<bool>,
    fallback: &str,
) -> String {
    let value: DateValue = value.into();
    let Some(ts) = value.present() else {
        return fallback.into();
    };
    let mut options = *options;
    if options.has_time() {
        options.hour12 = Some(hour12.unwrap_or(prefs.hour12));
    }
    format_wall_time(local(ts), &options, &prefs.locale()).unwrap_or_else(|| fallback.into())
}

/// `formatClock(value, { includeSeconds })`: `HH:MM[:SS]`, empty when unset.
pub fn format_clock<'v>(
    value: impl Into<DateValue<'v>>,
    prefs: &DatePrefs,
    include_seconds: bool,
) -> String {
    let mut options = DateOptions::new()
        .hour(Numeric::TwoDigit)
        .minute(Numeric::TwoDigit);
    if include_seconds {
        options = options.second(Numeric::TwoDigit);
    }
    format_date_time(value, &options, prefs, None, "")
}

fn pad2(n: impl Into<i32>) -> String {
    format!("{:02}", n.into())
}

/// `formatIsoDateTime`: `YYYY-MM-DD HH:mm:ss` in the system time zone.
pub fn format_iso_date_time(ts: Timestamp) -> String {
    let dt = local(ts);
    format!(
        "{}-{}-{} {}:{}:{}",
        dt.year(),
        pad2(dt.month()),
        pad2(dt.day()),
        pad2(dt.hour()),
        pad2(dt.minute()),
        pad2(dt.second())
    )
}

/// `formatDateFilterOrFallback`: `empty` when unset, `invalid` when the
/// filter gives `-`.
pub fn format_date_filter_or_fallback<'v>(
    value: impl Into<DateValue<'v>>,
    format: DateFilter,
    prefs: &DatePrefs,
    empty: &str,
    invalid: &str,
) -> String {
    let value: DateValue = value.into();
    if value.is_empty() {
        return empty.into();
    }
    match format_date_filter(value, format, prefs) {
        text if text == "-" => invalid.into(),
        text => text,
    }
}

/// `formatCompactDateTime`: `MM/DD HH:mm` in the locale's order.
pub fn format_compact_date_time<'v>(value: impl Into<DateValue<'v>>, prefs: &DatePrefs) -> String {
    let options = DateOptions::new()
        .month(MonthStyle::TwoDigit)
        .day(Numeric::TwoDigit)
        .hour(Numeric::TwoDigit)
        .minute(Numeric::TwoDigit);
    format_date_time(value, &options, prefs, None, "-")
}

/// The screenshot helpers' locale: `normalizeDateLocale(locale || appLocale,
/// 'en')`.
fn screenshot_locale(locale: Option<&str>, prefs: &DatePrefs) -> String {
    let locale = locale
        .filter(|l| !l.is_empty())
        .unwrap_or(&prefs.app_locale);
    let locale = locale.replace('_', "-").trim().to_string();
    if locale.is_empty() {
        "en".into()
    } else {
        locale
    }
}

/// `formatScreenshotDateTime`: ISO, else medium date and short time; `—`
/// when unset.
pub fn format_screenshot_date_time<'v>(
    value: impl Into<DateValue<'v>>,
    locale: Option<&str>,
    prefs: &DatePrefs,
) -> String {
    let value: DateValue = value.into();
    let Some(ts) = value.present() else {
        return "—".into();
    };
    if prefs.iso {
        return format_iso_date_time(ts);
    }
    let options = DateOptions::new()
        .date_style(FormatStyle::Medium)
        .time_style(FormatStyle::Short)
        .hour12(prefs.hour12);
    format_wall_time(local(ts), &options, &screenshot_locale(locale, prefs))
        .unwrap_or_else(|| "—".into())
}

/// `formatScreenshotDay`: `YYYY-MM-DD` with ISO, else the full date.
pub fn format_screenshot_day(ts: Timestamp, locale: Option<&str>, prefs: &DatePrefs) -> String {
    if prefs.iso {
        return format_iso_date_time(ts)[..10].to_string();
    }
    let options = DateOptions::new().date_style(FormatStyle::Full);
    format_wall_time(local(ts), &options, &screenshot_locale(locale, prefs))
        .unwrap_or_else(|| "—".into())
}

/// `formatScreenshotMonth`: `YYYY-MM` with ISO, else month and year.
pub fn format_screenshot_month(ts: Timestamp, locale: Option<&str>, prefs: &DatePrefs) -> String {
    if prefs.iso {
        return format_iso_date_time(ts)[..7].to_string();
    }
    let options = DateOptions::new()
        .year(Numeric::Numeric)
        .month(MonthStyle::Short);
    format_wall_time(local(ts), &options, &screenshot_locale(locale, prefs))
        .unwrap_or_else(|| "—".into())
}

// ---------------------------------------------------------------------------
// Local days (`dateRange.ts`, `instanceActivityDate.ts`, `useTodayDate`)
// ---------------------------------------------------------------------------

/// Today in the system time zone.
pub fn today() -> Date {
    local(Timestamp::now()).date()
}

/// `useTodayDate`'s timer: how long until just after the next local
/// midnight (at least a second).
pub fn until_next_local_day() -> std::time::Duration {
    let tz = TimeZone::system();
    let now = Timestamp::now();
    let next = local(now).date().tomorrow().ok().and_then(|d| {
        tz.to_ambiguous_timestamp(d.at(0, 0, 1, 0))
            .compatible()
            .ok()
    });
    let ms = next.map_or(1000, |t| {
        (t.as_millisecond() - now.as_millisecond()).max(1000)
    });
    std::time::Duration::from_millis(ms as u64)
}

/// `Date.prototype.toISOString`: `YYYY-MM-DDTHH:mm:ss.sssZ`.
pub fn to_iso_string(ts: Timestamp) -> String {
    let dt = TimeZone::UTC.to_datetime(ts);
    format!(
        "{:04}-{}-{}T{}:{}:{}.{:03}Z",
        dt.year(),
        pad2(dt.month()),
        pad2(dt.day()),
        pad2(dt.hour()),
        pad2(dt.minute()),
        pad2(dt.second()),
        dt.subsec_nanosecond() / 1_000_000
    )
}

/// `toIsoRangeStart`: a `YYYY-MM-DD` day's local midnight as an ISO
/// instant; empty when unset or invalid.
pub fn to_iso_range_start(day: &str) -> String {
    iso_range_bound(day, "00:00:00")
}

/// `toIsoRangeEnd`: the day's last local millisecond as an ISO instant.
pub fn to_iso_range_end(day: &str) -> String {
    iso_range_bound(day, "23:59:59.999")
}

fn iso_range_bound(day: &str, time: &str) -> String {
    if day.is_empty() {
        return String::new();
    }
    parse_date(&format!("{day}T{time}"))
        .map(to_iso_string)
        .unwrap_or_default()
}

/// `parseDateInput`: a `YYYY-MM-DD` day (months and days roll over, as
/// `new Date(y, m - 1, d)` does).
pub fn parse_date_input(value: &str) -> Option<Date> {
    let v = value.trim();
    let b = v.as_bytes();
    let shape = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
    if !shape {
        return None;
    }
    let (y, m, d): (i64, i64, i64) = (
        v[..4].parse().ok()?,
        v[5..7].parse().ok()?,
        v[8..].parse().ok()?,
    );
    Date::new(i16::try_from(y).ok()?, 1, 1)
        .ok()?
        .checked_add(jiff::Span::new().months(m - 1))
        .ok()?
        .checked_add(jiff::Span::new().days(d - 1))
        .ok()
}

/// `toDateInputValue` / `toLocalDayKey` of a day: `YYYY-MM-DD`.
pub fn day_key(date: Date) -> String {
    format!(
        "{:04}-{}-{}",
        date.year(),
        pad2(date.month()),
        pad2(date.day())
    )
}

/// `toLocalDayKey`: the local day of an instant; empty for invalid or
/// non-positive times.
pub fn local_day_key<'v>(value: impl Into<DateValue<'v>>) -> String {
    let value: DateValue = value.into();
    value
        .timestamp()
        .filter(|ts| ts.as_millisecond() > 0)
        .map_or_else(String::new, |ts| day_key(local(ts).date()))
}

/// `parseLocalDayKey`: `YYYY-MM-DD` with missing parts as 0 / 1 (rolling
/// over like `new Date(y, m - 1, d)`).
pub fn parse_local_day_key(key: &str) -> Date {
    let mut parts = key.split('-').map(|p| {
        let digits: String = p
            .trim()
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '-')
            .collect();
        digits.parse::<i64>().unwrap_or(0)
    });
    let (y, m, d) = (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    );
    let d = if d == 0 { 1 } else { d };
    // Two-digit years are 19xx in `new Date(y, …)`.
    let y = if (0..=99).contains(&y) { 1900 + y } else { y };
    Date::new(i16::try_from(y).unwrap_or(1970), 1, 1)
        .ok()
        .and_then(|first| {
            first
                .checked_add(jiff::Span::new().months((m - 1).max(0)))
                .ok()
        })
        .and_then(|month| month.checked_add(jiff::Span::new().days(d - 1)).ok())
        .unwrap_or_default()
}

/// `formatDateLabel`: a day key as `Tue, Mar 5, 2024`; the key itself when
/// it cannot be formatted.
pub fn format_date_label(key: &str, prefs: &DatePrefs) -> String {
    let options = DateOptions::new()
        .year(Numeric::Numeric)
        .month(MonthStyle::Short)
        .day(Numeric::Numeric)
        .weekday(TextStyle::Short);
    let dt = parse_local_day_key(key).at(0, 0, 0, 0);
    format_wall_time(dt, &options, &prefs.locale())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| key.into())
}

// ---------------------------------------------------------------------------
// The system locale
// ---------------------------------------------------------------------------

/// The calls that use the WebView's own language instead of the app's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemFormat {
    /// `toLocaleTimeString()`.
    Time,
    /// `toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })`.
    HourMinute,
    /// `toLocaleString()` of a date.
    DateTime,
}

impl SystemFormat {
    fn key(self) -> &'static str {
        match self {
            Self::Time => "hour=numeric,minute=numeric,second=numeric",
            Self::HourMinute => "hour=2-digit,minute=2-digit",
            Self::DateTime => {
                "year=numeric,month=numeric,day=numeric,hour=numeric,minute=numeric,second=numeric"
            }
        }
    }
}

/// The WebView's language: the OS display language (`navigator.language`).
pub fn system_locale() -> &'static str {
    static LOCALE: OnceLock<String> = OnceLock::new();
    LOCALE.get_or_init(|| sys_locale::get_locale().unwrap_or_else(|| "en-US".into()))
}

/// The data key for a system locale: itself, the Chinese script forms, its
/// language, else en.
fn system_key<'a, V>(map: &'a HashMap<String, V>, locale: &str) -> &'a str {
    let locale = locale.trim().replace('_', "-");
    let find = |tag: &str| {
        map.keys()
            .find(|k| k.eq_ignore_ascii_case(tag))
            .map(String::as_str)
    };
    if let Some(key) = find(&locale) {
        return key;
    }
    let lower = locale.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('-').collect();
    if parts[0] == "zh" {
        let tag = if parts.iter().any(|p| matches!(*p, "hk" | "mo")) {
            "zh-HK"
        } else if parts.iter().any(|p| matches!(*p, "hant" | "tw")) {
            "zh-TW"
        } else {
            "zh-CN"
        };
        if let Some(key) = find(tag) {
            return key;
        }
    }
    if parts.len() > 2 {
        if let Some(key) = find(&format!("{}-{}", parts[0], parts[parts.len() - 1])) {
            return key;
        }
    }
    find(parts[0]).or_else(|| find("en")).expect("en")
}

/// [`SystemFormat`] in the system locale and time zone.
pub fn format_system(ts: Timestamp, format: SystemFormat) -> String {
    format_system_in(local(ts), format, system_locale())
}

/// [`SystemFormat`] for a wall time in `locale`.
pub fn format_system_in(dt: DateTime, format: SystemFormat, locale: &str) -> String {
    let system = &data().system;
    fill(&system[system_key(system, locale)][format.key()], dt)
}

// ---------------------------------------------------------------------------
// Intl.RelativeTimeFormat
// ---------------------------------------------------------------------------

const MINUTE: f64 = 60.0;
const HOUR: f64 = 60.0 * MINUTE;
const DAY: f64 = 24.0 * HOUR;
const WEEK: f64 = 7.0 * DAY;
const MONTH: f64 = 30.0 * DAY;
const YEAR: f64 = 365.0 * DAY;

/// `Math.round`: halves toward +∞.
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RelativeStyle {
    #[default]
    Long,
    Short,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MinUnit {
    #[default]
    Second,
    /// Under a minute reads "now" (`minUnit: 'minute'`).
    Minute,
}

/// `formatRelativeTime(value, { nowMs, style, minUnit })`: the largest unit
/// that fits ("3 hours ago", "yesterday"); empty when unset.
pub fn format_relative_time<'v>(
    value: impl Into<DateValue<'v>>,
    now: Timestamp,
    locale: &str,
    style: RelativeStyle,
    min_unit: MinUnit,
) -> String {
    let value: DateValue = value.into();
    let Some(ts) = value.present() else {
        return String::new();
    };
    let diff = js_round((ts.as_millisecond() - now.as_millisecond()) as f64 / 1000.0);
    let units = [
        ("year", YEAR),
        ("month", MONTH),
        ("week", WEEK),
        ("day", DAY),
        ("hour", HOUR),
        ("minute", MINUTE),
        ("second", 1.0),
    ];
    let (unit, seconds) = units
        .iter()
        .copied()
        .find(|(_, s)| diff.abs() >= *s)
        .unwrap_or(units[6]);
    let amount = if min_unit == MinUnit::Minute && unit == "second" {
        0
    } else {
        js_round(diff / seconds) as i64
    };
    relative_text(&normalize_date_locale(locale), style, unit, amount)
}

/// `new Intl.RelativeTimeFormat(locale, { numeric: 'auto', style })
/// .format(amount, unit)`.
pub fn relative_text(locale: &str, style: RelativeStyle, unit: &str, amount: i64) -> String {
    let relative = &data().relative;
    let key = locale_key(relative, locale);
    let style = match style {
        RelativeStyle::Long => "long",
        RelativeStyle::Short => "short",
    };
    let r = &relative[key][style][unit];
    if let Some(text) = r.special.get(&amount.to_string()) {
        return text.clone();
    }
    let templates = if amount >= 0 { &r.future } else { &r.past };
    let category = plural_category(normalize_locale(key), amount);
    let template = templates
        .get(category)
        .or_else(|| templates.get("other"))
        .expect("other");
    template.replace(
        "{0}",
        &format_number(amount.unsigned_abs() as f64, key, NumberStyle::Default),
    )
}

/// `timeToText(ms, needSeconds)`: `1d 2h 3m`, seconds rounded to 5.
pub fn time_to_text(
    ms: f64,
    need_seconds: bool,
    labels: &TimeUnitLabels,
    separator: &str,
) -> String {
    if !ms.is_finite() {
        return if ms.is_nan() {
            "NaN".into()
        } else if ms > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    let mut n = (ms / 1000.0).floor().abs();
    if need_seconds || n < MINUTE {
        n = ((n + 2.5) / 5.0).floor() * 5.0;
    }
    let mut parts = Vec::new();
    for (size, label) in [
        (YEAR, &labels.y),
        (DAY, &labels.d),
        (HOUR, &labels.h),
        (MINUTE, &labels.m),
    ] {
        if n >= size {
            parts.push(format!("{}{label}", (n / size).floor()));
            n %= size;
        }
    }
    if need_seconds || (parts.is_empty() && n < MINUTE) {
        parts.push(format!("{n}{}", labels.s));
    }
    parts.join(separator)
}

/// `timeToText`'s unit labels (`common.time_units.*`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeUnitLabels {
    pub y: String,
    pub d: String,
    pub h: String,
    pub m: String,
    pub s: String,
}

impl Default for TimeUnitLabels {
    fn default() -> Self {
        Self {
            y: "y".into(),
            d: "d".into(),
            h: "h".into(),
            m: "m".into(),
            s: "s".into(),
        }
    }
}

impl TimeUnitLabels {
    /// The labels from `common.time_units`.
    pub fn from_translations(tr: &crate::i18n::Translations) -> Self {
        let t = |unit: &str| tr.text(&format!("common.time_units.{unit}"), None, &[]);
        Self {
            y: t("y"),
            d: t("d"),
            h: t("h"),
            m: t("m"),
            s: t("s"),
        }
    }
}

fn duration_parts(ms: f64) -> (u64, u64, u64) {
    let seconds = (ms / 1000.0).floor().max(0.0) as u64;
    (seconds / 3600, seconds % 3600 / 60, seconds % 60)
}

/// The status bar's `formatDuration`: `MM:SS`, or `HH:MM:SS` from an hour.
pub fn format_duration(ms: f64) -> String {
    let (h, m, s) = duration_parts(ms);
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// The status bar's `formatAppUptime`: `HH:MM:SS`.
pub fn format_app_uptime(ms: f64) -> String {
    let (h, m, s) = duration_parts(ms);
    format!("{h:02}:{m:02}:{s:02}")
}

// ---------------------------------------------------------------------------
// Intl.NumberFormat
// ---------------------------------------------------------------------------

/// The number formats the app uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberStyle {
    /// `new Intl.NumberFormat(locale)` (up to 3 fraction digits).
    Default,
    /// `{ maximumFractionDigits }`.
    MaxFraction(u8),
    /// `{ notation: 'compact', maximumFractionDigits: 1 }`: 1.2K.
    Compact,
    /// `{ style: 'unit', unit: 'gigabyte', unitDisplay: 'short',
    /// maximumFractionDigits: 1 }`.
    Gigabytes,
    /// The same with `megabyte`.
    Megabytes,
}

/// |v| / 10^shift rounded half away from zero to `max_frac` places:
/// (integer digits, fraction digits without trailing zeros).
fn decimal_parts(v: f64, shift: usize, max_frac: usize) -> (String, String) {
    // Rust prints the shortest round-trip digits, as V8 does.
    let text = format!("{}", v.abs());
    let (ip, fp) = text.split_once('.').unwrap_or((text.as_str(), ""));
    let mut digits: Vec<u8> = ip.bytes().chain(fp.bytes()).map(|b| b - b'0').collect();
    let mut int_len = ip.len() as isize - shift as isize;
    while int_len < 1 {
        digits.insert(0, 0);
        int_len += 1;
    }
    let mut int_len = int_len as usize;
    let keep = int_len + max_frac;
    if digits.len() > keep {
        let up = digits[keep] >= 5;
        digits.truncate(keep);
        if up {
            let mut carried = true;
            for d in digits.iter_mut().rev() {
                if *d == 9 {
                    *d = 0;
                } else {
                    *d += 1;
                    carried = false;
                    break;
                }
            }
            if carried {
                digits.insert(0, 1);
                int_len += 1;
            }
        }
    }
    let to_text = |ds: &[u8]| ds.iter().map(|d| char::from(b'0' + d)).collect::<String>();
    let int = to_text(&digits[..int_len]);
    let int = int.trim_start_matches('0');
    let int = if int.is_empty() {
        "0".to_string()
    } else {
        int.to_string()
    };
    let frac = to_text(&digits[int_len..])
        .trim_end_matches('0')
        .to_string();
    (int, frac)
}

fn group(int: &str, n: &Numbers, min_grouping: usize) -> String {
    let [primary, secondary] = n.gs;
    if n.g.is_empty() || int.len() < primary + min_grouping {
        return int.to_string();
    }
    let (head, tail) = int.split_at(int.len() - primary);
    let mut groups = vec![tail.to_string()];
    let mut rest = head;
    while rest.len() > secondary {
        let (h, t) = rest.split_at(rest.len() - secondary);
        groups.push(t.to_string());
        rest = h;
    }
    groups.push(rest.to_string());
    groups.reverse();
    groups.join(&n.g)
}

fn plain(v: f64, n: &Numbers, shift: usize, max_frac: usize, min_grouping: usize) -> String {
    let (int, frac) = decimal_parts(v, shift, max_frac);
    let mut out = group(&int, n, min_grouping);
    if !frac.is_empty() {
        out.push_str(&n.d);
        out.push_str(&frac);
    }
    out
}

fn signed(v: f64, n: &Numbers, text: String) -> String {
    if v.is_sign_negative() {
        n.neg.replace("{0}", &text)
    } else {
        text
    }
}

/// `new Intl.NumberFormat(locale, …).format(value)` for [`NumberStyle`].
pub fn format_number(value: f64, locale: &str, style: NumberStyle) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    let numbers = &data().numbers;
    let key = system_key(
        numbers,
        if locale.is_empty() {
            system_locale()
        } else {
            locale
        },
    );
    let n = &numbers[key];
    if value.is_infinite() {
        return signed(value, n, "∞".into());
    }
    match style {
        NumberStyle::Default => signed(value, n, plain(value, n, 0, 3, n.mg)),
        NumberStyle::MaxFraction(digits) => {
            signed(value, n, plain(value, n, 0, digits.into(), n.mg))
        }
        NumberStyle::Gigabytes | NumberStyle::Megabytes => {
            let units = n
                .unit
                .as_ref()
                .or_else(|| numbers["en"].unit.as_ref())
                .expect("units");
            let unit = if style == NumberStyle::Gigabytes {
                "gigabyte"
            } else {
                "megabyte"
            };
            signed(
                value,
                n,
                units[unit].replace("{0}", &plain(value, n, 0, 1, n.mg)),
            )
        }
        NumberStyle::Compact => {
            let table = n
                .compact
                .as_ref()
                .or_else(|| numbers["en"].compact.as_ref())
                .expect("compact");
            // The power of ten of the unrounded number picks the pattern…
            let text = format!("{}", value.abs());
            let int_digits = text.split('.').next().unwrap_or("0").len();
            let mut magnitude = (int_digits - 1).min(table.len() - 1);
            let mut div = table[magnitude].div;
            // …unless rounding carried it into the next one (999.95K → 1M).
            let (rounded, _) = decimal_parts(value, div, 1);
            if rounded.len() + div > magnitude + 1 && magnitude + 1 < table.len() {
                magnitude += 1;
                div = table[magnitude].div;
            }
            // Compact numbers group from five digits (`useGrouping: 'min2'`).
            let number = plain(value, n, div, 1, n.mg.max(2));
            signed(value, n, table[magnitude].t.replace("{0}", &number))
        }
    }
}

/// `formatDataDirMigrationBytes`: GB from 1 GiB, else MB.
pub fn format_data_size(bytes: f64, locale: &str) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    if bytes >= GIB {
        format_number(bytes / GIB, locale, NumberStyle::Gigabytes)
    } else {
        format_number(bytes / (1024.0 * 1024.0), locale, NumberStyle::Megabytes)
    }
}

// ---------------------------------------------------------------------------
// date-fns
// ---------------------------------------------------------------------------

/// The date-fns locales the group calendar and gantt use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CalendarLocale {
    #[default]
    EnUs,
    Ja,
    ZhCn,
}

/// `calendarLocaleForLanguage`: zh* → zh-CN, ja* → ja, else en-US.
pub fn calendar_locale_for_language(language: &str) -> CalendarLocale {
    let normalized = language.replacen('_', "-", 1).to_lowercase();
    if normalized.starts_with("zh") {
        CalendarLocale::ZhCn
    } else if normalized.starts_with("ja") {
        CalendarLocale::Ja
    } else {
        CalendarLocale::EnUs
    }
}

/// date-fns `format(date, pattern, { locale })` for the tokens the app
/// uses: y yyyy, M MM MMM MMMM LLLL, d dd do, E EE EEE EEEE, cccccc, QQQ,
/// H HH, h hh, m mm, s ss, a, PPPP and `'quoted'` text.
pub fn format_pattern(dt: DateTime, pattern: &str, locale: CalendarLocale) -> String {
    let names = &data().date_fns[match locale {
        CalendarLocale::EnUs => "en-US",
        CalendarLocale::Ja => "ja",
        CalendarLocale::ZhCn => "zh-CN",
    }];
    let mut out = String::new();
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            // 'text', with '' for a quote.
            i += 1;
            if chars.get(i) == Some(&'\'') {
                out.push('\'');
                i += 1;
                continue;
            }
            while i < chars.len() {
                if chars[i] == '\'' {
                    if chars.get(i + 1) == Some(&'\'') {
                        out.push('\'');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }
        if !c.is_ascii_alphabetic() {
            out.push(c);
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i] == c {
            i += 1;
        }
        let len = i - start;
        // `do`: the ordinal day.
        if c == 'd' && len == 1 && chars.get(i) == Some(&'o') {
            out.push_str(&names.ordinal[dt.day() as usize - 1]);
            i += 1;
            continue;
        }
        let hour12 = (i32::from(dt.hour()) + 11) % 12 + 1;
        let pad = |n: i32, w: usize| format!("{n:0w$}");
        let month = dt.month() as usize - 1;
        let weekday = dt.weekday().to_sunday_zero_offset() as usize;
        match c {
            'y' => out.push_str(&pad(dt.year().into(), len)),
            'M' if len >= 4 => out.push_str(&names.MMMM[month]),
            'M' if len == 3 => out.push_str(&names.MMM[month]),
            'M' => out.push_str(&pad(dt.month().into(), len)),
            'L' if len >= 4 => out.push_str(&names.LLLL[month]),
            'L' => out.push_str(&pad(dt.month().into(), len)),
            'd' => out.push_str(&pad(dt.day().into(), len)),
            'E' if len >= 4 => out.push_str(&names.EEEE[weekday]),
            'E' => out.push_str(&names.EEE[weekday]),
            'c' if len == 6 => out.push_str(&names.cccccc[weekday]),
            'Q' if len == 3 => out.push_str(&names.QQQ[month / 3]),
            'Q' => out.push_str(&pad(month as i32 / 3 + 1, len)),
            'H' => out.push_str(&pad(dt.hour().into(), len)),
            'h' => out.push_str(&pad(hour12, len)),
            'm' => out.push_str(&pad(dt.minute().into(), len)),
            's' => out.push_str(&pad(dt.second().into(), len)),
            'a' => out.push_str(&names.a[usize::from(dt.hour() >= 12)]),
            'P' if len == 4 => out.push_str(&format_pattern(dt, &names.PPPP, locale)),
            _ => {
                debug_assert!(false, "date-fns token {c}{len}");
                out.extend(std::iter::repeat_n(c, len));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Time zones
// ---------------------------------------------------------------------------

/// `Intl.DateTimeFormat().resolvedOptions().timeZone`: the system zone's
/// IANA name.
pub fn system_time_zone() -> String {
    TimeZone::system().iana_name().unwrap_or("UTC").to_string()
}

/// `getTimeZoneDateParts`: the day an instant falls on in a named zone.
pub fn time_zone_date(ts: Timestamp, zone: &str) -> Option<Date> {
    if zone.is_empty() {
        return None;
    }
    TimeZone::get(zone).ok().map(|tz| tz.to_datetime(ts).date())
}

/// `calendarDateKey`: `YYYY-MM-DD` in `zone`, else in the system zone.
pub fn calendar_date_key(ts: Timestamp, zone: &str) -> String {
    let date = time_zone_date(ts, zone).unwrap_or_else(|| local(ts).date());
    format!(
        "{}-{}-{}",
        date.year(),
        pad2(date.month()),
        pad2(date.day())
    )
}

/// The status-bar clocks' `normalizeUtcHour`: rounded, -12…14.
pub fn normalize_utc_hour(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    js_round(value).clamp(-12.0, 14.0) as i32
}

/// `parseClockOffset`: a clock entry (`{ offset }`, `{ timezone }`), an
/// hour, `"+9"`, `"UTC+5:30"` or an IANA zone, as whole UTC hours.
pub fn parse_clock_offset(entry: &serde_json::Value) -> i32 {
    let value = match entry {
        serde_json::Value::Object(map) => {
            if map.contains_key("offset") {
                &map["offset"]
            } else {
                map.get("timezone").unwrap_or(&serde_json::Value::Null)
            }
        }
        other => other,
    };
    match value {
        serde_json::Value::Number(n) => normalize_utc_hour(n.as_f64().unwrap_or(f64::NAN)),
        serde_json::Value::String(s) => parse_clock_offset_text(s),
        _ => 0,
    }
}

fn parse_clock_offset_text(value: &str) -> i32 {
    let trimmed = value.trim();
    let digits = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        return normalize_utc_hour(trimmed.parse::<f64>().unwrap_or(0.0));
    }
    if trimmed.len() > 3 && trimmed[..3].eq_ignore_ascii_case("utc") {
        let rest = &trimmed[3..];
        if let Some(sign) = rest.chars().next().filter(|c| *c == '+' || *c == '-') {
            let body = &rest[1..];
            let (h, m) = body.split_once(':').unwrap_or((body, ""));
            let ok = |s: &str, required: bool| {
                (1..=2).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
                    || (!required && s.is_empty())
            };
            if ok(h, true) && ok(m, false) && (m.is_empty() == !body.contains(':')) {
                let hours: f64 = h.parse().unwrap_or(0.0);
                let minutes: f64 = m.parse().unwrap_or(0.0);
                let sign = if sign == '+' { 1.0 } else { -1.0 };
                return normalize_utc_hour(sign * (hours + minutes / 60.0));
            }
        }
    }
    match TimeZone::get(value) {
        Ok(tz) => {
            let seconds = tz.to_offset(Timestamp::now()).seconds();
            // Intl's longOffset has no seconds: GMT±H[:MM].
            let minutes = seconds / 60;
            normalize_utc_hour(f64::from(minutes / 60) + f64::from(minutes % 60) / 60.0)
        }
        Err(_) => 0,
    }
}

/// `formatUtcHour`: `UTC+9`, `UTC-5`, `UTC+0`.
pub fn format_utc_hour(offset: i32) -> String {
    let n = normalize_utc_hour(offset.into());
    format!("UTC{}{n}", if n >= 0 { "+" } else { "" })
}

/// `TIMEZONE_OPTIONS`: UTC-12 … UTC+14.
pub fn timezone_options() -> Vec<(i32, String)> {
    (-12..=14).map(|n| (n, format_utc_hour(n))).collect()
}

/// The status bar's `formatClock`: `HH:MM UTC+n`.
pub fn format_status_clock(now: Timestamp, offset: i32) -> String {
    let shifted = now.as_millisecond() + i64::from(normalize_utc_hour(offset.into())) * 3_600_000;
    let dt = Timestamp::from_millisecond(shifted)
        .map(|ts| TimeZone::UTC.to_datetime(ts))
        .unwrap_or_default();
    format!(
        "{}:{} {}",
        pad2(dt.hour()),
        pad2(dt.minute()),
        format_utc_hour(offset)
    )
}

/// `createDefaultClocks`: the other side of the world, local, UTC.
pub fn default_clock_offsets() -> [i32; 3] {
    let seconds = TimeZone::system().to_offset(Timestamp::now()).seconds();
    let local = normalize_utc_hour(f64::from(seconds) / 3600.0);
    [if local >= 0 { -5 } else { 9 }, local, 0]
}

/// `Date.now()`: the Unix time in milliseconds.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::datetime;

    fn utc(ms: i64) -> DateTime {
        TimeZone::UTC.to_datetime(Timestamp::from_millisecond(ms).unwrap())
    }

    #[test]
    fn formats_dates_like_intl() {
        let dt = datetime(2024, 3, 5, 15, 7, 9, 0);
        let long = DateFilter::Long;
        assert_eq!(
            format_filter_wall_time(dt, long, "en", false),
            "March 5, 2024 at 15:07"
        );
        assert_eq!(
            format_filter_wall_time(dt, long, "en", true),
            "March 5, 2024 at 3:07 PM"
        );
        assert_eq!(
            format_filter_wall_time(dt, DateFilter::Short, "en", true),
            "Mar 5 3:07pm"
        );
        assert_eq!(
            format_filter_wall_time(dt, DateFilter::Date, "de", false),
            "5. März 2024"
        );
        let o = DateOptions::new()
            .hour(Numeric::TwoDigit)
            .minute(Numeric::TwoDigit)
            .hour12(true);
        assert_eq!(format_wall_time(dt, &o, "ja").unwrap(), "午後03:07");
        // Unknown option sets have no pattern.
        assert!(format_wall_time(dt, &DateOptions::new().second(Numeric::Numeric), "en").is_none());
        // Every key round-trips, and is found again once remembered (more
        // sets than are kept).
        for (locale, patterns) in &data().intl {
            for (key, value) in patterns {
                let options = DateOptions::from_key(key).unwrap();
                assert_eq!(&options.key(), key);
                for _ in 0..2 {
                    let found = pattern(&options, locale).expect("known");
                    assert!(std::ptr::eq(found, value), "{locale} {key}");
                }
            }
        }
    }

    #[test]
    fn parses_date_strings_like_js() {
        let ms = |s: &str| parse_date(s).map(jiff::Timestamp::as_millisecond);
        assert_eq!(ms("2024-01-02T03:04:05.678Z"), Some(1_704_164_645_678));
        assert_eq!(ms("2024-01-02T03:04:05+09:00"), Some(1_704_132_245_000));
        assert_eq!(ms("2024-01-02"), Some(1_704_153_600_000));
        assert_eq!(ms("2024-01"), Some(1_704_067_200_000));
        assert_eq!(ms("2024-01-02T24:00:00Z"), Some(1_704_240_000_000));
        let local = TimeZone::system()
            .to_ambiguous_timestamp(datetime(2024, 1, 2, 3, 4, 0, 0))
            .compatible()
            .unwrap()
            .as_millisecond();
        assert_eq!(ms("2024-01-02T03:04"), Some(local));
        assert_eq!(ms("2024-01-02 03:04"), Some(local));
        for bad in [
            "",
            "abc",
            "2024-13-01",
            "2024-1-2",
            "2024-01-02T3:04",
            "1700000000000",
        ] {
            assert_eq!(ms(bad), None, "{bad}");
        }
        assert_eq!(
            format_date_filter(0i64, DateFilter::Long, &DatePrefs::new("en")),
            "-"
        );
        assert_eq!(
            format_date_filter("nope", DateFilter::Long, &DatePrefs::new("en")),
            "-"
        );
    }

    #[test]
    fn relative_times_and_durations() {
        let now = Timestamp::from_millisecond(1_700_000_000_000).unwrap();
        let at = |s: i64| Timestamp::from_millisecond(1_700_000_000_000 + s * 1000).unwrap();
        let rel = |s, style, min| format_relative_time(at(s), now, "en", style, min);
        assert_eq!(
            rel(-3 * 3600, RelativeStyle::Long, MinUnit::Second),
            "3 hours ago"
        );
        assert_eq!(
            rel(-86_400, RelativeStyle::Long, MinUnit::Second),
            "yesterday"
        );
        assert_eq!(rel(-30, RelativeStyle::Short, MinUnit::Minute), "now");
        assert_eq!(
            rel(-30, RelativeStyle::Long, MinUnit::Second),
            "30 seconds ago"
        );
        assert_eq!(rel(120, RelativeStyle::Short, MinUnit::Second), "in 2 min.");
        let labels = TimeUnitLabels::default();
        assert_eq!(time_to_text(93_784_000.0, false, &labels, " "), "1d 2h 3m");
        assert_eq!(time_to_text(12_000.0, false, &labels, " "), "10s");
        assert_eq!(time_to_text(3_661_000.0, true, &labels, " "), "1h 1m 0s");
        assert_eq!(format_duration(65_000.0), "01:05");
        assert_eq!(format_duration(3_725_000.0), "01:02:05");
        assert_eq!(format_app_uptime(65_000.0), "00:01:05");
    }

    #[test]
    fn numbers_and_clocks() {
        assert_eq!(
            format_number(1234567.891, "en", NumberStyle::Default),
            "1,234,567.891"
        );
        assert_eq!(format_number(1234.5, "es", NumberStyle::Default), "1234,5");
        assert_eq!(format_number(12345.0, "es", NumberStyle::Default), "12.345");
        assert_eq!(
            format_number(1234567.0, "en-IN", NumberStyle::Default),
            "12,34,567"
        );
        assert_eq!(
            format_number(1.005, "en", NumberStyle::MaxFraction(2)),
            "1.01"
        );
        assert_eq!(
            format_number(15_500_000.0, "en", NumberStyle::Compact),
            "15.5M"
        );
        assert_eq!(format_number(999_950.0, "en", NumberStyle::Compact), "1M");
        assert_eq!(
            format_number(1.5, "de", NumberStyle::Gigabytes),
            "1,5\u{a0}GB"
        );
        assert_eq!(format_data_size(512.0 * 1024.0 * 1024.0, "en"), "512 MB");
        let clock = |v: serde_json::Value| parse_clock_offset(&v);
        assert_eq!(clock(serde_json::json!({ "offset": 9 })), 9);
        assert_eq!(clock(serde_json::json!({ "timezone": "UTC+5:30" })), 6);
        assert_eq!(clock(serde_json::json!("-20")), -12);
        assert_eq!(clock(serde_json::json!("Asia/Tokyo")), 9);
        assert_eq!(clock(serde_json::json!("Nowhere/Else")), 0);
        assert_eq!(
            format_status_clock(Timestamp::from_millisecond(0).unwrap(), 9),
            "09:00 UTC+9"
        );
        assert_eq!(format_utc_hour(-5), "UTC-5");
        assert_eq!(timezone_options().len(), 27);
        let at = Timestamp::from_millisecond(1_704_164_645_678).unwrap();
        assert_eq!(calendar_date_key(at, "America/Los_Angeles"), "2024-01-01");
        assert_eq!(calendar_date_key(at, "Asia/Tokyo"), "2024-01-02");
        let dt = datetime(2024, 3, 5, 15, 7, 9, 0);
        assert_eq!(
            format_pattern(dt, "PPPP", CalendarLocale::EnUs),
            "Tuesday, March 5th, 2024"
        );
        assert_eq!(
            format_pattern(dt, "yyyy-MM-dd'T'HH:mm:ss'Z'", CalendarLocale::EnUs),
            "2024-03-05T15:07:09Z"
        );
        assert_eq!(
            format_pattern(dt, "h:mm a", CalendarLocale::Ja),
            "3:07 午後"
        );
        assert_eq!(calendar_locale_for_language("zh_TW"), CalendarLocale::ZhCn);
        assert_eq!(
            format_system_in(dt, SystemFormat::HourMinute, "en-GB"),
            "15:07"
        );
        assert_eq!(
            format_system_in(dt, SystemFormat::HourMinute, "zh-Hant-TW"),
            format_system_in(dt, SystemFormat::HourMinute, "zh-TW")
        );
        let _ = utc(0);
    }

    #[test]
    fn local_days_and_ranges() {
        use jiff::civil::date;
        assert_eq!(parse_date_input(" 2024-03-05 "), Some(date(2024, 3, 5)));
        assert_eq!(parse_date_input("2024-02-30"), Some(date(2024, 3, 1)));
        assert_eq!(parse_date_input("2024-3-5"), None);
        assert_eq!(day_key(date(987, 1, 2)), "0987-01-02");
        assert_eq!(parse_local_day_key("2024-03-05"), date(2024, 3, 5));
        assert_eq!(parse_local_day_key("2024-03"), date(2024, 3, 1));
        assert_eq!(parse_local_day_key("2024-13-01"), date(2025, 1, 1));
        let ts = Timestamp::from_millisecond(1_704_164_645_678).unwrap();
        assert_eq!(to_iso_string(ts), "2024-01-02T03:04:05.678Z");
        assert_eq!(local_day_key(ts), day_key(local(ts).date()));
        assert_eq!(local_day_key(0i64), "");
        let start = parse_date(&to_iso_range_start("2024-03-05")).unwrap();
        assert_eq!(local(start), date(2024, 3, 5).at(0, 0, 0, 0));
        let end = parse_date(&to_iso_range_end("2024-03-05")).unwrap();
        assert_eq!(local(end), date(2024, 3, 5).at(23, 59, 59, 999_000_000));
        assert_eq!(to_iso_range_start(""), "");
        assert_eq!(to_iso_range_start("nope"), "");
        let prefs = DatePrefs::new("en");
        assert_eq!(format_date_label("2024-03-05", &prefs), "Tue, Mar 5, 2024");
        let iso = DatePrefs {
            iso: true,
            ..prefs.clone()
        };
        assert_eq!(
            format_screenshot_day(ts, None, &iso),
            format_iso_date_time(ts)[..10]
        );
        assert_eq!(format_screenshot_date_time(0i64, None, &prefs), "—");
        assert_eq!(
            format_date_filter_or_fallback("", DateFilter::Long, &prefs, "never", "bad"),
            "never"
        );
        assert_eq!(
            format_date_filter_or_fallback("x", DateFilter::Long, &prefs, "never", "bad"),
            "bad"
        );
        let wait = until_next_local_day();
        assert!(wait.as_secs() >= 1 && wait.as_secs() <= 25 * 3600);
    }

    /// Replays the export script's reference cases (`--cases out.json`):
    /// `DATES_REFERENCE=out.json cargo test -p vrcx-0-native-kit -- --ignored`.
    #[test]
    #[ignore]
    fn matches_intl_reference() {
        let path = std::env::var("DATES_REFERENCE").expect("DATES_REFERENCE");
        let cases: Vec<(String, String, String, f64, String)> =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let mut failures = Vec::new();
        for (kind, locale, key, value, expected) in &cases {
            let got = match kind.as_str() {
                "dt" => format_wall_time(
                    utc(*value as i64),
                    &DateOptions::from_key(key).unwrap(),
                    locale,
                )
                .unwrap_or_default(),
                "sys" => {
                    let format = [
                        SystemFormat::Time,
                        SystemFormat::HourMinute,
                        SystemFormat::DateTime,
                    ]
                    .into_iter()
                    .find(|f| f.key() == key)
                    .unwrap();
                    format_system_in(utc(*value as i64), format, locale)
                }
                "rel" => {
                    let (style, unit) = key.split_once(',').unwrap();
                    let style = if style == "long" {
                        RelativeStyle::Long
                    } else {
                        RelativeStyle::Short
                    };
                    relative_text(locale, style, unit, *value as i64)
                }
                "num" => {
                    let style = match key.as_str() {
                        "default" => NumberStyle::Default,
                        "max2" => NumberStyle::MaxFraction(2),
                        "compact" => NumberStyle::Compact,
                        "gigabyte" => NumberStyle::Gigabytes,
                        _ => NumberStyle::Megabytes,
                    };
                    format_number(*value, locale, style)
                }
                "fns" => {
                    let locale = match locale.as_str() {
                        "ja" => CalendarLocale::Ja,
                        "zh-CN" => CalendarLocale::ZhCn,
                        _ => CalendarLocale::EnUs,
                    };
                    format_pattern(utc(*value as i64), key, locale)
                }
                _ => unreachable!(),
            };
            if &got != expected {
                failures.push(format!(
                    "{kind} {locale} {key} {value}: {got:?} != {expected:?}"
                ));
            }
        }
        assert!(
            failures.is_empty(),
            "{} of {}:\n{}",
            failures.len(),
            cases.len(),
            failures[..failures.len().min(30)].join("\n")
        );
    }
}
