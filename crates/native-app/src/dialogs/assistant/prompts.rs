//! `AssistantFollowUps.tsx`'s prompt lists: the questions offered after a
//! profile answer and for a draft that starts from a user or world
//! (`useMentionPrompts`, `useDraftPrompts`), and the target a profile answer
//! is about (`briefTarget`).

use serde_json::Value;

use super::mentions::MentionTarget;
use super::store::{Role, ToolStatus, UiMessage};

const PROMPT_LIMIT: usize = 4;
const BRIEF_PROMPTS: [&str; 2] = ["assistant.brief.prompt", "assistant.brief.world"];
const FRIEND_PROMPTS: [&str; 5] = [
    "assistant.brief.prompt",
    "assistant.follow_up.companions",
    "assistant.follow_up.mutuals",
    "assistant.follow_up.fading",
    "assistant.follow_up.last_visit",
];
const STRANGER_PROMPTS: [&str; 4] = [
    "assistant.brief.prompt",
    "assistant.follow_up.last_visit",
    "assistant.follow_up.companions",
    "assistant.follow_up.mutuals",
];
const WORLD_PROMPTS: [&str; 4] = [
    "assistant.brief.world",
    "assistant.follow_up.world_visits",
    "assistant.follow_up.world_people",
    "assistant.follow_up.world_popularity",
];
const SCREENSHOT_NONE: [&str; 4] = [
    "assistant.screenshots.top_people",
    "assistant.screenshots.top_worlds",
    "assistant.screenshots.latest_together",
    "assistant.screenshots.monthly",
];
const SCREENSHOT_USER: [&str; 3] = [
    "assistant.screenshots.person_latest",
    "assistant.screenshots.person_first",
    "assistant.screenshots.person_worlds",
];
const SCREENSHOT_WORLD: [&str; 2] = [
    "assistant.screenshots.world_people",
    "assistant.screenshots.world_count",
];

/// `AssistantDraft['topic']`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftTopic {
    Profile,
    #[allow(dead_code)]
    Screenshots,
}

/// `AssistantDraft`: what the assistant opens with (`startAssistantDraft`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub topic: DraftTopic,
    pub target: Option<MentionTarget>,
}

/// The i18n keys of the prompts for a target, in order (`usePrompts`).
pub fn prompt_keys(
    target: Option<&MentionTarget>,
    topic: DraftTopic,
    is_friend: bool,
    include_brief: bool,
) -> Vec<&'static str> {
    if target.is_none() && topic == DraftTopic::Profile {
        return Vec::new();
    }
    let kind = target.map(|t| t.kind);
    let keys: &[&str] = match topic {
        DraftTopic::Screenshots => match kind {
            Some("user") => &SCREENSHOT_USER,
            Some(_) => &SCREENSHOT_WORLD,
            None => &SCREENSHOT_NONE,
        },
        DraftTopic::Profile => match kind {
            Some("world") => &WORLD_PROMPTS,
            _ if is_friend => &FRIEND_PROMPTS,
            _ => &STRANGER_PROMPTS,
        },
    };
    keys.iter()
        .copied()
        .filter(|key| include_brief || !BRIEF_PROMPTS.contains(key))
        .take(PROMPT_LIMIT)
        .collect()
}

/// `briefTarget`: the user or world a finished reply's last profile lookup
/// was about.
pub fn brief_target(message: &UiMessage) -> Option<MentionTarget> {
    if message.role != Role::Assistant || message.streaming {
        return None;
    }
    let (call, kind, argument) = message.tool_calls.iter().rev().find_map(|call| {
        if call.status != ToolStatus::Done {
            return None;
        }
        match call.name.as_str() {
            "get_friend_profile" => Some((call, "user", "user")),
            "get_world_profile" => Some((call, "world", "world")),
            _ => None,
        }
    })?;
    let args: Value = serde_json::from_str(&call.args).ok()?;
    let requested = args
        .get(argument)
        .map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default();
    let candidates: Vec<_> = call.entities.iter().filter(|e| e.kind == kind).collect();
    let entity = candidates
        .iter()
        .find(|e| e.id == requested)
        .or_else(|| candidates.iter().find(|e| e.display_name == requested))
        .or_else(|| (kind == "world" && candidates.len() == 1).then(|| &candidates[0]))?;
    (!entity.display_name.is_empty()).then(|| MentionTarget {
        kind: if kind == "world" { "world" } else { "user" },
        id: entity.id.clone(),
        name: entity.display_name.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogs::assistant::store::{Entity, UiToolCall};

    fn target(kind: &'static str) -> MentionTarget {
        MentionTarget {
            kind,
            id: "x".into(),
            name: "X".into(),
        }
    }

    #[test]
    fn friends_strangers_and_worlds_get_their_own_prompts() {
        assert_eq!(
            prompt_keys(Some(&target("user")), DraftTopic::Profile, true, false),
            vec![
                "assistant.follow_up.companions",
                "assistant.follow_up.mutuals",
                "assistant.follow_up.fading",
                "assistant.follow_up.last_visit",
            ]
        );
        assert_eq!(
            prompt_keys(Some(&target("user")), DraftTopic::Profile, false, true)[0],
            "assistant.brief.prompt"
        );
        assert_eq!(
            prompt_keys(Some(&target("world")), DraftTopic::Profile, false, false),
            vec![
                "assistant.follow_up.world_visits",
                "assistant.follow_up.world_people",
                "assistant.follow_up.world_popularity",
            ]
        );
        assert!(prompt_keys(None, DraftTopic::Profile, false, true).is_empty());
        assert_eq!(
            prompt_keys(None, DraftTopic::Screenshots, false, true).len(),
            4
        );
        assert_eq!(
            prompt_keys(Some(&target("world")), DraftTopic::Screenshots, false, true).len(),
            2
        );
    }

    fn profile_message(args: &str, entities: Vec<Entity>) -> UiMessage {
        let mut message = UiMessage {
            id: "m".into(),
            role: Role::Assistant,
            text: String::new(),
            turn_id: None,
            streaming: false,
            tool_calls: Vec::new(),
            choices: Vec::new(),
            error: None,
        };
        message.tool_calls.push(UiToolCall {
            id: "c".into(),
            name: "get_friend_profile".into(),
            args: args.into(),
            status: ToolStatus::Done,
            summary: String::new(),
            entities,
            charts: Vec::new(),
            screenshots: None,
            approval: None,
        });
        message
    }

    fn user(id: &str, name: &str) -> Entity {
        Entity {
            kind: "user".into(),
            id: id.into(),
            display_name: name.into(),
        }
    }

    #[test]
    fn the_brief_target_is_the_profile_the_last_lookup_asked_for() {
        let message = profile_message(
            r#"{"user":"Al"}"#,
            vec![user("usr_9", "Bo"), user("usr_1", "Al")],
        );
        let target = brief_target(&message).unwrap();
        assert_eq!((target.kind, target.id.as_str()), ("user", "usr_1"));
        let message = profile_message(r#"{"user":"usr_9"}"#, vec![user("usr_9", "Bo")]);
        assert_eq!(brief_target(&message).unwrap().name, "Bo");
        let message = profile_message("not json", vec![user("usr_9", "Bo")]);
        assert!(brief_target(&message).is_none());
        let mut streaming = profile_message(r#"{"user":"Bo"}"#, vec![user("usr_9", "Bo")]);
        streaming.streaming = true;
        assert!(brief_target(&streaming).is_none());
    }
}
