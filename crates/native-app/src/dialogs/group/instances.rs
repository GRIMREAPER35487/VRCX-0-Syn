//! The data half of the group dialog's Instances tab, with no drawing:
//! `groupInstanceFacts.ts` (`groupInstanceLocation`, `groupInstanceGroupId`,
//! `isOpenGroupInstance`), `useGroupDialogActiveInstances`, `groupInstances.ts`
//! (`mergeGroupInstances`) and the row helpers of `GroupInstanceRows.tsx`
//! (`getInstanceLocation`, `getInstanceUsers`, `isGroupInstanceFull`,
//! `normalizeGroupInstance`). The rows are the API's JSON records.

use serde_json::{json, Map, Value};

use crate::roster::{locale_compare, Place};

/// A user the roster says is in a live instance: the record the row shows,
/// the location it is at, and whether it counts as a friend.
pub struct PresentUser {
    pub user: Value,
    pub tag: String,
    pub is_friend: bool,
}

fn obj(v: &Value) -> Option<&Map<String, Value>> {
    v.as_object()
}

/// `String(value).trim()` for strings and numbers, else "".
fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// `firstText`: the first non-blank of the values.
fn first_text(values: &[Option<&Value>]) -> String {
    values
        .iter()
        .map(|v| text(*v))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

fn path<'a>(v: &'a Value, pointer: &str) -> Option<&'a Value> {
    v.pointer(pointer)
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.),
        Some(Value::Null) | None => false,
        Some(_) => true,
    }
}

/// `groupInstanceLocation`.
pub fn group_instance_location(instance: &Value) -> String {
    let direct = first_text(&[
        path(instance, "/location"),
        path(instance, "/instance/location"),
    ]);
    if !direct.is_empty() {
        return direct;
    }
    let world = first_text(&[
        path(instance, "/worldId"),
        path(instance, "/instance/worldId"),
    ]);
    let id = first_text(&[
        path(instance, "/instanceId"),
        path(instance, "/instance/instanceId"),
    ]);
    if !world.is_empty() && !id.is_empty() {
        format!("{world}:{id}")
    } else {
        id
    }
}

/// `groupInstanceGroupId`.
pub fn group_instance_group_id(instance: &Value) -> String {
    let parsed = Place::parse(&group_instance_location(instance)).group_id;
    let pointers = [
        "/group/groupId",
        "/group/id",
        "/instance/group/groupId",
        "/instance/group/id",
        "/groupId",
        "/group_id",
        "/instance/groupId",
        "/instance/group_id",
        "/ownerId",
        "/owner_id",
        "/instance/ownerId",
        "/instance/owner_id",
    ];
    pointers
        .iter()
        .map(|p| text(path(instance, p)))
        .chain(std::iter::once(parsed.trim().to_string()))
        .find(|id| id.starts_with("grp_"))
        .unwrap_or_default()
}

/// `isOpenGroupInstance`.
pub fn is_open_group_instance(instance: &Value) -> bool {
    path(instance, "/active") != Some(&Value::Bool(false))
        && path(instance, "/instance/active") != Some(&Value::Bool(false))
        && !truthy(path(instance, "/closedAt"))
        && !truthy(path(instance, "/instance/closedAt"))
}

/// `normalizeLocation`: a real location, else "".
pub fn normalize_location(value: &str) -> String {
    let value = value.trim();
    if value.is_empty() || value == "offline" || value == "private" {
        String::new()
    } else {
        value.to_string()
    }
}

/// `instanceLocation`: where a projected instance is.
pub fn instance_location(instance: &Value) -> String {
    let direct = normalize_location(&first_text(&[
        Some(&Value::String(group_instance_location(instance))),
        path(instance, "/tag"),
        path(instance, "/$location/tag"),
    ]));
    if !direct.is_empty() {
        return direct;
    }
    let world = first_text(&[path(instance, "/worldId"), path(instance, "/world/id")]);
    let id = first_text(&[
        path(instance, "/instanceId"),
        path(instance, "/id"),
        path(instance, "/name"),
    ]);
    if !world.is_empty() && !id.is_empty() {
        format!("{world}:{id}")
    } else {
        String::new()
    }
}

