//! `favoritesPageData.ts` and `useFavoritesViewData.ts`: the groups and
//! items the page shows, built from what the backend loaded.

use std::collections::HashMap;

use serde_json::Value;

use super::collections::RemoteFavorite;
use super::model::{
    group_type, normalize_entity_id, normalize_search_value, sort_items, GroupView, Item,
    SortValue, Source,
};
use super::Kind;
use crate::confusables::to_search_key;
use crate::entity::format::number_or_zero as number;
use crate::entity::user::image_url;
use crate::roster::Friend;

/// How far the remote details have loaded (`useFavoriteRemoteDetails`'s
/// status).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DetailsStatus {
    #[default]
    Idle,
    Running,
    Ready,
}

/// A VRChat favourite group of the baseline snapshot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemoteGroup {
    pub key: String,
    pub name: String,
    pub display_name: String,
    pub type_: String,
    pub count: i64,
    pub capacity: i64,
    pub visibility: String,
}

/// Everything the page loads from the backend.
#[derive(Clone, Debug, Default)]
pub struct FavData {
    pub remote: Vec<RemoteFavorite>,
    /// The remote groups of the page's kind.
    pub remote_groups: Vec<RemoteGroup>,
    /// `groupedFavoriteFriendIdsByGroupKey`.
    pub grouped_friend_ids: HashMap<String, Vec<String>>,
    /// `favoritesSortOrder`.
    pub sort_order: Vec<String>,
    pub favorite_world_ids: Vec<String>,
    pub favorite_avatar_ids: Vec<String>,
    /// The local groups, `(id, name)`, in their saved order.
    pub local_groups: Vec<(i64, String)>,
    /// Local group id to member ids, newest first.
    pub local_members: HashMap<String, Vec<String>>,
    /// `customOrderByGroup`.
    pub custom_order: HashMap<String, Vec<String>>,
    /// Hydrated world and avatar details by id.
    pub details: HashMap<String, Value>,
    pub availability: HashMap<String, String>,
    pub details_status: DetailsStatus,
    /// `avatarDetailFallbacksById`.
    pub avatar_fallbacks: HashMap<String, Value>,
    /// The avatar history, newest first.
    pub avatar_history: Vec<Value>,
    pub remote_ready: bool,
    /// Profiles of favourite users who are not friends, by id.
    pub fetched_users: HashMap<String, Value>,
}

fn text(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn string_array(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|v| match v {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        })
        .filter(|s| !s.is_empty())
        .collect()
}

impl FavData {
    /// Reads the baseline snapshot (`favoritesBaseline.snapshot`).
    pub fn apply_snapshot(&mut self, kind: Kind, snapshot: &Value) {
        let favorites = snapshot
            .get("remoteFavoritesById")
            .and_then(Value::as_object)
            .map(|map| map.values().map(RemoteFavorite::from_value).collect())
            .unwrap_or_default();
        self.remote = favorites;
        let groups_key = match kind {
            Kind::Friend => "favoriteFriendGroups",
            Kind::Avatar => "favoriteAvatarGroups",
            Kind::World => "favoriteWorldGroups",
        };
        self.remote_groups = snapshot
            .get(groups_key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|group| RemoteGroup {
                key: text(group, "key"),
                name: text(group, "name"),
                display_name: text(group, "displayName"),
                type_: text(group, "type"),
                count: number(group.get("count")) as i64,
                capacity: number(group.get("capacity")) as i64,
                visibility: text(group, "visibility"),
            })
            .collect();
        self.grouped_friend_ids = snapshot
            .get("groupedFavoriteFriendIdsByGroupKey")
            .and_then(Value::as_object)
            .map(|map| {
                map.iter()
                    .map(|(key, ids)| (key.clone(), string_array(Some(ids))))
                    .collect()
            })
            .unwrap_or_default();
        self.sort_order = string_array(snapshot.get("favoritesSortOrder"));
        self.favorite_world_ids = string_array(snapshot.get("favoriteWorldIds"));
        self.favorite_avatar_ids = string_array(snapshot.get("favoriteAvatarIds"));
        self.remote_ready = true;
    }

    /// The remote favourites of the page's kind by entity id
    /// (`remoteFavoritesByObjectId`).
    pub fn remote_by_entity(&self) -> HashMap<String, RemoteFavorite> {
        self.remote
            .iter()
            .map(|f| (f.favorite_id.clone(), f.clone()))
            .collect()
    }
}

/// `hasDisplayableEntityDetail`.
pub fn has_displayable_detail(value: Option<&Value>) -> bool {
    let Some(value) = value.filter(|v| v.is_object()) else {
        return false;
    };
    let non_empty = |field: &str| {
        value
            .get(field)
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
    };
    [
        "name",
        "authorName",
        "thumbnailImageUrl",
        "imageUrl",
        "description",
        "releaseStatus",
    ]
    .iter()
    .any(|f| non_empty(f))
        || value
            .get("tags")
            .and_then(Value::as_array)
            .is_some_and(|tags| !tags.is_empty())
}

