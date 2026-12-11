//! `sessionGroups.ts` and `lib/llmReasoning.ts`: the sidebar's day groups and
//! which reasoning efforts a model offers.

use vrcx_0_assistant::{LlmEndpointDto, LlmModelReasoning};

use super::store::SessionSummary;

// ---------------------------------------------------------- Session groups

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKey {
    Pinned,
    Today,
    Yesterday,
    Week,
    Older,
}

impl GroupKey {
    /// The `assistant.session_group.*` key.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Pinned => "assistant.session_group.pinned",
            Self::Today => "assistant.session_group.today",
            Self::Yesterday => "assistant.session_group.yesterday",
            Self::Week => "assistant.session_group.week",
            Self::Older => "assistant.session_group.older",
        }
    }
}

const DAY_MS: i64 = 86_400_000;
const GROUP_ORDER: [GroupKey; 5] = [
    GroupKey::Pinned,
    GroupKey::Today,
    GroupKey::Yesterday,
    GroupKey::Week,
    GroupKey::Older,
];

/// `Date.parse` of a session's `updatedAt` (ms since the epoch); `None`
/// (NaN) when unreadable.
fn updated_ms(text: &str) -> Option<i64> {
    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(text) {
        return Some(parsed.timestamp_millis());
    }
    vrcx_0_native_kit::dates::parse_date(text).map(|ts| ts.as_millisecond())
}

fn group_of(session: &SessionSummary, today_start: i64) -> GroupKey {
    if session.pinned {
        return GroupKey::Pinned;
    }
    // An unreadable date compares false everywhere, like NaN: older.
    let Some(updated) = updated_ms(&session.updated_at) else {
        return GroupKey::Older;
    };
    if updated >= today_start {
        GroupKey::Today
    } else if updated >= today_start - DAY_MS {
        GroupKey::Yesterday
    } else if updated >= today_start - 6 * DAY_MS {
        GroupKey::Week
    } else {
        GroupKey::Older
    }
}

/// Local midnight of today in ms.
pub fn today_start_ms() -> i64 {
    use chrono::{Local, TimeZone};
    let today = Local::now().date_naive();
    today
        .and_hms_opt(0, 0, 0)
        .and_then(|midnight| Local.from_local_datetime(&midnight).earliest())
        .map_or(0, |dt| dt.timestamp_millis())
}

/// `groupSessions`: pinned first, then by local day, keeping list order;
/// empty groups are left out.
pub fn group_sessions(
    sessions: &[SessionSummary],
    today_start: i64,
) -> Vec<(GroupKey, Vec<&SessionSummary>)> {
    GROUP_ORDER
        .iter()
        .filter_map(|key| {
            let members: Vec<&SessionSummary> = sessions
                .iter()
                .filter(|s| group_of(s, today_start) == *key)
                .collect();
            (!members.is_empty()).then_some((*key, members))
        })
        .collect()
}

// -------------------------------------------------------------- Reasoning

/// `OPENROUTER_API_BASE_URL`.
const OPENROUTER_API_BASE_URL: &str = "https://openrouter.ai/api/v1";

/// `isOpenRouterBaseUrl`.
fn is_openrouter_base_url(base_url: &str) -> bool {
    base_url.trim().trim_end_matches('/') == OPENROUTER_API_BASE_URL
}

/// `getModelReasoning`.
pub fn model_reasoning<'a>(
    endpoint: Option<&'a LlmEndpointDto>,
    model: Option<&str>,
) -> Option<&'a LlmModelReasoning> {
    let (endpoint, model) = (endpoint?, model.filter(|m| !m.is_empty())?);
    endpoint
        .model_reasoning
        .iter()
        .find(|entry| entry.model_id == model)
}

/// `getValidReasoningEfforts`: a mandatory model cannot turn reasoning off.
pub fn valid_reasoning_efforts(reasoning: Option<&LlmModelReasoning>) -> Vec<String> {
    let Some(reasoning) = reasoning else {
        return Vec::new();
    };
    let efforts = reasoning.supported_efforts.iter().filter(|e| !e.is_empty());
    if reasoning.mandatory {
        efforts.filter(|e| e.as_str() != "none").cloned().collect()
    } else {
        efforts.cloned().collect()
    }
}

/// `getEffectiveReasoningEffort`: the saved effort when the model offers it.
pub fn effective_reasoning_effort(
    saved: &str,
    reasoning: Option<&LlmModelReasoning>,
) -> Option<String> {
    let reasoning = reasoning?;
    if saved.is_empty() {
        return None;
    }
    valid_reasoning_efforts(Some(reasoning))
        .into_iter()
        .find(|effort| effort == saved)
}