/// `useGroupDialogActiveInstances`' `rawActiveInstances`.
pub fn raw_active_instances(group_instances: &[Value], group_id: &str) -> Vec<Value> {
    group_instances
        .iter()
        .filter(|i| is_open_group_instance(i) && group_instance_group_id(i) == group_id)
        .cloned()
        .collect()
}

fn entity_rows(v: Option<&Value>) -> Vec<Value> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter(|r| r.is_object()).cloned().collect())
        .unwrap_or_default()
}

/// The first non-blank string of the values, `normalizeString`d.
fn first_string(values: &[Option<&Value>]) -> String {
    first_text(values)
}

fn user_key(user: &Value) -> String {
    first_text(&[user.get("id"), user.get("userId")])
}

/// `mergeGroupInstances`: the projected instances, with the roster's users
/// of this group put in the rows they are at, current location first, then
/// the busiest.
pub fn merge_group_instances(
    base: &[Value],
    group_id: &str,
    present: &[PresentUser],
    current_location: &str,
) -> Vec<Value> {
    let group_id = group_id.trim();
    let current_key = normalize_location(current_location);
    let mut rows: Vec<(String, Map<String, Value>)> = Vec::new();

    let ensure = |rows: &mut Vec<(String, Map<String, Value>)>, location: &str, seed: &Value| {
        let location = normalize_location(location);
        if location.is_empty() {
            return;
        }
        let parsed = Place::parse(&location);
        let embedded = seed.get("instance").filter(|v| v.is_object());
        let world = seed.get("world").filter(|v| v.is_object()).or_else(|| {
            embedded
                .and_then(|e| e.get("world"))
                .filter(|v| v.is_object())
        });
        let world_id_of = |existing: &str| {
            first_string(&[
                seed.get("worldId"),
                world.and_then(|w| w.get("id")),
                Some(&Value::String(parsed.world_id.clone())),
                Some(&Value::String(existing.to_string())),
            ])
        };
        let seed_ref = seed.get("ref").filter(|v| v.is_object());
        if let Some((_, existing)) = rows.iter_mut().find(|(k, _)| *k == location) {
            let existing_instance_id = text(existing.get("instanceId"));
            let world_id = world_id_of(&text(existing.get("worldId")));
            let instance_id = first_string(&[
                seed.get("instanceId"),
                seed.get("id"),
                Some(&Value::String(parsed.instance_id.clone())),
                Some(&Value::String(existing_instance_id)),
            ]);
            let reference = seed_ref
                .or(embedded)
                .cloned()
                .or_else(|| existing.get("ref").cloned())
                .unwrap_or(Value::Null);
            let (users, friend_count) = (
                existing.get("users").cloned(),
                existing.get("friendCount").cloned(),
            );
            // `Object.assign(existing, embedded, seed, {...})`.
            for source in [embedded, Some(seed)].into_iter().flatten() {
                if let Some(map) = obj(source) {
                    for (k, v) in map {
                        existing.insert(k.clone(), v.clone());
                    }
                }
            }
            existing.insert("worldId".into(), Value::String(world_id));
            existing.insert("instanceId".into(), Value::String(instance_id));
            existing.insert("ref".into(), reference);
            existing.insert("location".into(), Value::String(location.clone()));
            existing.insert("tag".into(), Value::String(location));
            existing.insert("users".into(), users.unwrap_or(Value::Null));
            existing.insert("friendCount".into(), friend_count.unwrap_or(Value::Null));
            return;
        }
        let instance_id = first_string(&[
            seed.get("instanceId"),
            embedded.and_then(|e| e.get("instanceId")),
            seed.get("id"),
            Some(&Value::String(parsed.instance_id.clone())),
        ]);
        let mut row = Map::new();
        for source in [embedded, Some(seed)].into_iter().flatten() {
            if let Some(map) = obj(source) {
                for (k, v) in map {
                    row.insert(k.clone(), v.clone());
                }
            }
        }
        let count = ["friendCount", "userCount"]
            .iter()
            .filter_map(|k| seed.get(*k).and_then(Value::as_f64))
            .find(|n| *n != 0.)
            .unwrap_or(0.);
        row.insert(
            "id".into(),
            Value::String(if instance_id.is_empty() {
                location.clone()
            } else {
                instance_id.clone()
            }),
        );
        row.insert("location".into(), Value::String(location.clone()));
        row.insert("tag".into(), Value::String(location.clone()));
        row.insert("worldId".into(), Value::String(world_id_of("")));
        row.insert("instanceId".into(), Value::String(instance_id));
        row.insert("users".into(), Value::Array(entity_rows(seed.get("users"))));
        row.insert("friendCount".into(), json!(count));
        row.insert(
            "ref".into(),
            seed_ref
                .or(embedded)
                .cloned()
                .unwrap_or_else(|| seed.clone()),
        );
        rows.push((location, row));
    };

    for instance in base {
        ensure(&mut rows, &instance_location(instance), instance);
    }

    for present in present {
        let user = &present.user;
        let tag = &present.tag;
        if tag.is_empty() {
            continue;
        }
        let parsed = Place::parse(tag);
        if !group_id.is_empty() && parsed.group_id != group_id {
            continue;
        }
        let user_id = user_key(user);
        let Some((_, row)) = rows.iter_mut().find(|(k, _)| k == tag) else {
            continue;
        };
        if user_id.is_empty() {
            continue;
        }
        let users = row
            .entry("users")
            .or_insert_with(|| Value::Array(Vec::new()));
        let Some(list) = users.as_array_mut() else {
            continue;
        };
        if list.iter().any(|u| user_key(u) == user_id) {
            continue;
        }
        list.push(user.clone());
        let len = list.len() as f64;
        if present.is_friend {
            let current = row
                .get("friendCount")
                .and_then(Value::as_f64)
                .filter(|n| *n != 0.)
                .unwrap_or(0.);
            row.insert("friendCount".into(), json!(current.max(len)));
        }
    }

    let mut out: Vec<Map<String, Value>> = rows
        .into_iter()
        .map(|(_, mut row)| {
            let mut users = row
                .get("users")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let name = |u: &Value| {
                let n = first_text(&[u.get("displayName"), u.get("id")]);
                n
            };
            users.sort_by(|a, b| locale_compare(&name(a), &name(b)));
            let friend_count = row
                .get("friendCount")
                .and_then(Value::as_f64)
                .filter(|n| *n != 0.)
                .unwrap_or(users.len() as f64);
            row.insert("friendCount".into(), json!(friend_count));
            row.insert("users".into(), Value::Array(users));
            row
        })
        .collect();
    let weight = |row: &Map<String, Value>| -> f64 {
        let users = row
            .get("users")
            .and_then(Value::as_array)
            .map_or(0, Vec::len) as f64;
        if users != 0. {
            return users;
        }
        row.get("ref")
            .and_then(|r| r.get("userCount"))
            .and_then(|n| match n {
                Value::Number(n) => n.as_f64(),
                Value::String(s) => s.trim().parse().ok(),
                _ => None,
            })
            .filter(|n| n.is_finite())
            .unwrap_or(0.)
    };
    out.sort_by(|left, right| {
        let is_current = |row: &Map<String, Value>| {
            !current_key.is_empty()
                && row.get("location").and_then(Value::as_str) == Some(current_key.as_str())
        };
        if is_current(left) {
            return std::cmp::Ordering::Less;
        }
        if is_current(right) {
            return std::cmp::Ordering::Greater;
        }
        weight(right).total_cmp(&weight(left))
    });
    out.into_iter().map(Value::Object).collect()
}

