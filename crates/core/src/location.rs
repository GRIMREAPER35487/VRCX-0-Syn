//! Canonical VRChat location-tag parser.
//!
//! A VRChat location tag looks like
//! `wrld_<id>:<instanceName>~<segment>~<segment>...&shortName=<code>` (plus the
//! sentinels `offline` / `private` / `traveling`). This module is the single
//! source of truth for turning that string into structured data; every realtime,
//! presence, and Discord path consumes it instead of re-implementing parsing.

use compact_str::CompactString;
use serde::Serialize;
use serde_json::{json, Value};
use vrchat_location::{InstanceId, Location};

use crate::open_string_enum::open_string_enum;
use crate::vrchat_endpoints::VRCHAT_SITE_ORIGIN;

open_string_enum! {
    pub enum GroupAccessType {
        Members => "members",
        Plus => "plus",
        Public => "public",
    }
}

open_string_enum! {
    pub enum InstanceType {
        Friends => "friends",
        Group => "group",
        Hidden => "hidden",
        Private => "private",
        Public => "public",
    }
}

open_string_enum! {
    pub enum InstanceRegion {
        Eu => "eu",
        Jp => "jp",
        ApiUnknown => "unknown",
        Us => "us",
        Use => "use",
        Usw => "usw",
        Usx => "usx",
    }
}

#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ParsedLocation {
    pub tag: String,
    pub is_offline: bool,
    pub is_private: bool,
    pub is_traveling: bool,
    pub is_real_instance: bool,
    pub world_id: String,
    pub instance_id: String,
    #[specta(type = String)]
    pub instance_name: CompactString,
    pub access_type: String,
    pub access_type_name: String,
    #[specta(type = String)]
    pub region: InstanceRegion,
    #[specta(type = String)]
    pub short_name: CompactString,
    pub user_id: Option<String>,
    pub hidden_id: Option<String>,
    pub private_id: Option<String>,
    pub friends_id: Option<String>,
    pub group_id: Option<String>,
    #[specta(type = Option<String>)]
    pub group_access_type: Option<GroupAccessType>,
    pub can_request_invite: bool,
    pub strict: bool,
    pub age_gate: bool,
}

impl ParsedLocation {
    pub fn instance_key(&self) -> String {
        if self.world_id.is_empty() || self.instance_id.is_empty() {
            String::new()
        } else {
            format!("{}:{}", self.world_id, self.instance_id)
        }
    }

    pub fn to_frontend_value(&self, tag: &str) -> Value {
        json!({
            "tag": tag,
            "isOffline": self.is_offline,
            "isPrivate": self.is_private,
            "isTraveling": self.is_traveling,
            "isRealInstance": self.is_real_instance,
            "worldId": self.world_id,
            "instanceId": self.instance_id,
            "instanceName": self.instance_name,
            "accessType": self.access_type,
            "accessTypeName": self.access_type_name,
            "region": self.region,
            "shortName": self.short_name,
            "userId": self.user_id,
            "hiddenId": self.hidden_id,
            "privateId": self.private_id,
            "friendsId": self.friends_id,
            "groupId": self.group_id,
            "groupAccessType": self.group_access_type,
            "canRequestInvite": self.can_request_invite,
            "strict": self.strict,
            "ageGate": self.age_gate,
        })
    }
}

/// [`ParsedLocation`] borrowed from the tag: for hot paths that only look at
/// a location, as it copies nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocationRef<'a> {
    pub tag: &'a str,
    pub is_offline: bool,
    pub is_private: bool,
    pub is_traveling: bool,
    pub is_real_instance: bool,
    pub world_id: &'a str,
    pub instance_id: &'a str,
    pub instance_name: &'a str,
    pub access_type: &'static str,
    pub access_type_name: &'static str,
    pub region: &'a str,
    pub short_name: &'a str,
    pub user_id: Option<&'a str>,
    pub hidden_id: Option<&'a str>,
    pub private_id: Option<&'a str>,
    pub friends_id: Option<&'a str>,
    pub group_id: Option<&'a str>,
    pub group_access_type: Option<&'a str>,
    pub can_request_invite: bool,
    pub strict: bool,
    pub age_gate: bool,
}