/// `unavailableFavoriteDetailSubtitle`.
pub fn unavailable_subtitle(
    kind: Kind,
    is_unavailable: bool,
    is_deleted: bool,
    tr: &dyn Fn(&str) -> String,
) -> String {
    if !is_unavailable {
        return String::new();
    }
    if kind == Kind::World {
        return tr(if is_deleted {
            "view.favorites.error.world_deleted"
        } else {
            "view.favorites.error.world_details_unavailable"
        });
    }
    tr("view.favorites.error.avatar_details_unavailable")
}

/// `getFavoritesPageConfig`'s texts.
pub struct PageConfig {
    pub remote_section_title: String,
    pub local_section_title: String,
    pub local_new_group_label: String,
    pub search_placeholder: String,
}

pub fn page_config(kind: Kind, tr: &dyn Fn(&str) -> String) -> PageConfig {
    let (remote, local, new_group, search) = match kind {
        Kind::Avatar => (
            "view.favorite.avatars.vrchat_favorites",
            "view.favorite.avatars.local_favorites",
            "view.favorite.avatars.new_group",
            "view.favorite.avatars.search",
        ),
        Kind::World => (
            "view.favorite.worlds.vrchat_favorites",
            "view.favorite.worlds.local_favorites",
            "view.favorite.worlds.new_group",
            "view.favorite.worlds.search",
        ),
        Kind::Friend => (
            "dialog.favorite.vrchat_favorites",
            "dialog.favorite.local_favorites",
            "view.favorite.worlds.new_group",
            "common.actions.search",
        ),
    };
    PageConfig {
        remote_section_title: tr(remote),
        local_section_title: tr(local),
        local_new_group_label: tr(new_group),
        search_placeholder: tr(search),
    }
}

/// `buildRemoteFavoriteGroups`.
pub fn remote_group_views(kind: Kind, groups: &[RemoteGroup]) -> Vec<GroupView> {
    groups
        .iter()
        .map(|group| {
            let name = if !group.name.is_empty() {
                group.name.clone()
            } else {
                group.key.rsplit(':').next().unwrap_or("").to_string()
            };
            let label = [&group.display_name, &group.name, &group.key]
                .into_iter()
                .find(|s| !s.is_empty())
                .cloned()
                .unwrap_or_default();
            let mut view = GroupView::new(Source::Remote, group.key.clone(), label);
            view.name = name;
            view.type_ = if group.type_.is_empty() {
                group_type(kind, &group.type_)
            } else {
                group.type_.clone()
            };
            view.count = group.count;
            view.capacity = group.capacity;
            view.visibility = group.visibility.clone();
            view
        })
        .collect()
}

/// `buildLocalFavoriteGroups`.
pub fn local_group_views(
    groups: &[(i64, String)],
    members: &HashMap<String, Vec<String>>,
) -> Vec<GroupView> {
    groups
        .iter()
        .map(|(id, name)| {
            let key = id.to_string();
            let mut view = GroupView::new(Source::Local, key.clone(), name.clone());
            view.count = members.get(&key).map_or(0, Vec::len) as i64;
            view
        })
        .collect()
}

/// `buildFavoriteAvatarHistoryGroups`.
pub fn history_group_views(
    kind: Kind,
    history_len: usize,
    tr: &dyn Fn(&str) -> String,
) -> Vec<GroupView> {
    if kind != Kind::Avatar {
        return Vec::new();
    }
    let mut group = GroupView::new(
        Source::History,
        "local-history",
        tr("view.favorite.avatars.local_history"),
    );
    group.count = history_len as i64;
    group.capacity = 100;
    vec![group]
}

fn with_custom_index(items: &mut [Item], custom_order: Option<&Vec<String>>) {
    let Some(order) = custom_order.filter(|o| !o.is_empty()) else {
        return;
    };
    for item in items {
        if let Some(index) = order.iter().position(|id| *id == item.id) {
            item.custom_index = Some(index as i64);
        }
    }
}

/// What `buildFriendFavoriteItem` and the entity builders read.
pub struct Ctx<'a> {
    pub kind: Kind,
    pub friends: &'a HashMap<String, Friend>,
    pub endpoint: &'a str,
    /// Profiles fetched for favourite users who are not friends.
    pub users: &'a HashMap<String, Value>,
    pub tr: &'a dyn Fn(&str) -> String,
}

fn image_pair(detail: Option<&Value>, endpoint: &str) -> (String, String) {
    let field = |name: &str| {
        detail
            .and_then(|d| d.get(name))
            .and_then(Value::as_str)
            .unwrap_or("")
    };
    let large = image_url(field("imageUrl"), 256, endpoint);
    let thumbnail = image_url(field("thumbnailImageUrl"), 256, endpoint);
    let image = if large.is_empty() {
        thumbnail.clone()
    } else {
        large.clone()
    };
    let small_source = if thumbnail.is_empty() {
        &large
    } else {
        &thumbnail
    };
    let small = if small_source.is_empty() {
        String::new()
    } else {
        image_url(small_source, 128, endpoint)
    };
    (image, small)
}