// ------------------------------------------------------------ Row helpers

/// `getInstanceLocation` of a dialog row.
pub fn row_location(row: &Value) -> String {
    let direct = first_text(&[
        row.get("location"),
        row.get("tag"),
        path(row, "/$location/tag"),
    ]);
    if !direct.is_empty() {
        return direct;
    }
    let world = first_text(&[row.get("worldId"), path(row, "/world/id")]);
    let id = first_text(&[row.get("instanceId"), row.get("id"), row.get("name")]);
    if !world.is_empty() && !id.is_empty() {
        format!("{world}:{id}")
    } else {
        String::new()
    }
}

/// `getInstanceTitle`.
pub fn row_title(row: &Value) -> String {
    first_text(&[
        path(row, "/world/name"),
        row.get("worldName"),
        row.get("name"),
    ])
}

/// `getInstanceOwnerId`.
pub fn row_owner_id(row: &Value) -> String {
    first_text(&[
        row.get("ownerUserId"),
        row.get("owner_user_id"),
        row.get("ownerId"),
        row.get("owner_id"),
        row.get("creatorUserId"),
        row.get("creator_user_id"),
        row.get("userId"),
        row.get("user_id"),
        path(row, "/ownerUser/id"),
        path(row, "/ownerUser/userId"),
        path(row, "/owner/id"),
        path(row, "/owner/userId"),
        path(row, "/creatorUser/id"),
        path(row, "/creatorUser/userId"),
        path(row, "/user/id"),
        path(row, "/user/userId"),
        path(row, "/$location/userId"),
        path(row, "/$location/user_id"),
    ])
}

