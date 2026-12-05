//! Direct access ("open by ID or link"): turns pasted text into what to open.
//! Handles VRChat ids, vrchat.com / vrch.at / vrc.group links, `vrchat://launch`
//! URLs and VRCX-0 relay links. Short names and group codes need a lookup,
//! which the host does (`DirectAccessTarget::InstanceShortName` and
//! `GroupShortCode`).

use serde::Serialize;
use serde_json::Value;
use url::Url;

use crate::location::parse_location;
use crate::vrchat_ids::{is_avatar_id, is_world_id};

pub const VRCX_OPEN_RELAY_ORIGIN: &str = "https://open.vrcx-0.dev";
const VRCHAT_WEB_BASE: &str = "https://vrchat.com";

/// The launch dialog to show next to the world dialog.
#[derive(Clone, Debug, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceLaunchTarget {
    /// `worldId:instanceId`
    pub location: String,
    pub short_name: String,
    pub launch_token: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DirectAccessTarget {
    #[serde(rename_all = "camelCase")]
    User { user_id: String },
    #[serde(rename_all = "camelCase")]
    Avatar { avatar_id: String },
    #[serde(rename_all = "camelCase")]
    Group {
        group_id: String,
        title: String,
        /// The group as found by a short code search, to seed the dialog.
        seed: Option<Value>,
    },
    #[serde(rename_all = "camelCase")]
    World {
        /// World id, or a full location for the world dialog.
        world_id: String,
        title: String,
        launch: Option<InstanceLaunchTarget>,
    },
    /// An 8-character instance short name; needs a lookup.
    #[serde(rename_all = "camelCase")]
    InstanceShortName { short_name: String },
    /// A group code like `ABC.1234`; needs a lookup.
    #[serde(rename_all = "camelCase")]
    GroupShortCode { short_code: String },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DirectAccessResolution {
    /// Whether the text looks openable without opening it (paste detection).
    /// Bare short names and bare 10-character ids are not offered.
    pub detected: bool,
    pub target: Option<DirectAccessTarget>,
}

impl DirectAccessResolution {
    fn found(target: DirectAccessTarget) -> Self {
        Self {
            detected: true,
            target: Some(target),
        }
    }

    fn open_only(target: DirectAccessTarget) -> Self {
        Self {
            detected: false,
            target: Some(target),
        }
    }
}

fn is_alnum(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn is_group_short_code(value: &str) -> bool {
    let Some((code, discriminator)) = value.split_once('.') else {
        return false;
    };
    (3..=6).contains(&code.len())
        && code.bytes().all(|byte| byte.is_ascii_alphanumeric())
        && discriminator.len() == 4
        && discriminator.bytes().all(|byte| byte.is_ascii_digit())
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&value[index + 1..index + 3], 16) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| value.to_string())
}

fn path_parts(url: &Url) -> Vec<&str> {
    url.path().split('/').collect()
}

fn query_value(url: &Url, key: &str) -> Option<String> {
    url.query_pairs()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.into_owned())
}

fn query_count(url: &Url, key: &str) -> usize {
    url.query_pairs().filter(|(name, _)| name == key).count()
}

fn with_short_name(tag: String, short_name: &str) -> String {
    if tag.is_empty() || short_name.is_empty() || tag.contains("&shortName=") {
        tag
    } else {
        format!("{tag}&shortName={short_name}")
    }
}

/// `https://vrchat.com/home/launch?...` and `vrchat://launch?id=...` as a
/// location tag; anything else is returned as given.
pub fn launch_url_location(input: &str) -> String {
    let trimmed = input.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("vrchat://"))
    {
        return input.to_string();
    }
    let Ok(url) = Url::parse(trimmed) else {
        return input.to_string();
    };
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let short_name = query_value(&url, "shortName").unwrap_or_default();
    let short_name = short_name.trim();
    if matches!(url.scheme(), "https" | "http")
        && (host == "vrchat.com" || host.ends_with(".vrchat.com"))
        && url.path() == "/home/launch"
    {
        let world_id = query_value(&url, "worldId").unwrap_or_default();
        let instance_id = query_value(&url, "instanceId").unwrap_or_default();
        let (world_id, instance_id) = (world_id.trim(), instance_id.trim());
        if !world_id.is_empty() && !instance_id.is_empty() {
            return with_short_name(format!("{world_id}:{instance_id}"), short_name);
        }
        return if world_id.is_empty() {
            input.to_string()
        } else {
            world_id.to_string()
        };
    }
    if url.scheme() == "vrchat" && host == "launch" {
        let launch_id = query_value(&url, "id").unwrap_or_default();
        let tag = with_short_name(launch_id.trim().to_string(), short_name);
        return if tag.is_empty() {
            input.to_string()
        } else {
            tag
        };
    }
    input.to_string()
}

fn world_location(location: &str, title: &str) -> DirectAccessTarget {
    let parsed = parse_location(&launch_url_location(location));
    let world_id = if parsed.is_real_instance && !parsed.tag.is_empty() {
        parsed.tag.clone()
    } else if !parsed.world_id.is_empty() {
        parsed.world_id.clone()
    } else {
        location.to_string()
    };
    DirectAccessTarget::World {
        world_id: world_id.trim().to_string(),
        title: title.trim().to_string(),
        launch: None,
    }
}

