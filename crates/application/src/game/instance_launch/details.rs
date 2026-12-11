//! What the launch dialog shows for an instance, and the `vrchat://launch`
//! URL used to start the game into it. Short names come from
//! `instances/<world>:<instance>/shortName` when none was given.

use serde::Serialize;
use serde_json::Value;
use vrcx_0_core::direct_access::launch_url_location;
use vrcx_0_core::location::{is_real_instance, launch_url, parse_location, ParsedLocation};
use vrcx_0_core::text::first_non_empty_owned;
use vrcx_0_core::vrchat_endpoints::VRCHAT_API_DEFAULT_ENDPOINT;

use super::service::{build_vrc_launch_url, require_api_success, should_use_provided_launch_token};
use super::InstanceLaunchHttpClient;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceLaunchDetails {
    pub tag: String,
    /// `worldId:instanceId`, or the tag when it is not a concrete instance.
    pub location: String,
    /// vrchat.com launch page.
    pub url: String,
    /// `vrchat://launch?...` to start the game into the instance.
    pub vrc_url: String,
    pub short_name: String,
    /// Short name or secure name used to launch.
    pub launch_token: String,
    /// `https://vrch.at/<shortName>`, or empty.
    pub short_url: String,
}

fn text(json: &Value, key: &str) -> String {
    json.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

async fn fetch_short_names(
    api: &dyn InstanceLaunchHttpClient,
    parsed: &ParsedLocation,
) -> Option<Value> {
    let response = api
        .instance_short_name(
            VRCHAT_API_DEFAULT_ENDPOINT,
            &parsed.world_id,
            &parsed.instance_id,
        )
        .await;
    match response.map(|response| require_api_success(response, "VRChat instance request failed")) {
        Ok(Ok(json)) => Some(json),
        Ok(Err(error)) | Err(error) => {
            tracing::warn!("Resolving the instance short name failed: {error}");
            None
        }
    }
}

fn concrete(location: &str) -> Option<ParsedLocation> {
    let parsed = parse_location(&launch_url_location(location));
    (!parsed.world_id.is_empty() && !parsed.instance_id.is_empty()).then_some(parsed)
}

/// Token for the `vrchat://` URL: a given token for non-public instances,
/// otherwise the instance's current short (or secure) name.
async fn vrc_launch_token(
    api: &dyn InstanceLaunchHttpClient,
    parsed: &ParsedLocation,
    provided: &str,
    fetched: Option<Value>,
) -> String {
    if should_use_provided_launch_token(parsed, provided) {
        return provided.to_string();
    }
    let json = match fetched {
        Some(json) => Some(json),
        None => fetch_short_names(api, parsed).await,
    };
    match json {
        Some(json) => first_non_empty_owned([
            text(&json, "shortName").as_str(),
            text(&json, "secureName").as_str(),
            provided,
        ]),
        None => provided.to_string(),
    }
}

pub async fn resolve_vrc_launch_url(
    api: &dyn InstanceLaunchHttpClient,
    location: &str,
    short_name: &str,
) -> String {
    let location = location.trim();
    let Some(parsed) = concrete(location) else {
        return build_vrc_launch_url(location, short_name.trim());
    };
    let provided = first_non_empty_owned([short_name, parsed.short_name.as_str()]);
    let token = vrc_launch_token(api, &parsed, &provided, None).await;
    build_vrc_launch_url(
        &format!("{}:{}", parsed.world_id, parsed.instance_id),
        &token,
    )
}

pub async fn resolve_instance_launch_details(
    api: &dyn InstanceLaunchHttpClient,
    tag: &str,
    short_name: &str,
    launch_token: &str,
) -> InstanceLaunchDetails {
    let tag = tag.trim().to_string();
    let parsed = match concrete(&tag) {
        Some(parsed) if is_real_instance(&tag) => parsed,
        _ => {
            return InstanceLaunchDetails {
                location: tag.clone(),
                tag,
                ..InstanceLaunchDetails::default()
            }
        }
    };
    let mut short_name = first_non_empty_owned([short_name, parsed.short_name.as_str()]);
    let mut token = first_non_empty_owned([launch_token, short_name.as_str()]);
    let mut fetched = None;
    if token.is_empty() {
        if let Some(json) = fetch_short_names(api, &parsed).await {
            short_name = text(&json, "shortName");
            token =
                first_non_empty_owned([short_name.as_str(), text(&json, "secureName").as_str()]);
            fetched = Some(json);
        }
    }
    let location = format!("{}:{}", parsed.world_id, parsed.instance_id);
    let mut url_parsed = parsed.clone();
    url_parsed.short_name = short_name.as_str().into();
    let vrc_token = vrc_launch_token(api, &parsed, &token, fetched).await;
    InstanceLaunchDetails {
        url: launch_url(&url_parsed),
        vrc_url: build_vrc_launch_url(&location, &vrc_token),
        short_url: if short_name.is_empty() {
            String::new()
        } else {
            format!("https://vrch.at/{short_name}")
        },
        tag,
        location,
        short_name,
        launch_token: token,
    }
}
