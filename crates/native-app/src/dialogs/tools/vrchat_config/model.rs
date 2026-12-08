//! `vrchatConfigModel.ts`: the VRChat `config.json` as an open JSON object,
//! the form's field reads, the resolution keys and the save normalisation;
//! plus `VRChatScreenshotResolutions` / `VRChatCameraResolutions`.

use serde_json::{Map, Number, Value};

/// `VrchatConfig`: every key VRChat knows (or will), kept as it was read.
pub type VrchatConfig = Map<String, Value>;

/// `VRCHAT_MIN_CACHE_SIZE_GB`.
pub const MIN_CACHE_SIZE_GB: i64 = 30;

/// `VRChatResolution`: a name and the size (0 for the default, `''`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolution {
    pub name: &'static str,
    pub width: u32,
    pub height: u32,
}

/// `VRChatScreenshotResolutions`.
pub const SCREENSHOT_RESOLUTIONS: &[Resolution] = &[
    Resolution {
        name: "1280x720 (720p)",
        width: 1280,
        height: 720,
    },
    Resolution {
        name: "1920x1080 (1080p Default)",
        width: 0,
        height: 0,
    },
    Resolution {
        name: "2560x1440 (1440p)",
        width: 2560,
        height: 1440,
    },
    Resolution {
        name: "3840x2160 (4K)",
        width: 3840,
        height: 2160,
    },
];

/// `VRChatCameraResolutions`.
pub const CAMERA_RESOLUTIONS: &[Resolution] = &[
    Resolution {
        name: "1280x720 (720p)",
        width: 1280,
        height: 720,
    },
    Resolution {
        name: "1920x1080 (1080p Default)",
        width: 0,
        height: 0,
    },
    Resolution {
        name: "2560x1440 (1440p)",
        width: 2560,
        height: 1440,
    },
    Resolution {
        name: "3840x2160 (4K)",
        width: 3840,
        height: 2160,
    },
    Resolution {
        name: "7680x4320 (8K)",
        width: 7680,
        height: 4320,
    },
];

/// `parseVrchatConfig`: `{}` for empty text; an error unless the JSON is an
/// object.
pub fn parse_vrchat_config(json: &str) -> Result<VrchatConfig, String> {
    if json.is_empty() {
        return Ok(VrchatConfig::new());
    }
    match serde_json::from_str::<Value>(json) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err("VRChat configuration must be a JSON object.".into()),
        Err(error) => Err(error.to_string()),
    }
}

/// JavaScript's `Number(text)` for the text a field can hold.
fn js_number(text: &str) -> f64 {
    let text = text.trim();
    if text.is_empty() {
        return 0.;
    }
    text.parse::<f64>().unwrap_or(f64::NAN)
}

/// `String(number)` for the integers and decimals a config holds.
pub fn format_number(value: f64) -> String {
    if value.fract() == 0. && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        value.to_string()
    }
}

/// `getConfigFieldValue` as the text an input shows: a string as it is, a
/// number as `Number(value)` prints, anything else empty.
pub fn config_field_text(config: &VrchatConfig, key: &str) -> String {
    match config.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.as_f64().map(format_number).unwrap_or_default(),
        _ => String::new(),
    }
}

/// `getResolutionKey`: `WxH` for a positive size, else `__default__`.
pub fn resolution_key(width: &str, height: &str) -> String {
    let (width, height) = (js_number(width), js_number(height));
    if width > 0. && height > 0. {
        format!("{}x{}", format_number(width), format_number(height))
    } else {
        "__default__".into()
    }
}

/// `getResolutionKey(row)` for a listed row.
pub fn row_key(row: &Resolution) -> String {
    resolution_key(&row.width.to_string(), &row.height.to_string())
}

/// `applyResolution`: sets `<prefix>_width` / `<prefix>_height` from a key
/// (`''` for the default).
pub fn apply_resolution(config: &mut VrchatConfig, key_prefix: &str, value: Option<&str>) {
    let (width_key, height_key) = (
        format!("{key_prefix}_width"),
        format!("{key_prefix}_height"),
    );
    let value = value.filter(|v| !v.is_empty() && *v != "__default__");
    let Some(value) = value else {
        config.insert(width_key, Value::String(String::new()));
        config.insert(height_key, Value::String(String::new()));
        return;
    };
    let mut parts = value.split('x');
    let size = |part: Option<&str>| {
        let number = part.map(js_number).unwrap_or(f64::NAN);
        if number.is_nan() || number == 0. {
            Value::String(String::new())
        } else {
            Number::from_f64(number)
                .map(|n| {
                    if number.fract() == 0. {
                        Value::Number(Number::from(number as i64))
                    } else {
                        Value::Number(n)
                    }
                })
                .unwrap_or_else(|| Value::String(String::new()))
        }
    };
    let width = size(parts.next());
    let height = size(parts.next());
    config.insert(width_key, width);
    config.insert(height_key, height);
}

