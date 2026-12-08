//! `useWorldDialogCurrentInstance`: when the dialog is for the instance the
//! game is in, the players of that instance from the game log's player list
//! (`loadCurrentInstanceRoster`), merged into the instance's row so it shows
//! who is there before (or without) the instance record naming them.
//!
//! The owner fetch is the hook's `ownerUser` / `ownerGroup`: the instance's
//! owner, from the instance record's seed or `getUserProfile` /
//! `getGroupProfile`, kept in [`Owner`] for the row's creator.

use gpui::Context;
use serde_json::{json, Value};
use vrcx_0_application::social::VrchatGroupProfileInput;
use vrcx_0_core::vrchat_ids::is_group_id;

use super::{response_json, s, WorldDialog};

/// `ownerUser` / `ownerGroup`: the instance's owner and its record.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Owner {
    /// The instance location the owner is for.
    pub location: String,
    pub id: String,
    /// `ownerGroup` rather than `ownerUser`.
    pub is_group: bool,
    /// The user or group record (the seed, the fetched profile or the id
    /// standing in for both).
    pub profile: Value,
}

/// `CurrentInstanceRosterSnapshot`, as far as the rows use it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Live {
    /// The location the snapshot is for.
    pub location: String,
    /// `players`: user id and display name.
    pub players: Vec<(String, String)>,
    /// `context.playerCount`.
    pub player_count: Option<f64>,
}

/// Whether `target` is a concrete instance location (`isInstanceLocation`).
pub(super) fn is_instance_location(target: &str) -> bool {
    let place = crate::roster::Place::parse(target);
    place.is_real_instance && !place.world_id.is_empty() && !place.instance_id.is_empty()
}

/// `firstText`: the first non-blank text.
fn first_text<'a>(values: impl IntoIterator<Item = &'a str>) -> String {
    values
        .into_iter()
        .map(str::trim)
        .find(|v| !v.is_empty())
        .unwrap_or("")
        .to_string()
}

/// `firstRecord`: the first object at these keys of `instance`.
fn first_record(instance: &Value, keys: &[&str]) -> Option<Value> {
    keys.iter()
        .filter_map(|k| instance.get(*k))
        .find(|v| v.is_object())
        .cloned()
}

/// `groupSeed`: the value when it is a group record.
fn group_seed(value: Option<&Value>) -> Option<Value> {
    let value = value.filter(|v| v.is_object())?;
    let id = first_text([
        s(Some(value), "groupId"),
        s(Some(value), "group_id"),
        s(Some(value), "id"),
    ]);
    is_group_id(&id).then(|| value.clone())
}

/// `normalizeInstanceGroup`.
fn normalize_group(value: &Value, fallback: &str) -> Option<Value> {
    let nested = value.get("group").filter(|v| v.is_object());
    let n = |k: &str| s(nested, k);
    let v = |k: &str| s(Some(value), k);
    let own_id = Some(v("id")).filter(|id| is_group_id(id)).unwrap_or("");
    let id = first_text([
        v("groupId"),
        v("group_id"),
        n("id"),
        n("groupId"),
        n("group_id"),
        own_id,
        fallback,
    ]);
    if id.is_empty() {
        return None;
    }
    let name = first_text([
        v("name"),
        v("displayName"),
        v("display_name"),
        v("groupName"),
        v("group_name"),
        v("shortCode"),
        n("name"),
        n("displayName"),
        n("display_name"),
        &id,
    ]);
    let mut out = nested
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(object) = value.as_object() {
        out.extend(object.clone());
    }
    let pick = |a: &str, b: &str, c: &str, d: &str| first_text([v(a), v(b), n(c), n(d)]);
    out.insert("id".into(), json!(id));
    out.insert("groupId".into(), json!(id));
    out.insert(
        "displayName".into(),
        json!(first_text([v("displayName"), v("display_name"), &name])),
    );
    out.insert("name".into(), json!(name));
    out.insert(
        "iconUrl".into(),
        json!(pick("iconUrl", "icon_url", "iconUrl", "icon_url")),
    );
    out.insert(
        "thumbnailImageUrl".into(),
        json!(pick(
            "thumbnailImageUrl",
            "thumbnail_image_url",
            "thumbnailImageUrl",
            "thumbnail_image_url"
        )),
    );
    out.insert(
        "imageUrl".into(),
        json!(pick("imageUrl", "image_url", "imageUrl", "image_url")),
    );
    Some(Value::Object(out))
}

