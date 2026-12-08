//! The data side of the invite message dialogs (`inviteMessageData.ts`,
//! `InviteMessageTranslator.tsx`'s state): rows, cooldowns, titles, the
//! save check and the translator's draft logic. No UI here.
// Send-dialog helpers: used once `pick` has callers.
#![allow(dead_code)]

use chrono::DateTime;
use serde_json::Value;
use vrcx_0_contracts::vrchat_api::VrchatResponse;
use vrcx_0_contracts::vrchat_requests::InviteMessageType;
use vrcx_0_native_kit::dates::{time_to_text, TimeUnitLabels};

const MINUTE_MS: f64 = 60_000.;
const HOUR_MS: f64 = 3_600_000.;

/// `MESSAGE_MAX_LENGTH`.
pub(crate) const MESSAGE_MAX_LENGTH: usize = 64;

/// `INVITE_MESSAGE_TYPES`: each type with the i18n key of its tab.
pub(crate) const INVITE_MESSAGE_TYPES: [(InviteMessageType, &str); 4] = [
    (
        InviteMessageType::Message,
        "dialog.edit_invite_messages.invite_message_tab",
    ),
    (
        InviteMessageType::Request,
        "dialog.edit_invite_messages.invite_request_tab",
    ),
    (
        InviteMessageType::RequestResponse,
        "dialog.edit_invite_messages.invite_request_response_tab",
    ),
    (
        InviteMessageType::Response,
        "dialog.edit_invite_messages.invite_response_tab",
    ),
];

/// `InviteMessageRow`: the API's record with its slot and message resolved.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InviteMessageRow {
    pub slot: i64,
    pub message: String,
    pub message_type: InviteMessageType,
    /// `rowUpdatedAt` (`updatedAt || updated_at`), as the record had it.
    pub updated_at: Option<Value>,
}

/// `InviteMessageUsePayload`.
#[derive(Clone, Debug)]
pub(crate) struct InviteMessageUse {
    pub row: InviteMessageRow,
    pub message_type: InviteMessageType,
    pub message: String,
    /// The attached image, base64 (`imageData`); empty for none.
    pub image_data: String,
}

/// JavaScript's truthiness of a JSON value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0. && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// `String(value)` for the JSON scalars a record carries.
fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// `Number.parseInt(text, 10)`: the leading integer, else `None` (`NaN`).
fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end].parse::<i64>().ok().map(|n| n * sign)
}

/// `inviteMessageSourceRows`: an array, the `messages` array of an object,
/// or an object's own values; only the object entries count.
fn source_rows(value: &Value) -> Vec<&Value> {
    match value {
        Value::Array(items) => items.iter().filter(|v| v.is_object()).collect(),
        Value::Object(map) => match map.get("messages") {
            Some(Value::Array(items)) => items.iter().filter(|v| v.is_object()).collect(),
            _ => map.values().filter(|v| v.is_object()).collect(),
        },
        _ => Vec::new(),
    }
}

/// `normalizeInviteMessageRows`.
pub(crate) fn normalize_rows(
    value: &Value,
    message_type: InviteMessageType,
) -> Vec<InviteMessageRow> {
    let mut rows: Vec<InviteMessageRow> = source_rows(value)
        .into_iter()
        .enumerate()
        .filter_map(|(index, row)| {
            // `row.slot ?? row.messageSlot ?? row.requestSlot ?? index`
            let slot_value = ["slot", "messageSlot", "requestSlot"]
                .iter()
                .filter_map(|k| row.get(*k))
                .find(|v| !v.is_null())
                .map(js_string)
                .unwrap_or_else(|| index.to_string());
            let slot = parse_int(&slot_value)?;
            let message = ["message", "text"]
                .iter()
                .filter_map(|k| row.get(*k))
                .find(|v| truthy(v))
                .map(js_string)
                .unwrap_or_default();
            let updated_at = ["updatedAt", "updated_at"]
                .iter()
                .filter_map(|k| row.get(*k))
                .find(|v| truthy(v))
                .cloned();
            Some(InviteMessageRow {
                slot,
                message,
                message_type,
                updated_at,
            })
        })
        .collect();
    rows.sort_by_key(|r| r.slot);
    rows
}

