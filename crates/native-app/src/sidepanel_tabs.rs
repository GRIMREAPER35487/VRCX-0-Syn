//! The side panel's custom tabs: the tab layout (`sidebarTabLayout`,
//! `src/shared/utils/sidebarTabLayout.ts`), the favourite-collection tab's
//! rows (`favoriteCollectionSidebarRows.ts`) and the world-rooms tab
//! (`WorldRoomsSidebar`, `worldRoomsModel.ts`, `useWorldRooms.ts`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FocusHandle, FontWeight, Global,
    SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::{json, Value};
use vrcx_0_core::location::is_real_instance;
use vrcx_0_native_kit::components::{tab_stop_with, Ring};
use vrcx_0_native_kit::i18n::{t, t_count};
use vrcx_0_native_kit::images::{EntityAvatar, EntityKind, RemoteImage};
use vrcx_0_native_kit::overlay::{ContextMenu, MenuEntry, MenuItem, Tooltip};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::sidebar_list::{
    sidebar_message, sidebar_skeleton, sidebar_spacer, SidebarList, SkeletonShape,
};
use vrcx_0_native_kit::theme::{radius_lg, text, theme, Palette};
use vrcx_0_native_kit::virtual_list::VirtualListState;

use crate::confusables::to_search_key;
use crate::entity::actions::{self, WorldTarget};
use crate::entity::friend_actions::can_invite_self;
use crate::entity::hover_card::Population;
use crate::entity::location::{access_label, region_badge};
use crate::entity::user::image_url;
use crate::friends_locations::worlds::{Pop, Populations};
use crate::roster::{
    locale_compare, matches_query, normalize_query, sorted_active, sorted_by as sort_by_prefs,
    Friend, Kind, Place, Prefs, Roster, Row,
};
use crate::session::{instance_location_key, Session};
use crate::sidepanel_groups::launch_entries;

// ------------------------------------------------------------ Tab layout

/// The config key `saveSidebarTabLayout` writes.
pub const LAYOUT_KEY: &str = "sidebarTabLayout";
pub const FRIENDS: &str = "friends";
pub const GROUPS: &str = "groups";

/// What a tab shows.
#[derive(Clone, Debug, PartialEq)]
pub enum TabKind {
    /// The built-in Friends tab (always visible).
    Friends,
    /// The built-in Groups tab.
    Groups,
    /// A favourite collection: friends of the chosen favourite groups.
    Favorites { name: String, sources: Vec<String> },
    /// The instances of one world.
    WorldRooms { world_id: String, name: String },
}

/// `SidebarTabLayoutItem`. `icon` is a bare Lucide name (empty for world
/// rooms).
#[derive(Clone, Debug, PartialEq)]
pub struct TabItem {
    pub id: String,
    pub kind: TabKind,
    pub icon: String,
    pub visible: bool,
}

impl TabItem {
    pub fn is_friends(&self) -> bool {
        self.kind == TabKind::Friends
    }

    /// The label (`getTabLabel`).
    pub fn label(&self, cx: &App) -> String {
        match &self.kind {
            TabKind::Friends => t("side_panel.friends", cx).to_string(),
            TabKind::Groups => t("side_panel.groups", cx).to_string(),
            TabKind::Favorites { name, .. } | TabKind::WorldRooms { name, .. } => name.clone(),
        }
    }

    /// `sidebarTabFallbackIcon`.
    pub fn fallback_icon(&self) -> &'static str {
        match self.kind {
            TabKind::Friends => "UserRound",
            TabKind::Groups => "UsersRound",
            TabKind::Favorites { .. } => "UserStar",
            TabKind::WorldRooms { .. } => "Circle",
        }
    }
}

/// `navIconEntries`: the icons the tab editor offers, with their labels.
pub const NAV_ICON_OPTIONS: &[(&str, &str)] = &[
    ("Circle", "Circle"),
    ("Rss", "RSS"),
    ("MapPin", "Map Pin"),
    ("History", "History"),
    ("Logs", "Logs"),
    ("TextSearch", "Text Search"),
    ("Footprints", "Browse History"),
    ("Gamepad2", "Gamepad"),
    ("UsersRound", "Round Users"),
    ("Search", "Search"),
    ("Heart", "Heart"),
    ("UserStar", "Favorite User"),
    ("UserRoundCheck", "Friend"),
    ("Globe", "Globe"),
    ("MapPinned", "Map"),
    ("Smile", "Smile"),
    ("Box", "Model"),
    ("Cuboid", "3D Model"),
    ("Boxes", "Model Library"),
    ("Contact", "Contact"),
    ("ContactRound", "Round Contact"),
    ("PersonStanding", "Person Standing"),
    ("BookOpen", "Book"),
    ("ShieldAlert", "Shield"),
    ("ShieldUser", "Moderation"),
    ("Bell", "Bell"),
    ("Image", "Image"),
    ("ChartBar", "Chart"),
    ("Users", "Users"),
    ("Waypoints", "Connections"),
    ("Wrench", "Tools"),
    ("Star", "Star"),
    ("Folder", "Folder"),
    ("LayoutDashboard", "Dashboard"),
    ("Camera", "Camera"),
    ("Images", "Images"),
    ("Database", "Database"),
    ("DatabaseBackup", "Database Backup"),
    ("Server", "Server"),
    ("ServerCog", "Server Cog"),
    ("RadioTower", "Radio Tower"),
    ("Receipt", "Receipt"),
    ("Archive", "Archive"),
    ("Package", "Package"),
    ("SlidersHorizontal", "Sliders"),
    ("SquareTerminal", "Terminal"),
    ("Bot", "Bot"),
    ("Plug", "Plug"),
    ("CalendarDays", "Calendar"),
    ("FileText", "File Text"),
    ("Download", "Download"),
    ("MessageSquareText", "Message"),
    ("Flag", "Flag"),
    ("Settings", "Settings"),
    ("House", "Home"),
    ("Compass", "Compass"),
    ("Tags", "Tags"),
    ("UserRound", "User"),
    ("Activity", "Activity"),
    ("Rocket", "Rocket"),
    ("Gauge", "Gauge"),
    ("List", "List"),
    ("PanelLeft", "Panel"),
];

