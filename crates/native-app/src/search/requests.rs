//! The Search page's requests and result shaping: `searchRequests.ts`,
//! `searchResults.ts` (`dedupeById`), `searchHotWorlds.ts`
//! (`aggregateHotWorlds`), the avatar provider's search
//! (`avatarSearchProviderRepository.search`) and `avatarSearchQuery.ts`.

use std::collections::HashMap;

use serde_json::{json, Map, Value};
use vrcx_0_contracts::vrchat_requests::{
    GroupSearchParams, QueryOrder, ReleaseStatusFilter, UserSearchCustomField, UserSearchParams,
    UserSearchSort, WorldSearchParams, WorldSearchSort,
};
use vrcx_0_core::entity_profile::replace_bio_symbols;

/// `DEFAULT_SEARCH_PAGE_SIZE`.
pub const DEFAULT_PAGE_SIZE: usize = 10;
/// `SEARCH_PAGE_SIZE_OPTIONS`.
pub const PAGE_SIZE_OPTIONS: [usize; 5] = [10, 20, 30, 40, 50];

/// A search as it was asked (`UserSearchRequest`, `WorldSearchRequest`,
/// `GroupSearchRequest`, `AvatarSearchRequest`); paging re-asks it with
/// another offset.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    User(UserSearchParams),
    World {
        params: WorldSearchParams,
        option: Option<String>,
    },
    Group(GroupSearchParams),
    Avatar {
        provider: String,
        query: String,
        offset: usize,
    },
}

impl Request {
    /// `params.n` (the avatar search pages locally: 0).
    pub fn n(&self) -> usize {
        let n = match self {
            Request::User(p) => p.n,
            Request::World { params, .. } => params.n,
            Request::Group(p) => p.n,
            Request::Avatar { .. } => return 0,
        };
        n.map_or(DEFAULT_PAGE_SIZE, |n| n.max(0) as usize)
    }

    /// `params.offset`.
    pub fn offset(&self) -> usize {
        match self {
            Request::User(p) => p.offset,
            Request::World { params, .. } => params.offset,
            Request::Group(p) => p.offset,
            Request::Avatar { offset, .. } => return *offset,
        }
        .map_or(0, |o| o.max(0) as usize)
    }

    /// The same search with another page size and offset.
    pub fn at(&self, n: usize, offset: usize) -> Request {
        let mut next = self.clone();
        let (n, offset) = (Some(n as i32), Some(offset as i32));
        match &mut next {
            Request::User(p) => (p.n, p.offset) = (n, offset),
            Request::World { params, .. } => (params.n, params.offset) = (n, offset),
            Request::Group(p) => (p.n, p.offset) = (n, offset),
            Request::Avatar { offset: o, .. } => *o = offset.unwrap_or(0) as usize,
        }
        next
    }
}

/// A `dynamicWorldRows` entry (`SearchWorldCategory`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Category {
    /// `String(index)`.
    pub index: String,
    pub name: String,
    pub sort_heading: String,
    pub sort_order: String,
    pub sort_ownership: String,
    pub tag: String,
}

impl Category {
    /// `isWorldCategory`: an entry with a string or number `index` whose
    /// other fields are strings when present.
    pub fn from_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let index = match object.get("index")? {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => return None,
        };
        let text = |key: &str| -> Option<String> {
            match object.get(key) {
                None | Some(Value::Null) => Some(String::new()),
                Some(Value::String(s)) => Some(s.clone()),
                Some(_) => None,
            }
        };
        Some(Self {
            index,
            name: text("name")?,
            sort_heading: text("sortHeading")?,
            sort_order: text("sortOrder")?,
            sort_ownership: text("sortOwnership")?,
            tag: text("tag")?,
        })
    }

    /// The menu label: `row.name || String(row.index)`.
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.index
        } else {
            &self.name
        }
    }
}

