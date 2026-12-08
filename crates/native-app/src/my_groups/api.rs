//! Shared request helpers of the group pages.

use serde_json::Value;
use vrcx_0_contracts::vrchat_api::VrchatResponse;

/// `unwrapVrchatResponse`: the body of a VRChat response, or the failure it
/// throws (the API's own message when it sent one).
pub(crate) fn response_json(response: &VrchatResponse, fallback: &str) -> Result<Value, String> {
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

/// `userFacingErrorMessage(error, fallback)`.
pub(crate) fn user_error(message: &str, fallback: &str) -> String {
    vrcx_0_native_kit::layout::user_facing_error(message, fallback)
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