/// `getInstanceOwnerName`.
pub fn row_owner_name(row: &Value) -> String {
    first_text(&[
        path(row, "/ownerUser/displayName"),
        path(row, "/ownerUser/username"),
        path(row, "/owner/displayName"),
        path(row, "/owner/username"),
        path(row, "/creatorUser/displayName"),
        path(row, "/creatorUser/username"),
        path(row, "/user/displayName"),
        path(row, "/user/username"),
        row.get("ownerName"),
        row.get("owner_name"),
        row.get("ownerDisplayName"),
        row.get("owner_display_name"),
    ])
}

/// `getInstanceUsers`: the first of the row's player lists that is an
/// array, else `usersById`'s values; strings and objects only.
pub fn row_users(row: &Value) -> Vec<Value> {
    let reference = row.get("ref");
    let candidates = [
        row.get("users"),
        row.get("players"),
        row.get("playerList"),
        row.get("userList"),
        reference.and_then(|r| r.get("users")),
        reference.and_then(|r| r.get("players")),
    ];
    let keep = |v: &&Value| v.is_string() || v.is_object();
    if let Some(list) = candidates.iter().flatten().find_map(|v| v.as_array()) {
        if !list.is_empty() {
            return list.iter().filter(keep).cloned().collect();
        }
    }
    row.get("usersById")
        .or_else(|| reference.and_then(|r| r.get("usersById")))
        .and_then(Value::as_object)
        .map(|m| m.values().filter(keep).cloned().collect())
        .unwrap_or_default()
}

/// `firstKnownValue`: the first value that is a finite number.
fn first_known(values: &[Option<f64>]) -> Option<f64> {
    values.iter().flatten().copied().find(|n| n.is_finite())
}