/// `extractLucideIconName`.
fn lucide_name(value: &str) -> &str {
    let v = value.trim();
    let v = v.strip_prefix("lucide:").unwrap_or(v);
    v.strip_suffix("Icon").unwrap_or(v)
}

/// `normalizeNavIconKey`, as the bare Lucide name ("" for none).
pub fn normalize_icon(value: &str, fallback: &str) -> String {
    for candidate in [value, fallback] {
        let name = lucide_name(candidate);
        if !name.is_empty() && NAV_ICON_OPTIONS.iter().any(|(k, _)| *k == name) {
            return name.to_string();
        }
    }
    String::new()
}

/// The kit's glyph name for a Lucide name (`Gamepad2` to `gamepad-2`).
pub fn glyph(lucide: &str) -> String {
    crate::nav::kebab(lucide)
}

/// `DEFAULT_SIDEBAR_TAB_LAYOUT`.
pub fn default_layout() -> Vec<TabItem> {
    vec![
        TabItem {
            id: FRIENDS.into(),
            kind: TabKind::Friends,
            icon: "UserRound".into(),
            visible: true,
        },
        TabItem {
            id: GROUPS.into(),
            kind: TabKind::Groups,
            icon: "UsersRound".into(),
            visible: true,
        },
    ]
}

/// `normalizeText`.
fn text_of(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.trim().to_string(),
        Some(other) => other.to_string().trim().to_string(),
    }
}