fn has_launch_breaking_char(value: &str) -> bool {
    value
        .chars()
        .any(|ch| ch.is_whitespace() || matches!(ch, ':' | '/' | '?' | '#' | '&'))
}

/// A world (and its instance, if any) to open: the world dialog plus the
/// launch dialog for a real instance.
pub fn instance_location(
    location: &str,
    short_name: &str,
    title: &str,
    launch_token: &str,
) -> Option<DirectAccessTarget> {
    let parsed = parse_location(&launch_url_location(location));
    if !is_world_id(&parsed.world_id) {
        return None;
    }
    let launch = (parsed.is_real_instance
        && !parsed.instance_name.is_empty()
        && !has_launch_breaking_char(&parsed.instance_id))
    .then(|| InstanceLaunchTarget {
        location: format!("{}:{}", parsed.world_id, parsed.instance_id),
        short_name: if short_name.is_empty() {
            parsed.short_name.to_string()
        } else {
            short_name.to_string()
        },
        launch_token: launch_token.to_string(),
    });
    Some(DirectAccessTarget::World {
        world_id: parsed.world_id.clone(),
        title: title.trim().to_string(),
        launch,
    })
}

fn instance_resolution(
    location: &str,
    short_name: &str,
    launch_token: &str,
) -> DirectAccessResolution {
    match instance_location(location, short_name, "", launch_token) {
        Some(target) => DirectAccessResolution::found(target),
        None => DirectAccessResolution::default(),
    }
}

fn is_control(ch: char) -> bool {
    let code = ch as u32;
    code < 32 || (127..=159).contains(&code)
}

/// `https://open.vrcx-0.dev/instance/<worldId>?instanceId=...`
fn relay_instance_link(input: &str) -> Option<(String, String, String, String)> {
    let url = Url::parse(input).ok()?;
    if url.origin().ascii_serialization() != VRCX_OPEN_RELAY_ORIGIN
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let parts = path_parts(&url);
    if parts.len() != 3 || parts[1] != "instance" {
        return None;
    }
    if query_count(&url, "instanceId") != 1
        || query_count(&url, "shortName") > 1
        || query_count(&url, "launchToken") > 1
    {
        return None;
    }
    let world_id = percent_decode(parts[2]);
    let instance_id = query_value(&url, "instanceId").unwrap_or_default();
    let short_name = query_value(&url, "shortName").unwrap_or_default();
    let launch_token = query_value(&url, "launchToken").unwrap_or_default();
    let valid = is_world_id(&world_id)
        && world_id == world_id.trim()
        && !instance_id.is_empty()
        && !has_launch_breaking_char(&instance_id)
        && !format!("{short_name}{launch_token}")
            .chars()
            .any(char::is_whitespace)
        && !format!("{instance_id}{short_name}{launch_token}")
            .chars()
            .any(is_control);
    valid.then_some((world_id, instance_id, short_name, launch_token))
}

/// `https://open.vrcx-0.dev/world/<id>` or `/avatar/<id>`
fn relay_share_link(input: &str) -> Option<DirectAccessTarget> {
    let url = Url::parse(input).ok()?;
    if url.origin().ascii_serialization() != VRCX_OPEN_RELAY_ORIGIN {
        return None;
    }
    let parts = path_parts(&url);
    if parts.len() != 3 {
        return None;
    }
    let id = parts[2].to_string();
    match parts[1] {
        "world" if is_world_id(&id) => Some(DirectAccessTarget::World {
            world_id: id,
            title: String::new(),
            launch: None,
        }),
        "avatar" if is_avatar_id(&id) => Some(DirectAccessTarget::Avatar { avatar_id: id }),
        _ => None,
    }
}

fn parse_world(raw: &str) -> Option<DirectAccessResolution> {
    let mut input = raw.trim().to_string();
    if input.is_empty() {
        return None;
    }
    if input.starts_with("/home/") {
        input = format!("{VRCHAT_WEB_BASE}{input}");
    }
    if input.starts_with("vrchat://launch") {
        return Some(instance_resolution(&input, "", "")).filter(|found| found.detected);
    }
    if is_alnum(&input, 8) {
        return Some(DirectAccessResolution::open_only(
            DirectAccessTarget::InstanceShortName { short_name: input },
        ));
    }
    if input.starts_with("https://vrch.at/") {
        let short_name = Url::parse(&input)
            .map(|url| url.path().trim_start_matches('/').to_string())
            .unwrap_or_default();
        return is_alnum(&short_name, 8).then(|| {
            DirectAccessResolution::found(DirectAccessTarget::InstanceShortName { short_name })
        });
    }
    if input.starts_with("https://vrchat.") {
        let url = Url::parse(&input).ok()?;
        let parts = path_parts(&url);
        if parts.len() >= 4 && parts[2] == "world" {
            return Some(DirectAccessResolution::found(world_location(
                &percent_decode(parts[3]),
                "",
            )));
        }
        if url.path() == "/home/launch" {
            let world_id = query_value(&url, "worldId").unwrap_or_else(|| "null".into());
            let location = match query_value(&url, "instanceId").filter(|id| !id.is_empty()) {
                Some(instance_id) => format!("{world_id}:{instance_id}"),
                None => world_id,
            };
            let short_name = query_value(&url, "shortName").unwrap_or_default();
            return Some(instance_resolution(&location, &short_name, ""))
                .filter(|found| found.detected);
        }
    }
    if input.starts_with("wrld_") || input.starts_with("wld_") || input.starts_with("o_") {
        if input.contains("&instanceId=") {
            return parse_world(&format!("{VRCHAT_WEB_BASE}/home/launch?worldId={input}"));
        }
        if input.starts_with("wrld_") {
            return Some(instance_resolution(&input, "", "")).filter(|found| found.detected);
        }
        return Some(DirectAccessResolution::found(world_location(&input, "")));
    }
    None
}

