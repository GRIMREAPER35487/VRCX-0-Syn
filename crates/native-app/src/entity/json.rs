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

/// `unwrapVrchatResponse`: the body of a VRChat response, or the failure it
/// throws (the API's own message when it sent one).
pub fn response_json(response: &VrchatResponse, fallback: &str) -> Result<Value, String> {
    let json = serde_json::from_str::<Value>(&response.data).ok();
    let api_error = json
        .as_ref()
        .and_then(|j| j.get("error"))
        .filter(|e| e.is_object() || e.as_str().is_some_and(|s| !s.trim().is_empty()));
    if (200..300).contains(&response.status) && api_error.is_none() {
        return Ok(json.unwrap_or(Value::Null));
    }
    let message = api_error
        .and_then(|e| {
            e.as_str()
                .map(str::to_string)
                .or_else(|| e.get("message").and_then(Value::as_str).map(str::to_string))
        })
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| fallback.to_string());
    Err(message)
}

/// JavaScript truthiness of a JSON value.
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

/// The first non-blank value, trimmed.
/// The first non-empty text, trimmed (`a || b || c` over strings).
pub fn first_text<'a>(values: impl IntoIterator<Item = &'a str>) -> String {
    values
        .into_iter()
        .map(str::trim)
        .find(|v| !v.is_empty())
        .unwrap_or("")
        .to_string()
}

/// `isVrcPlusSupporter`: `$isVRCPlus` or the `system_supporter` tag.
pub fn is_vrc_plus(user: &Value) -> bool {
    user.get("$isVRCPlus")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || user
            .get("tags")
            .and_then(Value::as_array)
            .is_some_and(|tags| tags.iter().any(|t| t.as_str() == Some("system_supporter")))
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
