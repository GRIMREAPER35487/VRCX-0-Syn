//! Small JSON helpers shared by the entity dialogs and pages.

use serde_json::Value;
use vrcx_0_contracts::vrchat_api::VrchatResponse;

/// A record's string field, trimmed; empty when missing.
pub fn s<'a>(v: Option<&'a Value>, k: &str) -> &'a str {
    v.and_then(|v| v.get(k))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
}

/// Whether a record's field is the boolean `true` (missing or other: false).
pub fn flag(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool) == Some(true)
}

/// `responseRows(json, key)`: the body itself when it is an array, else its
/// `key` array.
pub fn rows_of(json: &Value, key: &str) -> Vec<Value> {
    json.as_array()
        .or_else(|| json.get(key).and_then(Value::as_array))
        .cloned()
        .unwrap_or_default()
}

/// A record's string array field.
pub fn strings(v: Option<&Value>, k: &str) -> Vec<String> {
    v.and_then(|v| v.get(k))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// A 2xx reply's JSON body (`null` when it isn't JSON) unless the body
/// carries an API `error`; otherwise the error's message, `None` when blank.
pub fn parse_response(status: i32, data: &str) -> Result<Value, Option<String>> {
    let json = serde_json::from_str::<Value>(data).ok();
    let api_error = json
        .as_ref()
        .and_then(|j| j.get("error"))
        .filter(|e| e.is_object() || e.as_str().is_some_and(|s| !s.trim().is_empty()));
    if (200..300).contains(&status) && api_error.is_none() {
        return Ok(json.unwrap_or(Value::Null));
    }
    Err(api_error
        .and_then(|e| {
            e.as_str()
                .map(str::to_string)
                .or_else(|| e.get("message").and_then(Value::as_str).map(str::to_string))
        })
        .filter(|m| !m.trim().is_empty()))
}

/// `unwrapVrchatResponse`: the body of a VRChat response, or the failure it
/// throws (the API's own message when it sent one).
pub fn response_json(response: &VrchatResponse, fallback: &str) -> Result<Value, String> {
    parse_response(response.status, &response.data)
        .map_err(|message| message.unwrap_or_else(|| fallback.to_string()))
}

/// `unwrapVrchatResponse`'s failure: a non-2xx status or an `error` in the
/// body, as its message (`fallback (status)` when the API sent none).
pub fn response_error(status: i32, data: &str, fallback: &str) -> Option<String> {
    parse_response(status, data)
        .err()
        .map(|message| message.unwrap_or_else(|| format!("{fallback} ({status})")))
}

/// `normalizeProfileLanguageRows`: `$languages`, `languages`, then the
/// `language_*` tags, as key and display name.
pub fn language_rows(profile: &Value) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut add = |entry: &Value| {
        let raw = match entry {
            Value::String(text) => text.as_str(),
            Value::Object(_) => ["key", "id", "value", "label", "name"]
                .into_iter()
                .map(|k| s(Some(entry), k))
                .find(|v| !v.is_empty())
                .unwrap_or(""),
            _ => "",
        };
        let key = raw.trim().to_lowercase();
        let key = key.strip_prefix("language_").unwrap_or(&key).to_string();
        if key.is_empty() || rows.iter().any(|(k, _)| *k == key) {
            return;
        }
        let name = if entry.is_object() {
            ["value", "label", "name"]
                .into_iter()
                .map(|k| s(Some(entry), k))
                .find(|v| !v.is_empty())
                .unwrap_or("")
                .to_string()
        } else {
            String::new()
        };
        let name = if name.is_empty() {
            crate::entity::instance::native_language_name(&key)
        } else {
            name
        };
        rows.push((key, name));
    };
    for field in ["$languages", "languages"] {
        if let Some(list) = profile.get(field).and_then(Value::as_array) {
            list.iter().for_each(&mut add);
        }
    }
    if let Some(tags) = profile.get("tags").and_then(Value::as_array) {
        for tag in tags.iter().filter_map(Value::as_str) {
            if tag.trim().to_lowercase().starts_with("language_") {
                add(&Value::String(tag.trim().to_lowercase()));
            }
        }
    }
    rows
}

/// JavaScript's truthiness of a JSON value.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0. && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// The first non-empty text, trimmed (`a || b || c` over strings).
pub fn first_text<'a>(values: impl IntoIterator<Item = &'a str>) -> String {
    values
        .into_iter()
        .map(str::trim)
        .find(|v| !v.is_empty())
        .unwrap_or("")
        .to_string()
}