fn number(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) if !s.trim().is_empty() => s.trim().parse().ok(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

/// `playerCount` of a row.
pub fn row_player_count(row: &Value) -> Option<f64> {
    first_known(&[
        number(row.get("playerCount")),
        number(row.get("userCount")),
        number(row.get("occupants")),
        Some(row_users(row).len() as f64),
    ])
}

/// `capacity` of a row.
pub fn row_capacity(row: &Value) -> Option<f64> {
    first_known(&[
        number(row.get("capacity")),
        number(path(row, "/ref/capacity")),
        number(path(row, "/ref/world/capacity")),
        number(path(row, "/world/capacity")),
    ])
}

/// `isGroupInstanceFull`.
pub fn is_group_instance_full(row: &Value) -> bool {
    match (row_player_count(row), row_capacity(row)) {
        (Some(players), Some(capacity)) => capacity > 0. && players >= capacity,
        _ => false,
    }
}

fn is_user_id(value: &str) -> bool {
    value.starts_with("usr_")
}

/// `normalizeGroupInstance`: the record the action bar and the location
/// read.
pub fn normalize_group_instance(row: &Value, location: &str, users: &[Value]) -> Value {
    let owner_id = row_owner_id(row);
    let owner_name = if is_user_id(&owner_id) {
        row_owner_name(row)
    } else {
        String::new()
    };
    let parsed = Place::parse(location);
    let mut out: Map<String, Value> = row
        .get("ref")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(map) = row.as_object() {
        for (k, v) in map {
            out.insert(k.clone(), v.clone());
        }
    }
    let short_name = first_text(&[row.get("shortName")]);
    let short_name = if short_name.is_empty() {
        parsed.short_name.clone()
    } else {
        short_name
    };
    let launch = first_text(&[
        row.get("shortName"),
        row.get("secureName"),
        Some(&Value::String(parsed.short_name.clone())),
    ]);
    out.insert("location".into(), json!(location));
    out.insert("tag".into(), json!(location));
    out.insert("shortName".into(), json!(short_name));
    out.insert("launchToken".into(), json!(launch));
    out.insert("users".into(), Value::Array(users.to_vec()));
    let user_owner = is_user_id(&owner_id);
    out.insert(
        "creatorUserId".into(),
        json!(if user_owner { owner_id.as_str() } else { "" }),
    );
    out.insert(
        "creatorUser".into(),
        if user_owner && (!owner_id.is_empty() || !owner_name.is_empty()) {
            json!({
                "id": owner_id,
                "userId": owner_id,
                "displayName": if owner_name.is_empty() { owner_id.clone() } else { owner_name },
            })
        } else {
            Value::Null
        },
    );
    let world_name = first_text(&[
        Some(&Value::String(row_title(row))),
        row.get("worldName"),
        path(row, "/world/name"),
    ]);
    out.insert("worldName".into(), json!(world_name));
    Value::Object(out)
}

/// `GroupDialogInstancesTab`: joinable rows first (stable), the full ones
/// last, or dropped when `hide_full`.
pub fn tab_rows(instances: &[Value], hide_full: bool) -> Vec<Value> {
    let mut rows = instances.to_vec();
    rows.sort_by_key(is_group_instance_full);
    if hide_full {
        rows.retain(|i| !is_group_instance_full(i));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUP: &str = "grp_target";

    fn at(user: Value, tag: &str, friend: bool) -> PresentUser {
        PresentUser {
            user,
            tag: tag.to_string(),
            is_friend: friend,
        }
    }

    #[test]
    fn normalizes_ids_and_locations_for_group_instance_rows() {
        assert_eq!(normalize_location(" offline "), "");
        assert_eq!(normalize_location("private"), "");
        assert_eq!(normalize_location("wrld_1:2"), "wrld_1:2");
        assert_eq!(
            instance_location(&json!({
                "worldId": "wrld_fallback",
                "instanceId": "fallback~group(grp_target)"
            })),
            "wrld_fallback:fallback~group(grp_target)"
        );
    }

    #[test]
    fn enriches_projected_instances_without_creating_presence_only_rows() {
        let base = [json!({
            "id": "base",
            "location": "wrld_base:base~group(grp_target)",
            "userCount": 3,
            "users": [{ "id": "usr_existing", "displayName": "Existing" }]
        })];
        let here = "wrld_base:base~group(grp_target)";
        let current = "wrld_current:current~group(grp_target)";
        let present = [
            at(
                json!({"id": "usr_existing", "displayName": "Existing Duplicate"}),
                here,
                true,
            ),
            at(
                json!({"id": "usr_friend", "displayName": "Friend"}),
                here,
                true,
            ),
            // Traveling to the current location: no row there.
            at(
                json!({"id": "usr_traveling", "displayName": "Traveling"}),
                current,
                true,
            ),
            at(
                json!({"id": "usr_wrong_group", "displayName": "Wrong Group"}),
                "wrld_wrong:1~group(grp_other)",
                true,
            ),
            at(
                json!({"id": "usr_self", "displayName": "Self"}),
                current,
                false,
            ),
        ];
        let rows = merge_group_instances(&base, GROUP, &present, current);
        let locations: Vec<_> = rows
            .iter()
            .map(|r| r["location"].as_str().unwrap())
            .collect();
        assert_eq!(locations, vec![here]);
        let ids: Vec<_> = rows[0]["users"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| u["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["usr_existing", "usr_friend"]);
        assert_eq!(rows[0]["friendCount"], json!(3.));
    }

    #[test]
    fn sorts_non_current_rows_by_user_count_and_keeps_users_display_name_sorted() {
        let base = [
            json!({"location": "wrld_small:1~group(grp_target)",
                   "users": [{"id": "usr_z", "displayName": "Zed"}]}),
            json!({"location": "wrld_big:1~group(grp_target)",
                   "users": [{"id": "usr_b", "displayName": "Beta"},
                             {"id": "usr_a", "displayName": "Alpha"}]}),
        ];
        let rows = merge_group_instances(&base, GROUP, &[], "");
        let locations: Vec<_> = rows
            .iter()
            .map(|r| r["location"].as_str().unwrap())
            .collect();
        assert_eq!(
            locations,
            vec![
                "wrld_big:1~group(grp_target)",
                "wrld_small:1~group(grp_target)"
            ]
        );
        let names: Vec<_> = rows[0]["users"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| u["displayName"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["Alpha", "Beta"]);
    }

    #[test]
    fn the_current_location_comes_first() {
        let base = [
            json!({"location": "wrld_big:1~group(grp_target)",
                   "users": [{"id": "usr_a"}, {"id": "usr_b"}]}),
            json!({"location": "wrld_here:1~group(grp_target)"}),
        ];
        let rows = merge_group_instances(&base, GROUP, &[], "wrld_here:1~group(grp_target)");
        assert_eq!(rows[0]["location"], "wrld_here:1~group(grp_target)");
    }

    #[test]
    fn keeps_existing_users_and_counts_when_duplicate_base_instances_merge() {
        let location = "wrld_dup:1~group(grp_target)";
        let base = [
            json!({"id": "first", "location": location, "userCount": 4,
                   "users": [{"id": "usr_first", "displayName": "First"}]}),
            json!({"id": "second", "tag": location, "worldId": "wrld_dup_override",
                   "ref": {"source": "repository"},
                   "users": [{"id": "usr_second", "displayName": "Second"}]}),
        ];
        let rows = merge_group_instances(&base, GROUP, &[], "");
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row["id"], "second");
        assert_eq!(row["location"], location);
        assert_eq!(row["tag"], location);
        assert_eq!(row["worldId"], "wrld_dup_override");
        assert_eq!(row["friendCount"], json!(4.));
        assert_eq!(row["ref"], json!({"source": "repository"}));
        assert_eq!(row["users"][0]["id"], "usr_first");
        assert_eq!(row["users"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn only_open_instances_of_this_group_are_active() {
        let all = [
            json!({"location": "wrld_1:1~group(grp_target)"}),
            json!({"location": "wrld_2:1~group(grp_target)", "closedAt": "2026-01-01"}),
            json!({"location": "wrld_3:1~group(grp_other)"}),
            json!({"location": "wrld_4:1", "groupId": "grp_target", "active": false}),
        ];
        let active = raw_active_instances(&all, GROUP);
        assert_eq!(active.len(), 1);
        assert_eq!(
            group_instance_location(&active[0]),
            "wrld_1:1~group(grp_target)"
        );
    }

    #[test]
    fn treats_rooms_at_capacity_as_full() {
        let full = json!({"ref": {}, "userCount": 2, "capacity": 2});
        let open = json!({"ref": {}, "userCount": 1, "capacity": 2});
        assert!(is_group_instance_full(&full));
        assert!(!is_group_instance_full(&open));
        let rows = tab_rows(&[full.clone(), open.clone()], false);
        assert_eq!(rows, vec![open.clone(), full.clone()]);
        assert_eq!(tab_rows(&[full, open.clone()], true), vec![open]);
    }

    #[test]
    fn normalized_instances_name_their_creator_only_by_user_id() {
        let row = json!({"ownerId": "usr_me", "ownerName": "Me",
                         "location": "wrld_1:1~group(grp_target)",
                         "world": {"name": "Home"}});
        let n = normalize_group_instance(&row, "wrld_1:1~group(grp_target)", &[]);
        assert_eq!(n["creatorUserId"], "usr_me");
        assert_eq!(n["creatorUser"]["displayName"], "Me");
        assert_eq!(n["worldName"], "Home");
        let group_owned = json!({"ownerId": "grp_target"});
        let n = normalize_group_instance(&group_owned, "wrld_1:1", &[]);
        assert_eq!(n["creatorUserId"], "");
        assert!(n["creatorUser"].is_null());
    }
}