/// The owner id the hook resolves (`ownerId`): the location's user, the
/// instance record's owner fields, then its group.
fn owner_id(place: &crate::roster::Place, instance: &Value) -> String {
    let sub = |key: &str, field: &str| s(instance.get(key), field);
    let top = |key: &str| s(Some(instance), key);
    first_text([
        place.user_id.as_str(),
        top("ownerUserId"),
        top("owner_user_id"),
        top("ownerId"),
        top("owner_id"),
        top("userId"),
        top("user_id"),
        top("creatorUserId"),
        top("creator_user_id"),
        sub("ownerUser", "id"),
        sub("ownerUser", "userId"),
        sub("owner", "id"),
        sub("owner", "userId"),
        sub("creatorUser", "id"),
        sub("creatorUser", "userId"),
        sub("user", "id"),
        sub("user", "userId"),
        top("groupId"),
        top("group_id"),
        sub("group", "id"),
        place.group_id.as_str(),
    ])
}

/// The hook's instance fetch and owner resolution for `location`.
async fn resolve_owner(
    h: std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>,
    location: String,
) -> Option<Owner> {
    let place = crate::roster::Place::parse(&location);
    let instance = h
        .vrchat_remote()
        .instance_get(place.world_id.clone(), place.instance_id.clone())
        .await
        .ok()
        .and_then(|r| response_json(&r, "").ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    let id = owner_id(&place, &instance);
    if id.is_empty() {
        return None;
    }
    if is_group_id(&id) {
        let seed = first_record(&instance, &["group", "ownerGroup", "owner_group"])
            .or_else(|| group_seed(instance.get("owner")))
            .or_else(|| first_record(&instance, &["creatorGroup", "creator_group"]));
        let profile = match seed {
            Some(seed) => normalize_group(&seed, &id)?,
            None => {
                let input = VrchatGroupProfileInput {
                    group_id: id.clone(),
                    include_roles: false,
                };
                match h.groups().get(input).await {
                    Ok(r) => response_json(&r, "VRChat group request failed")
                        .unwrap_or_else(|_| json!({"id": id, "groupId": id, "name": id})),
                    Err(_) => json!({"id": id, "groupId": id, "name": id}),
                }
            }
        };
        return Some(Owner {
            location,
            id,
            is_group: true,
            profile,
        });
    }
    let profile = match first_record(&instance, &["ownerUser", "owner", "creatorUser", "user"]) {
        Some(seed) => seed,
        None => match h.vrchat_remote().user_profile(id.clone(), false).await {
            Ok(r) => response_json(&r, "VRChat user request failed")
                .unwrap_or_else(|_| json!({"id": id, "userId": id, "displayName": id})),
            Err(_) => json!({"id": id, "userId": id, "displayName": id}),
        },
    };
    Some(Owner {
        location,
        id,
        is_group: false,
        profile,
    })
}

impl WorldDialog {
    /// The instance's owner, fetched once per instance location.
    pub(super) fn refresh_owner(&mut self, cx: &mut Context<Self>) {
        if !is_instance_location(&self.target) || self.owner_requested == self.target {
            return;
        }
        self.owner_requested = self.target.clone();
        let location = self.target.clone();
        self.run(
            cx,
            move |h| resolve_owner(h, location),
            |d, owner, cx| {
                if owner.is_some() && d.owner != owner {
                    d.owner = owner;
                    cx.notify();
                }
            },
        );
    }

    /// Loads the live player list when this dialog is for the instance the
    /// running game is in, else drops it. Called when the session changes.
    pub(super) fn refresh_live(&mut self, cx: &mut Context<Self>) {
        self.refresh_owner(cx);
        let (running, current, backend) = {
            let s = self.session.read(cx);
            (
                s.game_running,
                s.current_location.clone(),
                s.backend.clone(),
            )
        };
        let live_here = running
            && is_instance_location(&self.target)
            && super::instances_tab::same_instance(&self.target, &current);
        if !live_here {
            if self.live.take().is_some() {
                cx.notify();
            }
            return;
        }
        let Some(backend) = backend else {
            return;
        };
        if self.live_loading {
            return;
        }
        self.live_loading = true;
        let target = self.target.clone();
        cx.spawn(async move |this, cx| {
            let asked = target.clone();
            let live = backend
                .call(move |h| {
                    let snapshot = h.current_player_list_snapshot(&asked);
                    Live {
                        location: asked,
                        player_count: snapshot.context.player_count.map(|n| n as f64),
                        players: snapshot
                            .players
                            .into_iter()
                            .map(|p| (p.user_id, p.display_name))
                            .collect(),
                    }
                })
                .await;
            let _ = this.update(cx, |d, cx| {
                d.live_loading = false;
                if let Some(live) = live {
                    if d.live.as_ref() != Some(&live) {
                        d.live = Some(live);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_concrete_instance_is_an_instance_location() {
        assert!(is_instance_location("wrld_1:123~region(us)"));
        assert!(!is_instance_location("wrld_1"));
        assert!(!is_instance_location("offline"));
        assert!(!is_instance_location(""));
    }
}