/// `uniqueStrings`.
fn unique_strings(v: Option<&Value>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in v.and_then(Value::as_array).into_iter().flatten() {
        let s = text_of(Some(item));
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

fn system_tab(kind: TabKind, source: Option<&Value>) -> TabItem {
    let (id, fallback) = match kind {
        TabKind::Friends => (FRIENDS, "UserRound"),
        _ => (GROUPS, "UsersRound"),
    };
    let icon = normalize_icon(
        source
            .and_then(|s| s.get("icon"))
            .and_then(Value::as_str)
            .unwrap_or(""),
        fallback,
    );
    let visible = match kind {
        TabKind::Friends => true,
        _ => source.and_then(|s| s.get("visible")) != Some(&Value::Bool(false)),
    };
    TabItem {
        id: id.into(),
        kind,
        icon,
        visible,
    }
}

/// `normalizeSidebarTabLayout` over a stored JSON string.
pub fn normalize_str(stored: &str) -> Vec<TabItem> {
    let parsed: Value = serde_json::from_str(stored).unwrap_or(Value::Null);
    normalize_value(&parsed)
}

fn normalize_value(parsed: &Value) -> Vec<TabItem> {
    let mut layout: Vec<TabItem> = Vec::new();
    let (mut friends, mut groups) = (false, false);
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_worlds: HashSet<String> = HashSet::new();
    for item in parsed.as_array().into_iter().flatten() {
        if !item.is_object() {
            continue;
        }
        let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
        let visible = item.get("visible") != Some(&Value::Bool(false));
        match kind {
            "system" => {
                let tab = {
                    let s = text_of(item.get("systemTab"));
                    if s.is_empty() {
                        text_of(item.get("id"))
                    } else {
                        s
                    }
                };
                if tab == FRIENDS && !friends {
                    friends = true;
                    layout.push(system_tab(TabKind::Friends, Some(item)));
                } else if tab == GROUPS && !groups {
                    groups = true;
                    layout.push(system_tab(TabKind::Groups, Some(item)));
                }
            }
            "favoriteCollection" => {
                let id = text_of(item.get("id"));
                if id.is_empty() || !seen_ids.insert(id.clone()) {
                    continue;
                }
                let name = text_of(item.get("name"));
                layout.push(TabItem {
                    id,
                    kind: TabKind::Favorites {
                        name: if name.is_empty() {
                            "Favorite Collection".into()
                        } else {
                            name
                        },
                        sources: unique_strings(item.get("sourceGroupKeys")),
                    },
                    icon: normalize_icon(
                        item.get("icon").and_then(Value::as_str).unwrap_or(""),
                        "UserStar",
                    ),
                    visible,
                });
            }
            "worldRooms" => {
                let id = text_of(item.get("id"));
                let world_id = text_of(item.get("worldId"));
                if id.is_empty()
                    || !world_id.starts_with("wrld_")
                    || seen_ids.contains(&id)
                    || seen_worlds.contains(&world_id)
                {
                    continue;
                }
                seen_ids.insert(id.clone());
                seen_worlds.insert(world_id.clone());
                let name = text_of(item.get("name"));
                layout.push(TabItem {
                    id,
                    kind: TabKind::WorldRooms {
                        name: if name.is_empty() {
                            world_id.clone()
                        } else {
                            name
                        },
                        world_id,
                    },
                    icon: String::new(),
                    visible,
                });
            }
            _ => {}
        }
    }
    if !friends {
        layout.insert(0, system_tab(TabKind::Friends, None));
    }
    if !groups {
        layout.push(system_tab(TabKind::Groups, None));
    }
    layout
}

/// `normalizeSidebarTabLayout` over a layout already parsed.
pub fn normalize(layout: &[TabItem]) -> Vec<TabItem> {
    normalize_value(&to_value(layout))
}

fn to_value(layout: &[TabItem]) -> Value {
    Value::Array(
        layout
            .iter()
            .map(|item| match &item.kind {
                TabKind::Friends | TabKind::Groups => json!({
                    "id": item.id,
                    "type": "system",
                    "systemTab": item.id,
                    "icon": format!("lucide:{}", item.icon),
                    "visible": item.visible,
                }),
                TabKind::Favorites { name, sources } => json!({
                    "id": item.id,
                    "type": "favoriteCollection",
                    "name": name,
                    "icon": format!("lucide:{}", item.icon),
                    "visible": item.visible,
                    "sourceGroupKeys": sources,
                }),
                TabKind::WorldRooms { world_id, name } => json!({
                    "id": item.id,
                    "type": "worldRooms",
                    "worldId": world_id,
                    "name": name,
                    "visible": item.visible,
                }),
            })
            .collect(),
    )
}

/// `serializeSidebarTabLayout`.
pub fn serialize(layout: &[TabItem]) -> String {
    to_value(&normalize(layout)).to_string()
}

/// `getVisibleSidebarTabs`.
pub fn visible_tabs(layout: &[TabItem]) -> Vec<TabItem> {
    normalize(layout)
        .into_iter()
        .filter(|t| t.visible)
        .collect()
}

/// The layout last written in this run. Config writes land off the UI, so a
/// read right after one could still return the older layout.
struct Written(Vec<TabItem>);
impl Global for Written {}

/// The layout written since the app started, if any: newer than the config.
pub fn written_layout(cx: &App) -> Option<Vec<TabItem>> {
    cx.try_global::<Written>().map(|w| w.0.clone())
}

/// `saveSidebarTabLayout`: the only way the layout is written.
pub fn write_layout(session: &Entity<Session>, layout: &[TabItem], cx: &mut App) {
    let layout = normalize(layout);
    let json = serialize(&layout);
    cx.set_global(Written(layout));
    session.update(cx, |s, cx| s.set_config(vec![(LAYOUT_KEY, json)], cx));
    // The side panel and the world dialog's pin draw it.
    cx.refresh_windows();
}

/// The tab editor's `draft`, opened on `base`, saved over `current`: tabs
/// added or removed elsewhere meanwhile stay added or removed, and a tab
/// the editor left alone keeps its current form.
pub fn merge_layout(base: &[TabItem], draft: &[TabItem], current: &[TabItem]) -> Vec<TabItem> {
    let find = |layout: &[TabItem], id: &str| layout.iter().find(|i| i.id == id).cloned();
    let mut merged: Vec<TabItem> = draft
        .iter()
        .filter_map(
            |item| match (find(base, &item.id), find(current, &item.id)) {
                (Some(_), None) => None,
                (Some(old), Some(new)) if old == *item => Some(new),
                _ => Some(item.clone()),
            },
        )
        .collect();
    let added: Vec<TabItem> = current
        .iter()
        .filter(|i| find(base, &i.id).is_none() && find(&merged, &i.id).is_none())
        .cloned()
        .collect();
    merged.extend(added);
    normalize(&merged)
}

/// `createFavoriteCollectionTab`.
pub fn new_favorite_collection(existing: &[TabItem], label: &str) -> TabItem {
    let ids: HashSet<&str> = existing.iter().map(|t| t.id.as_str()).collect();
    let mut index = existing
        .iter()
        .filter(|t| matches!(t.kind, TabKind::Favorites { .. }))
        .count();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let id = loop {
        index += 1;
        let id = format!("favorite-collection-{now}-{index}");
        if !ids.contains(id.as_str()) {
            break id;
        }
    };
    TabItem {
        id,
        kind: TabKind::Favorites {
            name: label.to_string(),
            sources: Vec::new(),
        },
        icon: "UserStar".into(),
        visible: true,
    }
}

// ----------------------------------------------------- Favourite collection

/// `buildFavoriteCollectionFriendIdSet`.
pub fn collection_ids(sources: &[String], roster: &Roster) -> HashSet<String> {
    let mut ids = HashSet::new();
    for key in sources {
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let list = match key.strip_prefix("local:") {
            Some(local) => roster.local_favorites.get(local),
            None => roster.favorite_groups.get(key),
        };
        for id in list.into_iter().flatten() {
            let id = id.trim();
            if !id.is_empty() {
                ids.insert(id.to_string());
            }
        }
    }
    ids
}

/// The rail's count: the collection's friends the roster has.
pub fn collection_count(sources: &[String], roster: &Roster) -> usize {
    collection_ids(sources, roster)
        .iter()
        .filter(|id| roster.friends.contains_key(*id))
        .count()
}

/// `buildSameInstanceFriendGroups` over `sorted`: the instances two or more
/// of them share (ours needs one).
fn same_instance_groups<'a>(
    sorted: &[&'a Friend],
    roster: &Roster,
    current_location: &str,
) -> Vec<(String, Vec<&'a Friend>, bool)> {
    let mut groups: Vec<(String, Vec<&'a Friend>)> = Vec::new();
    for f in sorted {
        let time = roster.location_times.get(&f.id);
        let local = time
            .filter(|t| t.source == "gameLog")
            .map(|t| t.location.clone())
            .unwrap_or_default();
        if local.is_empty() && f.presence.kind != Kind::Online {
            continue;
        }
        let location = if !local.is_empty() {
            local
        } else if let Some(t) = time {
            t.location.clone()
        } else {
            f.presence.live_instance_tag(true)
        };
        if !is_real_instance(&location) {
            continue;
        }
        match groups.iter_mut().find(|(l, _)| *l == location) {
            Some((_, list)) => list.push(f),
            None => groups.push((location, vec![f])),
        }
    }
    let mut out: Vec<(String, Vec<&Friend>, bool)> = groups
        .into_iter()
        .filter(|(location, list)| {
            let min = if !current_location.is_empty() && location == current_location {
                1
            } else {
                2
            };
            list.len() >= min
        })
        .map(|(location, list)| {
            let current = !current_location.is_empty() && location == current_location;
            (location, list, current)
        })
        .collect();
    out.sort_by_key(|g| std::cmp::Reverse(g.1.len()));
    out
}

/// The friends of `list` in the collection that match the filter.
fn keep_ids<'a>(list: Vec<&'a Friend>, ids: &HashSet<String>, query: &str) -> Vec<&'a Friend> {
    list.into_iter()
        .filter(|f| ids.contains(&f.id) && matches_query(f, query))
        .collect()
}

/// `list` without the friends in `hidden`.
fn drop_ids<'a>(list: Vec<&'a Friend>, hidden: &HashSet<&str>) -> Vec<&'a Friend> {
    list.into_iter()
        .filter(|f| !hidden.contains(f.id.as_str()))
        .collect()
}