impl<'a> LocationRef<'a> {
    pub fn parse(tag: &'a str) -> Self {
        let raw = tag.trim();
        let mut parsed = Self {
            tag: raw,
            ..Self::default()
        };
        match raw {
            "offline" | "offline:offline" => {
                parsed.is_offline = true;
                return parsed;
            }
            "private" | "private:private" => {
                parsed.is_private = true;
                return parsed;
            }
            "traveling" | "traveling:traveling" => {
                parsed.is_traveling = true;
                return parsed;
            }
            _ => {}
        }
        if !is_real_instance(raw) {
            return parsed;
        }
        parsed.is_real_instance = true;
        let (rest, short_name) = split_short_name(raw);
        parsed.short_name = short_name;
        let Some((world_id, instance_id)) = rest.split_once(':') else {
            parsed.world_id = rest;
            return parsed;
        };
        parsed.world_id = world_id;
        parsed.instance_id = instance_id;
        let instance = InstanceId::parse(instance_id);
        parsed.instance_name = instance.name();
        // A repeated qualifier: the last one counts.
        for segment in instance.segments() {
            let value = segment.value.unwrap_or_default();
            match segment.qualifier {
                "hidden" => parsed.hidden_id = Some(value),
                "private" => parsed.private_id = Some(value),
                "friends" => parsed.friends_id = Some(value),
                "group" => parsed.group_id = Some(value),
                "groupAccessType" => parsed.group_access_type = Some(value),
                "region" => parsed.region = value,
                "canRequestInvite" => parsed.can_request_invite = true,
                "strict" => parsed.strict = true,
                "ageGate" => parsed.age_gate = true,
                _ => {}
            }
        }
        // The precedence of `InstanceId::kind`.
        (parsed.access_type, parsed.user_id) = if parsed.private_id.is_some() {
            let access_type = if parsed.can_request_invite {
                "invite+"
            } else {
                "invite"
            };
            (access_type, parsed.private_id)
        } else if parsed.friends_id.is_some() {
            ("friends", parsed.friends_id)
        } else if parsed.hidden_id.is_some() {
            ("friends+", parsed.hidden_id)
        } else if parsed.group_id.is_some() {
            ("group", None)
        } else {
            ("public", None)
        };
        parsed.access_type_name = match parsed.group_access_type {
            Some("public") => "groupPublic",
            Some("plus") => "groupPlus",
            _ => parsed.access_type,
        };
        parsed
    }
}

pub fn parse_location(tag: &str) -> ParsedLocation {
    let parsed = LocationRef::parse(tag);
    let owned = |id: Option<&str>| id.map(str::to_string);
    ParsedLocation {
        tag: parsed.tag.to_string(),
        is_offline: parsed.is_offline,
        is_private: parsed.is_private,
        is_traveling: parsed.is_traveling,
        is_real_instance: parsed.is_real_instance,
        world_id: parsed.world_id.to_string(),
        instance_id: parsed.instance_id.to_string(),
        instance_name: parsed.instance_name.into(),
        access_type: parsed.access_type.to_string(),
        access_type_name: parsed.access_type_name.to_string(),
        region: parsed.region.into(),
        short_name: parsed.short_name.into(),
        user_id: owned(parsed.user_id),
        hidden_id: owned(parsed.hidden_id),
        private_id: owned(parsed.private_id),
        friends_id: owned(parsed.friends_id),
        group_id: owned(parsed.group_id),
        group_access_type: parsed.group_access_type.map(Into::into),
        can_request_invite: parsed.can_request_invite,
        strict: parsed.strict,
        age_gate: parsed.age_gate,
    }
}

/// The world and instance ID of a location that has both, without parsing
/// the rest of the tag.
pub fn instance_parts(location: &str) -> Option<(&str, &str)> {
    let location = location.trim();
    if !is_real_instance(location) {
        return None;
    }
    split_short_name(location)
        .0
        .split_once(':')
        .filter(|(world_id, instance_id)| !world_id.is_empty() && !instance_id.is_empty())
}

fn split_short_name(tag: &str) -> (&str, &str) {
    const SHORT_NAME_QUALIFIER: &str = "&shortName=";
    match tag.find(SHORT_NAME_QUALIFIER) {
        Some(index) => (&tag[..index], &tag[index + SHORT_NAME_QUALIFIER.len()..]),
        None => (tag, ""),
    }
}

pub fn is_concrete_instance(location: &str) -> bool {
    let location = location.trim();
    is_real_instance(location)
        && matches!(
            Location::parse(split_short_name(location).0),
            Ok(Location::Instance(_))
        )
}

pub fn is_real_instance(location: &str) -> bool {
    const SENTINELS: [&str; 7] = [
        ":",
        "offline",
        "offline:offline",
        "traveling",
        "traveling:traveling",
        "private",
        "private:private",
    ];
    let location = location.trim();
    let is_local = location
        .as_bytes()
        .get(..5)
        .is_some_and(|start| start.eq_ignore_ascii_case(b"local"));
    !location.is_empty()
        && !is_local
        && !SENTINELS
            .iter()
            .any(|sentinel| location.eq_ignore_ascii_case(sentinel))
}