/// `favoriteSeedData`: the detail with its display fields as strings.
fn seed_data(detail: Option<&Value>) -> Value {
    detail.cloned().unwrap_or(Value::Null)
}

fn default_title(kind: Kind, tr: &dyn Fn(&str) -> String) -> String {
    tr(if kind == Kind::World {
        "view.favorites.empty.world_fallback"
    } else {
        "view.favorites.empty.avatar_fallback"
    })
}

/// The detail's name, or the kind's fallback title when it has none.
fn detail_title(detail: Option<&Value>, ctx: &Ctx) -> String {
    detail
        .map(|d| text(d, "name"))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| default_title(ctx.kind, ctx.tr))
}

fn friend_item(
    ctx: &Ctx,
    source: Source,
    group_key: &str,
    group_label: &str,
    friend_id: &str,
    index: usize,
    sort_index: Option<&HashMap<&str, usize>>,
) -> Item {
    let id = friend_id.trim();
    let friend = ctx.friends.get(id);
    let is_non_friend = friend.is_none();
    let mut item = Item::new(ctx.kind, source, group_key, id);
    item.group_label = group_label.to_string();
    item.title = friend
        .map(|f| {
            if f.display_name.is_empty() {
                f.username.clone()
            } else {
                f.display_name.clone()
            }
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| (ctx.tr)("view.favorites.empty.user_fallback"));
    item.is_non_friend = is_non_friend;
    if let Some(friend) = friend {
        let location = friend.presence.location_tag(true, false);
        item.subtitle = if !location.is_empty() && location != "offline" {
            location.clone()
        } else {
            friend.status_description.clone()
        };
        item.location = location;
        item.traveling_to = friend.presence.traveling_tag();
        item.image_url = image_url(&friend.icon_url, 64, ctx.endpoint);
        item.status_label = match friend.presence.section() {
            crate::roster::Section::Online => "online",
            crate::roster::Section::Active => "active",
            crate::roster::Section::Offline => "offline",
        }
        .to_string();
        item.friend_status = friend.status.clone();
        item.presence = Some(friend.presence.clone());
        item.trust = Some(friend.trust);
    } else {
        item.subtitle = (ctx.tr)("view.favorites.description.not_friend");
        item.status_label = "offline".into();
        if let Some(profile) = ctx.users.get(id) {
            let name = text(profile, "displayName");
            if !name.is_empty() {
                item.title = name;
            }
            let icon = [
                "userIcon",
                "profilePicOverride",
                "currentAvatarThumbnailImageUrl",
            ]
            .iter()
            .map(|key| text(profile, key))
            .find(|url| !url.is_empty())
            .unwrap_or_default();
            item.image_url = image_url(&icon, 64, ctx.endpoint);
        }
    }
    item.order_index = Some(
        sort_index
            .and_then(|map| map.get(id).copied())
            .unwrap_or(index) as i64,
    );
    item
}

/// `buildFavoriteRemoteItemsByGroup`.
pub fn remote_items_by_group(
    ctx: &Ctx,
    data: &FavData,
    groups: &[GroupView],
    sort: SortValue,
) -> HashMap<String, Vec<Item>> {
    let mut by_group: HashMap<String, Vec<Item>> =
        groups.iter().map(|g| (g.key.clone(), Vec::new())).collect();
    let sort_index: HashMap<&str, usize> = data
        .sort_order
        .iter()
        .enumerate()
        .map(|(position, id)| (id.as_str(), position))
        .collect();
    let label_of: HashMap<&str, &str> = groups
        .iter()
        .map(|g| (g.key.as_str(), g.label.as_str()))
        .collect();

    if ctx.kind == Kind::Friend {
        for group in groups {
            let ids = data
                .grouped_friend_ids
                .get(&group.key)
                .map_or(&[][..], Vec::as_slice);
            let items: Vec<Item> = ids
                .iter()
                .enumerate()
                .map(|(index, id)| {
                    friend_item(
                        ctx,
                        Source::Remote,
                        &group.key,
                        &group.label,
                        id,
                        index,
                        Some(&sort_index),
                    )
                })
                .collect();
            by_group.insert(group.key.clone(), sort_items(&items, sort));
        }
        return by_group;
    }

    let ready = data.details_status == DetailsStatus::Ready;
    for favorite in data.remote.iter().filter(|f| f.matches(ctx.kind)) {
        let favorite_id = favorite.favorite_id.trim();
        let group_key = favorite.group_key.as_str();
        if favorite_id.is_empty() || group_key.is_empty() || !by_group.contains_key(group_key) {
            continue;
        }
        let detail = data.details.get(favorite_id);
        let displayable = has_displayable_detail(detail);
        let (live, fallback): (Option<&Value>, Option<&Value>) = if ctx.kind == Kind::World {
            (detail.filter(|_| displayable), None)
        } else {
            let hidden = displayable
                && detail
                    .and_then(|d| d.get("releaseStatus"))
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.eq_ignore_ascii_case("hidden"));
            let live = detail.filter(|_| displayable && !hidden);
            let candidates = [
                detail.filter(|_| hidden),
                data.avatar_fallbacks.get(favorite_id),
            ];
            let fallback = candidates
                .into_iter()
                .flatten()
                .find(|c| has_displayable_detail(Some(c)));
            (live, fallback)
        };
        let display = live.or(fallback);
        let used_fallback = live.is_none() && display.is_some();
        let availability = if ctx.kind == Kind::World {
            data.availability.get(favorite_id).map(String::as_str)
        } else {
            None
        };
        let is_deleted = availability == Some("deleted");
        let is_unavailable = ready && display.is_none();
        let release_private = display
            .and_then(|d| d.get("releaseStatus"))
            .and_then(Value::as_str)
            == Some("private");
        let is_private = if ctx.kind == Kind::World {
            !is_deleted
                && (release_private
                    || availability == Some("private")
                    || availability == Some("unverified"))
        } else {
            release_private || used_fallback
        };
        let is_loading = display.is_none() && !is_unavailable && !is_deleted;
        let author = display.map(|d| text(d, "authorName")).unwrap_or_default();
        let (image, small) = image_pair(display, ctx.endpoint);

        let mut item = Item::new(ctx.kind, Source::Remote, group_key, favorite_id);
        item.group_label = label_of
            .get(group_key)
            .filter(|l| !l.is_empty())
            .map(|l| l.to_string())
            .unwrap_or_else(|| (ctx.tr)("view.favorites.empty.favorites_fallback"));
        item.title = if is_loading {
            String::new()
        } else {
            detail_title(display, ctx)
        };
        item.subtitle = if is_loading {
            String::new()
        } else if !author.is_empty() {
            author.clone()
        } else {
            unavailable_subtitle(ctx.kind, is_unavailable, is_deleted, ctx.tr)
        };
        item.author_name = author;
        item.description = display.map(|d| text(d, "description")).unwrap_or_default();
        item.seed = seed_data(display);
        item.image_url = image;
        item.image_small_url = small;
        item.is_private = is_private;
        item.is_deleted = is_deleted;
        item.is_unavailable = is_unavailable;
        item.is_loading_detail = is_loading;
        item.tags = string_array(display.and_then(|d| d.get("tags")));
        item.player_count = number(display.and_then(|d| d.get("occupants"))) as i64;
        item.order_index = Some(
            sort_index
                .get(favorite_id)
                .map_or(9_007_199_254_740_991, |p| *p as i64),
        );
        by_group
            .entry(group_key.to_string())
            .or_default()
            .push(item);
    }

    for items in by_group.values_mut() {
        *items = sort_items(items, sort);
    }
    by_group
}

