//! `screenshotShareMessages.ts`: the Discord messages built from the shared
//! screenshots' facts (consecutive screenshots of one world share a
//! message) and the chosen fields.

use vrcx_0_core::screenshots::{
    ScreenshotShareEmbed, ScreenshotShareEmbedField, ScreenshotShareFacts, ScreenshotShareFields,
    ScreenshotShareMessage,
};

/// `SCREENSHOT_SHARE_MAX_PEOPLE`.
pub const MAX_PEOPLE: usize = 20;

/// `ScreenshotShareText`: the embed's wording.
pub struct ShareText<'a> {
    pub player_count: String,
    pub people: String,
    pub stay: String,
    pub stay_value: Box<dyn Fn(i64, bool) -> String + 'a>,
    pub more_people: Box<dyn Fn(usize) -> String + 'a>,
}

/// `vrchatWorldUrl`.
pub fn world_url(id: &str) -> String {
    format!("https://vrchat.com/home/world/{}", encode_uri_component(id))
}

/// `encodeURIComponent`.
fn encode_uri_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `new Date(ms).toISOString()`.
fn iso_string(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .unwrap_or_default()
}

/// `groupConsecutiveByWorld`: capture order, a new group whenever the world
/// changes.
fn group_consecutive_by_world(facts: &[ScreenshotShareFacts]) -> Vec<Vec<&ScreenshotShareFacts>> {
    let mut sorted: Vec<&ScreenshotShareFacts> = facts.iter().collect();
    sorted.sort_by_key(|fact| fact.captured_at_ms);
    let mut groups: Vec<Vec<&ScreenshotShareFacts>> = Vec::new();
    for fact in sorted {
        match groups.last_mut() {
            Some(current) if current[0].world_id == fact.world_id => current.push(fact),
            _ => groups.push(vec![fact]),
        }
    }
    groups
}

/// `peopleValue`.
fn people_value(group: &[&ScreenshotShareFacts], text: &ShareText) -> String {
    let mut names: Vec<&str> = Vec::new();
    for fact in group {
        for person in &fact.people {
            if !names.contains(&person.as_str()) {
                names.push(person);
            }
        }
    }
    if names.len() <= MAX_PEOPLE {
        return names.join(", ");
    }
    format!(
        "{} {}",
        names[..MAX_PEOPLE].join(", "),
        (text.more_people)(names.len() - MAX_PEOPLE)
    )
}

/// `embedFields`.
fn embed_fields(
    group: &[&ScreenshotShareFacts],
    fields: &ScreenshotShareFields,
    text: &ShareText,
) -> Vec<ScreenshotShareEmbedField> {
    let mut result = Vec::new();
    let counts: Vec<i64> = group.iter().filter_map(|fact| fact.player_count).collect();
    if fields.player_count {
        if let Some(max) = counts.iter().max() {
            result.push(ScreenshotShareEmbedField {
                name: text.player_count.clone(),
                value: max.to_string(),
                inline: true,
            });
        }
    }
    let stay = group.iter().find_map(|fact| fact.stay);
    if fields.stay {
        if let Some(stay) = stay {
            result.push(ScreenshotShareEmbedField {
                name: text.stay.clone(),
                value: (text.stay_value)(stay.ms, stay.ongoing),
                inline: true,
            });
        }
    }
    let people = if fields.people {
        people_value(group, text)
    } else {
        String::new()
    };
    if !people.is_empty() {
        result.push(ScreenshotShareEmbedField {
            name: text.people.clone(),
            value: people,
            inline: false,
        });
    }
    result
}

/// `buildMessage`.
fn build_message(
    group: &[&ScreenshotShareFacts],
    fields: &ScreenshotShareFields,
    text: &ShareText,
) -> ScreenshotShareMessage {
    let first = group[0];
    let world_name = if fields.world {
        first.world_name.clone().filter(|name| !name.is_empty())
    } else {
        None
    };
    let captured_at_ms = if fields.time { first.captured_at_ms } else { 0 };
    let extra_fields = embed_fields(group, fields, text);
    let embed = if world_name.is_some() || !extra_fields.is_empty() {
        Some(ScreenshotShareEmbed {
            url: match (&world_name, &first.world_id) {
                (Some(_), Some(id)) if !id.is_empty() => Some(world_url(id)),
                _ => None,
            },
            title: world_name,
            timestamp: (captured_at_ms > 0).then(|| iso_string(captured_at_ms)),
            fields: extra_fields,
        })
    } else {
        None
    };
    ScreenshotShareMessage {
        paths: group.iter().map(|fact| fact.path.clone()).collect(),
        content: if embed.is_none() && captured_at_ms > 0 {
            format!("<t:{}:f>", captured_at_ms.div_euclid(1000))
        } else {
            String::new()
        },
        embed,
        spoiler: fields.spoiler,
        metadata: fields.metadata,
        compression: fields.compression,
        print_captions: Vec::new(),
    }
}

