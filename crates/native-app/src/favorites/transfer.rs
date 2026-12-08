//! `favoriteTransfer.ts`: the targets of a copy or move, the payload the
//! backend transfers with, and the summary of what happened.

use std::collections::HashMap;

use serde_json::{json, Value};

use super::collections::RemoteFavorite;
use super::model::{group_type, GroupView, Item, Source};
use super::Kind;

/// `FavoriteTransferMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Move,
    Copy,
}

impl Mode {
    fn key(self) -> &'static str {
        match self {
            Self::Move => "move",
            Self::Copy => "copy",
        }
    }
}

/// `FavoriteTransferItemResult`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransferResult {
    pub key: String,
    pub entity_id: String,
    pub status: String,
    pub stage: String,
    pub message: String,
}

impl TransferResult {
    pub fn from_value(value: &Value) -> Self {
        let text = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        Self {
            key: text("key"),
            entity_id: text("entityId"),
            status: text("status"),
            stage: text("stage"),
            message: text("message"),
        }
    }
}

/// `FavoriteTransferStatusSummary`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusSummary {
    pub succeeded: usize,
    pub skipped_already_present: usize,
    pub restored_to_source: usize,
    pub saved_to_local_fallback: usize,
    pub target_added_source_delete_failed: usize,
    pub failed: usize,
}

fn location(source: Source) -> &'static str {
    if source == Source::Remote {
        "remote"
    } else {
        "local"
    }
}

/// `remoteGroupName`: the group's name, or the key's last `:` part.
fn remote_group_name(group: &GroupView) -> String {
    let name = group.name.trim();
    if !name.is_empty() {
        return name.to_string();
    }
    group
        .key
        .trim()
        .rsplit(':')
        .next()
        .unwrap_or("")
        .to_string()
}

fn transfer_group_name(group: &GroupView) -> String {
    if group.source == Source::Remote {
        remote_group_name(group)
    } else {
        group.key.trim().to_string()
    }
}

/// `buildFavoriteTransferSuccessfulKeys`.
pub fn successful_keys(results: &[TransferResult]) -> Vec<String> {
    results
        .iter()
        .filter(|r| r.status != "failed" && !r.key.is_empty())
        .map(|r| r.key.clone())
        .collect()
}