/// `buildWorldSearchRequest`.
pub fn build_world_request(
    search_text: &str,
    category: Option<&Category>,
    include_community_labs: bool,
    page_size: usize,
    offset: usize,
) -> Request {
    let mut params = WorldSearchParams {
        n: Some(page_size as i32),
        offset: Some(offset as i32),
        ..Default::default()
    };
    let mut option = None;
    match category.map_or("", |c| c.sort_heading.as_str()) {
        "featured" => {
            params.sort = Some(WorldSearchSort::Order);
            params.featured = Some(true);
        }
        "trending" => {
            params.sort = Some(WorldSearchSort::Popularity);
            params.featured = Some(false);
        }
        "updated" => params.sort = Some(WorldSearchSort::Updated),
        "created" => params.sort = Some(WorldSearchSort::Created),
        "publication" => params.sort = Some(WorldSearchSort::PublicationDate),
        "shuffle" => params.sort = Some(WorldSearchSort::Shuffle),
        "active" => option = Some("active".to_string()),
        "recent" => option = Some("recent".to_string()),
        "favorite" => option = Some("favorites".to_string()),
        "labs" => params.sort = Some(WorldSearchSort::LabsPublicationDate),
        "heat" => {
            params.sort = Some(WorldSearchSort::Heat);
            params.featured = Some(false);
        }
        _ => {
            params.sort = Some(WorldSearchSort::Relevance);
            params.search = Some(replace_bio_symbols(search_text));
        }
    }
    params.order = Some(if category.is_some_and(|c| c.sort_order == "ascending") {
        QueryOrder::Ascending
    } else {
        QueryOrder::Descending
    });
    if category.is_some_and(|c| c.sort_ownership == "mine") {
        params.user = Some("me".into());
        params.release_status = Some(ReleaseStatusFilter::All);
    }
    if let Some(tag) = category.map(|c| c.tag.as_str()).filter(|t| !t.is_empty()) {
        params.tag = Some(tag.to_string());
    }
    if !include_community_labs {
        params.tag = Some(match params.tag.take() {
            Some(tag) => format!("{tag},system_approved"),
            None => "system_approved".to_string(),
        });
    }
    Request::World { params, option }
}

/// `buildGroupSearchRequest`.
pub fn build_group_request(search_text: &str, page_size: usize, offset: usize) -> Request {
    Request::Group(GroupSearchParams {
        n: Some(page_size as i32),
        offset: Some(offset as i32),
        query: Some(replace_bio_symbols(search_text)),
    })
}

/// `buildAvatarSearchRequest`.
pub fn build_avatar_request(search_text: &str, provider: &str, offset: usize) -> Request {
    Request::Avatar {
        provider: provider.to_string(),
        query: search_text.to_string(),
        offset,
    }
}

/// `buildUserSearchRequest`.
pub fn build_user_request(
    search_text: &str,
    sort_by_last_logged_in: bool,
    page_size: usize,
    offset: usize,
) -> Request {
    Request::User(UserSearchParams {
        n: Some(page_size as i32),
        offset: Some(offset as i32),
        search: Some(search_text.to_string()),
        custom_fields: Some(UserSearchCustomField::DisplayName),
        sort: Some(if sort_by_last_logged_in {
            UserSearchSort::LastLogin
        } else {
            UserSearchSort::Relevance
        }),
        ..Default::default()
    })
}

/// `isAvatarSearchQueryLongEnough`: at least three English characters or
/// equivalent (a character past ASCII counts two).
pub fn avatar_query_long_enough(query: &str) -> bool {
    let length: usize = query
        .trim()
        .chars()
        .map(|c| if (c as u32) <= 0x7f { 1 } else { 2 })
        .sum();
    length >= 3
}

/// `dedupeById`: items with an id, the last of each id taking the place of
/// the first.
pub fn dedupe_by_id(items: Vec<Value>) -> Vec<Value> {
    let mut places: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<Value> = Vec::new();
    for item in items {
        let Some(id) = item
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
        else {
            continue;
        };
        match places.get(&id) {
            Some(i) => out[*i] = item,
            None => {
                places.insert(id, out.len());
                out.push(item);
            }
        }
    }
    out
}

/// The first of `keys` the object has a non-null value for (`pick`).
fn pick<'a>(object: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    keys.iter()
        .filter_map(|k| object.get(*k))
        .find(|v| !v.is_null())
}

/// `normalizeAvatarProviderItem`: the avatar under the names providers use.
fn normalize_avatar_item(item: &Value) -> Value {
    let empty = Map::new();
    let object = item.as_object().unwrap_or(&empty);
    let text = |keys: &[&str]| -> String {
        match pick(object, keys) {
            Some(Value::String(s)) => s.trim().to_string(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        }
    };
    let release = text(&["releaseStatus", "ReleaseStatus", "release_status"]);
    let created = text(&["created_at", "createdAt", "CreatedAt"]);
    let updated = text(&["updated_at", "updatedAt", "UpdatedAt"]);
    const NEVER: &str = "0001-01-01T00:00:00.0000000Z";
    json!({
        "id": text(&["id", "Id", "_id", "avatarId", "AvatarId"]),
        "name": text(&["name", "Name"]),
        "description": text(&["description", "Description"]),
        "authorId": text(&["authorId", "AuthorId", "author_id"]),
        "authorName": text(&["authorName", "AuthorName", "author_name"]),
        "imageUrl": text(&["imageUrl", "ImageUrl", "image_url"]),
        "thumbnailImageUrl": text(&[
            "thumbnailImageUrl",
            "ThumbnailImageUrl",
            "thumbnail_image_url",
        ]),
        "created_at": if created.is_empty() { NEVER.to_string() } else { created },
        "updated_at": if updated.is_empty() { NEVER.to_string() } else { updated },
        "releaseStatus": if release.is_empty() { "public".to_string() } else { release },
    })
}

/// `avatarSearchProviderRepository.search`'s items: normalized, the first
/// of each id.
pub fn normalize_avatar_items(items: &[Value]) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    items
        .iter()
        .map(normalize_avatar_item)
        .filter(|a| {
            let id = a.get("id").and_then(Value::as_str).unwrap_or("");
            !id.is_empty() && seen.insert(id.to_string())
        })
        .collect()
}