/// `buildFavoriteCollectionSidebarVirtualRows`: same instance, online,
/// active and offline sections of the collection's friends. Also returns
/// how many friends the collection has (`rowsLength`).
pub fn collection_rows<'a>(
    roster: &'a Roster,
    sources: &[String],
    prefs: &Prefs,
    query: &str,
    current_location: &str,
) -> (Vec<Row>, usize) {
    let ids = collection_ids(sources, roster);
    let query = normalize_query(query);
    let [online, active, offline] = roster.ordering();
    let (online, active, offline) = (
        keep_ids(online, &ids, &query),
        keep_ids(active, &ids, &query),
        keep_ids(offline, &ids, &query),
    );
    let all: Vec<&Friend> = online
        .iter()
        .chain(&active)
        .chain(&offline)
        .copied()
        .collect();
    let total = all.len();
    if !roster.loaded && total == 0 {
        let mut rows = vec![Row::Skeleton; 6];
        rows.push(Row::Footer);
        return (rows, 0);
    }
    let sorted = |list: Vec<&'a Friend>| sort_by_prefs(list, roster, prefs);
    let groups = if prefs.group_by_instance {
        same_instance_groups(&sorted(all), roster, current_location)
    } else {
        Vec::new()
    };
    let same_ids: HashSet<&str> = if prefs.hide_friends_in_same_instance {
        groups
            .iter()
            .flat_map(|(_, list, _)| list.iter().map(|f| f.id.as_str()))
            .collect()
    } else {
        HashSet::new()
    };
    let rest = |list: Vec<&'a Friend>| drop_ids(list, &same_ids);
    let online_rows = sorted(rest(online));
    let active_rows = sorted_active(rest(active), roster, prefs);
    let offline_rows = sort_by_prefs(rest(offline), roster, prefs);

    let mut rows = Vec::new();
    let friends = |rows: &mut Vec<Row>, section: &'static str, list: &[&Friend], grouped: bool| {
        rows.extend(list.iter().map(|f| Row::Friend {
            id: f.id.clone(),
            section,
            grouped,
        }));
    };
    if !groups.is_empty() {
        let open = prefs.is_open("sameInstance");
        rows.push(Row::Section {
            id: "sameInstance",
            title_key: "side_panel.same_instance",
            count: None,
            open,
        });
        if open {
            for (location, list, current) in &groups {
                rows.push(Row::InstanceHeader {
                    location: location.clone(),
                    count: list.len(),
                    current: *current,
                });
                friends(&mut rows, "sameInstance", list, true);
            }
        }
    }
    for (id, key, list) in [
        ("online", "side_panel.online", &online_rows),
        ("active", "side_panel.active", &active_rows),
        ("offline", "side_panel.offline", &offline_rows),
    ] {
        let open = prefs.is_open(id);
        rows.push(Row::Section {
            id,
            title_key: key,
            count: Some(list.len()),
            open,
        });
        if open {
            friends(&mut rows, id, list, false);
        }
    }
    rows.push(Row::Footer);
    (rows, total)
}

// ------------------------------------------------------------ World rooms

/// `WORLD_ROOMS_REFRESH_INTERVAL_MS`.
const REFRESH: Duration = Duration::from_secs(5 * 60);
/// How long a group's icon is kept: icons rarely change.
const ICON_REFRESH: Duration = Duration::from_secs(60 * 60);

/// A world's profile as the tab reads it.
#[derive(Debug, PartialEq)]
pub struct WorldInfo {
    pub name: String,
    pub capacity: Option<f64>,
    pub cover: String,
    /// `resolveInstanceRows`: location and occupants.
    pub instances: Vec<(String, Option<f64>)>,
}

/// Where a world's profile stands.
#[derive(Clone, Default)]
pub struct WorldSlot {
    pub info: Option<Rc<WorldInfo>>,
    /// The last fetch failed.
    pub failed: bool,
    /// Never settled (`worldQuery.isPending`).
    pub pending: bool,
    fetched: Option<Instant>,
    fetching: bool,
    /// Edited since it was read.
    expired: bool,
}

/// `useWorldRoomsQuery`: world profiles by id, refetched every five
/// minutes while something reads them. Cheap to clone (shared).
#[derive(Clone, Default)]
pub struct WorldRooms(
    Rc<RefCell<HashMap<String, WorldSlot>>>,
    Rc<RefCell<HashMap<String, IconSlot>>>,
);

/// Where a group's icon (`group.iconUrl`) stands.
#[derive(Default)]
struct IconSlot {
    url: String,
    /// When it may be read again: [`ICON_REFRESH`] after a success,
    /// [`REFRESH`] after a failure.
    next: Option<Instant>,
    fetching: bool,
}

/// `iconUrl` of a group profile's response; `None` when it did not succeed.
fn group_icon_url(status: i32, data: &str) -> Option<String> {
    if !(200..300).contains(&status) {
        return None;
    }
    let json: Value = serde_json::from_str(data).ok()?;
    Some(first_text(&json, &["iconUrl"]))
}

fn first_text(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .filter_map(|k| v.get(k).and_then(Value::as_str))
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("")
        .to_string()
}

fn finite(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64().filter(|n| n.is_finite()),
        Some(Value::String(s)) if !s.trim().is_empty() => {
            s.trim().parse::<f64>().ok().filter(|n| n.is_finite())
        }
        _ => None,
    }
}

/// `worldInstanceKey`: `world:instance` for a real instance of the world.
fn instance_key(location: &str, world_id: &str) -> Option<String> {
    // Most friends are elsewhere: nothing to parse for them.
    if !location.contains(world_id) {
        return None;
    }
    let place = Place::parse(location);
    (place.is_real_instance && !place.instance_id.is_empty() && place.world_id == world_id)
        .then(|| format!("{}:{}", place.world_id, place.instance_id))
}

/// `resolveInstanceRows` (what the tab reads of it).
fn parse_world(world_id: &str, v: &Value) -> WorldInfo {
    let id = {
        let own = first_text(v, &["id"]);
        if own.is_empty() {
            world_id.to_string()
        } else {
            own
        }
    };
    let for_id = |raw: &str| -> String {
        let raw = raw.trim();
        if raw.is_empty() || raw.contains(':') {
            raw.to_string()
        } else {
            format!("{id}:{raw}")
        }
    };
    let entries = v
        .get("slimInstances")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .or_else(|| v.get("instances").and_then(Value::as_array));
    let mut instances = Vec::new();
    for entry in entries.into_iter().flatten() {
        match entry {
            Value::Array(parts) => {
                let raw = parts.first().map(|p| text_of(Some(p))).unwrap_or_default();
                instances.push((for_id(&raw), finite(parts.get(1))));
            }
            Value::Object(_) => {
                let mut location = first_text(entry, &["location", "tag"]);
                if location.is_empty() {
                    let raw = first_text(entry, &["id", "instanceId"]);
                    location = for_id(&raw);
                }
                let occupants =
                    finite(entry.get("occupants")).or_else(|| finite(entry.get("n_users")));
                instances.push((location, occupants));
            }
            _ => {}
        }
    }
    WorldInfo {
        name: first_text(v, &["name"]),
        capacity: finite(v.get("capacity")),
        cover: first_text(v, &["thumbnailImageUrl", "imageUrl"]),
        instances,
    }
}