/// `buildScreenshotShareMessages`.
pub fn build_messages(
    facts: &[ScreenshotShareFacts],
    fields: &ScreenshotShareFields,
    text: &ShareText,
) -> Vec<ScreenshotShareMessage> {
    group_consecutive_by_world(facts)
        .iter()
        .map(|group| build_message(group, fields, text))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use vrcx_0_core::screenshots::{ScreenshotShareCompression, ScreenshotStay};

    fn text() -> ShareText<'static> {
        ShareText {
            player_count: "Players".into(),
            people: "With".into(),
            stay: "Stay".into(),
            stay_value: Box::new(|ms, ongoing| format!("{}{ms}", if ongoing { "+" } else { "" })),
            more_people: Box::new(|count| format!("+{count}")),
        }
    }

    fn all_fields() -> ScreenshotShareFields {
        ScreenshotShareFields {
            world: true,
            time: true,
            player_count: true,
            people: true,
            stay: true,
            spoiler: false,
            metadata: false,
            compression: ScreenshotShareCompression::High,
            print: false,
        }
    }

    fn fact(path: &str) -> ScreenshotShareFacts {
        ScreenshotShareFacts {
            path: path.into(),
            world_id: Some("wrld_a".into()),
            world_name: Some("World A".into()),
            world_author_name: None,
            author_name: None,
            captured_at_ms: 1_000_000,
            people: Vec::new(),
            player_count: None,
            stay: None,
        }
    }

    #[test]
    fn groups_consecutive_screenshots_from_the_same_world_in_capture_order() {
        let mut b = fact("b");
        b.captured_at_ms = 3;
        let mut c = fact("c");
        c.world_id = Some("wrld_b".into());
        c.world_name = Some("World B".into());
        c.captured_at_ms = 2;
        let mut a = fact("a");
        a.captured_at_ms = 1;
        let mut d = fact("d");
        d.captured_at_ms = 4;
        let messages = build_messages(&[b, c, a, d], &all_fields(), &text());
        let paths: Vec<Vec<String>> = messages.iter().map(|m| m.paths.clone()).collect();
        assert_eq!(
            paths,
            vec![
                vec!["a".to_string()],
                vec!["c".to_string()],
                vec!["b".to_string(), "d".to_string()]
            ]
        );
    }

    #[test]
    fn builds_an_embed_from_the_chosen_fields_and_leaves_unknown_facts_out() {
        let mut a = fact("a");
        a.people = vec!["Alice".into(), "Bob".into()];
        a.player_count = Some(3);
        a.stay = Some(ScreenshotStay {
            ms: 600_000,
            ongoing: true,
        });
        let mut b = fact("b");
        b.people = vec!["Bob".into(), "Carol".into()];
        b.player_count = Some(5);
        let messages = build_messages(&[a, b], &all_fields(), &text());
        let message = &messages[0];
        assert_eq!(message.content, "");
        assert_eq!(
            serde_json::to_value(message.embed.as_ref().unwrap()).unwrap(),
            json!({
                "title": "World A",
                "url": "https://vrchat.com/home/world/wrld_a",
                "timestamp": "1970-01-01T00:16:40.000Z",
                "fields": [
                    { "name": "Players", "value": "5", "inline": true },
                    { "name": "Stay", "value": "+600000", "inline": true },
                    { "name": "With", "value": "Alice, Bob, Carol", "inline": false }
                ]
            })
        );

        let mut unknown = fact("a");
        unknown.world_name = None;
        let messages = build_messages(&[unknown], &all_fields(), &text());
        assert!(messages[0].embed.is_none());
        assert_eq!(messages[0].content, "<t:1000:f>");
    }

    #[test]
    fn sends_bare_images_when_every_info_field_is_off() {
        let mut a = fact("a");
        a.people = vec!["Alice".into()];
        a.player_count = Some(2);
        let fields = ScreenshotShareFields {
            world: false,
            time: false,
            player_count: false,
            people: false,
            stay: false,
            spoiler: true,
            compression: ScreenshotShareCompression::Standard,
            ..all_fields()
        };
        let messages = build_messages(&[a], &fields, &text());
        let message = &messages[0];
        assert_eq!(message.paths, vec!["a".to_string()]);
        assert_eq!(message.content, "");
        assert!(message.embed.is_none());
        assert!(message.spoiler);
        assert!(!message.metadata);
        assert_eq!(message.compression, ScreenshotShareCompression::Standard);
        assert!(message.print_captions.is_empty());
    }

    #[test]
    fn caps_the_people_list() {
        let mut a = fact("a");
        a.people = (0..MAX_PEOPLE + 2).map(|i| format!("P{i}")).collect();
        let messages = build_messages(&[a], &all_fields(), &text());
        let value = &messages[0]
            .embed
            .as_ref()
            .unwrap()
            .fields
            .last()
            .unwrap()
            .value;
        assert!(value.ends_with(" +2"), "{value}");
    }
}