/// JavaScript truthiness of a JSON value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0. && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// `Number.parseInt(text, 10)`: leading whitespace, a sign, then digits.
pub fn js_parse_int(text: &str) -> Option<i64> {
    let text = text.trim_start();
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    let value = digits[..end].parse::<i64>().ok()?;
    Some(if negative { -value } else { value })
}

/// `normalizeVrchatConfigForSave`: drops the date-sorting flag when on and
/// the empty or `false` values, and turns numeric text into numbers.
pub fn normalize_for_save(config: &VrchatConfig) -> VrchatConfig {
    let mut output = config.clone();
    let keys: Vec<String> = output.keys().cloned().collect();
    for key in keys {
        let value = &output[&key];
        if key == "picture_output_split_by_date" {
            if truthy(value) {
                output.remove(&key);
            }
        } else if *value == Value::String(String::new()) || *value == Value::Bool(false) {
            output.remove(&key);
        } else if let Value::String(text) = value {
            if let Some(parsed) = js_parse_int(text) {
                output.insert(key, Value::Number(Number::from(parsed)));
            }
        }
    }
    output
}

/// `JSON.stringify(config, null, '\t')`.
pub fn to_tab_json(config: &VrchatConfig) -> String {
    use serde::Serialize;
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"\t");
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    if config.serialize(&mut serializer).is_err() {
        return "{}".into();
    }
    String::from_utf8(out).unwrap_or_else(|_| "{}".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn object(value: Value) -> VrchatConfig {
        value.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn accepts_open_objects_while_rejecting_other_json_roots() {
        assert_eq!(
            parse_vrchat_config(r#"{"cache_size": 30, "future": {"on": true}}"#),
            Ok(object(json!({"cache_size": 30, "future": {"on": true}})))
        );
        assert_eq!(
            parse_vrchat_config("[]"),
            Err("VRChat configuration must be a JSON object.".to_string())
        );
        assert_eq!(parse_vrchat_config(""), Ok(VrchatConfig::new()));
    }

    #[test]
    fn preserves_unknown_fields_and_normalizes_only_form_values() {
        let config = object(json!({
            "cache_size": "45",
            "cache_directory": "",
            "disableRichPresence": false,
            "picture_output_split_by_date": true,
            "future": {"on": true}
        }));
        assert_eq!(
            normalize_for_save(&config),
            object(json!({"cache_size": 45, "future": {"on": true}}))
        );
        // The flag stays when it is off.
        let off = object(json!({"picture_output_split_by_date": false}));
        assert_eq!(normalize_for_save(&off), off);
    }

    #[test]
    fn maps_configured_and_default_resolutions_without_touching_other_keys() {
        assert_eq!(resolution_key("2560", "1440"), "2560x1440");
        assert_eq!(resolution_key("", ""), "__default__");
        assert_eq!(row_key(&CAMERA_RESOLUTIONS[1]), "__default__");
        assert_eq!(row_key(&CAMERA_RESOLUTIONS[4]), "7680x4320");
        let mut config = object(json!({"future": true}));
        apply_resolution(&mut config, "camera_res", Some("1920x1080"));
        assert_eq!(
            config,
            object(json!({
                "future": true,
                "camera_res_width": 1920,
                "camera_res_height": 1080
            }))
        );
        apply_resolution(&mut config, "camera_res", Some("__default__"));
        assert_eq!(config["camera_res_width"], json!(""));
        assert_eq!(config["camera_res_height"], json!(""));
    }

    #[test]
    fn exposes_only_input_compatible_scalar_field_values() {
        let config = object(json!({"path": "C:\\VRChat", "future": {"on": true}, "n": 30}));
        assert_eq!(config_field_text(&config, "path"), "C:\\VRChat");
        assert_eq!(config_field_text(&config, "future"), "");
        assert_eq!(config_field_text(&config, "n"), "30");
        assert_eq!(config_field_text(&config, "missing"), "");
    }

    #[test]
    fn parses_ints_like_javascript() {
        assert_eq!(js_parse_int("45"), Some(45));
        assert_eq!(js_parse_int(" 12abc"), Some(12));
        assert_eq!(js_parse_int("-5"), Some(-5));
        assert_eq!(js_parse_int("abc"), None);
        assert_eq!(js_parse_int(""), None);
    }

    #[test]
    fn writes_tab_indented_json() {
        let config = object(json!({"cache_size": 45}));
        assert_eq!(to_tab_json(&config), "{\n\t\"cache_size\": 45\n}");
    }
}