/// Parses pasted text without network lookups.
pub fn parse_direct_access(input: &str) -> DirectAccessResolution {
    let value = input.trim();
    if value.is_empty() {
        return DirectAccessResolution::default();
    }
    if let Some((world_id, instance_id, short_name, launch_token)) = relay_instance_link(value) {
        return instance_resolution(
            &format!("{world_id}:{instance_id}"),
            &short_name,
            &launch_token,
        );
    }
    if let Some(target) = relay_share_link(value) {
        return DirectAccessResolution::found(target);
    }
    if let Some(found) = parse_world(value) {
        return found;
    }
    if value.starts_with("https://vrchat.") {
        let Ok(url) = Url::parse(value) else {
            return DirectAccessResolution::default();
        };
        let parts = path_parts(&url);
        if parts.len() < 4 {
            return DirectAccessResolution::default();
        }
        let id = percent_decode(parts[3]);
        return match parts[2] {
            "user" => DirectAccessResolution::found(DirectAccessTarget::User { user_id: id }),
            "avatar" => DirectAccessResolution::found(DirectAccessTarget::Avatar { avatar_id: id }),
            "group" => DirectAccessResolution::found(DirectAccessTarget::Group {
                group_id: id,
                title: String::new(),
                seed: None,
            }),
            _ => DirectAccessResolution::default(),
        };
    }
    if let Some(short_code) = value.strip_prefix("https://vrc.group/") {
        if short_code.is_empty() {
            return DirectAccessResolution::default();
        }
        return DirectAccessResolution::found(DirectAccessTarget::GroupShortCode {
            short_code: short_code.to_string(),
        });
    }
    if is_group_short_code(value) {
        return DirectAccessResolution::found(DirectAccessTarget::GroupShortCode {
            short_code: value.to_string(),
        });
    }
    if value.starts_with("usr_") {
        return DirectAccessResolution::found(DirectAccessTarget::User {
            user_id: value.to_string(),
        });
    }
    if is_alnum(value, 10) {
        return DirectAccessResolution::open_only(DirectAccessTarget::User {
            user_id: value.to_string(),
        });
    }
    if value.starts_with("avtr_") || value.starts_with("b_") {
        return DirectAccessResolution::found(DirectAccessTarget::Avatar {
            avatar_id: value.to_string(),
        });
    }
    if value.starts_with("grp_") {
        return DirectAccessResolution::found(DirectAccessTarget::Group {
            group_id: value.to_string(),
            title: String::new(),
            seed: None,
        });
    }
    DirectAccessResolution::default()
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("").trim()
}

/// The world to open from an `instances/s/<shortName>` response.
pub fn instance_from_short_name(json: &Value, short_name: &str) -> Option<DirectAccessTarget> {
    let world = json.get("world").unwrap_or(&Value::Null);
    let location = text(json, "location");
    let location = if is_world_id(&parse_location(&launch_url_location(location)).world_id) {
        location
    } else {
        text(world, "id")
    };
    let found_short_name = text(json, "shortName");
    let title = [text(world, "name"), text(json, "worldName"), location]
        .into_iter()
        .find(|value| !value.is_empty())
        .unwrap_or("");
    instance_location(
        location,
        if found_short_name.is_empty() {
            short_name.trim()
        } else {
            found_short_name
        },
        title,
        "",
    )
}

/// The group matching `CODE.1234` in a `groups/strictsearch` response.
pub fn group_from_short_code(json: &Value, short_code: &str) -> Option<DirectAccessTarget> {
    let group = json.as_array()?.iter().find(|entry| {
        format!(
            "{}.{}",
            text(entry, "shortCode"),
            text(entry, "discriminator")
        ) == short_code
    })?;
    let group_id = text(group, "id");
    if group_id.is_empty() {
        return None;
    }
    Some(DirectAccessTarget::Group {
        group_id: group_id.to_string(),
        title: text(group, "name").to_string(),
        seed: Some(group.clone()),
    })
}

#[cfg(test)]
mod tests;