/// `encodeURIComponent`-like form encoding as `URLSearchParams` writes it:
/// spaces as `+`.
fn form_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// `buildProviderSearchUrl`: the provider with `search` and `n=5000` set.
pub fn provider_search_url(provider: &str, query: &str) -> String {
    let (rest, fragment) = match provider.split_once('#') {
        Some((rest, fragment)) => (rest, Some(fragment)),
        None => (provider, None),
    };
    let (base, existing) = match rest.split_once('?') {
        Some((base, existing)) => (base, existing),
        None => (rest, ""),
    };
    let mut pairs: Vec<String> = existing
        .split('&')
        .filter(|pair| !pair.is_empty())
        .filter(|pair| {
            let key = pair.split('=').next().unwrap_or("");
            key != "search" && key != "n"
        })
        .map(str::to_string)
        .collect();
    pairs.push(format!("search={}", form_encode(query)));
    pairs.push("n=5000".to_string());
    let mut url = format!("{base}?{}", pairs.join("&"));
    if let Some(fragment) = fragment {
        url.push('#');
        url.push_str(fragment);
    }
    url
}

/// A world on the Explore tab (`SearchHotWorld`).
#[derive(Clone, Debug, PartialEq)]
pub struct HotWorld {
    pub id: String,
    pub name: String,
    pub author: String,
    pub image_url: String,
    pub thumbnail_url: String,
    pub description: String,
    pub user_count: i64,
    pub instance_count: usize,
}

/// `aggregateHotWorlds`: the instances' worlds with their users and
/// instances summed, busiest first.
pub fn aggregate_hot_worlds(instances: &[Value]) -> Vec<HotWorld> {
    let mut worlds: Vec<HotWorld> = Vec::new();
    let mut places: HashMap<String, usize> = HashMap::new();
    for instance in instances {
        let Some(world) = instance.get("world").filter(|w| w.is_object()) else {
            continue;
        };
        let Some(id) = world
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        else {
            continue;
        };
        let text = |key: &str| {
            world
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string()
        };
        let count = |key: &str| {
            instance
                .get(key)
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite())
        };
        let users = count("userCount")
            .or_else(|| count("n_users"))
            .unwrap_or(0.) as i64;
        let place = *places.entry(id.to_string()).or_insert_with(|| {
            let author = [text("authorName"), text("authorId")]
                .into_iter()
                .find(|a| !a.is_empty())
                .unwrap_or_else(|| "Unknown author".into());
            worlds.push(HotWorld {
                id: id.to_string(),
                name: replace_bio_symbols(&text("name")),
                author,
                image_url: text("imageUrl"),
                thumbnail_url: text("thumbnailImageUrl"),
                description: replace_bio_symbols(&text("description")),
                user_count: 0,
                instance_count: 0,
            });
            worlds.len() - 1
        });
        worlds[place].user_count += users;
        worlds[place].instance_count += 1;
    }
    worlds.sort_by_key(|w| std::cmp::Reverse(w.user_count));
    worlds
}

#[cfg(test)]
mod tests {
    use super::*;

    fn category(heading: &str) -> Category {
        Category {
            index: "1".into(),
            sort_heading: heading.into(),
            ..Default::default()
        }
    }

    fn world_params(request: Request) -> (WorldSearchParams, Option<String>) {
        match request {
            Request::World { params, option } => (params, option),
            _ => panic!("not a world request"),
        }
    }

    #[test]
    fn world_search_by_text_sorts_by_relevance_and_hides_labs() {
        let (params, option) = world_params(build_world_request("club", None, false, 10, 0));
        assert_eq!(params.sort, Some(WorldSearchSort::Relevance));
        assert_eq!(params.search.as_deref(), Some("club"));
        assert_eq!(params.tag.as_deref(), Some("system_approved"));
        assert_eq!(params.order, Some(QueryOrder::Descending));
        assert_eq!(option, None);
    }

