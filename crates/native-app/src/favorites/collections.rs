//! `favoritesCollectionsState.ts`: the id lists the page asks the backend
//! to hydrate, built from the remote favourites and the local groups.

use std::collections::{HashMap, HashSet};

use super::model::normalize_entity_id;
use super::Kind;
use serde_json::Value;

/// A `FavoriteRecord` of `remoteFavoritesById`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemoteFavorite {
    /// `type`: `friend`, `world`, `vrcPlusWorld` or `avatar`.
    pub type_: String,
    /// `favoriteId`: the entity's id.
    pub favorite_id: String,
    /// `tags[0]`.
    pub tag: String,
    /// `$groupKey`.
    pub group_key: String,
}

impl RemoteFavorite {
    pub fn from_value(record: &Value) -> Self {
        let text = |key: &str| record.get(key).map(normalize_entity_id).unwrap_or_default();
        let tag = record
            .get("tags")
            .and_then(Value::as_array)
            .and_then(|tags| tags.first())
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let type_ = text("type");
        let mut group_key = text("$groupKey");
        if group_key.is_empty() {
            group_key = format!("{type_}:{tag}");
        }
        Self {
            type_,
            favorite_id: text("favoriteId"),
            tag,
            group_key,
        }
    }

    fn is_world(&self) -> bool {
        self.type_ == "world" || self.type_ == "vrcPlusWorld"
    }

    /// Whether the record belongs to the page's kind.
    pub fn matches(&self, kind: Kind) -> bool {
        match kind {
            Kind::Friend => self.type_ == "friend",
            Kind::World => self.is_world(),
            Kind::Avatar => self.type_ == "avatar",
        }
    }
}

/// Pushes the trimmed `id` unless it is blank or already there.
/// Trimmed ids, each once, in the order they came.
#[derive(Default)]
struct UniqueIds {
    ids: Vec<String>,
    seen: HashSet<String>,
}

impl UniqueIds {
    fn push(&mut self, id: &str) {
        let id = id.trim();
        if !id.is_empty() && !self.seen.contains(id) {
            self.seen.insert(id.to_string());
            self.ids.push(id.to_string());
        }
    }

    fn add_groups(&mut self, by_group: &HashMap<String, Vec<String>>, order: &[String]) {
        for key in order {
            for id in by_group.get(key).into_iter().flatten() {
                self.push(id);
            }
        }
    }
}

fn sorted_keys(map: &HashMap<String, Vec<String>>) -> Vec<String> {
    let mut keys: Vec<String> = map.keys().cloned().collect();
    keys.sort();
    keys
}

/// `buildFavoriteFriendFactIds`: unique friend ids across remote and local
/// groups.
pub fn friend_fact_ids(
    kind: Kind,
    remote_by_group: &HashMap<String, Vec<String>>,
    local_by_group: &HashMap<String, Vec<String>>,
) -> Vec<String> {
    if kind != Kind::Friend {
        return Vec::new();
    }
    let mut ids = UniqueIds::default();
    ids.add_groups(remote_by_group, &sorted_keys(remote_by_group));
    ids.add_groups(local_by_group, &sorted_keys(local_by_group));
    ids.ids
}

/// `buildFavoriteAvatarDetailIds`.
pub fn avatar_detail_ids(
    kind: Kind,
    favorite_avatar_ids: &[String],
    local_by_group: &HashMap<String, Vec<String>>,
) -> Vec<String> {
    if kind != Kind::Avatar {
        return Vec::new();
    }
    let mut ids = UniqueIds::default();
    for id in favorite_avatar_ids {
        ids.push(id);
    }
    ids.add_groups(local_by_group, &sorted_keys(local_by_group));
    ids.ids
}

/// `buildFavoriteAvatarTags`: unique group tags of the avatar favourites.
pub fn avatar_tags(kind: Kind, remote: &[RemoteFavorite]) -> Vec<String> {
    if kind != Kind::Avatar {
        return Vec::new();
    }
    let mut tags: Vec<String> = Vec::new();
    for favorite in remote.iter().filter(|f| f.type_ == "avatar") {
        if !favorite.tag.is_empty() && !tags.contains(&favorite.tag) {
            tags.push(favorite.tag.clone());
        }
    }
    tags
}

/// `buildFavoriteWorldGroupTags`: the selected group's tags first, so they
/// load before the rest.
pub fn world_group_tags(
    kind: Kind,
    remote: &[RemoteFavorite],
    selected_group_key: &str,
) -> Vec<String> {
    if kind != Kind::World {
        return Vec::new();
    }
    let selected_key = selected_group_key.trim();
    let mut selected: Vec<String> = Vec::new();
    let mut rest: Vec<String> = Vec::new();
    for favorite in remote.iter().filter(|f| f.is_world()) {
        let tag = &favorite.tag;
        if tag.is_empty() || selected.contains(tag) || rest.contains(tag) {
            continue;
        }
        if favorite.group_key.trim() == selected_key {
            selected.push(tag.clone());
        } else {
            rest.push(tag.clone());
        }
    }
    selected.extend(rest);
    selected
}