/// `getInviteCooldownLabel`: the time left of the hour a template cannot
/// be edited again, or empty.
pub(crate) fn cooldown_label(updated_at: Option<&Value>, now_ms: f64) -> String {
    let Some(updated_at) = updated_at.filter(|v| truthy(v)) else {
        return String::new();
    };
    let updated_ms = match updated_at {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|d| d.timestamp_millis() as f64),
        _ => None,
    };
    let Some(updated_ms) = updated_ms else {
        return js_string(updated_at);
    };
    let remaining = updated_ms + HOUR_MS - now_ms;
    if remaining <= 0. {
        return String::new();
    }
    let rounded = (remaining / MINUTE_MS).ceil() * MINUTE_MS;
    time_to_text(rounded, false, &TimeUnitLabels::default(), " ")
}

/// `inviteMessageDialogTitle`'s key.
pub(crate) fn dialog_title_key(message_type: InviteMessageType) -> &'static str {
    match message_type {
        InviteMessageType::Request => "dialog.invite_request_message.header",
        InviteMessageType::Response => "dialog.invite_response_message.header",
        InviteMessageType::RequestResponse => "dialog.invite_request_response_message.header",
        InviteMessageType::Message => "dialog.invite_message.header",
    }
}

/// `inviteMessageActionLabel`'s key.
pub(crate) fn action_label_key(message_type: InviteMessageType) -> &'static str {
    if message_type == InviteMessageType::Request {
        "dialog.user.actions.request_invite"
    } else {
        "dialog.edit_send_invite_message.send"
    }
}

/// `requiresMessage`: the response types cannot go out empty.
pub(crate) fn requires_message(message_type: InviteMessageType) -> bool {
    matches!(
        message_type,
        InviteMessageType::Response | InviteMessageType::RequestResponse
    )
}

/// `unwrapVrchatResponse`: the body of a VRChat response, or the API's own
/// message (else `fallback`).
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

/// What `saveInviteMessage` decides before it calls the API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SaveCheck {
    /// No current user or no slot: the "slot must be a number" error.
    Invalid,
    /// The text did not change: nothing is sent.
    Unchanged,
    Send,
}

/// `saveInviteMessage`'s guards.
pub(crate) fn check_save(
    current_user_id: &str,
    row: &InviteMessageRow,
    message: &str,
) -> SaveCheck {
    if current_user_id.is_empty() {
        return SaveCheck::Invalid;
    }
    if message == row.message {
        return SaveCheck::Unchanged;
    }
    SaveCheck::Send
}

/// The check after the edit: VRChat answers with the slots; a slot that
/// still has the old text means the edit did not take.
pub(crate) fn edit_took_effect(response: &Value, row: &InviteMessageRow) -> bool {
    let slot = usize::try_from(row.slot).ok();
    let message = slot
        .and_then(|i| response.get(i))
        .and_then(|r| r.get("message"))
        .and_then(Value::as_str);
    message != Some(row.message.as_str())
}

// ------------------------------------------------------------ Translator

/// `TARGET_CONFIG_KEY`.
pub(crate) const TARGET_CONFIG_KEY: &str = "inviteMessageTranslateTarget";
/// `DEFAULT_TARGET`.
pub(crate) const DEFAULT_TARGET: &str = "en";
/// `languageCodes`.
pub(crate) const LANGUAGE_CODES: [&str; 11] = [
    "cs", "de", "en", "es", "fr", "ja", "ko", "pt", "ru", "zh-CN", "zh-TW",
];
/// `SHORTEN_PROMPT`.
const SHORTEN_PROMPT: &str = "You are a translation assistant for VRChat invite messages. Translate the user message into {targetLang} in at most {maxChars} characters, shortening the wording while keeping the meaning. Only return the translated text.";

/// The shorten run's prompt (`SHORTEN_PROMPT.replace('{maxChars}', ..)`;
/// `{targetLang}` is the runtime's own placeholder).
pub(crate) fn shorten_prompt(max_length: usize) -> String {
    SHORTEN_PROMPT.replace("{maxChars}", &max_length.to_string())
}

/// The stored target when it is a known language, else the default.
pub(crate) fn resolve_target(stored: &str) -> String {
    if LANGUAGE_CODES.contains(&stored) {
        stored.to_string()
    } else {
        DEFAULT_TARGET.to_string()
    }
}

/// `Translation`: one result, kept for the text and language it was made
/// for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Translation {
    pub source: String,
    pub target: String,
    pub text: String,
    /// Whether the provider was the LLM (`provider === 'openai'`).
    pub llm: bool,
}

impl Translation {
    /// `current`: the result when it still matches the draft and target.
    pub fn current<'a>(
        translation: Option<&'a Translation>,
        trimmed_source: &str,
        target: &str,
    ) -> Option<&'a Translation> {
        translation.filter(|t| t.source == trimmed_source && t.target == target)
    }

    /// `tooLong`: counted in UTF-16 units like `String.length`.
    pub fn too_long(&self, max_length: usize) -> bool {
        js_length(&self.text) > max_length
    }
}

