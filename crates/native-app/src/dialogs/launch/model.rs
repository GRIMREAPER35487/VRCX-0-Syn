//! The launch dialog's pure logic: the profile option
//! (`LaunchProfileOption.tsx`'s `parseLaunchProfile` and
//! `rememberLaunchProfile`), the launch arguments (`launchService.ts`'s
//! `launchVrchat`), the VRCX share link (`vrcxInstanceDeepLink`) and the
//! checks `LaunchDialogHost.tsx` makes on the instance it shows.

use vrcx_0_core::vrchat_ids::is_world_id;

use crate::roster::Place;

/// `LAUNCH_PROFILE_HISTORY_LIMIT`.
pub const PROFILE_HISTORY_LIMIT: usize = 5;
/// `DEFAULT_LAUNCH_PROFILE_INPUT`.
pub const DEFAULT_PROFILE_INPUT: &str = "1";
/// `AVATAR_SWITCH_TIMEOUT_MS`.
pub const AVATAR_SWITCH_TIMEOUT_MS: u64 = 3000;

/// `LaunchCreatedInstance` (`launchStore.ts`): the instance the world
/// dialog just created. `group` is not kept: the dialog never reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchCreatedInstance {
    pub location: String,
    pub short_name: String,
    pub secure_or_short_name: String,
    pub access_type: String,
    pub owner_id: String,
    pub group_id: String,
    pub url: String,
}

/// `parseLaunchProfile`: a whole number, else none.
pub fn parse_launch_profile(value: &str) -> Option<u64> {
    let trimmed = value.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse().ok()
}

/// `rememberLaunchProfile`: the profile first, the others after it, five at
/// most.
pub fn remember_launch_profile(history: &[String], profile: u64) -> Vec<String> {
    let value = profile.to_string();
    let mut out = vec![value.clone()];
    out.extend(history.iter().filter(|entry| **entry != value).cloned());
    out.truncate(PROFILE_HISTORY_LIMIT);
    out
}

/// A stored history, without what is not a profile number.
pub fn clean_profile_history(stored: &[serde_json::Value]) -> Vec<String> {
    stored
        .iter()
        .filter_map(|entry| entry.as_str())
        .filter(|entry| parse_launch_profile(entry).is_some())
        .map(str::to_string)
        .collect()
}

/// `LaunchProfileSettings`: one account's profile option.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct LaunchProfileSettings {
    pub open: bool,
    pub history: Vec<String>,
}

/// `LaunchProfileSettingsByAccount`: keyed by user id.
pub type LaunchProfileSettingsByAccount = std::collections::BTreeMap<String, LaunchProfileSettings>;

/// `parseLaunchProfileSettings`: what is stored under `launchProfileHistory`
/// (`getObject`). Anything but an object (the old plain history array
/// included) is nothing; entries that are not objects are skipped; `open`
/// is only `true` when it is exactly that.
pub fn parse_launch_profile_settings(value: &serde_json::Value) -> LaunchProfileSettingsByAccount {
    let Some(map) = value.as_object() else {
        return LaunchProfileSettingsByAccount::new();
    };
    map.iter()
        .filter_map(|(user_id, entry)| {
            let entry = entry.as_object()?;
            let history = entry
                .get("history")
                .and_then(serde_json::Value::as_array)
                .map(|items| clean_profile_history(items.as_slice()))
                .unwrap_or_default();
            Some((
                user_id.clone(),
                LaunchProfileSettings {
                    open: entry.get("open") == Some(&serde_json::Value::Bool(true)),
                    history,
                },
            ))
        })
        .collect()
}