/// `buildFavoriteRemoteGroupEntityIds`: the entity ids of one remote group.
/// The page asks for every group's details at once, so only the tests
/// call it.
#[cfg_attr(not(test), allow(dead_code))]
pub fn remote_group_entity_ids(
    kind: Kind,
    remote: &[RemoteFavorite],
    group_key: &str,
) -> Vec<String> {
    let group_key = group_key.trim();
    if group_key.is_empty() || kind == Kind::Friend {
        return Vec::new();
    }
    let mut ids = UniqueIds::default();
    for favorite in remote {
        if !favorite.matches(kind) || favorite.group_key.trim() != group_key {
            continue;
        }
        ids.push(&favorite.favorite_id);
    }
    ids.ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fav(type_: &str, id: &str, tag: &str, group: &str) -> RemoteFavorite {
        RemoteFavorite::from_value(&json!({
            "type": type_, "favoriteId": id, "tags": [tag], "$groupKey": group
        }))
    }

    fn map(entries: &[(&str, &[&str])]) -> HashMap<String, Vec<String>> {
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect()))
            .collect()
    }

    #[test]
    fn builds_avatar_ids_from_remote_and_local() {
        let local = map(&[("1", &[" avtr_b ", "avtr_c", ""])]);
        let ids = avatar_detail_ids(Kind::Avatar, &["avtr_a".into(), "avtr_b".into()], &local);
        assert_eq!(ids, ["avtr_a", "avtr_b", "avtr_c"]);
        assert!(avatar_detail_ids(Kind::World, &["avtr_a".into()], &local).is_empty());
    }

    #[test]
    fn builds_unique_friend_ids() {
        let remote = map(&[("friend:group_0", &["usr_a", " usr_b "])]);
        let local = map(&[("1", &["usr_b", "usr_c"])]);
        let ids = friend_fact_ids(Kind::Friend, &remote, &local);
        assert_eq!(ids, ["usr_a", "usr_b", "usr_c"]);
        assert!(friend_fact_ids(Kind::World, &remote, &local).is_empty());
    }

    #[test]
    fn builds_unique_avatar_tags_only_for_avatars() {
        let remote = vec![
            fav("avatar", "avtr_a", "avatars1", "avatar:avatars1"),
            fav("avatar", "avtr_b", " avatars1 ", "avatar:avatars1"),
            fav("avatar", "avtr_c", "avatars2", "avatar:avatars2"),
            fav("world", "wrld_a", "worlds1", "world:worlds1"),
        ];
        assert_eq!(avatar_tags(Kind::Avatar, &remote), ["avatars1", "avatars2"]);
        assert!(avatar_tags(Kind::World, &remote).is_empty());
    }

    #[test]
    fn selects_world_and_vrc_plus_ids_for_one_group() {
        let remote = vec![
            fav("world", "wrld_a", "worlds1", "world:worlds1"),
            fav(
                "vrcPlusWorld",
                "wrld_b",
                "vrcPlusWorld1",
                "vrcPlusWorld:vrcPlusWorld1",
            ),
            fav("world", "wrld_c", "worlds2", "world:worlds2"),
            fav("avatar", "avtr_a", "worlds1", "world:worlds1"),
        ];
        assert_eq!(
            remote_group_entity_ids(Kind::World, &remote, "world:worlds1"),
            ["wrld_a"]
        );
        assert_eq!(
            remote_group_entity_ids(Kind::World, &remote, " vrcPlusWorld:vrcPlusWorld1 "),
            ["wrld_b"]
        );
        assert!(remote_group_entity_ids(Kind::Friend, &remote, "world:worlds1").is_empty());
        assert!(remote_group_entity_ids(Kind::World, &remote, "").is_empty());
    }

    #[test]
    fn orders_world_group_tags_with_the_selected_group_first() {
        let remote = vec![
            fav("world", "wrld_a", "worlds1", "world:worlds1"),
            fav("world", "wrld_b", "worlds2", "world:worlds2"),
            fav("vrcPlusWorld", "wrld_c", "plus", "vrcPlusWorld:plus"),
            fav("world", "wrld_d", "worlds2", "world:worlds2"),
        ];
        assert_eq!(
            world_group_tags(Kind::World, &remote, "world:worlds2"),
            ["worlds2", "worlds1", "plus"]
        );
        assert!(world_group_tags(Kind::Avatar, &remote, "world:worlds2").is_empty());
    }

    #[test]
    fn falls_back_to_a_type_and_tag_group_key() {
        let record = RemoteFavorite::from_value(
            &json!({ "type": "world", "favoriteId": "w", "tags": ["worlds3"] }),
        );
        assert_eq!(record.group_key, "world:worlds3");
    }
}
