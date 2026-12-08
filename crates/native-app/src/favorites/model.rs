//! `favoritesTypes.ts` and `favoritesItems.ts`: the page's group and item
//! views, the sort values and the search normalisation.

use std::cmp::Ordering;

use serde_json::Value;

use super::Kind;
use crate::roster::{Presence, Trust};

/// `FavoriteSource`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Remote,
    Local,
    History,
}

impl Source {
    pub fn key(self) -> &'static str {
        match self {
            Self::Remote => "remote",
            Self::Local => "local",
            Self::History => "history",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "remote" => Some(Self::Remote),
            "local" => Some(Self::Local),
            "history" => Some(Self::History),
            _ => None,
        }
    }
}

/// `FavoriteGroupView`.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupView {
    pub key: String,
    pub source: Source,
    pub label: String,
    pub name: String,
    pub type_: String,
    pub count: i64,
    pub capacity: i64,
    pub visibility: String,
}

impl GroupView {
    pub fn new(source: Source, key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            source,
            label: label.into(),
            name: String::new(),
            type_: String::new(),
            count: 0,
            capacity: 0,
            visibility: String::new(),
        }
    }
}

/// `FavoriteItem`. `seed` is `seedData` (`Value::Null` when there is none).
#[derive(Clone, Debug)]
pub struct Item {
    pub key: String,
    pub id: String,
    pub kind: Kind,
    pub source: Source,
    pub group_key: String,
    pub group_label: String,
    pub title: String,
    pub subtitle: String,
    pub author_name: String,
    pub description: String,
    pub image_small_url: String,
    pub image_url: String,
    pub seed: Value,
    pub is_unavailable: bool,
    pub is_private: bool,
    pub is_deleted: bool,
    pub is_loading_detail: bool,
    pub location: String,
    pub order_index: Option<i64>,
    pub custom_index: Option<i64>,
    pub player_count: i64,
    pub status_label: String,
    pub tags: Vec<String>,
    pub trust: Option<Trust>,
    pub traveling_to: String,
    pub is_non_friend: bool,
    /// The friend's `status` (for the dot) and presence.
    pub friend_status: String,
    pub presence: Option<Presence>,
}

impl Item {
    pub fn new(kind: Kind, source: Source, group_key: &str, id: &str) -> Self {
        Self {
            key: format!("{}:{group_key}:{id}", source.key()),
            id: id.to_string(),
            kind,
            source,
            group_key: group_key.to_string(),
            group_label: String::new(),
            title: String::new(),
            subtitle: String::new(),
            author_name: String::new(),
            description: String::new(),
            image_small_url: String::new(),
            image_url: String::new(),
            seed: Value::Null,
            is_unavailable: false,
            is_private: false,
            is_deleted: false,
            is_loading_detail: false,
            location: String::new(),
            order_index: None,
            custom_index: None,
            player_count: 0,
            status_label: String::new(),
            tags: Vec::new(),
            trust: None,
            traveling_to: String::new(),
            is_non_friend: false,
            friend_status: String::new(),
            presence: None,
        }
    }

    /// `seedData.releaseStatus`.
    pub fn release_status(&self) -> &str {
        self.seed
            .get("releaseStatus")
            .and_then(Value::as_str)
            .unwrap_or("")
    }
}

/// `FavoriteSortValue`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortValue {
    Name,
    Date,
    Players,
    Custom,
}

impl SortValue {
    pub fn key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Date => "date",
            Self::Players => "players",
            Self::Custom => "custom",
        }
    }
}

/// `normalizeFavoriteSortValue`.
pub fn normalize_sort_value(kind: Kind, value: &str) -> SortValue {
    match value.trim() {
        "name" => SortValue::Name,
        "date" => SortValue::Date,
        "custom" => SortValue::Custom,
        "players" if kind == Kind::World => SortValue::Players,
        _ => SortValue::Date,
    }
}

/// `normalizeFavoriteSearchValue`.
pub fn normalize_search_value(value: &str) -> String {
    value.trim().to_lowercase()
}