/// `withoutProfileArgument`: the arguments without any `--profile=`.
pub fn without_profile_argument(launch_arguments: &str) -> String {
    launch_arguments
        .split_whitespace()
        .filter(|argument| {
            !argument
                .strip_prefix('"')
                .unwrap_or(argument)
                .starts_with("--profile=")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The argument string `launchVrchat` hands the game: the launch URL, the
/// configured arguments (without their own `--profile` when one is chosen),
/// `--profile=N` and `--no-vr`.
pub fn build_launch_arguments(
    launch_url: &str,
    configured_arguments: &str,
    profile: Option<u64>,
    desktop_mode: bool,
) -> String {
    let configured = configured_arguments.trim();
    let launch_arguments = match profile {
        None => configured.to_string(),
        Some(_) => without_profile_argument(configured),
    };
    let mut args = vec![launch_url.to_string()];
    if !launch_arguments.is_empty() {
        args.push(launch_arguments);
    }
    if let Some(profile) = profile {
        args.push(format!("--profile={profile}"));
    }
    if desktop_mode {
        args.push("--no-vr".to_string());
    }
    args.join(" ")
}

/// `URLSearchParams` serialization of one component.
fn form_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// `isVrcxInstanceLink`.
fn is_vrcx_instance_link(
    world_id: &str,
    instance_id: &str,
    short_name: &str,
    launch_token: &str,
) -> bool {
    let tokens = format!("{short_name}{launch_token}");
    is_world_id(world_id)
        && world_id == world_id.trim()
        && !instance_id.is_empty()
        && !instance_id
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, ':' | '/' | '?' | '#' | '&'))
        && !tokens.chars().any(char::is_whitespace)
        && !format!("{instance_id}{tokens}")
            .chars()
            .any(|c| (c as u32) < 32 || ((c as u32) >= 127 && (c as u32) <= 159))
}

/// `vrcxInstanceDeepLink`: the share link, or nothing for an instance it
/// cannot link.
pub fn vrcx_instance_deep_link(
    world_id: &str,
    instance_id: &str,
    short_name: &str,
    launch_token: &str,
) -> String {
    if !is_vrcx_instance_link(world_id, instance_id, short_name, launch_token) {
        return String::new();
    }
    let mut query = format!("instanceId={}", form_encode(instance_id));
    if !short_name.is_empty() {
        query.push_str(&format!("&shortName={}", form_encode(short_name)));
    }
    if !launch_token.is_empty() {
        query.push_str(&format!("&launchToken={}", form_encode(launch_token)));
    }
    format!(
        "{}/instance/{world_id}?{query}",
        vrcx_0_core::direct_access::VRCX_OPEN_RELAY_ORIGIN
    )
}

/// `canInviteCreatedInstance`.
pub fn can_invite_created(created: Option<&LaunchCreatedInstance>, current_user_id: &str) -> bool {
    let Some(created) = created else {
        return false;
    };
    let location = created.location.trim();
    if location.is_empty() {
        return false;
    }
    let parsed = Place::parse(location);
    if parsed.world_id.is_empty() || parsed.instance_id.is_empty() {
        return false;
    }
    let access_type = first_non_empty(&[created.access_type.trim(), &parsed.access_type]);
    let owner_id = first_non_empty(&[created.owner_id.trim(), &parsed.user_id]);
    if access_type == "public" || access_type == "group" {
        return true;
    }
    !owner_id.is_empty() && !current_user_id.is_empty() && owner_id == current_user_id
}

fn first_non_empty(values: &[&str]) -> String {
    values
        .iter()
        .find(|v| !v.is_empty())
        .map(|v| v.to_string())
        .unwrap_or_default()
}

/// `actionTag`: the resolved location, else the tag, else the created
/// instance's location.
pub fn action_tag(
    details_location: &str,
    details_tag: &str,
    created: Option<&LaunchCreatedInstance>,
) -> String {
    first_non_empty(&[
        details_location,
        details_tag,
        created.map(|c| c.location.trim()).unwrap_or(""),
    ])
}

/// `actionLaunchToken`.
pub fn action_launch_token(
    details_launch_token: &str,
    details_short_name: &str,
    created: Option<&LaunchCreatedInstance>,
    target_launch_token: &str,
    target_short_name: &str,
) -> String {
    first_non_empty(&[
        details_launch_token,
        details_short_name,
        created.map(|c| c.secure_or_short_name.trim()).unwrap_or(""),
        created.map(|c| c.short_name.trim()).unwrap_or(""),
        target_launch_token,
        target_short_name,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORLD: &str = "wrld_12345678-1234-1234-1234-1234567890ab";

    #[test]
    fn profile_is_a_whole_number() {
        assert_eq!(parse_launch_profile(" 2 "), Some(2));
        assert_eq!(parse_launch_profile("0"), Some(0));
        assert_eq!(parse_launch_profile(""), None);
        assert_eq!(parse_launch_profile("1.5"), None);
        assert_eq!(parse_launch_profile("-1"), None);
        assert_eq!(parse_launch_profile("a"), None);
    }

    #[test]
    fn remembered_profile_goes_first_without_duplicates() {
        let history: Vec<String> = ["1", "2", "3", "4", "5"].map(String::from).to_vec();
        assert_eq!(
            remember_launch_profile(&history, 3),
            ["3", "1", "2", "4", "5"]
        );
        assert_eq!(
            remember_launch_profile(&history, 9),
            ["9", "1", "2", "3", "4"]
        );
    }

    #[test]
    fn stored_history_keeps_only_profile_numbers() {
        let stored = vec![
            serde_json::json!("2"),
            serde_json::json!(3),
            serde_json::json!("x"),
            serde_json::json!("7"),
        ];
        assert_eq!(clean_profile_history(&stored), ["2", "7"]);
    }

    #[test]
    fn profile_settings_are_kept_per_account() {
        let stored = serde_json::json!({
            "usr_a": { "open": true, "history": ["3", 4, "x", "1"] },
            "usr_b": { "open": "yes" },
            "usr_c": ["2"],
        });
        let settings = parse_launch_profile_settings(&stored);
        assert_eq!(
            settings.get("usr_a"),
            Some(&LaunchProfileSettings {
                open: true,
                history: vec!["3".into(), "1".into()],
            })
        );
        assert_eq!(
            settings.get("usr_b"),
            Some(&LaunchProfileSettings::default())
        );
        assert!(!settings.contains_key("usr_c"));
        assert!(parse_launch_profile_settings(&serde_json::json!(["1", "2"])).is_empty());
        assert!(parse_launch_profile_settings(&serde_json::Value::Null).is_empty());
    }

    #[test]
    fn chosen_profile_replaces_the_configured_one() {
        let url = format!("vrchat://launch?id={WORLD}:1");
        assert_eq!(
            build_launch_arguments(&url, "--fps=90 \"--profile=0\"", Some(2), true),
            format!("{url} --fps=90 --profile=2 --no-vr")
        );
    }

    #[test]
    fn configured_arguments_stay_without_a_chosen_profile() {
        let url = format!("vrchat://launch?id={WORLD}:1");
        assert_eq!(
            build_launch_arguments(&url, "--profile=1", None, false),
            format!("{url} --profile=1")
        );
        assert_eq!(build_launch_arguments(&url, "", None, false), url);
    }

    #[test]
    fn deep_link_carries_the_tokens() {
        let link = vrcx_instance_deep_link(WORLD, "12345~private(usr_x)", "tok", "tok");
        assert_eq!(
            link,
            format!(
                "https://open.vrcx-0.dev/instance/{WORLD}?instanceId=12345%7Eprivate%28usr_x%29&shortName=tok&launchToken=tok"
            )
        );
        let secure = vrcx_instance_deep_link(WORLD, "1", "", "secureToken");
        assert!(secure.contains("launchToken=secureToken"));
        assert!(!secure.contains("shortName="));
    }

    #[test]
    fn deep_link_refuses_what_it_cannot_link() {
        assert_eq!(vrcx_instance_deep_link("wrld_x", "1", "", ""), "");
        assert_eq!(vrcx_instance_deep_link(WORLD, "", "", ""), "");
        assert_eq!(vrcx_instance_deep_link(WORLD, "a:b", "", ""), "");
        assert_eq!(vrcx_instance_deep_link(WORLD, "1", "a b", ""), "");
    }

    #[test]
    fn created_instance_invite_rules() {
        let mut created = LaunchCreatedInstance {
            location: format!("{WORLD}:123~hidden(usr_owner)"),
            access_type: "friends+".into(),
            owner_id: "usr_owner".into(),
            ..Default::default()
        };
        assert!(can_invite_created(Some(&created), "usr_owner"));
        assert!(!can_invite_created(Some(&created), "usr_other"));
        created.access_type = "public".into();
        assert!(can_invite_created(Some(&created), "usr_other"));
        created.location = WORLD.into();
        assert!(!can_invite_created(Some(&created), "usr_owner"));
        assert!(!can_invite_created(None, "usr_owner"));
    }

    #[test]
    fn action_values_fall_back_in_order() {
        let created = LaunchCreatedInstance {
            location: " loc ".into(),
            short_name: "short".into(),
            secure_or_short_name: "".into(),
            ..Default::default()
        };
        assert_eq!(action_tag("", "tag", Some(&created)), "tag");
        assert_eq!(action_tag("", "", Some(&created)), "loc");
        assert_eq!(
            action_launch_token("", "", Some(&created), "t", "s"),
            "short"
        );
        assert_eq!(action_launch_token("", "", None, "", "s"), "s");
        assert_eq!(action_launch_token("a", "b", None, "c", "d"), "a");
    }
}
