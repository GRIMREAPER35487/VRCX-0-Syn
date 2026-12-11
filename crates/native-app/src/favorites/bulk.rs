//! `favoriteBulkRemove.ts`, `useLocalFavoriteCustomOrder.ts`'s pure parts
//! and `shareCollectionDialogModel.ts`.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use super::model::{Item, Source};
use super::Kind;

/// `buildFavoriteBulkRemoveInput`: history entries are not favourites.
pub fn bulk_remove_input(items: &[Item], kind: Kind) -> Result<Value, String> {
    let mut batch = Vec::with_capacity(items.len());
    for item in items {
        if item.source == Source::History {
            return Err("Favorite history entries cannot be removed as favorites.".into());
        }
        let group_id = if item.source == Source::Local {
            json!(item.group_key.trim().parse::<i64>().unwrap_or(0))
        } else {
            Value::Null
        };
        batch.push(json!({
            "key": item.key,
            "source": item.source.key(),
            "entityId": item.id,
            "groupId": group_id,
        }));
    }
    Ok(json!({ "kind": kind.key(), "items": batch }))
}

/// `favoriteBulkRemoveSuccessfulKeys`: the keys the backend removed.
pub fn bulk_remove_successful_keys(result: &Value) -> HashSet<String> {
    result
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|item| item.get("state").and_then(Value::as_str) == Some("removed"))
        .filter_map(|item| item.get("key").and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

/// `moveFavoritesToEdge`: the selected ids first or last, keeping their
/// relative order.
pub fn move_to_edge(entity_ids: &[String], selected: &HashSet<String>, top: bool) -> Vec<String> {
    let (picked, rest): (Vec<String>, Vec<String>) = entity_ids
        .iter()
        .cloned()
        .partition(|id| selected.contains(id));
    if top {
        picked.into_iter().chain(rest).collect()
    } else {
        rest.into_iter().chain(picked).collect()
    }
}

/// `buildCustomOrderByGroup`: row ids per group, in backend order.
pub fn custom_order_by_group(rows: &[(i64, String)]) -> HashMap<String, Vec<String>> {
    let mut by_group: HashMap<String, Vec<String>> = HashMap::new();
    for (group_id, entity_id) in rows {
        let id = entity_id.trim();
        if id.is_empty() {
            continue;
        }
        let ids = by_group.entry(group_id.to_string()).or_default();
        if !ids.iter().any(|known| known == id) {
            ids.push(id.to_string());
        }
    }
    by_group
}

/// `SHARE_COLLECTION_CLIENT_WORLD_CAP`.
pub const SHARE_WORLD_CAP: usize = 1000;

/// `buildShareCollectionWorldIds`'s result.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ShareWorldIds {
    pub world_ids: Vec<String>,
    /// `(worldId, name)`.
    pub skipped: Vec<(String, String)>,
    pub total_world_ids: usize,
    pub truncated: bool,
}

/// `isWorldId`: `wrld_` and a UUID, in either case.
pub fn is_world_id(value: &str) -> bool {
    let Some(rest) = value.trim().strip_prefix("wrld_") else {
        return false;
    };
    let groups: Vec<&str> = rest.split('-').collect();
    let lengths = [8, 4, 4, 4, 12];
    groups.len() == lengths.len()
        && groups
            .iter()
            .zip(lengths)
            .all(|(g, n)| g.len() == n && g.chars().all(|c| c.is_ascii_hexdigit()))
}

