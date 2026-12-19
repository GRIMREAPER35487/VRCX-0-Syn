//! Changes to the signed-in user's own uploads: an avatar's name and
//! description, as the avatar details dialog saves them.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{schemars, tool, tool_router};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::server::VrcxMcpServer;

use super::common::{map_application_query_error, require_current_user_id, structured_result};

#[tool_router(router = me_edit_tool_router, vis = "pub(crate)")]
impl VrcxMcpServer {
    #[tool(
        description = "[write·account] Rename one of the signed-in user's OWN uploaded avatars and/or change its description, on the real VRChat account. Give avatarId (from get_my_avatars) and name and/or description; an empty description clears it. Only avatars the user uploaded can be changed. dry_run defaults to true and shows the before and after; confirm with the user before a real write.",
        annotations(read_only_hint = false)
    )]
    async fn update_my_avatar(
        &self,
        Parameters(input): Parameters<UpdateMyAvatarParams>,
    ) -> Result<CallToolResult, String> {
        structured_result(self.update_my_avatar_output(input).await?)
    }
}

#[derive(Clone, Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct UpdateMyAvatarParams {
    /// The avatar's id (avtr_...), from get_my_avatars.
    avatar_id: String,
    /// The new name; leave out to keep it. Cannot be blank.
    #[serde(default)]
    name: Option<String>,
    /// The new description; leave out to keep it, "" clears it.
    #[serde(default)]
    description: Option<String>,
    /// Defaults to true: only preview the change.
    #[serde(default)]
    dry_run: Option<bool>,
}

#[derive(Debug, Serialize, schemars::JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct AvatarText {
    name: String,
    description: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct UpdateMyAvatarOutput {
    avatar_id: String,
    dry_run: bool,
    /// The fields that change (or changed): name, description.
    changed: Vec<String>,
    before: AvatarText,
    after: AvatarText,
    caveats: Vec<String>,
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn avatar_text(avatar: &Value) -> AvatarText {
    AvatarText {
        name: text(avatar, "name"),
        description: text(avatar, "description"),
    }
}

fn caveats(blocked_by_setting: bool) -> Vec<String> {
    let mut caveats = vec![
        "This changes the avatar on the signed-in VRChat account only when dry_run is false."
            .into(),
    ];
    if blocked_by_setting {
        caveats.push(
            "A real write was requested but VRChat writes are disabled; enable them in VRCX-0 settings first."
                .into(),
        );
    }
    caveats
}

impl VrcxMcpServer {
    async fn update_my_avatar_output(
        &self,
        input: UpdateMyAvatarParams,
    ) -> Result<UpdateMyAvatarOutput, String> {
        require_current_user_id(&self.runtime)?;
        let avatar_id = input.avatar_id.trim().to_string();
        if !avatar_id.starts_with("avtr_") {
            return Err("update_my_avatar requires an avatarId like avtr_...".into());
        }
        let name = input.name.map(|name| name.trim().to_string());
        if name.as_deref() == Some("") {
            return Err("An avatar name cannot be blank.".into());
        }
        let description = input
            .description
            .map(|description| description.trim().to_string());
        if name.is_none() && description.is_none() {
            return Err("update_my_avatar needs a name, a description, or both.".into());
        }

        let own = &self.runtime.own_content;
        let avatars = own
            .my_avatars()
            .await
            .map_err(map_application_query_error)?;
        let current = avatars
            .iter()
            .find(|avatar| text(avatar, "id") == avatar_id)
            .ok_or_else(|| {
                format!("{avatar_id} is not one of your uploaded avatars; check get_my_avatars.")
            })?;
        let before = avatar_text(current);
        let name = name.filter(|name| *name != before.name);
        let description = description.filter(|description| *description != before.description);
        let mut changed = Vec::new();
        if name.is_some() {
            changed.push("name".to_string());
        }
        if description.is_some() {
            changed.push("description".to_string());
        }
        let after = AvatarText {
            name: name.clone().unwrap_or_else(|| before.name.clone()),
            description: description
                .clone()
                .unwrap_or_else(|| before.description.clone()),
        };

        let requested_write = !input.dry_run.unwrap_or(true);
        let writes_allowed = self.runtime.vrchat_writes_allowed();
        if changed.is_empty() || !requested_write || !writes_allowed {
            return Ok(UpdateMyAvatarOutput {
                avatar_id,
                dry_run: true,
                changed,
                before,
                after,
                caveats: caveats(requested_write && !writes_allowed),
            });
        }

        let saved = own
            .update_avatar(avatar_id.clone(), name, description)
            .await
            .map_err(|error| error.to_string())?;
        let after = if saved.is_object() {
            avatar_text(&saved)
        } else {
            after
        };
        Ok(UpdateMyAvatarOutput {
            avatar_id,
            dry_run: false,
            changed,
            before,
            after,
            caveats: Vec::new(),
        })
    }
}