/// `buildFavoriteLocalItemsByGroup`.
pub fn local_items_by_group(
    ctx: &Ctx,
    data: &FavData,
    groups: &[GroupView],
    sort: SortValue,
) -> HashMap<String, Vec<Item>> {
    let mut by_group = HashMap::new();
    for group in groups {
        let ids = data
            .local_members
            .get(&group.key)
            .map_or(&[][..], Vec::as_slice);
        let mut items: Vec<Item> = if ctx.kind == Kind::Friend {
            ids.iter()
                .enumerate()
                .map(|(index, id)| {
                    friend_item(
                        ctx,
                        Source::Local,
                        &group.key,
                        &group.label,
                        id,
                        index,
                        None,
                    )
                })
                .collect()
        } else {
            ids.iter()
                .enumerate()
                .map(|(index, entity_id)| {
                    let id = entity_id.trim();
                    let detail = if ctx.kind == Kind::Avatar {
                        // The cache's copy, else what VRChat sent before the
                        // avatar was moved here.
                        data.avatar_fallbacks
                            .get(id)
                            .or_else(|| data.details.get(id))
                    } else {
                        data.details.get(id)
                    };
                    let loading =
                        !has_displayable_detail(detail) && !data.availability.contains_key(id);
                    let (image, small) = image_pair(detail, ctx.endpoint);
                    let mut item = Item::new(ctx.kind, Source::Local, &group.key, id);
                    item.group_label = group.label.clone();
                    item.title = if loading {
                        String::new()
                    } else {
                        detail_title(detail, ctx)
                    };
                    let author = detail.map(|d| text(d, "authorName")).unwrap_or_default();
                    item.subtitle = author.clone();
                    item.author_name = author;
                    item.description = detail.map(|d| text(d, "description")).unwrap_or_default();
                    item.seed = seed_data(detail);
                    item.image_url = image;
                    item.image_small_url = small;
                    item.is_private = detail
                        .and_then(|d| d.get("releaseStatus"))
                        .and_then(Value::as_str)
                        == Some("private");
                    item.is_loading_detail = loading;
                    item.tags = string_array(detail.and_then(|d| d.get("tags")));
                    item.player_count = number(detail.and_then(|d| d.get("occupants"))) as i64;
                    item.order_index = Some(index as i64);
                    item
                })
                .collect()
        };
        with_custom_index(&mut items, data.custom_order.get(&group.key));
        by_group.insert(group.key.clone(), sort_items(&items, sort));
    }
    by_group
}