/// `buildShareCollectionWorldIds`.
pub fn share_world_ids(items: &[Item]) -> ShareWorldIds {
    let mut seen: HashSet<String> = HashSet::new();
    let mut valid: Vec<String> = Vec::new();
    let mut skipped = Vec::new();
    for item in items {
        let id = item.id.trim().to_string();
        if !is_world_id(&id) {
            let name = item.title.trim();
            let name = if name.is_empty() {
                id.clone()
            } else {
                name.to_string()
            };
            skipped.push((id, name));
            continue;
        }
        if seen.insert(id.clone()) {
            valid.push(id);
        }
    }
    let total = valid.len();
    valid.truncate(SHARE_WORLD_CAP);
    ShareWorldIds {
        world_ids: valid,
        skipped,
        total_world_ids: total,
        truncated: total > SHARE_WORLD_CAP,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(source: Source, group_key: &str, id: &str, title: &str) -> Item {
        let mut item = Item::new(Kind::World, source, group_key, id);
        item.title = title.into();
        item
    }

    #[test]
    fn builds_one_mixed_batch() {
        let input = bulk_remove_input(
            &[
                item(Source::Local, "12", "wrld_a", ""),
                item(Source::Remote, "world:worlds1", "wrld_b", ""),
            ],
            Kind::World,
        )
        .unwrap();
        assert_eq!(
            input,
            json!({
                "kind": "world",
                "items": [
                    { "key": "local:12:wrld_a", "source": "local", "entityId": "wrld_a", "groupId": 12 },
                    { "key": "remote:world:worlds1:wrld_b", "source": "remote", "entityId": "wrld_b", "groupId": null },
                ],
            })
        );
    }

    #[test]
    fn returns_only_removed_keys() {
        let result = json!({ "items": [
            { "key": "a", "state": "removed" },
            { "key": "b", "state": "failed" },
            { "key": "c", "state": "notAttempted" },
            { "key": "d", "state": "removed" },
        ]});
        let keys = bulk_remove_successful_keys(&result);
        assert_eq!(keys, HashSet::from(["a".to_string(), "d".to_string()]));
    }

    #[test]
    fn rejects_history_entries() {
        let error = bulk_remove_input(
            &[item(Source::History, "local-history", "avtr_a", "")],
            Kind::Avatar,
        )
        .unwrap_err();
        assert_eq!(
            error,
            "Favorite history entries cannot be removed as favorites."
        );
    }

    #[test]
    fn groups_rows_by_group_in_backend_order() {
        let rows = vec![
            (2, "wrld_b".to_string()),
            (1, "wrld_a".to_string()),
            (2, String::new()),
            (2, "wrld_a".to_string()),
            (2, "wrld_b".to_string()),
        ];
        let by_group = custom_order_by_group(&rows);
        assert_eq!(by_group["2"], ["wrld_b", "wrld_a"]);
        assert_eq!(by_group["1"], ["wrld_a"]);
    }

    #[test]
    fn moves_selected_to_an_edge_keeping_order() {
        let ids: Vec<String> = ["a", "b", "c", "d"].iter().map(|s| s.to_string()).collect();
        let selected = HashSet::from(["b".to_string(), "d".to_string()]);
        assert_eq!(move_to_edge(&ids, &selected, true), ["b", "d", "a", "c"]);
        assert_eq!(move_to_edge(&ids, &selected, false), ["a", "c", "b", "d"]);
    }

    #[test]
    fn world_id_check() {
        assert!(is_world_id("wrld_00000001-1111-1111-1111-111111111111"));
        assert!(is_world_id("wrld_0000000A-1111-1111-1111-111111111111"));
        assert!(!is_world_id("legacy-world-id"));
        assert!(!is_world_id("wrld_1"));
        assert!(!is_world_id(""));
    }

    #[test]
    fn share_ids_keep_order_skip_invalid_dedupe_and_cap() {
        let id = |n: usize| format!("wrld_{n:08x}-1111-1111-1111-111111111111");
        let mut items = vec![
            item(Source::Remote, "g", &id(1), "Second"),
            item(Source::Remote, "g", "   ", "Missing ID"),
            item(Source::Remote, "g", "legacy-world-id", "Legacy ID"),
            item(Source::Remote, "g", &id(0), "First"),
            item(Source::Remote, "g", &id(1), "Second duplicate"),
        ];
        for n in 2..SHARE_WORLD_CAP + 2 {
            items.push(item(Source::Remote, "g", &id(n), ""));
        }
        let result = share_world_ids(&items);
        assert_eq!(result.world_ids.len(), SHARE_WORLD_CAP);
        assert_eq!(result.total_world_ids, SHARE_WORLD_CAP + 2);
        assert!(result.truncated);
        assert_eq!(
            result.skipped,
            [
                (String::new(), "Missing ID".to_string()),
                ("legacy-world-id".to_string(), "Legacy ID".to_string()),
            ]
        );
        assert_eq!(result.world_ids[0], id(1));
        assert_eq!(result.world_ids[1], id(0));
        assert_eq!(result.world_ids.last().unwrap(), &id(SHARE_WORLD_CAP - 1));
    }
}