pub fn world_id_from_location(tag: &str) -> String {
    let trimmed = tag.trim();
    if !trimmed.starts_with("wrld_") {
        return String::new();
    }
    trimmed
        .split([':', '~'])
        .next()
        .unwrap_or_default()
        .to_string()
}

pub fn normalize_instance_type(parsed: &ParsedLocation) -> String {
    if parsed.access_type != "group" {
        return parsed.access_type.clone();
    }
    match parsed.group_access_type.as_ref() {
        Some(GroupAccessType::Members) => "groupOnly".into(),
        Some(GroupAccessType::Plus) => "groupPlus".into(),
        _ => "groupPublic".into(),
    }
}

pub fn format_display_location(
    parsed: &ParsedLocation,
    world_name: &str,
    group_name: &str,
) -> String {
    format_display_location_with_instance(parsed, world_name, group_name, false)
}

pub fn format_display_location_with_instance(
    parsed: &ParsedLocation,
    world_name: &str,
    group_name: &str,
    show_instance_id: bool,
) -> String {
    format_display_location_parts(
        parsed,
        world_name,
        group_name,
        parsed.access_type_name.as_str(),
        show_instance_id,
    )
}

pub struct DisplayLocationLabels<'a> {
    pub public: &'a str,
    pub invite: &'a str,
    pub invite_plus: &'a str,
    pub friends: &'a str,
    pub friends_plus: &'a str,
    pub group: &'a str,
    pub group_public: &'a str,
    pub group_plus: &'a str,
}

pub fn format_display_location_with_labels_and_instance(
    parsed: &ParsedLocation,
    world_name: &str,
    group_name: &str,
    labels: &DisplayLocationLabels<'_>,
    show_instance_id: bool,
) -> String {
    format_display_location_parts(
        parsed,
        world_name,
        group_name,
        access_type_label(parsed, labels),
        show_instance_id,
    )
}

pub fn access_type_label<'a>(
    parsed: &'a ParsedLocation,
    labels: &'a DisplayLocationLabels<'a>,
) -> &'a str {
    match parsed.access_type_name.as_str() {
        "public" => labels.public,
        "invite" => labels.invite,
        "invite+" => labels.invite_plus,
        "friends" => labels.friends,
        "friends+" => labels.friends_plus,
        "group" => labels.group,
        "groupPublic" => labels.group_public,
        "groupPlus" => labels.group_plus,
        _ => parsed.access_type_name.as_str(),
    }
}

pub fn launch_url(parsed: &ParsedLocation) -> String {
    if parsed.world_id.is_empty() || parsed.instance_id.is_empty() {
        return String::new();
    }
    let mut url = format!(
        "{VRCHAT_SITE_ORIGIN}/home/launch?worldId={}&instanceId={}",
        parsed.world_id, parsed.instance_id
    );
    if !parsed.short_name.is_empty() {
        url.push_str("&shortName=");
        url.push_str(&parsed.short_name);
    }
    url
}

pub fn region_label(region: &str) -> String {
    region.trim().to_ascii_uppercase()
}

fn format_display_location_parts(
    parsed: &ParsedLocation,
    world_name: &str,
    group_name: &str,
    access_type_name: &str,
    show_instance_id: bool,
) -> String {
    if parsed.is_offline {
        return "Offline".to_string();
    }
    if parsed.is_private {
        return "Private".to_string();
    }
    if parsed.is_traveling {
        return "Traveling".to_string();
    }
    let world_name = readable_location_part(world_name);
    let group_name = readable_location_part(group_name);
    let instance_suffix = if show_instance_id && !parsed.instance_name.is_empty() {
        format!(" #{}", parsed.instance_name)
    } else {
        String::new()
    };
    if !parsed.world_id.is_empty() {
        if !group_name.is_empty() {
            return format!("{world_name} {access_type_name}({group_name}){instance_suffix}")
                .trim()
                .to_string();
        }
        if !parsed.instance_id.is_empty() {
            return format!("{world_name} {access_type_name}{instance_suffix}")
                .trim()
                .to_string();
        }
    }
    world_name.to_string()
}

pub fn is_meaningful_world_name(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty() && !trimmed.starts_with("wrld_")
}

fn readable_location_part(value: &str) -> &str {
    let trimmed = value.trim();
    if trimmed == "private"
        || trimmed == "private:private"
        || trimmed.starts_with("wrld_")
        || trimmed.starts_with("grp_")
    {
        ""
    } else {
        trimmed
    }
}

#[cfg(test)]
mod tests;