/// `String.length`.
pub(crate) fn js_length(text: &str) -> usize {
    text.encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rows_read_every_shape_the_api_answers_with() {
        let rows = normalize_rows(
            &json!([{ "slot": 1, "message": "b" }, { "slot": 0, "text": "a" }, 3]),
            InviteMessageType::Message,
        );
        assert_eq!(
            rows.iter()
                .map(|r| (r.slot, r.message.as_str()))
                .collect::<Vec<_>>(),
            vec![(0, "a"), (1, "b")]
        );
        let wrapped = normalize_rows(
            &json!({ "messages": [{ "messageSlot": "4", "message": "x" }] }),
            InviteMessageType::Request,
        );
        assert_eq!(wrapped[0].slot, 4);
        assert_eq!(wrapped[0].message_type, InviteMessageType::Request);
        let by_value = normalize_rows(
            &json!({ "a": { "requestSlot": 2 }, "b": "no" }),
            InviteMessageType::Response,
        );
        assert_eq!(by_value.len(), 1);
        assert_eq!(by_value[0].slot, 2);
        // A record without a slot takes its position.
        let indexed = normalize_rows(&json!([{ "message": "z" }]), InviteMessageType::Message);
        assert_eq!(indexed[0].slot, 0);
        assert!(normalize_rows(&json!("nope"), InviteMessageType::Message).is_empty());
    }

    #[test]
    fn cooldown_counts_down_the_hour_after_an_edit() {
        let updated = json!("2024-01-01T00:00:00.000Z");
        let at = DateTime::parse_from_rfc3339("2024-01-01T00:30:00Z")
            .unwrap()
            .timestamp_millis() as f64;
        assert_eq!(cooldown_label(Some(&updated), at), "30m");
        let later = at + HOUR_MS;
        assert_eq!(cooldown_label(Some(&updated), later), "");
        assert_eq!(cooldown_label(None, at), "");
        // An unreadable date shows as it came.
        assert_eq!(cooldown_label(Some(&json!("soon")), at), "soon");
    }

    #[test]
    fn titles_and_actions_follow_the_message_type() {
        assert_eq!(
            dialog_title_key(InviteMessageType::RequestResponse),
            "dialog.invite_request_response_message.header"
        );
        assert_eq!(
            action_label_key(InviteMessageType::Request),
            "dialog.user.actions.request_invite"
        );
        assert_eq!(
            action_label_key(InviteMessageType::Message),
            "dialog.edit_send_invite_message.send"
        );
        assert!(requires_message(InviteMessageType::Response));
        assert!(!requires_message(InviteMessageType::Message));
    }

    #[test]
    fn saving_skips_unchanged_text_and_catches_ignored_edits() {
        let row = InviteMessageRow {
            slot: 0,
            message: "old".into(),
            message_type: InviteMessageType::Message,
            updated_at: None,
        };
        assert_eq!(check_save("", &row, "new"), SaveCheck::Invalid);
        assert_eq!(check_save("usr_1", &row, "old"), SaveCheck::Unchanged);
        assert_eq!(check_save("usr_1", &row, "new"), SaveCheck::Send);
        assert!(edit_took_effect(&json!([{ "message": "new" }]), &row));
        assert!(!edit_took_effect(&json!([{ "message": "old" }]), &row));
    }

    #[test]
    fn api_errors_use_the_api_message() {
        let bad = VrchatResponse {
            status: 403,
            data: r#"{"error":{"message":"Nope"}}"#.into(),
        };
        assert_eq!(response_json(&bad, "x"), Err("Nope".to_string()));
        let ok = VrchatResponse {
            status: 200,
            data: "[]".into(),
        };
        assert_eq!(response_json(&ok, "x"), Ok(json!([])));
    }

    #[test]
    fn a_translation_only_counts_for_its_own_draft_and_language() {
        let result = Translation {
            source: "back soon".into(),
            target: "ja".into(),
            text: "x".repeat(10),
            llm: true,
        };
        assert!(Translation::current(Some(&result), "back soon", "ja").is_some());
        assert!(Translation::current(Some(&result), "back soon!", "ja").is_none());
        assert!(Translation::current(Some(&result), "back soon", "en").is_none());
        assert!(result.too_long(8));
        assert!(!result.too_long(10));
    }

    #[test]
    fn shortening_asks_for_the_character_limit() {
        assert!(shorten_prompt(8).contains("at most 8 characters"));
        assert_eq!(resolve_target("ja"), "ja");
        assert_eq!(resolve_target("xx"), "en");
    }
}