/// `shouldShowReasoningEffortSelector`: OpenRouter models that offer any.
pub fn show_reasoning_effort(endpoint: Option<&LlmEndpointDto>, model: Option<&str>) -> bool {
    let Some(endpoint) = endpoint else {
        return false;
    };
    if model.is_none_or(str::is_empty) || !is_openrouter_base_url(&endpoint.base_url) {
        return false;
    }
    !valid_reasoning_efforts(model_reasoning(Some(endpoint), model)).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Local, TimeZone};

    fn session(id: &str, updated: chrono::DateTime<Local>, pinned: bool) -> SessionSummary {
        SessionSummary {
            id: id.into(),
            title: id.into(),
            pinned,
            busy: false,
            updated_at: updated.to_rfc3339(),
        }
    }

    #[test]
    fn puts_pinned_first_then_buckets_by_local_day_keeping_list_order() {
        let today_start = Local
            .with_ymd_and_hms(2026, 11, 3, 0, 0, 0)
            .unwrap()
            .timestamp_millis();
        let at = |days: i64, hour: u32| {
            Local.with_ymd_and_hms(2026, 11, 3, hour, 0, 0).unwrap() - chrono::Duration::days(days)
        };
        let sessions = [
            session("today-late", at(0, 8), false),
            session("pinned-old", at(40, 12), true),
            session("today-early", at(0, 0), false),
            session("yesterday", at(1, 23), false),
            session("six-days", at(6, 1), false),
            session("seven-days", at(7, 23), false),
        ];
        let groups = group_sessions(&sessions, today_start);
        let names: Vec<(GroupKey, Vec<&str>)> = groups
            .iter()
            .map(|(key, members)| (*key, members.iter().map(|s| s.id.as_str()).collect()))
            .collect();
        assert_eq!(
            names,
            vec![
                (GroupKey::Pinned, vec!["pinned-old"]),
                (GroupKey::Today, vec!["today-late", "today-early"]),
                (GroupKey::Yesterday, vec!["yesterday"]),
                (GroupKey::Week, vec!["six-days"]),
                (GroupKey::Older, vec!["seven-days"]),
            ]
        );
    }

    fn endpoint(base_url: &str, reasoning: Vec<LlmModelReasoning>) -> LlmEndpointDto {
        LlmEndpointDto {
            id: "e".into(),
            name: "E".into(),
            base_url: base_url.into(),
            api_key: String::new(),
            has_key: false,
            models: vec!["m".into()],
            model_reasoning: reasoning,
            last_detected_at: None,
        }
    }

    fn reasoning(mandatory: bool, efforts: &[&str]) -> LlmModelReasoning {
        LlmModelReasoning {
            model_id: "m".into(),
            supported_efforts: efforts.iter().map(|e| e.to_string()).collect(),
            mandatory,
        }
    }

    #[test]
    fn a_mandatory_model_cannot_turn_reasoning_off() {
        let r = reasoning(true, &["none", "low", ""]);
        assert_eq!(valid_reasoning_efforts(Some(&r)), vec!["low"]);
        let r = reasoning(false, &["none", "low"]);
        assert_eq!(valid_reasoning_efforts(Some(&r)), vec!["none", "low"]);
        assert!(valid_reasoning_efforts(None).is_empty());
    }

    #[test]
    fn the_effective_effort_is_the_saved_one_when_offered() {
        let r = reasoning(false, &["low", "high"]);
        assert_eq!(
            effective_reasoning_effort("high", Some(&r)),
            Some("high".into())
        );
        assert_eq!(effective_reasoning_effort("medium", Some(&r)), None);
        assert_eq!(effective_reasoning_effort("", Some(&r)), None);
        assert_eq!(effective_reasoning_effort("high", None), None);
    }

    #[test]
    fn only_open_router_models_with_efforts_show_the_selector() {
        let with = endpoint(
            "https://openrouter.ai/api/v1/",
            vec![reasoning(false, &["low"])],
        );
        assert!(show_reasoning_effort(Some(&with), Some("m")));
        assert!(!show_reasoning_effort(Some(&with), Some("other")));
        assert!(!show_reasoning_effort(Some(&with), None));
        let other = endpoint(
            "https://api.openai.com/v1",
            vec![reasoning(false, &["low"])],
        );
        assert!(!show_reasoning_effort(Some(&other), Some("m")));
        assert!(!show_reasoning_effort(None, Some("m")));
    }
}