impl WorldRooms {
    /// Your worlds changed: each profile is fetched again when next read.
    pub fn expire(&self) {
        for slot in self.0.borrow_mut().values_mut() {
            slot.expired = true;
        }
    }

    /// The world's slot; the first read (and each stale one) starts a
    /// fetch.
    pub fn get(&self, world_id: &str, session: &Entity<Session>, cx: &mut App) -> WorldSlot {
        let backend = session.read(cx).backend.clone();
        let (start, force) = {
            let mut map = self.0.borrow_mut();
            let slot = map
                .entry(world_id.to_string())
                .or_insert_with(|| WorldSlot {
                    pending: true,
                    ..WorldSlot::default()
                });
            let stale = slot.expired || slot.fetched.is_none_or(|t| t.elapsed() >= REFRESH);
            let start = stale && !slot.fetching && backend.is_some();
            if start {
                slot.fetching = true;
                slot.expired = false;
            }
            (start, slot.fetched.is_some())
        };
        if start {
            if let Some(backend) = backend {
                let (store, weak, id) = (self.0.clone(), session.downgrade(), world_id.to_string());
                cx.spawn(async move |cx| {
                    let lookup = id.clone();
                    let data = backend
                        .call_async(move |h| async move {
                            let input = vrcx_0_runtime_host_desktop::local_data::WorldGetInput {
                                world_id: lookup,
                                force,
                                full: true,
                            };
                            let data = h.local_data().world_get(input).await.ok()?.data;
                            serde_json::from_str::<Value>(&data).ok()
                        })
                        .await
                        .flatten();
                    {
                        let mut map = store.borrow_mut();
                        let slot = map.entry(id.clone()).or_default();
                        slot.fetching = false;
                        slot.fetched = Some(Instant::now());
                        slot.pending = false;
                        match data {
                            Some(json) => {
                                slot.info = Some(Rc::new(parse_world(&id, &json)));
                                slot.failed = false;
                            }
                            None => slot.failed = true,
                        }
                    }
                    let _ = weak.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
        }
        self.0.borrow().get(world_id).cloned().unwrap_or_default()
    }

    /// The group's icon, empty until known.
    fn group_icon(&self, group_id: &str, session: &Entity<Session>, cx: &mut App) -> String {
        let backend = session.read(cx).backend.clone();
        let (url, start) = {
            let mut map = self.1.borrow_mut();
            let slot = map.entry(group_id.to_string()).or_default();
            let start = backend.is_some()
                && !slot.fetching
                && slot.next.is_none_or(|t| Instant::now() >= t);
            slot.fetching |= start;
            (slot.url.clone(), start)
        };
        if let Some(backend) = backend.filter(|_| start) {
            let (store, weak, id) = (self.1.clone(), session.downgrade(), group_id.to_string());
            cx.spawn(async move |cx| {
                let lookup = id.clone();
                let icon = backend
                    .call_async(move |h| async move {
                        let input = vrcx_0_application::social::VrchatGroupProfileInput {
                            group_id: lookup,
                            include_roles: false,
                        };
                        let response = h.groups().get(input).await.ok()?;
                        group_icon_url(response.status, &response.data)
                    })
                    .await
                    .flatten();
                {
                    let mut map = store.borrow_mut();
                    let slot = map.entry(id).or_default();
                    slot.fetching = false;
                    let wait = if icon.is_some() {
                        ICON_REFRESH
                    } else {
                        REFRESH
                    };
                    slot.next = Some(Instant::now() + wait);
                    // A failed re-read keeps the icon already shown.
                    if let Some(icon) = icon {
                        slot.url = icon;
                    }
                }
                let _ = weak.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        url
    }

    /// `WorldRoomsTabRail`'s count: nothing while the profile is pending.
    pub fn count(&self, world_id: &str, session: &Entity<Session>, cx: &mut App) -> Option<usize> {
        let slot = self.get(world_id, session, cx);
        if slot.pending {
            return None;
        }
        let s = session.read(cx);
        Some(
            build_rooms(
                world_id,
                slot.info.as_deref(),
                &s.roster,
                &s.current_location,
            )
            .len(),
        )
    }

    /// `WorldRoomsCover`: the world's image on a `bg-muted` rounded square.
    pub fn cover(
        &self,
        world_id: &str,
        size: f32,
        session: &Entity<Session>,
        cx: &mut App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let url = self
            .get(world_id, session, cx)
            .info
            .map(|i| i.cover.clone())
            .unwrap_or_default();
        let url = if url.is_empty() {
            url
        } else {
            image_url(&url, 128, &session.read(cx).endpoint)
        };
        div()
            .flex_none()
            .size(px(size))
            .overflow_hidden()
            .rounded(px(4.))
            .bg(p.get("muted"))
            .child(RemoteImage::new(url).size_hint(size).rounded(4.))
            .into_any_element()
    }
}

/// `WorldRoomRow`.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomRow {
    pub location: String,
    pub occupants: Option<f64>,
    /// Friend ids in the room.
    pub friends: Vec<String>,
    pub current: bool,
}

/// `buildWorldRoomRows`.
pub fn build_rooms(
    world_id: &str,
    world: Option<&WorldInfo>,
    roster: &Roster,
    current_location: &str,
) -> Vec<RoomRow> {
    let mut order: Vec<String> = Vec::new();
    let mut rows: HashMap<String, RoomRow> = HashMap::new();
    fn ensure(
        order: &mut Vec<String>,
        rows: &mut HashMap<String, RoomRow>,
        key: String,
        location: &str,
    ) -> String {
        if !rows.contains_key(&key) {
            order.push(key.clone());
            rows.insert(
                key.clone(),
                RoomRow {
                    location: location.to_string(),
                    occupants: None,
                    friends: Vec::new(),
                    current: false,
                },
            );
        }
        key
    }
    for (location, occupants) in world.into_iter().flat_map(|w| w.instances.iter()) {
        if let Some(key) = instance_key(location, world_id) {
            let key = ensure(&mut order, &mut rows, key, location);
            rows.get_mut(&key).expect("ensured").occupants = *occupants;
        }
    }
    for id in roster.order() {
        let Some(friend) = roster.friends.get(id) else {
            continue;
        };
        let location = friend.presence.live_instance_tag(false);
        if let Some(key) = instance_key(&location, world_id) {
            let key = ensure(&mut order, &mut rows, key, &location);
            rows.get_mut(&key)
                .expect("ensured")
                .friends
                .push(id.clone());
        }
    }
    if let Some(key) = instance_key(current_location, world_id) {
        let key = ensure(&mut order, &mut rows, key, current_location);
        rows.get_mut(&key).expect("ensured").current = true;
    }
    let mut out: Vec<RoomRow> = order.into_iter().filter_map(|k| rows.remove(&k)).collect();
    out.sort_by(|a, b| {
        let (ao, bo) = (a.occupants.unwrap_or(0.), b.occupants.unwrap_or(0.));
        a.occupants
            .is_none()
            .cmp(&b.occupants.is_none())
            .then_with(|| bo.partial_cmp(&ao).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| b.friends.len().cmp(&a.friends.len()))
            .then_with(|| locale_compare(&a.location, &b.location))
    });
    out
}

/// `filterWorldRoomRows`.
fn filter_rooms(rooms: Vec<RoomRow>, query: &str, roster: &Roster) -> Vec<RoomRow> {
    if query.is_empty() {
        return rooms;
    }
    rooms
        .into_iter()
        .filter(|r| {
            to_search_key(&Place::parse(&r.location).instance_name).contains(query)
                || r.friends.iter().any(|id| {
                    roster
                        .friends
                        .get(id)
                        .is_some_and(|f| to_search_key(&f.display_name).contains(query))
                })
        })
        .collect()
}

/// `WorldRoomsSidebarRow`.
#[derive(Clone, Debug, PartialEq)]
enum WRow {
    Room(RoomRow),
    Message(String),
    Skeleton(usize),
    Footer,
}

impl WRow {
    fn key(&self) -> SharedString {
        match self {
            WRow::Room(r) => format!("room:{}", r.location),
            WRow::Message(t) => format!("message:{t}"),
            WRow::Skeleton(i) => format!("skeleton:{i}"),
            WRow::Footer => "footer".into(),
        }
        .into()
    }
}

/// A world's rooms, as a side panel tab.
pub struct WorldRoomsTab {
    session: Entity<Session>,
    store: WorldRooms,
    world_id: String,
    filter: Entity<InputState>,
    list: VirtualListState,
    rows: Rc<RefCell<Vec<WRow>>>,
    /// The head counts of the rooms the world's profile doesn't list.
    populations: Populations,
    _subs: Vec<Subscription>,
}

impl WorldRoomsTab {
    pub fn new(
        session: Entity<Session>,
        store: WorldRooms,
        world_id: String,
        filter: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subs = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe_in(&filter, window, |_, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        Self {
            session,
            store,
            world_id,
            filter,
            list: VirtualListState::new(50.),
            rows: Rc::default(),
            populations: Populations::default(),
            _subs: subs,
        }
    }
}

/// The small outlined badge (`h-4 rounded px-1 text-[10px]`).
fn mini_badge(label: SharedString, strong: bool, p: &Palette) -> gpui::Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .h(px(16.))
        .px(px(4.))
        .rounded(px(4.))
        .border_1()
        .border_color(p.alpha("border", 70.))
        .bg(p.alpha("muted", 70.))
        .text_color(p.get("muted-foreground"))
        .text_size(px(10.))
        .line_height(px(10.))
        .font_weight(if strong {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .child(label)
}

/// `RoomFriends`: up to three overlapping avatars and a `+n`.
fn room_friends(
    room: &RoomRow,
    key: &str,
    session: &Entity<Session>,
    cx: &App,
) -> Option<AnyElement> {
    if room.friends.is_empty() {
        return None;
    }
    let p = theme(cx).palette().clone();
    let s = session.read(cx);
    let friends: Vec<&Friend> = room
        .friends
        .iter()
        .filter_map(|id| s.roster.friends.get(id))
        .collect();
    let names = friends
        .iter()
        .map(|f| f.display_name.clone())
        .collect::<Vec<_>>()
        .join(", ");
    let avatars = friends.iter().take(3).enumerate().map(|(i, f)| {
        div()
            .flex_none()
            .size(px(16.))
            .when(i > 0, |el| el.ml(px(-6.)))
            .overflow_hidden()
            .rounded_full()
            .border_2()
            .border_color(p.get("background"))
            .bg(p.get("muted"))
            .child(
                RemoteImage::new(image_url(&f.icon_url, 64, &s.endpoint))
                    .size_hint(16.)
                    .rounded(8.),
            )
    });
    let more = friends.len().saturating_sub(3);
    let trigger = div()
        .flex()
        .items_center()
        .pl(px(8.))
        .children(avatars)
        .when(more > 0, |el| {
            el.child(
                div()
                    .ml(px(4.))
                    .text_size(px(11.))
                    .child(format!("+{more}")),
            )
        });
    // The tooltip's wrapper takes no styles: a box takes the row's free space.
    Some(
        div()
            .ml_auto()
            .flex_none()
            .child(Tooltip::new(
                SharedString::from(format!("room-friends-{key}")),
                trigger,
                SharedString::from(names),
            ))
            .into_any_element(),
    )
}

/// `WorldRoomItem`.
#[allow(clippy::too_many_arguments)]
fn room_item(
    room: &RoomRow,
    population: Option<Population>,
    info: Option<&WorldInfo>,
    store: &WorldRooms,
    world_id: &str,
    focus: FocusHandle,
    session: &Entity<Session>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let hover = p.get("state-hover-surface");
    let place = Place::parse(&room.location);
    let group_id = place.group_id.clone();
    let group_name = if group_id.is_empty() {
        None
    } else {
        let names = session.read(cx).names.clone();
        names
            .group(&group_id, session, cx)
            .filter(|n| !n.is_empty())
    };
    let access = access_label(&place.access_type_name, cx);
    let world_name = info.map(|i| i.name.clone()).unwrap_or_default();
    let capacity = population
        .map(|p| p.capacity)
        .filter(|c| *c != 0.)
        .or_else(|| info.and_then(|i| i.capacity).filter(|c| *c != 0.));
    let occupants = room.occupants.or(population.map(|p| p.users));
    let count = |v: Option<f64>| v.map_or("?".to_string(), |v| format!("{v}"));
    let current_label = t("side_panel.you_are_here", cx);
    let visited = {
        let s = session.read(cx);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as f64)
            .unwrap_or(0.);
        instance_location_key(&room.location)
            .and_then(|k| s.last_joined_at.get(&k).copied())
            .map(|at| (now - at).max(0.))
            .filter(|elapsed| *elapsed <= 3. * 3_600_000.)
    };
    let visited_label = visited.map(|elapsed| {
        if elapsed < 3_600_000. {
            let n = ((elapsed / 60_000.).floor() as i64).max(1);
            t_count(
                "side_panel.visited_minutes_ago",
                n,
                &[("count", n.to_string())],
                cx,
            )
        } else {
            let n = (elapsed / 3_600_000.).floor() as i64;
            t_count(
                "side_panel.visited_hours_ago",
                n,
                &[("count", n.to_string())],
                cx,
            )
        }
    });
    let can_use = {
        let s = session.read(cx);
        can_invite_self(
            &room.location,
            &s.user_id,
            |id| s.roster.friends.contains_key(id),
            &[],
        )
    };
    let badge = place
        .is_real_instance
        .then(|| region_badge(&place.region, &p))
        .flatten();
    let avatar: AnyElement = if group_id.is_empty() {
        let cover = info.map(|i| i.cover.clone()).unwrap_or_default();
        let cover = if cover.is_empty() {
            cover
        } else {
            image_url(&cover, 128, &session.read(cx).endpoint)
        };
        EntityAvatar::new(EntityKind::World, cover).into_any_element()
    } else {
        let icon = store.group_icon(&group_id, session, cx);
        let icon = if icon.is_empty() {
            icon
        } else {
            image_url(&icon, 128, &session.read(cx).endpoint)
        };
        EntityAvatar::new(EntityKind::Group, icon).into_any_element()
    };
    let key = format!("{world_id}-{}", room.location);
    let open: vrcx_0_native_kit::components::Activate = {
        let (target, title) = (room.location.clone(), world_name);
        Rc::new(move |window, cx| {
            actions::open_world(
                WorldTarget {
                    target: target.clone(),
                    title: title.clone(),
                    ..WorldTarget::default()
                },
                window,
                cx,
            )
        })
    };
    let title_el: AnyElement = match &group_name {
        Some(name) => div()
            .id(SharedString::from(format!("room-group-{key}")))
            .min_w(px(0.))
            .truncate()
            .cursor_pointer()
            .font_weight(FontWeight::MEDIUM)
            .child(name.clone())
            .on_click({
                let (gid, name) = (group_id.clone(), name.clone());
                move |_, window, cx| {
                    cx.stop_propagation();
                    actions::open_group((gid.clone(), name.clone()), window, cx)
                }
            })
            .into_any_element(),
        None => div()
            .min_w(px(0.))
            .truncate()
            .font_weight(FontWeight::MEDIUM)
            .child(access.clone())
            .into_any_element(),
    };
    let friends = room_friends(room, &key, session, cx);
    let row = div()
        .id(SharedString::from(format!("room-{key}")))
        .flex()
        .items_center()
        .gap(px(8.))
        .w_full()
        .min_w(px(0.))
        .p(px(6.))
        .rounded(radius_lg())
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(avatar)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .flex_1()
                .min_w(px(0.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .min_w(px(0.))
                        .text_size(px(text::SM))
                        .line_height(px(20.))
                        .child(title_el)
                        .when(room.current, |el| {
                            el.child(mini_badge(current_label.clone(), true, &p))
                        })
                        .when(!room.current, |el| {
                            el.children(visited_label.clone().map(|l| mini_badge(l, false, &p)))
                        })
                        .child(
                            div()
                                .ml_auto()
                                .flex_none()
                                .pl(px(8.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(format!("{}/{}", count(occupants), count(capacity))),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .min_h(px(16.))
                        .min_w(px(0.))
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .text_color(p.get("muted-foreground"))
                        .children(badge)
                        .when(group_name.is_some(), |el| {
                            el.child(div().mr(px(6.)).truncate().child(access.clone()))
                        })
                        .child(
                            div()
                                .flex_none()
                                .text_color(p.alpha("muted-foreground", 70.))
                                .child(format!("#{}", place.instance_name)),
                        )
                        .children(friends),
                ),
        )
        .on_click({
            let open = open.clone();
            move |_, window, cx| open(window, cx)
        });
    let row = tab_stop_with(
        row,
        focus,
        Ring::standard(&p),
        radius_lg(),
        Some(open.clone()),
        window,
    );
    // `ContextMenuContent`: view details, launch modes, self invite.
    let (sess, location, short) = (session.clone(), room.location.clone(), place.short_name);
    ContextMenu::deferred(
        SharedString::from(format!("room-menu-{key}")),
        row,
        move |_, cx| {
            let open = open.clone();
            let mut entries: Vec<MenuEntry> = vec![
                MenuItem::new(t("common.actions.view_details", cx))
                    .icon("external-link")
                    .on_select(move |window, cx| open(window, cx))
                    .into(),
                MenuEntry::Separator,
            ];
            entries.extend(launch_entries(&location, &short, can_use, &sess, cx));
            entries
        },
    )
    .width(208.)
    .into_any_element()
}

impl Render for WorldRoomsTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = normalize_query(&self.filter.read(cx).value());
        let slot = self.store.get(&self.world_id, &self.session, cx);
        let rows = {
            let s = self.session.read(cx);
            let rooms = build_rooms(
                &self.world_id,
                slot.info.as_deref(),
                &s.roster,
                &s.current_location,
            );
            let visible = filter_rooms(rooms, &query, &s.roster);
            let mut rows: Vec<WRow> = visible.iter().cloned().map(WRow::Room).collect();
            if visible.is_empty() {
                if !query.is_empty() {
                    rows.push(WRow::Message(
                        t("side_panel.filter_no_results", cx).to_string(),
                    ));
                } else if slot.failed && slot.info.is_none() {
                    rows.push(WRow::Message(
                        t("component.world_rooms_sidebar.failed", cx).to_string(),
                    ));
                } else if slot.info.is_some() {
                    rows.push(WRow::Message(
                        t("component.world_rooms_sidebar.empty", cx).to_string(),
                    ));
                } else {
                    rows.extend((0..4).map(WRow::Skeleton));
                }
            }
            rows.push(WRow::Footer);
            rows
        };
        if *self.rows.borrow() != rows {
            let keys = rows.iter().map(WRow::key).collect();
            *self.rows.borrow_mut() = rows;
            self.list
                .set_rows(keys, format!("world-rooms:{}", self.world_id));
        }

        // `worldSettled`: only then is a missing count asked for.
        let settled = slot.info.is_some() || slot.failed;
        let populations = self.populations.clone();
        let notify: Rc<dyn Fn(&mut App)> = {
            let tab = cx.weak_entity();
            Rc::new(move |cx: &mut App| {
                let _ = tab.update(cx, |_, cx| cx.notify());
            })
        };
        let (rows, session, world_id, list_state, info, store) = (
            self.rows.clone(),
            self.session.clone(),
            self.world_id.clone(),
            self.list.clone(),
            slot.info,
            self.store.clone(),
        );
        SidebarList::new(
            SharedString::from(format!("world-rooms-list-{}", self.world_id)),
            &self.list,
            move |ix, window, cx| {
                let Some(row) = rows.borrow().get(ix).cloned() else {
                    return div().into_any_element();
                };
                match row {
                    WRow::Room(room) => {
                        let focus = list_state.row_focus(&format!("room:{}", room.location), cx);
                        let population = (settled && room.occupants.is_none()).then(|| {
                            populations.get(
                                &room.location,
                                room.friends.len(),
                                &session,
                                notify.clone(),
                                cx,
                            )
                        });
                        room_item(
                            &room,
                            match population {
                                Some(Pop::Known(population)) => Some(population),
                                _ => None,
                            },
                            info.as_deref(),
                            &store,
                            &world_id,
                            focus,
                            &session,
                            window,
                            cx,
                        )
                    }
                    WRow::Message(text) => sidebar_message(text, cx).into_any_element(),
                    WRow::Skeleton(i) => {
                        sidebar_skeleton(("world-room-skeleton", i), SkeletonShape::Entity, cx)
                            .into_any_element()
                    }
                    WRow::Footer => sidebar_spacer().into_any_element(),
                }
            },
        )
        .padding(4., 6., 10.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_icon_is_read_only_from_a_successful_answer() {
        let body = r#"{"iconUrl":"https://x/i.png"}"#;
        assert_eq!(
            group_icon_url(200, body).as_deref(),
            Some("https://x/i.png")
        );
        assert_eq!(group_icon_url(200, "{}").as_deref(), Some(""));
        assert_eq!(group_icon_url(429, body), None);
    }

    #[test]
    fn saving_the_editor_keeps_changes_made_elsewhere() {
        let rooms = |id: &str| TabItem {
            id: id.into(),
            kind: TabKind::WorldRooms {
                world_id: format!("wrld_{id}"),
                name: id.into(),
            },
            icon: String::new(),
            visible: true,
        };
        let mut base = default_layout();
        base.push(rooms("old"));
        // The editor hid Groups; meanwhile `old` was unpinned and `new`
        // pinned.
        let mut draft = base.clone();
        draft[1].visible = false;
        let mut current = default_layout();
        current.push(rooms("new"));
        let merged = merge_layout(&base, &draft, &current);
        let ids: Vec<&str> = merged.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, [FRIENDS, GROUPS, "new"]);
        assert!(!merged[1].visible);
        // Nothing changed elsewhere: the draft as it is.
        assert_eq!(merge_layout(&base, &draft, &base), draft);
    }

    #[test]
    fn layout_is_normalized_like_the_tsx() {
        let layout = normalize_str("not json");
        assert_eq!(layout, default_layout());

        let stored = r#"[
            {"id":"groups","type":"system","systemTab":"groups","visible":false,"icon":"lucide:Star"},
            {"id":"fav-1","type":"favoriteCollection","name":" ","sourceGroupKeys":["a"," a","b",""]},
            {"id":"fav-1","type":"favoriteCollection","name":"dup"},
            {"id":"w1","type":"worldRooms","worldId":"wrld_1","name":"W"},
            {"id":"w2","type":"worldRooms","worldId":"wrld_1","name":"dup world"},
            {"id":"w3","type":"worldRooms","worldId":"notaworld"}
        ]"#;
        let layout = normalize_str(stored);
        let ids: Vec<&str> = layout.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["friends", "groups", "fav-1", "w1"].map(|s| s));
        assert!(layout[0].is_friends() || layout[0].id == "friends");
        let groups = layout.iter().find(|t| t.id == "groups").unwrap();
        assert!(!groups.visible);
        assert_eq!(groups.icon, "Star");
        let fav = layout.iter().find(|t| t.id == "fav-1").unwrap();
        assert_eq!(
            fav.kind,
            TabKind::Favorites {
                name: "Favorite Collection".into(),
                sources: vec!["a".into(), "b".into()],
            }
        );
        // Serializing and parsing again changes nothing.
        assert_eq!(normalize_str(&serialize(&layout)), layout);
    }

    #[test]
    fn world_instances_are_read_from_both_shapes() {
        let world = json!({ "id": "wrld_1", "name": "W", "capacity": 16, "instances": [
            ["12345~region(us)", 4],
            { "location": "wrld_1:777", "n_users": "3" },
            { "id": "888", "occupants": 2 }
        ]});
        let info = parse_world("wrld_1", &world);
        assert_eq!(info.name, "W");
        assert_eq!(info.capacity, Some(16.));
        assert_eq!(
            info.instances,
            vec![
                ("wrld_1:12345~region(us)".to_string(), Some(4.)),
                ("wrld_1:777".to_string(), Some(3.)),
                ("wrld_1:888".to_string(), Some(2.)),
            ]
        );
    }
}