/// A value as text: a string trimmed, a number as written, anything else
/// (or missing) empty.
pub fn text_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// VRCX `firstText`: the first of `values` with text (see [`text_of`]).
pub fn first_text_of(values: &[Option<&Value>]) -> String {
    values
        .iter()
        .map(|v| text_of(*v))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

/// `isVrcPlusSupporter`:`$isVRCPlus` or the `system_supporter` tag.
pub fn is_vrc_plus(user: &Value) -> bool {
    user.get("$isVRCPlus")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || user
            .get("tags")
            .and_then(Value::as_array)
            .is_some_and(|tags| tags.iter().any(|t| t.as_str() == Some("system_supporter")))
}

// ---------------------------------------------------------------- Raw JSON

/// VRCX `textToHex`: UTF-16 code units in upper-case hex, space-separated.
pub fn text_to_hex(text: &str) -> String {
    text.encode_utf16()
        .map(|unit| format!("{unit:X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// VRCX `formatJsonVars`: the entity's fields without `$` keys, sorted, with
/// `_hexDisplayName` (users, or anything with a `user.displayName`) or
/// `_hexName` (anything else with a `name`) first.
pub fn format_json_vars(value: &Value) -> Vec<(String, Value)> {
    let Some(map) = value.as_object() else {
        return Vec::new();
    };
    let mut fields: Vec<(String, Value)> = map
        .iter()
        .filter(|(key, _)| !key.starts_with('$'))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    fields.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    let display = |v: &Value| match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    let first = if let Some(name) = map
        .get("displayName")
        .filter(|_| fields.iter().any(|(k, _)| k == "displayName"))
    {
        Some(("_hexDisplayName", text_to_hex(&display(name))))
    } else if let Some(name) = map
        .get("user")
        .and_then(|u| u.get("displayName"))
        .filter(|n| truthy(n))
    {
        Some(("_hexDisplayName", text_to_hex(&display(name))))
    } else {
        map.get("name")
            .filter(|_| fields.iter().any(|(k, _)| k == "name"))
            .map(|name| ("_hexName", text_to_hex(&display(name))))
    };
    if let Some((key, hex)) = first {
        // `{ [key]: hex, ...sorted }`: the key comes first, but a field
        // already named so keeps its own value.
        let value = match fields.iter().position(|(k, _)| k == key) {
            Some(i) => fields.remove(i).1,
            None => Value::String(hex),
        };
        fields.insert(0, (key.to_string(), value));
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn errors_use_the_api_message() {
        let ok = VrchatResponse {
            status: 200,
            data: r#"[1]"#.into(),
        };
        assert!(response_json(&ok, "x").is_ok());
        let bad = VrchatResponse {
            status: 403,
            data: r#"{"error":{"message":"Nope"}}"#.into(),
        };
        assert_eq!(response_json(&bad, "x"), Err("Nope".to_string()));
        let plain = VrchatResponse {
            status: 500,
            data: "".into(),
        };
        assert_eq!(
            response_json(&plain, "fallback"),
            Err("fallback".to_string())
        );
    }

    #[test]
    fn json_vars_drop_dollar_keys_sort_and_lead_with_the_hex_name() {
        let user = json!({ "displayName": "Ab", "$online": true, "id": "usr_1", "bio": "" });
        let keys: Vec<String> = format_json_vars(&user)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(keys, ["_hexDisplayName", "bio", "displayName", "id"]);
        assert_eq!(format_json_vars(&user)[0].1, json!("41 62"));

        let world = json!({ "name": "W", "id": "wrld_1" });
        assert_eq!(
            format_json_vars(&world)[0],
            ("_hexName".into(), json!("57"))
        );

        let favorite = json!({ "user": { "displayName": "Z" }, "id": "f" });
        assert_eq!(format_json_vars(&favorite)[0].0, "_hexDisplayName");
    }

    #[test]
    fn language_tags_are_named_in_their_own_words() {
        let rows = language_rows(&json!({ "tags": ["language_eng", "language_jpn"] }));
        assert_eq!(
            rows,
            [
                ("eng".to_string(), "English".to_string()),
                ("jpn".to_string(), "日本語".to_string())
            ]
        );
    }

    #[test]
    fn hex_is_utf16_code_units() {
        assert_eq!(text_to_hex("é😀"), "E9 D83D DE00");
    }
}