/// `buildFavoriteAvatarHistoryItems`.
pub fn avatar_history_items(ctx: &Ctx, data: &FavData) -> Vec<Item> {
    if ctx.kind != Kind::Avatar {
        return Vec::new();
    }
    let label = (ctx.tr)("view.favorite.avatars.local_history");
    data.avatar_history
        .iter()
        .enumerate()
        .map(|(index, detail)| {
            let id = detail
                .get("id")
                .map(normalize_entity_id)
                .unwrap_or_default();
            let (image, small) = image_pair(Some(detail), ctx.endpoint);
            let mut item = Item::new(Kind::Avatar, Source::History, "local-history", &id);
            if id.is_empty() {
                item.key = format!("history:local-history:{index}");
            }
            item.group_label = label.clone();
            let name = text(detail, "name");
            item.title = if name.is_empty() {
                (ctx.tr)("view.favorites.empty.avatar_fallback")
            } else {
                name
            };
            let author = text(detail, "authorName");
            item.subtitle = author.clone();
            item.author_name = author;
            item.description = text(detail, "description");
            item.seed = detail.clone();
            item.image_url = image;
            item.image_small_url = small;
            item.is_private = text(detail, "releaseStatus") == "private";
            item.tags = string_array(detail.get("tags"));
            item.order_index = Some(index as i64);
            item
        })
        .collect()
}

/// The page's groups and items (`useFavoritesViewData`).
#[derive(Clone, Debug, Default)]
pub struct View {
    pub remote_groups: Vec<GroupView>,
    pub local_groups: Vec<GroupView>,
    pub history_groups: Vec<GroupView>,
    pub remote_items: HashMap<String, Vec<Item>>,
    pub local_items: HashMap<String, Vec<Item>>,
    pub history_items: Vec<Item>,
    /// Remote then local items, in group order.
    pub all_items: Vec<Item>,
}

/// Builds the view of `data` for `kind`.
pub fn build_view(ctx: &Ctx, data: &FavData, sort: SortValue) -> View {
    let remote_groups = remote_group_views(ctx.kind, &data.remote_groups);
    let local_groups = local_group_views(&data.local_groups, &data.local_members);
    let history_groups = history_group_views(ctx.kind, data.avatar_history.len(), ctx.tr);
    let remote_items = remote_items_by_group(ctx, data, &remote_groups, sort);
    let local_items = local_items_by_group(ctx, data, &local_groups, sort);
    let history_items = avatar_history_items(ctx, data);
    let all_items = remote_groups
        .iter()
        .filter_map(|g| remote_items.get(&g.key))
        .chain(local_groups.iter().filter_map(|g| local_items.get(&g.key)))
        .flatten()
        .cloned()
        .collect();
    View {
        remote_groups,
        local_groups,
        history_groups,
        remote_items,
        local_items,
        history_items,
        all_items,
    }
}

impl View {
    /// The groups of a source.
    pub fn groups(&self, source: Source) -> &[GroupView] {
        match source {
            Source::Remote => &self.remote_groups,
            Source::Local => &self.local_groups,
            Source::History => &self.history_groups,
        }
    }

    /// `selectedGroup`.
    pub fn selected_group(&self, source: Source, key: &str) -> Option<&GroupView> {
        self.groups(source).iter().find(|g| g.key == key)
    }

    /// `selectedItems`.
    pub fn selected_items(&self, source: Source, key: &str) -> &[Item] {
        if self.selected_group(source, key).is_none() {
            return &[];
        }
        match source {
            Source::History => &self.history_items,
            Source::Remote => self.remote_items.get(key).map_or(&[], Vec::as_slice),
            Source::Local => self.local_items.get(key).map_or(&[], Vec::as_slice),
        }
    }

    /// The items of one group of a source.
    pub fn group_items(&self, group: &GroupView) -> &[Item] {
        self.selected_items(group.source, &group.key)
    }
}