/// `normalizeFavoriteEntityId` on a JSON value.
pub fn normalize_entity_id(value: &Value) -> String {
    match value {
        Value::String(s) => s.trim().to_string(),
        Value::Null => String::new(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        other => other.to_string().trim().to_string(),
    }
}

/// `localeCompare(.., { sensitivity: 'base' })`: case-insensitive.
fn base_compare(a: &str, b: &str) -> Ordering {
    let fold = |s: &str| s.chars().flat_map(char::to_lowercase).collect::<String>();
    fold(a).cmp(&fold(b))
}

/// `sortFavoriteItems`: a stable sort, as `Array.prototype.sort`.
pub fn sort_items(items: &[Item], sort: SortValue) -> Vec<Item> {
    let mut out = items.to_vec();
    out.sort_by(|left, right| {
        if sort == SortValue::Players {
            return right.player_count.cmp(&left.player_count);
        }
        if sort == SortValue::Custom {
            let delta = left
                .custom_index
                .unwrap_or(-1)
                .cmp(&right.custom_index.unwrap_or(-1));
            if delta != Ordering::Equal {
                return delta;
            }
        }
        if matches!(sort, SortValue::Date | SortValue::Custom) {
            let delta = left
                .order_index
                .unwrap_or(i64::MAX)
                .cmp(&right.order_index.unwrap_or(i64::MAX));
            if delta != Ordering::Equal {
                return delta;
            }
        }
        base_compare(&left.title, &right.title).then_with(|| base_compare(&left.id, &right.id))
    });
    out
}

/// `favoriteGroupType`: the VRChat favourite type of a group.
pub fn group_type(kind: Kind, group_type: &str) -> String {
    match group_type {
        "avatar" | "world" | "vrcPlusWorld" | "friend" => group_type.to_string(),
        _ => kind.key().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, title: &str) -> Item {
        let mut item = Item::new(Kind::World, Source::Remote, "g", id);
        item.title = title.into();
        item
    }

    #[test]
    fn sort_value_defaults_to_date() {
        assert_eq!(
            normalize_sort_value(Kind::World, "players"),
            SortValue::Players
        );
        assert_eq!(
            normalize_sort_value(Kind::Friend, "players"),
            SortValue::Date
        );
        assert_eq!(
            normalize_sort_value(Kind::Avatar, " name "),
            SortValue::Name
        );
        assert_eq!(
            normalize_sort_value(Kind::Avatar, "custom"),
            SortValue::Custom
        );
        assert_eq!(normalize_sort_value(Kind::Avatar, "bogus"), SortValue::Date);
        assert_eq!(normalize_sort_value(Kind::Avatar, ""), SortValue::Date);
    }

    #[test]
    fn sorts_by_name_then_id() {
        let items = [item("b", "beta"), item("a2", "Alpha"), item("a1", "alpha")];
        let sorted = sort_items(&items, SortValue::Name);
        let ids: Vec<_> = sorted.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["a1", "a2", "b"]);
    }

    #[test]
    fn sorts_by_date_with_missing_last() {
        let mut first = item("a", "z");
        first.order_index = Some(1);
        let mut second = item("b", "a");
        second.order_index = Some(0);
        let third = item("c", "a");
        let sorted = sort_items(&[first, third, second], SortValue::Date);
        let ids: Vec<_> = sorted.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["b", "a", "c"]);
    }

    #[test]
    fn sorts_by_players_keeping_ties_stable() {
        let mut a = item("a", "a");
        a.player_count = 2;
        let mut b = item("b", "b");
        b.player_count = 9;
        let c = item("c", "c");
        let d = item("d", "d");
        let sorted = sort_items(&[c, a, d, b], SortValue::Players);
        let ids: Vec<_> = sorted.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["b", "a", "c", "d"]);
    }

    #[test]
    fn custom_order_puts_unindexed_first() {
        let mut a = item("a", "a");
        a.custom_index = Some(1);
        let mut b = item("b", "b");
        b.custom_index = Some(0);
        let c = item("c", "c");
        let sorted = sort_items(&[a, b, c], SortValue::Custom);
        let ids: Vec<_> = sorted.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["c", "b", "a"]);
    }

    #[test]
    fn group_type_falls_back_to_the_kind() {
        assert_eq!(group_type(Kind::World, "vrcPlusWorld"), "vrcPlusWorld");
        assert_eq!(group_type(Kind::World, ""), "world");
        assert_eq!(group_type(Kind::Friend, "x"), "friend");
        assert_eq!(group_type(Kind::Avatar, ""), "avatar");
    }

    #[test]
    fn search_value_is_trimmed_and_lowercased() {
        assert_eq!(normalize_search_value("  AbC "), "abc");
    }
}
