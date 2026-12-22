//! Shared number, byte, date and label formatting helpers.

use serde_json::Value;
use vrcx_0_native_kit::dates::parse_date;

/// `String.length`: UTF-16 code units.
pub fn js_length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// `value.slice(0, max)` for a field over its limit, on a character
/// boundary; `None` when it fits (nothing to write back).
pub fn over_limit(text: &str, max: usize) -> Option<String> {
    if js_length(text) <= max {
        return None;
    }
    let mut units = 0;
    Some(
        text.chars()
            .take_while(|c| {
                units += c.len_utf16();
                units <= max
            })
            .collect(),
    )
}

/// `Number.parseInt(text, 10)`: leading whitespace, a sign, then the leading
/// digits; `None` (`NaN`) when there are none.
pub fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    digits[..end].parse::<i64>().ok().map(|n| n * sign)
}

/// JavaScript's `Number(text)` for text: an empty field is 0, text that is
/// not a number `NaN`.
pub fn js_number_text(text: &str) -> f64 {
    let text = text.trim();
    if text.is_empty() {
        return 0.;
    }
    text.parse::<f64>().unwrap_or(f64::NAN)
}

/// `String(number)` for the integers and decimals a config holds: no `.0`.
pub fn format_number(value: f64) -> String {
    if value.fract() == 0. && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        value.to_string()
    }
}

/// `count.toLocaleString()` (en): digits in groups of three.
pub fn group_digits(n: impl Into<i128>) -> String {
    let n: i128 = n.into();
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// `Number(value)` of a JSON value: numbers, numeric strings and booleans;
/// `NaN` as `None`.
pub fn json_number(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) if !s.trim().is_empty() => s.trim().parse().ok(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

/// A finite number from a JSON number or numeric string.
pub fn finite_json_number(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) if !s.trim().is_empty() => s.trim().parse().ok(),
        _ => None,
    }
    .filter(|n| n.is_finite())
}

/// `Number(x) || 0` of a JSON value.
pub fn number_or_zero(value: Option<&Value>) -> f64 {
    let n = match value {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0.),
        _ => 0.,
    };
    if n.is_finite() {
        n
    } else {
        0.
    }
}

/// `parseTimeMs`: a number of ms or a date text; 0 when neither.
pub fn parse_time_ms(text: &str) -> f64 {
    let text = text.trim();
    if text.is_empty() {
        return 0.;
    }
    if let Ok(number) = text.parse::<f64>() {
        if number.is_finite() && number > 0. {
            return number;
        }
    }
    parse_date(text)
        .map(|ts| ts.as_millisecond() as f64)
        .filter(|ms| ms.is_finite())
        .unwrap_or(0.)
}

/// `Date.parse` on an RFC 3339 timestamp, in milliseconds.
pub fn parse_rfc3339_ms(value: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|d| d.timestamp_millis())
}

/// `truncateLabel` / `truncateMutualFriendLabel`: at most `max` characters,
/// the last one an ellipsis when cut.
pub fn truncate_label(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_string();
    }
    let head: String = value.chars().take(max.saturating_sub(1)).collect();
    format!("{head}\u{2026}")
}

/// `infoChartHeight`: `max(220, rows * (barWidth + 10) + 200 + topInset)`.
pub fn info_chart_height(rows: usize, bar_width: f32, top_inset: f32) -> f32 {
    (rows as f32 * (bar_width + 10.) + 200. + top_inset).max(220.)
}

/// ECharts' nice number (`nice(x, round)`).
pub fn nice(x: f64) -> f64 {
    let exponent = x.log10().floor();
    let fraction = x / 10f64.powf(exponent);
    let nice_fraction = if fraction < 1.5 {
        1.
    } else if fraction < 2.5 {
        2.
    } else if fraction < 4. {
        3.
    } else if fraction < 7. {
        5.
    } else {
        10.
    };
    nice_fraction * 10f64.powf(exponent)
}

/// JavaScript's `toFixed`: the nearest value, ties to the larger.
pub fn to_fixed(value: f64, digits: i32) -> String {
    let scale = 10f64.powi(digits);
    let rounded = (value * scale + 0.5).floor() / scale;
    format!("{:.*}", digits as usize, rounded)
}

/// `formatBytes` (shared/utils/formatBytes.ts): B, KB, MB or GB, one
/// decimal under 10 of a unit above bytes.
pub fn format_bytes(value: f64) -> String {
    if !value.is_finite() || value <= 0. {
        return "0 B".to_string();
    }
    let units = ["B", "KB", "MB", "GB"];
    let mut size = value;
    let mut unit = 0;
    while size >= 1024. && unit < units.len() - 1 {
        size /= 1024.;
        unit += 1;
    }
    let digits = if size >= 10. || unit == 0 { 0 } else { 1 };
    format!("{} {}", to_fixed(size, digits), units[unit])
}