/// `filteredItems`: the items matching a search of at least three
/// characters (`tag` searches a world's author tags).
pub fn search_items(all: &[Item], kind: Kind, tag_mode: bool, query: &str) -> Vec<Item> {
    let needle = normalize_search_value(query);
    if needle.chars().count() < 3 {
        return Vec::new();
    }
    let name_needle = to_search_key(&needle);
    all.iter()
        .filter(|item| {
            if kind == Kind::World && tag_mode {
                return item.tags.iter().any(|tag| {
                    tag.strip_prefix("author_tag_")
                        .is_some_and(|rest| rest.to_lowercase().contains(&needle))
                });
            }
            to_search_key(&item.title).contains(&name_needle)
                || [
                    item.title.as_str(),
                    item.subtitle.as_str(),
                    item.description.as_str(),
                    item.id.as_str(),
                    item.group_label.as_str(),
                    item.status_label.as_str(),
                ]
                .iter()
                .filter(|s| !s.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
                .contains(&needle)
        })
        .cloned()
        .collect()
}

/// `useFavoritesSelectedGroupSync`: which group to select when the current
/// one is gone.
pub fn auto_select_group(view: &View) -> Option<(Source, String)> {
    let with_items = |groups: &[GroupView], source| {
        groups
            .iter()
            .find(|g| g.count > 0)
            .map(|g| (source, g.key.clone()))
    };
    let first = |groups: &[GroupView], source| groups.first().map(|g| (source, g.key.clone()));
    with_items(&view.remote_groups, Source::Remote)
        .or_else(|| with_items(&view.local_groups, Source::Local))
        .or_else(|| with_items(&view.history_groups, Source::History))
        .or_else(|| first(&view.remote_groups, Source::Remote))
        .or_else(|| first(&view.local_groups, Source::Local))
        .or_else(|| first(&view.history_groups, Source::History))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tr(key: &str) -> String {
        key.to_string()
    }

    fn no_users() -> &'static HashMap<String, Value> {
        static EMPTY: std::sync::OnceLock<HashMap<String, Value>> = std::sync::OnceLock::new();
        EMPTY.get_or_init(HashMap::new)
    }

    fn ctx<'a>(kind: Kind, friends: &'a HashMap<String, Friend>) -> Ctx<'a> {
        Ctx {
            kind,
            friends,
            endpoint: "https://api.vrchat.cloud/api/1",
            users: no_users(),
            tr: &tr,
        }
    }

    fn group(key: &str, label: &str) -> GroupView {
        GroupView::new(Source::Remote, key, label)
    }

    fn data(kind: Kind, details: &[(&str, Value)], status: DetailsStatus) -> FavData {
        let type_ = if kind == Kind::Avatar {
            "avatar"
        } else {
            "world"
        };
        FavData {
            remote: vec![RemoteFavorite {
                type_: type_.into(),
                favorite_id: "x_1".into(),
                tag: "g1".into(),
                group_key: format!("{type_}:g1"),
            }],
            details: details
                .iter()
                .map(|(id, v)| (id.to_string(), v.clone()))
                .collect(),
            details_status: status,
            ..Default::default()
        }
    }

    fn world_item(data: &FavData) -> Item {
        let friends = HashMap::new();
        let groups = [group("world:g1", "Group 1")];
        let by_group =
            remote_items_by_group(&ctx(Kind::World, &friends), data, &groups, SortValue::Date);
        by_group["world:g1"][0].clone()
    }

    fn avatar_item(data: &FavData) -> Item {
        let friends = HashMap::new();
        let groups = [group("avatar:g1", "Group 1")];
        let by_group =
            remote_items_by_group(&ctx(Kind::Avatar, &friends), data, &groups, SortValue::Date);
        by_group["avatar:g1"][0].clone()
    }

    #[test]
    fn locks_private_world_details() {
        let d = data(
            Kind::World,
            &[(
                "x_1",
                json!({ "id": "x_1", "name": "W", "releaseStatus": "private" }),
            )],
            DetailsStatus::Ready,
        );
        assert!(world_item(&d).is_private);
    }

    #[test]
    fn locks_unverified_and_unlocks_public_worlds() {
        let mut d = data(
            Kind::World,
            &[(
                "x_1",
                json!({ "id": "x_1", "name": "W", "releaseStatus": "public" }),
            )],
            DetailsStatus::Ready,
        );
        assert!(!world_item(&d).is_private);
        d.availability.insert("x_1".into(), "unverified".into());
        assert!(world_item(&d).is_private);
        d.availability.insert("x_1".into(), "public".into());
        assert!(!world_item(&d).is_private);
    }

    #[test]
    fn marks_a_world_without_details_as_loading() {
        let d = data(Kind::World, &[], DetailsStatus::Running);
        let item = world_item(&d);
        assert!(item.is_loading_detail);
        assert!(!item.is_unavailable);
        assert_eq!(item.title, "");
        assert_eq!(item.subtitle, "");
    }

    #[test]
    fn keeps_a_world_unavailable_once_the_backend_resolved_nothing() {
        let d = data(Kind::World, &[], DetailsStatus::Ready);
        let item = world_item(&d);
        assert!(item.is_unavailable);
        assert!(!item.is_loading_detail);
        assert_eq!(item.title, "view.favorites.empty.world_fallback");
        assert_eq!(
            item.subtitle,
            "view.favorites.error.world_details_unavailable"
        );
        // An id shell is not a detail.
        let shell = data(
            Kind::World,
            &[("x_1", json!({ "id": "x_1" }))],
            DetailsStatus::Ready,
        );
        assert!(world_item(&shell).is_unavailable);
    }

    #[test]
    fn uses_occupants_as_the_player_count() {
        let d = data(
            Kind::World,
            &[("x_1", json!({ "id": "x_1", "name": "W", "occupants": 12 }))],
            DetailsStatus::Ready,
        );
        assert_eq!(world_item(&d).player_count, 12);
    }

    #[test]
    fn shows_live_remote_avatar_details_without_a_lock() {
        let d = data(
            Kind::Avatar,
            &[(
                "x_1",
                json!({ "id": "x_1", "name": "A", "authorName": "Me", "releaseStatus": "public" }),
            )],
            DetailsStatus::Ready,
        );
        let item = avatar_item(&d);
        assert!(!item.is_private);
        assert_eq!((item.title.as_str(), item.subtitle.as_str()), ("A", "Me"));
    }

    #[test]
    fn locks_hidden_remote_avatars_while_showing_their_details() {
        let d = data(
            Kind::Avatar,
            &[(
                "x_1",
                json!({ "id": "x_1", "name": "Hidden", "releaseStatus": "hidden" }),
            )],
            DetailsStatus::Ready,
        );
        let item = avatar_item(&d);
        assert!(item.is_private);
        assert_eq!(item.title, "Hidden");
        assert!(!item.is_unavailable);
    }

    #[test]
    fn uses_cached_avatar_details_with_a_lock_when_remote_ones_are_missing() {
        let mut d = data(Kind::Avatar, &[], DetailsStatus::Ready);
        d.avatar_fallbacks
            .insert("x_1".into(), json!({ "id": "x_1", "name": "Cached" }));
        let item = avatar_item(&d);
        assert!(item.is_private);
        assert_eq!(item.title, "Cached");
        assert!(!item.is_unavailable);
    }

    #[test]
    fn keeps_remote_missing_avatars_unavailable_without_a_cache() {
        let d = data(Kind::Avatar, &[], DetailsStatus::Ready);
        let item = avatar_item(&d);
        assert!(item.is_unavailable);
        assert_eq!(
            item.subtitle,
            "view.favorites.error.avatar_details_unavailable"
        );
    }

    #[test]
    fn prefers_live_avatar_details_over_cached_ones() {
        let mut d = data(
            Kind::Avatar,
            &[(
                "x_1",
                json!({ "id": "x_1", "name": "Live", "releaseStatus": "public" }),
            )],
            DetailsStatus::Ready,
        );
        d.avatar_fallbacks
            .insert("x_1".into(), json!({ "id": "x_1", "name": "Cached" }));
        let item = avatar_item(&d);
        assert_eq!(item.title, "Live");
        assert!(!item.is_private);
    }

    #[test]
    fn shows_a_deleted_world_with_cached_details_and_no_lock() {
        let mut d = data(
            Kind::World,
            &[(
                "x_1",
                json!({ "id": "x_1", "name": "Old", "releaseStatus": "private" }),
            )],
            DetailsStatus::Ready,
        );
        d.availability.insert("x_1".into(), "deleted".into());
        let item = world_item(&d);
        assert!(item.is_deleted);
        assert!(!item.is_private);
        assert_eq!(item.title, "Old");
    }

    #[test]
    fn keeps_a_deleted_world_without_details_unavailable_with_deleted_copy() {
        let mut d = data(Kind::World, &[], DetailsStatus::Ready);
        d.availability.insert("x_1".into(), "deleted".into());
        let item = world_item(&d);
        assert!(item.is_deleted && item.is_unavailable);
        assert_eq!(item.subtitle, "view.favorites.error.world_deleted");
    }

    #[test]
    fn keeps_full_and_small_image_urls_apart() {
        let url =
            "https://api.vrchat.cloud/api/1/file/file_00000000-0000-0000-0000-000000000001/1/file";
        let d = data(
            Kind::World,
            &[(
                "x_1",
                json!({ "id": "x_1", "name": "W", "imageUrl": url, "thumbnailImageUrl": url }),
            )],
            DetailsStatus::Ready,
        );
        let item = world_item(&d);
        assert!(item.image_url.ends_with("/256"), "{}", item.image_url);
        assert!(
            item.image_small_url.ends_with("/128"),
            "{}",
            item.image_small_url
        );
    }

    #[test]
    fn labels_local_users_that_are_not_friends() {
        let friends = HashMap::new();
        let mut d = FavData {
            local_groups: vec![(1, "Mine".into())],
            ..FavData::default()
        };
        d.local_members.insert("1".into(), vec!["usr_x".into()]);
        let groups = local_group_views(&d.local_groups, &d.local_members);
        let items =
            local_items_by_group(&ctx(Kind::Friend, &friends), &d, &groups, SortValue::Date);
        let item = &items["1"][0];
        assert!(item.is_non_friend);
        assert_eq!(item.subtitle, "view.favorites.description.not_friend");
        assert_eq!(item.title, "view.favorites.empty.user_fallback");
    }

    #[test]
    fn orders_local_items_by_custom_order_keeping_date_order_for_the_rest() {
        let friends = HashMap::new();
        let mut d = FavData {
            local_groups: vec![(1, "Mine".into())],
            ..FavData::default()
        };
        d.local_members.insert(
            "1".into(),
            vec!["a".into(), "b".into(), "c".into(), "d".into()],
        );
        d.custom_order
            .insert("1".into(), vec!["c".into(), "a".into()]);
        let groups = local_group_views(&d.local_groups, &d.local_members);
        let items =
            local_items_by_group(&ctx(Kind::World, &friends), &d, &groups, SortValue::Custom);
        let ids: Vec<&str> = items["1"].iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["b", "d", "c", "a"]);
    }

    #[test]
    fn local_world_items_use_requested_details_and_loading_state() {
        let friends = HashMap::new();
        let mut d = FavData {
            local_groups: vec![(1, "Mine".into())],
            ..FavData::default()
        };
        d.local_members
            .insert("1".into(), vec!["w_1".into(), "w_2".into(), "w_3".into()]);
        d.details.insert(
            "w_1".into(),
            json!({ "id": "w_1", "name": "One", "occupants": 4 }),
        );
        d.availability.insert("w_3".into(), "deleted".into());
        let groups = local_group_views(&d.local_groups, &d.local_members);
        let items = local_items_by_group(&ctx(Kind::World, &friends), &d, &groups, SortValue::Date);
        let list = &items["1"];
        assert_eq!((list[0].title.as_str(), list[0].player_count), ("One", 4));
        assert!(list[1].is_loading_detail);
        assert!(!list[2].is_loading_detail);
        assert_eq!(list[2].title, "view.favorites.empty.world_fallback");
    }

    #[test]
    fn builds_avatar_history_items_with_small_images() {
        let friends = HashMap::new();
        let url =
            "https://api.vrchat.cloud/api/1/file/file_00000000-0000-0000-0000-000000000001/1/file";
        let d = FavData {
            avatar_history: vec![
                json!({ "id": "avtr_1", "name": "Hist", "thumbnailImageUrl": url }),
            ],
            ..FavData::default()
        };
        let items = avatar_history_items(&ctx(Kind::Avatar, &friends), &d);
        assert_eq!(items[0].key, "history:local-history:avtr_1");
        assert!(items[0].image_small_url.ends_with("/128"));
        assert!(avatar_history_items(&ctx(Kind::World, &friends), &d).is_empty());
    }

    #[test]
    fn searches_text_and_tags_with_at_least_three_characters() {
        let mut a = Item::new(Kind::World, Source::Remote, "g", "wrld_1");
        a.title = "Night Club".into();
        a.tags = vec!["author_tag_Dance".into(), "system_x".into()];
        let mut b = Item::new(Kind::World, Source::Remote, "g", "wrld_2");
        b.title = "Forest".into();
        let all = [a, b];
        assert!(search_items(&all, Kind::World, false, "ni").is_empty());
        assert_eq!(search_items(&all, Kind::World, false, " CLUB ").len(), 1);
        assert_eq!(search_items(&all, Kind::World, true, "danc").len(), 1);
        assert!(search_items(&all, Kind::World, true, "club").is_empty());
        assert_eq!(search_items(&all, Kind::World, false, "wrld_2").len(), 1);
    }

    #[test]
    fn auto_selects_the_first_group_with_items() {
        let mut view = View::default();
        let mut empty = group("a", "a");
        empty.count = 0;
        let mut full = group("b", "b");
        full.count = 2;
        view.remote_groups = vec![empty, full];
        assert_eq!(
            auto_select_group(&view),
            Some((Source::Remote, "b".to_string()))
        );
        view.remote_groups[1].count = 0;
        assert_eq!(
            auto_select_group(&view),
            Some((Source::Remote, "a".to_string()))
        );
        assert_eq!(auto_select_group(&View::default()), None);
    }

    #[test]
    fn page_config_picks_texts_by_kind() {
        let config = page_config(Kind::Avatar, &tr);
        assert_eq!(
            config.remote_section_title,
            "view.favorite.avatars.vrchat_favorites"
        );
        assert_eq!(
            page_config(Kind::Friend, &tr).search_placeholder,
            "common.actions.search"
        );
    }

    #[test]
    fn parses_the_baseline_snapshot() {
        let mut d = FavData::default();
        d.apply_snapshot(
            Kind::World,
            &json!({
                "remoteFavoritesById": {
                    "w_1": { "type": "world", "favoriteId": "w_1", "tags": ["worlds1"], "$groupKey": "world:worlds1" }
                },
                "favoriteWorldGroups": [
                    { "key": "world:worlds1", "name": "worlds1", "displayName": "Mine", "type": "world", "count": "3", "capacity": 100, "visibility": "private" }
                ],
                "favoritesSortOrder": ["w_1"],
                "favoriteWorldIds": ["w_1"],
            }),
        );
        assert_eq!(d.remote.len(), 1);
        assert_eq!(
            (d.remote_groups[0].count, d.remote_groups[0].capacity),
            (3, 100)
        );
        let views = remote_group_views(Kind::World, &d.remote_groups);
        assert_eq!(
            (views[0].label.as_str(), views[0].name.as_str()),
            ("Mine", "worlds1")
        );
        assert_eq!(d.favorite_world_ids, ["w_1"]);
    }
}