/// `buildFavoriteTransferFailureDescription`.
pub fn failure_description(
    results: &[TransferResult],
    selected: &[Item],
    fallback_message: &str,
    max_items: usize,
) -> String {
    let by_key: HashMap<&str, &Item> = selected.iter().map(|i| (i.key.as_str(), i)).collect();
    results
        .iter()
        .filter(|r| r.status == "failed")
        .take(max_items)
        .map(|r| {
            let label = by_key
                .get(r.key.as_str())
                .map(|i| i.title.as_str())
                .filter(|t| !t.is_empty())
                .or(Some(r.entity_id.as_str()).filter(|t| !t.is_empty()))
                .unwrap_or(&r.key);
            let message = if r.message.is_empty() {
                fallback_message
            } else {
                &r.message
            };
            format!("{label} [{}]: {message}", r.stage)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `isFavoriteMoveTargetOverCapacity`: a capacity of zero is unlimited.
pub fn is_over_capacity(target: &GroupView, additional: i64) -> bool {
    if target.capacity <= 0 {
        return false;
    }
    target.count + additional > target.capacity
}

/// `groupFavoriteItemsBySourceGroup`: one batch per source and group, in
/// first-seen order.
pub fn group_by_source_group(items: &[Item]) -> Vec<Vec<Item>> {
    let mut order: Vec<String> = Vec::new();
    let mut buckets: HashMap<String, Vec<Item>> = HashMap::new();
    for item in items {
        let key = format!("{}:{}", item.source.key(), item.group_key);
        if !buckets.contains_key(&key) {
            order.push(key.clone());
        }
        buckets.entry(key).or_default().push(item.clone());
    }
    order
        .into_iter()
        .filter_map(|key| buckets.remove(&key))
        .collect()
}

/// `resolveFavoriteSourceGroup`: the group an item sits in, or a stand-in
/// built from the item.
pub fn resolve_source_group(
    item: &Item,
    remote_groups: &[GroupView],
    local_groups: &[GroupView],
) -> GroupView {
    let candidates = if item.source == Source::Remote {
        remote_groups
    } else {
        local_groups
    };
    if let Some(group) = candidates.iter().find(|g| g.key == item.group_key) {
        return group.clone();
    }
    let label = if item.group_label.is_empty() {
        item.group_key.clone()
    } else {
        item.group_label.clone()
    };
    GroupView::new(item.source, item.group_key.clone(), label)
}

/// `buildFavoriteTransferTargets`: every group but the current one.
pub fn transfer_targets(
    remote_groups: &[GroupView],
    local_groups: &[GroupView],
    selected_source: Source,
    selected_group_key: &str,
) -> Vec<GroupView> {
    remote_groups
        .iter()
        .chain(local_groups)
        .filter(|g| {
            g.source != Source::History
                && !(g.source == selected_source && g.key == selected_group_key)
        })
        .cloned()
        .collect()
}

/// `buildFavoriteTransferInput`: one batch for the backend.
pub fn transfer_input(
    kind: Kind,
    mode: Mode,
    source_group: &GroupView,
    target_group: &GroupView,
    selected: &[Item],
) -> Value {
    let favorite_type = if target_group.source == Source::Remote {
        json!(group_type(kind, &target_group.type_))
    } else {
        Value::Null
    };
    json!({
        "kind": kind.key(),
        "mode": mode.key(),
        "source": {
            "location": location(source_group.source),
            "group": transfer_group_name(source_group),
        },
        "target": {
            "location": location(target_group.source),
            "group": transfer_group_name(target_group),
            "favoriteType": favorite_type,
        },
        "items": selected.iter().map(|item| json!({
            "key": item.key,
            "entityId": item.id,
            "entity": item.seed,
        })).collect::<Vec<_>>(),
    })
}

/// `selectedItemsHaveOnlineFavoriteConflict`: a selected entity is already a
/// VRChat favourite somewhere other than the group it is selected from.
pub fn has_online_conflict(
    selected: &[Item],
    selected_source: Source,
    selected_group_key: &str,
    remote_by_entity: &HashMap<String, RemoteFavorite>,
) -> bool {
    selected.iter().any(|item| {
        if !remote_by_entity.contains_key(&item.id) {
            return false;
        }
        !(selected_source == Source::Remote && item.group_key == selected_group_key)
    })
}

/// `filterFavoriteTransferTargetsForOnlineUniqueness`.
pub fn filter_for_online_uniqueness(
    targets: Vec<GroupView>,
    has_online_conflict: bool,
) -> Vec<GroupView> {
    if !has_online_conflict {
        return targets;
    }
    targets
        .into_iter()
        .filter(|t| t.source != Source::Remote)
        .collect()
}

/// `buildFavoriteCopyTargets`.
pub fn copy_targets(
    remote_groups: &[GroupView],
    local_groups: &[GroupView],
    selected_source: Source,
    selected_group_key: &str,
    selected: &[Item],
    remote_by_entity: &HashMap<String, RemoteFavorite>,
) -> Vec<GroupView> {
    let base = transfer_targets(
        remote_groups,
        local_groups,
        selected_source,
        selected_group_key,
    );
    let conflict = selected_source == Source::Remote
        || has_online_conflict(
            selected,
            selected_source,
            selected_group_key,
            remote_by_entity,
        );
    filter_for_online_uniqueness(base, conflict)
}

/// `buildFavoriteMoveTargets`.
pub fn move_targets(
    remote_groups: &[GroupView],
    local_groups: &[GroupView],
    selected_source: Source,
    selected_group_key: &str,
    selected: &[Item],
    remote_by_entity: &HashMap<String, RemoteFavorite>,
) -> Vec<GroupView> {
    let base = transfer_targets(
        remote_groups,
        local_groups,
        selected_source,
        selected_group_key,
    );
    let conflict = has_online_conflict(
        selected,
        selected_source,
        selected_group_key,
        remote_by_entity,
    );
    filter_for_online_uniqueness(base, conflict)
}

/// `summarizeFavoriteTransferStatuses`.
pub fn summarize(results: &[TransferResult]) -> StatusSummary {
    let mut summary = StatusSummary::default();
    for result in results {
        match result.status.as_str() {
            "moved" | "copied" => summary.succeeded += 1,
            "skippedAlreadyPresent" => summary.skipped_already_present += 1,
            "restoredToSource" => summary.restored_to_source += 1,
            "savedToLocalFallback" => summary.saved_to_local_fallback += 1,
            "targetAddedSourceDeleteFailed" => summary.target_added_source_delete_failed += 1,
            "failed" => summary.failed += 1,
            _ => {}
        }
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(source: Source, key: &str, name: &str) -> GroupView {
        let mut g = GroupView::new(source, key, key);
        g.name = name.into();
        g
    }

    fn item(source: Source, group_key: &str, id: &str) -> Item {
        let mut item = Item::new(Kind::World, source, group_key, id);
        item.title = id.into();
        item
    }

    fn remote_groups() -> Vec<GroupView> {
        let mut g = group(Source::Remote, "world:worlds1", "worlds1");
        g.type_ = "world".into();
        vec![g, group(Source::Remote, "world:worlds2", "worlds2")]
    }

    fn local_groups() -> Vec<GroupView> {
        vec![group(Source::Local, "1", ""), group(Source::Local, "2", "")]
    }

    fn remote_map(entries: &[(&str, &str)]) -> HashMap<String, RemoteFavorite> {
        entries
            .iter()
            .map(|(id, group)| {
                (
                    id.to_string(),
                    RemoteFavorite {
                        type_: "world".into(),
                        favorite_id: id.to_string(),
                        tag: String::new(),
                        group_key: group.to_string(),
                    },
                )
            })
            .collect()
    }

    fn keys(groups: &[GroupView]) -> Vec<&str> {
        groups.iter().map(|g| g.key.as_str()).collect()
    }

    fn result(status: &str) -> TransferResult {
        TransferResult {
            status: status.into(),
            ..Default::default()
        }
    }

    #[test]
    fn move_targets_exclude_only_the_current_group() {
        let targets = transfer_targets(&remote_groups(), &local_groups(), Source::Local, "1");
        assert_eq!(keys(&targets), ["world:worlds1", "world:worlds2", "2"]);
    }

    #[test]
    fn builds_remote_to_local_payload() {
        let source = remote_groups().remove(0);
        let target = group(Source::Local, "7", "");
        let mut it = item(Source::Remote, "world:worlds1", "wrld_1");
        it.seed = json!({ "id": "wrld_1" });
        let input = transfer_input(Kind::World, Mode::Move, &source, &target, &[it]);
        assert_eq!(
            input,
            json!({
                "kind": "world",
                "mode": "move",
                "source": { "location": "remote", "group": "worlds1" },
                "target": { "location": "local", "group": "7", "favoriteType": null },
                "items": [{ "key": "remote:world:worlds1:wrld_1", "entityId": "wrld_1", "entity": { "id": "wrld_1" } }],
            })
        );
    }

    #[test]
    fn builds_local_to_remote_copy_payload() {
        let source = group(Source::Local, "7", "");
        let mut target = group(Source::Remote, "vrcPlusWorld:plus", "plus");
        target.type_ = "vrcPlusWorld".into();
        let it = item(Source::Local, "7", "wrld_1");
        let input = transfer_input(Kind::World, Mode::Copy, &source, &target, &[it]);
        assert_eq!(input["mode"], "copy");
        assert_eq!(
            input["source"],
            json!({ "location": "local", "group": "7" })
        );
        assert_eq!(
            input["target"],
            json!({ "location": "remote", "group": "plus", "favoriteType": "vrcPlusWorld" })
        );
        assert_eq!(input["items"][0]["entity"], Value::Null);
    }

    #[test]
    fn remote_group_name_falls_back_to_the_key() {
        let g = group(Source::Remote, "world:worlds9", "");
        assert_eq!(transfer_group_name(&g), "worlds9");
    }

    #[test]
    fn returns_only_successful_keys() {
        let results = vec![
            TransferResult {
                key: "a".into(),
                ..result("moved")
            },
            TransferResult {
                key: "b".into(),
                ..result("failed")
            },
            TransferResult {
                key: "c".into(),
                ..result("skippedAlreadyPresent")
            },
        ];
        assert_eq!(successful_keys(&results), ["a", "c"]);
    }

    #[test]
    fn describes_failures_with_stage_and_message() {
        let mut it = item(Source::Remote, "g", "wrld_1");
        it.title = "Hangout".into();
        let results = vec![
            TransferResult {
                key: it.key.clone(),
                entity_id: "wrld_1".into(),
                stage: "addRemote".into(),
                message: "Group full".into(),
                ..result("failed")
            },
            TransferResult {
                key: "x".into(),
                entity_id: "wrld_2".into(),
                stage: "validate".into(),
                ..result("failed")
            },
        ];
        assert_eq!(
            failure_description(&results, &[it], "Unknown error", 5),
            "Hangout [addRemote]: Group full\nwrld_2 [validate]: Unknown error"
        );
        assert_eq!(
            failure_description(&results, &[], "x", 1).lines().count(),
            1
        );
    }

    #[test]
    fn capacity_check() {
        let mut target = group(Source::Remote, "k", "n");
        target.count = 98;
        target.capacity = 100;
        assert!(!is_over_capacity(&target, 2));
        assert!(is_over_capacity(&target, 3));
        target.capacity = 0;
        assert!(!is_over_capacity(&target, 1000));
    }

    #[test]
    fn groups_selected_items_by_source_group() {
        let items = [
            item(Source::Remote, "a", "1"),
            item(Source::Local, "a", "2"),
            item(Source::Remote, "a", "3"),
            item(Source::Remote, "b", "4"),
        ];
        let batches = group_by_source_group(&items);
        let ids: Vec<Vec<&str>> = batches
            .iter()
            .map(|b| b.iter().map(|i| i.id.as_str()).collect())
            .collect();
        assert_eq!(ids, [vec!["1", "3"], vec!["2"], vec!["4"]]);
    }

    #[test]
    fn resolves_the_source_group_or_a_stand_in() {
        let groups = remote_groups();
        let it = item(Source::Remote, "world:worlds2", "w");
        assert_eq!(resolve_source_group(&it, &groups, &[]).name, "worlds2");
        let mut orphan = item(Source::Local, "99", "w");
        orphan.group_label = "Gone".into();
        let stand_in = resolve_source_group(&orphan, &groups, &local_groups());
        assert_eq!(
            (
                stand_in.key.as_str(),
                stand_in.label.as_str(),
                stand_in.source
            ),
            ("99", "Gone", Source::Local)
        );
    }

    #[test]
    fn online_conflict_rules() {
        let selected = [item(Source::Local, "1", "wrld_1")];
        assert!(!has_online_conflict(
            &selected,
            Source::Local,
            "1",
            &HashMap::new()
        ));
        let map = remote_map(&[("wrld_1", "world:worlds1")]);
        assert!(has_online_conflict(&selected, Source::Local, "1", &map));
        let in_group = [item(Source::Remote, "world:worlds1", "wrld_1")];
        assert!(!has_online_conflict(
            &in_group,
            Source::Remote,
            "world:worlds1",
            &map
        ));
    }

    #[test]
    fn copy_targets_hide_remote_groups_from_remote_selections() {
        let selected = [item(Source::Remote, "world:worlds1", "wrld_1")];
        let targets = copy_targets(
            &remote_groups(),
            &local_groups(),
            Source::Remote,
            "world:worlds1",
            &selected,
            &remote_map(&[("wrld_1", "world:worlds1")]),
        );
        assert_eq!(keys(&targets), ["1", "2"]);
    }

    #[test]
    fn copy_targets_allow_remote_for_a_plain_local_selection() {
        let selected = [item(Source::Local, "1", "wrld_1")];
        let targets = copy_targets(
            &remote_groups(),
            &local_groups(),
            Source::Local,
            "1",
            &selected,
            &HashMap::new(),
        );
        assert_eq!(keys(&targets), ["world:worlds1", "world:worlds2", "2"]);
    }

    #[test]
    fn move_targets_between_remote_groups_stay_open() {
        let selected = [item(Source::Remote, "world:worlds1", "wrld_1")];
        let targets = move_targets(
            &remote_groups(),
            &local_groups(),
            Source::Remote,
            "world:worlds1",
            &selected,
            &remote_map(&[("wrld_1", "world:worlds1")]),
        );
        assert_eq!(keys(&targets), ["world:worlds2", "1", "2"]);
    }

    #[test]
    fn move_targets_block_remote_when_already_online_elsewhere() {
        let selected = [item(Source::Local, "1", "wrld_1")];
        let targets = move_targets(
            &remote_groups(),
            &local_groups(),
            Source::Local,
            "1",
            &selected,
            &remote_map(&[("wrld_1", "world:worlds1")]),
        );
        assert_eq!(keys(&targets), ["2"]);
    }

    #[test]
    fn summarizes_statuses() {
        let summary = summarize(&[
            result("moved"),
            result("copied"),
            result("skippedAlreadyPresent"),
            result("restoredToSource"),
            result("savedToLocalFallback"),
            result("targetAddedSourceDeleteFailed"),
            result("failed"),
            result("failed"),
        ]);
        assert_eq!(
            summary,
            StatusSummary {
                succeeded: 2,
                skipped_already_present: 1,
                restored_to_source: 1,
                saved_to_local_fallback: 1,
                target_added_source_delete_failed: 1,
                failed: 2,
            }
        );
    }
}