    #[test]
    fn world_categories_pick_sorts_and_options() {
        let (params, _) = world_params(build_world_request(
            "",
            Some(&category("featured")),
            true,
            20,
            40,
        ));
        assert_eq!(params.sort, Some(WorldSearchSort::Order));
        assert_eq!(params.featured, Some(true));
        assert_eq!((params.n, params.offset), (Some(20), Some(40)));
        assert_eq!(params.tag, None);
        assert_eq!(params.search, None);

        let (params, option) = world_params(build_world_request(
            "",
            Some(&category("favorite")),
            true,
            10,
            0,
        ));
        assert_eq!(option.as_deref(), Some("favorites"));
        assert_eq!(params.sort, None);
    }

    #[test]
    fn world_category_tag_and_ownership() {
        let mine = Category {
            sort_ownership: "mine".into(),
            sort_order: "ascending".into(),
            tag: "author_tag_x".into(),
            ..category("created")
        };
        let (params, _) = world_params(build_world_request("", Some(&mine), false, 10, 0));
        assert_eq!(params.user.as_deref(), Some("me"));
        assert_eq!(params.release_status, Some(ReleaseStatusFilter::All));
        assert_eq!(params.order, Some(QueryOrder::Ascending));
        assert_eq!(params.tag.as_deref(), Some("author_tag_x,system_approved"));
    }

    #[test]
    fn user_and_group_requests() {
        let Request::User(params) = build_user_request("ann", true, 30, 60) else {
            panic!()
        };
        assert_eq!(params.sort, Some(UserSearchSort::LastLogin));
        assert_eq!(
            params.custom_fields,
            Some(UserSearchCustomField::DisplayName)
        );
        assert_eq!((params.n, params.offset), (Some(30), Some(60)));
        let Request::Group(params) = build_group_request("band", 10, 0) else {
            panic!()
        };
        assert_eq!(params.query.as_deref(), Some("band"));
    }

    #[test]
    fn paging_moves_the_offset() {
        let request = build_user_request("a", false, 10, 20);
        assert_eq!((request.n(), request.offset()), (10, 20));
        let next = request.at(10, 30);
        assert_eq!(next.offset(), 30);
        let avatar = build_avatar_request("abc", "https://p", 5).at(0, 0);
        assert_eq!(avatar.offset(), 0);
    }

    #[test]
    fn avatar_query_length_counts_wide_characters_twice() {
        assert!(!avatar_query_long_enough("ab"));
        assert!(avatar_query_long_enough("abc"));
        assert!(avatar_query_long_enough("\u{3042}\u{3044}"));
        assert!(!avatar_query_long_enough("  a "));
    }

    #[test]
    fn provider_url_replaces_search_and_n() {
        assert_eq!(
            provider_search_url("https://api.example/v3/search/vrcx", "a b"),
            "https://api.example/v3/search/vrcx?search=a+b&n=5000"
        );
        assert_eq!(
            provider_search_url("https://x/s?key=1&n=3&search=old#f", "q"),
            "https://x/s?key=1&search=q&n=5000#f"
        );
    }

    #[test]
    fn dedupe_keeps_the_first_place_and_the_last_value() {
        let rows = dedupe_by_id(vec![
            json!({"id": "a", "v": 1}),
            json!({"id": ""}),
            json!({"id": "b"}),
            json!({"id": "a", "v": 2}),
        ]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["v"], 2);
        assert_eq!(rows[1]["id"], "b");
    }

    #[test]
    fn hot_worlds_sum_their_instances() {
        let worlds = aggregate_hot_worlds(&[
            json!({"userCount": 3, "world": {"id": "wrld_a", "name": "A"}}),
            json!({"n_users": 9, "world": {"id": "wrld_b", "name": "B"}}),
            json!({"userCount": 4, "world": {"id": "wrld_a"}}),
            json!({"world": "x"}),
        ]);
        assert_eq!(worlds.len(), 2);
        assert_eq!(worlds[0].id, "wrld_b");
        assert_eq!(worlds[0].user_count, 9);
        assert_eq!(worlds[1].id, "wrld_a");
        assert_eq!((worlds[1].user_count, worlds[1].instance_count), (7, 2));
    }

    #[test]
    fn categories_need_an_index() {
        assert!(Category::from_value(&json!({"name": "x"})).is_none());
        assert!(Category::from_value(&json!({"index": 3, "name": 4})).is_none());
        let c = Category::from_value(&json!({"index": 3, "name": "Hot"})).unwrap();
        assert_eq!((c.index.as_str(), c.label()), ("3", "Hot"));
    }
}
