//! The navigation menu model: `navMenuModel.ts` `loadNavMenuModel` with the
//! definitions from `shared/constants/ui.ts` (`navDefinitions`, tools
//! included) and dashboards from `dashboardRepository.getDashboards`.
//!
//! The stored layout (`VRCX_customNavMenuLayoutList`) is sanitised the same
//! way: unknown, hidden and repeated keys dropped, the old charts folder
//! flattened, icons outside the picker's set reset, and every definition the
//! layout leaves out appended (tools only when the layout pins them).

use std::collections::HashSet;

use serde_json::Value;

/// `(key, lucide icon, labelKey)` from `navDefinitions`.
const DEFINITIONS: &[(&str, &str, &str)] = &[
    ("feed", "Rss", "nav_tooltip.feed"),
    (
        "friends-locations",
        "MapPin",
        "nav_tooltip.friends_locations",
    ),
    ("game-log", "History", "nav_tooltip.game_log"),
    (
        "instance-history",
        "TextSearch",
        "nav_tooltip.instance_history",
    ),
    ("player-list", "Gamepad2", "nav_tooltip.player_list"),
    ("search", "Search", "nav_tooltip.search"),
    ("browse-history", "Footprints", "browse_history.title"),
    (
        "favorite-friends",
        "UserStar",
        "nav_tooltip.favorite_friends",
    ),
    (
        "favorite-groups",
        "UsersRound",
        "saved_group_favorites.title",
    ),
    (
        "favorite-worlds",
        "MapPinned",
        "nav_tooltip.favorite_worlds",
    ),
    (
        "favorite-avatars",
        "PersonStanding",
        "nav_tooltip.favorite_avatars",
    ),
    ("friend-log", "Logs", "nav_tooltip.friend_log"),
    ("friend-list", "UserRoundCheck", "nav_tooltip.friend_list"),
    ("moderation", "ShieldUser", "nav_tooltip.moderation"),
    ("notification", "Bell", "nav_tooltip.notification"),
    ("my-avatars", "PersonStanding", "nav_tooltip.my_avatars"),
    ("activity", "Activity", "view.activity.title"),
    (
        "charts-mutual",
        "Waypoints",
        "view.charts.mutual_friend.tab_label",
    ),
    ("tools", "Wrench", "nav_tooltip.tools"),
    (
        "tool-screenshot-metadata",
        "Camera",
        "view.tools.pictures.screenshot",
    ),
    ("tool-gallery", "Images", "view.tools.pictures.gallery"),
    ("tool-inventory", "Package", "view.tools.pictures.inventory"),
    (
        "tool-vrc-photos",
        "Folder",
        "view.tools.pictures.pictures.vrc_photos",
    ),
    (
        "tool-steam-screenshots",
        "Image",
        "view.tools.pictures.pictures.steam_screenshots",
    ),
    (
        "tool-vrcx-data",
        "Database",
        "view.tools.shortcuts.vrcx_data",
    ),
    (
        "tool-vrchat-data",
        "ServerCog",
        "view.tools.shortcuts.vrchat_data",
    ),
    (
        "tool-vrchat-log",
        "FileText",
        "view.tools.system_tools.vrchat_log",
    ),
    (
        "tool-profile-backup",
        "DatabaseBackup",
        "profile_backup.header",
    ),
    ("tool-offline-record", "Server", "offline_record.header"),
    (
        "tool-llm-endpoints",
        "Plug",
        "view.tools.system_tools.llm_endpoints",
    ),
    (
        "tool-crash-dumps",
        "Archive",
        "view.tools.shortcuts.crash_dumps",
    ),
    (
        "tool-vrchat-config",
        "SlidersHorizontal",
        "view.tools.system_tools.vrchat_config",
    ),
    (
        "tool-launch-options",
        "SquareTerminal",
        "view.settings.advanced.advanced.launch_options",
    ),
    (
        "tool-chatbox",
        "MessageSquareText",
        "view.tools.chatbox.title",
    ),
    (
        "tool-app-launcher",
        "Rocket",
        "view.tools.system_tools.app_launcher",
    ),
    (
        "tool-registry-backup",
        "Archive",
        "view.settings.advanced.advanced.vrc_registry_backup",
    ),
    (
        "tool-presence-schedule",
        "CalendarDays",
        "view.tools.social_automation.status_schedule",
    ),
    (
        "tool-presence-room-rules",
        "UsersRound",
        "view.tools.social_automation.room_status_rules",
    ),
    (
        "tool-presence-invite-requests",
        "MessageSquareText",
        "view.tools.social_automation.invite_request_auto_reply",
    ),
    (
        "tool-group-calendar",
        "CalendarDays",
        "view.tools.group.calendar",
    ),
    ("tool-my-groups", "UsersRound", "view.tools.group.my_groups"),
    (
        "tool-group-moderation",
        "ShieldUser",
        "view.tools.group.moderation",
    ),
    (
        "tool-discord-names",
        "Users",
        "view.tools.export.discord_names",
    ),
    (
        "tool-export-notes",
        "FileText",
        "view.tools.export.export_notes",
    ),
    (
        "tool-export-friend-list",
        "Contact",
        "view.tools.export.export_friend_list",
    ),
    (
        "tool-export-own-avatars",
        "Download",
        "view.tools.export.export_own_avatars",
    ),
    (
        "tool-edit-invite-message",
        "MessageSquareText",
        "view.tools.other.edit_invite_message",
    ),
    (
        "tool-moderation-reports",
        "Flag",
        "view.tools.other.moderation_reports",
    ),
    (
        "tool-purchase-history",
        "Receipt",
        "view.tools.other.purchase_history",
    ),
    (
        "tool-auto-change-status",
        "Bot",
        "view.tools.social_automation.room_status_rules",
    ),
];

/// The icon picker's set (`navIcons.ts` `navIconEntries`).
const ICON_NAMES: &[&str] = &[
    "Circle",
    "Rss",
    "MapPin",
    "History",
    "Logs",
    "TextSearch",
    "Footprints",
    "Gamepad2",
    "UsersRound",
    "Search",
    "Heart",
    "UserStar",
    "UserRoundCheck",
    "Globe",
    "MapPinned",
    "Smile",
    "Box",
    "Cuboid",
    "Boxes",
    "Contact",
    "ContactRound",
    "PersonStanding",
    "BookOpen",
    "ShieldAlert",
    "ShieldUser",
    "Bell",
    "Image",
    "ChartBar",
    "Users",
    "Waypoints",
    "Wrench",
    "Star",
    "Folder",
    "LayoutDashboard",
    "Camera",
    "Images",
    "Database",
    "DatabaseBackup",
    "Server",
    "ServerCog",
    "RadioTower",
    "Receipt",
    "Archive",
    "Package",
    "SlidersHorizontal",
    "SquareTerminal",
    "Bot",
    "Plug",
    "CalendarDays",
    "FileText",
    "Download",
    "MessageSquareText",
    "Flag",
    "Settings",
    "House",
    "Compass",
    "Tags",
    "UserRound",
    "Activity",
    "Rocket",
    "Gauge",
    "List",
    "PanelLeft",
];

const DEFAULT_NAV_ICON: &str = "Circle";
const DEFAULT_FOLDER_ICON: &str = "Folder";
const DEFAULT_DASHBOARD_ICON: &str = "LayoutDashboard";
const DASHBOARD_PREFIX: &str = "dashboard-";

/// `extractLucideIconName`: `lucide:Name`, `Name` or `NameIcon` to `Name`.
fn lucide_name(value: Option<&Value>) -> &str {
    let Some(raw) = value.and_then(Value::as_str).map(str::trim) else {
        return "";
    };
    let raw = raw.strip_prefix("lucide:").unwrap_or(raw);
    raw.strip_suffix("Icon").unwrap_or(raw)
}

/// `normalizeNavIconKey`, giving the bare Lucide name ("" for none).
fn normalize_icon<'a>(value: Option<&'a Value>, fallback: &'a str) -> &'a str {
    let name = lucide_name(value);
    if !name.is_empty() && ICON_NAMES.contains(&name) {
        return name;
    }
    let fallback = fallback.strip_prefix("lucide:").unwrap_or(fallback);
    if ICON_NAMES.contains(&fallback) {
        fallback
    } else {
        ""
    }
}

/// `MapPin` / `Gamepad2` to the kit's asset name, `map-pin` / `gamepad-2`.
pub fn kebab(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    let mut prev: Option<char> = None;
    for c in name.chars() {
        if let Some(p) = prev {
            let boundary = (c.is_ascii_uppercase()
                && (p.is_ascii_lowercase() || p.is_ascii_digit()))
                || (c.is_ascii_digit() && p.is_ascii_alphabetic());
            if boundary {
                out.push('-');
            }
        }
        out.push(c.to_ascii_lowercase());
        prev = Some(c);
    }
    out
}

/// A nav definition: built in, or a dashboard (named by the user).
#[derive(Clone, Debug, PartialEq)]
pub struct Definition {
    pub key: String,
    pub icon: String,
    /// The translation key, or the dashboard's own name.
    pub label: String,
    pub custom_label: bool,
}

/// A menu row: an entry, or a folder of entries.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuItem {
    Entry(Entry),
    Folder {
        id: String,
        icon: String,
        /// The folder's name (already translated for default folders).
        title: String,
        children: Vec<Entry>,
    },
}

/// An entry with its icon (kit asset name) and label.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub key: String,
    pub icon: String,
    pub label: String,
    pub custom_label: bool,
}

fn definitions(dashboards: &[Definition]) -> Vec<Definition> {
    DEFINITIONS
        .iter()
        .map(|(key, icon, label)| Definition {
            key: (*key).into(),
            icon: (*icon).into(),
            label: (*label).into(),
            custom_label: false,
        })
        .chain(dashboards.iter().cloned())
        .collect()
}

/// `getDashboards` + `buildDashboardNavDefinitions` from
/// `VRCX_dashboardConfigs`.
pub fn dashboard_definitions(stored: &str) -> Vec<Definition> {
    let Ok(parsed) = serde_json::from_str::<Value>(stored) else {
        return Vec::new();
    };
    let Some(list) = parsed.get("dashboards").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter(|d| d.is_object())
        .filter_map(|d| {
            let id = d.get("id").and_then(Value::as_str).map(str::trim)?;
            if id.is_empty() {
                return None;
            }
            let name = d
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .unwrap_or("Dashboard");
            Some(Definition {
                key: format!("{DASHBOARD_PREFIX}{id}"),
                icon: normalize_icon(d.get("icon"), DEFAULT_DASHBOARD_ICON).into(),
                label: name.into(),
                custom_label: true,
            })
        })
        .collect()
}

fn folder_item_key(item: &Value) -> &str {
    match item {
        Value::String(s) => s,
        Value::Object(o) => o.get("key").and_then(Value::as_str).unwrap_or(""),
        _ => "",
    }
}

fn layout_keys(layout: &[Value]) -> HashSet<String> {
    let mut keys = HashSet::new();
    for entry in layout.iter().filter(|e| e.is_object()) {
        match entry.get("type").and_then(Value::as_str) {
            Some("item") => {
                if let Some(k) = entry.get("key").and_then(Value::as_str) {
                    keys.insert(k.to_string());
                }
            }
            Some("folder") => {
                for item in entry
                    .get("items")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let k = folder_item_key(item);
                    if !k.is_empty() {
                        keys.insert(k.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    keys
}

/// `createBaseDefaultNavLayout` (folder names are translation keys here).
fn default_layout() -> Vec<Value> {
    serde_json::json!([
        { "type": "item", "key": "feed" },
        { "type": "item", "key": "friends-locations" },
        { "type": "item", "key": "game-log" },
        { "type": "item", "key": "instance-history" },
        { "type": "item", "key": "player-list" },
        { "type": "item", "key": "search" },
        { "type": "item", "key": "browse-history" },
        {
            "type": "folder", "id": "default-folder-favorites",
            "nameKey": "nav_tooltip.favorites", "name": "", "icon": "lucide:Star",
            "items": ["favorite-friends", "favorite-groups", "favorite-worlds", "favorite-avatars"]
        },
        {
            "type": "folder", "id": "default-folder-social",
            "nameKey": "nav_tooltip.social", "name": "", "icon": "lucide:ContactRound",
            "items": ["friend-log", "friend-list", "moderation"]
        },
        { "type": "item", "key": "notification" },
        { "type": "item", "key": "my-avatars" },
        { "type": "item", "key": "activity" },
        { "type": "item", "key": "charts-mutual" },
        { "type": "item", "key": "tools" }
    ])
    .as_array()
    .cloned()
    .unwrap_or_default()
}

/// `insertDashboardEntries`.
fn insert_dashboards(
    mut layout: Vec<Value>,
    dashboards: &[Definition],
    hidden: &[String],
) -> Vec<Value> {
    let existing = layout_keys(&layout);
    for d in dashboards {
        if !existing.contains(&d.key) && !hidden.contains(&d.key) {
            layout.push(serde_json::json!({ "type": "item", "key": d.key }));
        }
    }
    layout
}

/// `loadNavMenuModel(...).menuItems`. `translate` resolves folder
/// `nameKey`s; `notification_center` drops the Notification entry
/// (`notificationLayout === 'notification-center'`).
pub fn load(
    stored_layout: &str,
    stored_dashboards: &str,
    notification_center: bool,
    translate: impl Fn(&str) -> String,
) -> Vec<MenuItem> {
    let dashboards = dashboard_definitions(stored_dashboards);
    let defs = definitions(&dashboards);
    let find = |key: &str| defs.iter().find(|d| d.key == key);
    let default = insert_dashboards(default_layout(), &dashboards, &[]);

    let mut layout = default.clone();
    let mut hidden: Vec<String> = Vec::new();
    if !stored_layout.is_empty() {
        match serde_json::from_str::<Value>(stored_layout) {
            Ok(Value::Array(list)) => layout = insert_dashboards(list, &dashboards, &[]),
            Ok(Value::Object(o)) if o.get("layout").is_some_and(Value::is_array) => {
                hidden = o
                    .get("hiddenKeys")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|k| !k.starts_with("tool-"))
                    .map(String::from)
                    .collect();
                let list = o["layout"].as_array().cloned().unwrap_or_default();
                layout = insert_dashboards(list, &dashboards, &hidden);
            }
            Ok(_) => {}
            Err(_) => {
                layout = default;
                hidden.clear();
            }
        }
    }

    // `buildAppendDefinitions`: built-ins (tools only when in the layout),
    // then dashboards in the layout or hidden.
    let in_layout = layout_keys(&layout);
    let append: Vec<String> = defs
        .iter()
        .filter(|d| {
            if d.custom_label {
                in_layout.contains(&d.key) || hidden.contains(&d.key)
            } else {
                !d.key.starts_with("tool-") || in_layout.contains(&d.key)
            }
        })
        .map(|d| d.key.clone())
        .collect();

    // `normalizeHiddenKeys`: known keys only.
    let hidden: HashSet<String> = hidden.into_iter().filter(|k| find(k).is_some()).collect();
    let mut used: HashSet<String> = HashSet::new();
    let mut items: Vec<MenuItem> = Vec::new();

    let entry_for = |key: &str, source: Option<&Value>| -> Option<Entry> {
        let def = find(key)?;
        let default_icon = normalize_icon(None, &def.icon).to_string();
        let default_icon = if default_icon.is_empty() {
            DEFAULT_NAV_ICON.to_string()
        } else {
            default_icon
        };
        let icon = normalize_icon(source.and_then(|s| s.get("icon")), &default_icon);
        Some(Entry {
            key: def.key.clone(),
            icon: kebab(icon),
            label: def.label.clone(),
            custom_label: def.custom_label,
        })
    };
    let usable = |key: &str, used: &HashSet<String>| {
        !key.is_empty() && !used.contains(key) && !hidden.contains(key) && find(key).is_some()
    };

    for entry in layout.iter().filter(|e| e.is_object()) {
        match entry.get("type").and_then(Value::as_str) {
            Some("item") => {
                let key = entry.get("key").and_then(Value::as_str).unwrap_or("");
                if usable(key, &used) {
                    items.extend(entry_for(key, Some(entry)).map(MenuItem::Entry));
                    used.insert(key.to_string());
                }
            }
            Some("folder") => {
                let list = entry
                    .get("items")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let charts = entry.get("id").and_then(Value::as_str)
                    == Some("default-folder-charts")
                    || entry.get("nameKey").and_then(Value::as_str) == Some("nav_tooltip.charts");
                if charts {
                    for item in &list {
                        let key = folder_item_key(item);
                        if usable(key, &used) {
                            items.extend(entry_for(key, None).map(MenuItem::Entry));
                            used.insert(key.to_string());
                        }
                    }
                    continue;
                }
                let mut children = Vec::new();
                for item in &list {
                    let key = folder_item_key(item);
                    if usable(key, &used) {
                        children.extend(entry_for(key, item.is_object().then_some(item)));
                        used.insert(key.to_string());
                    }
                }
                if children.is_empty() {
                    continue;
                }
                let name_key = entry.get("nameKey").and_then(Value::as_str);
                let name = match name_key {
                    Some(k) => translate(k),
                    None => entry
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                };
                let title = if name.trim().is_empty() {
                    translate("nav_menu.custom_nav.folder_name_placeholder")
                } else {
                    name.trim().to_string()
                };
                let id = entry
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map_or_else(|| format!("nav-folder-{}", items.len()), String::from);
                items.push(MenuItem::Folder {
                    id,
                    icon: kebab(normalize_icon(entry.get("icon"), DEFAULT_FOLDER_ICON)),
                    title,
                    children,
                });
            }
            _ => {}
        }
    }
    for key in &append {
        if usable(key, &used) {
            items.extend(entry_for(key, None).map(MenuItem::Entry));
            used.insert(key.clone());
        }
    }

    if notification_center {
        items = items
            .into_iter()
            .filter_map(|item| match item {
                MenuItem::Entry(e) if e.key == "notification" => None,
                MenuItem::Folder {
                    id,
                    icon,
                    title,
                    children,
                } => {
                    let children: Vec<Entry> = children
                        .into_iter()
                        .filter(|c| c.key != "notification")
                        .collect();
                    (!children.is_empty()).then_some(MenuItem::Folder {
                        id,
                        icon,
                        title,
                        children,
                    })
                }
                other => Some(other),
            })
            .collect();
    }
    items
}

/// `isDashboardEntry`: the `dashboard-<id>` nav keys.
pub fn dashboard_id(key: &str) -> Option<&str> {
    key.strip_prefix(DASHBOARD_PREFIX)
        .filter(|id| !id.is_empty())
}

/// `isToolNavKey`.
pub fn is_tool_key(key: &str) -> bool {
    key.starts_with("tool-")
}

/// A fresh dashboard id (`generateDashboardId`: a v4-shaped UUID).
fn generate_dashboard_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut bytes = [0u8; 16];
    for chunk in bytes.chunks_mut(8) {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        chunk.copy_from_slice(&hasher.finish().to_le_bytes());
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

fn stored_dashboards(stored: &str) -> Vec<Value> {
    serde_json::from_str::<Value>(stored)
        .ok()
        .and_then(|v| v.get("dashboards").and_then(Value::as_array).cloned())
        .unwrap_or_default()
}

/// `createDashboard`: appends an empty dashboard named by
/// `generateNextDashboardName`; returns its id and the new
/// `VRCX_dashboardConfigs` value.
pub fn add_dashboard(stored: &str, base_name: &str) -> (String, String) {
    let mut list = stored_dashboards(stored);
    let base = base_name.trim();
    let base = if base.is_empty() { "Dashboard" } else { base };
    let names: HashSet<&str> = list
        .iter()
        .filter_map(|d| d.get("name").and_then(Value::as_str))
        .filter(|n| !n.is_empty())
        .collect();
    let mut name = base.to_string();
    let mut index = 1;
    while names.contains(name.as_str()) {
        name = format!("{base} {index}");
        index += 1;
    }
    let id = generate_dashboard_id();
    list.push(serde_json::json!({
        "id": id,
        "name": name,
        "icon": format!("lucide:{DEFAULT_DASHBOARD_ICON}"),
        "rows": [],
    }));
    (id, serde_json::json!({ "dashboards": list }).to_string())
}

/// `deleteDashboard`: the new `VRCX_dashboardConfigs` value.
pub fn remove_dashboard(stored: &str, id: &str) -> String {
    let mut list = stored_dashboards(stored);
    list.retain(|d| d.get("id").and_then(Value::as_str).map(str::trim) != Some(id));
    serde_json::json!({ "dashboards": list }).to_string()
}

/// `removeNavKeyFromLayout` over the stored layout: the new
/// `VRCX_customNavMenuLayoutList` value, or `None` when nothing is stored.
pub fn remove_key_from_layout(stored: &str, key: &str) -> Option<String> {
    let parsed = serde_json::from_str::<Value>(stored).ok()?;
    let (layout, hidden) = match parsed {
        Value::Array(list) => (list, Vec::new()),
        Value::Object(o) => (
            o.get("layout").and_then(Value::as_array).cloned()?,
            o.get("hiddenKeys")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        ),
        _ => return None,
    };
    let layout: Vec<Value> = layout
        .into_iter()
        .filter_map(|entry| match entry.get("type").and_then(Value::as_str) {
            Some("item") => {
                (entry.get("key").and_then(Value::as_str) != Some(key)).then_some(entry)
            }
            Some("folder") => {
                let items: Vec<Value> = entry
                    .get("items")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter(|item| folder_item_key(item) != key)
                    .cloned()
                    .collect();
                (!items.is_empty()).then(|| {
                    let mut entry = entry.clone();
                    entry["items"] = Value::Array(items);
                    entry
                })
            }
            _ => Some(entry),
        })
        .collect();
    Some(serde_json::json!({ "layout": layout, "hiddenKeys": hidden }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(items: &[MenuItem]) -> Vec<String> {
        items
            .iter()
            .map(|i| match i {
                MenuItem::Entry(e) => e.key.clone(),
                MenuItem::Folder { id, children, .. } => {
                    format!(
                        "{id}[{}]",
                        children
                            .iter()
                            .map(|c| c.key.as_str())
                            .collect::<Vec<_>>()
                            .join(",")
                    )
                }
            })
            .collect()
    }

    #[test]
    fn default_layout_has_every_built_in_and_no_tools() {
        let items = load("", "", false, |k| k.to_string());
        assert_eq!(
            keys(&items),
            [
                "feed", "friends-locations", "game-log", "instance-history", "player-list", "search",
                "browse-history",
                "default-folder-favorites[favorite-friends,favorite-groups,favorite-worlds,favorite-avatars]",
                "default-folder-social[friend-log,friend-list,moderation]",
                "notification", "my-avatars", "activity", "charts-mutual", "tools",
            ]
        );
        let MenuItem::Entry(e) = &items[4] else {
            panic!()
        };
        assert_eq!(e.icon, "gamepad-2");
    }

    #[test]
    fn stored_layout_hides_repeats_and_appends() {
        let stored = r#"{"layout":[
            {"type":"item","key":"dashboard-a"},
            {"type":"item","key":"feed","icon":"lucide:Heart"},
            {"type":"item","key":"feed"},
            {"type":"folder","id":"f","name":" Mine ","icon":"Nope","items":["search",{"key":"tool-gallery","icon":"lucide:Star"}]},
            {"type":"folder","id":"default-folder-charts","items":["charts-mutual"]}
        ],"hiddenKeys":["game-log","tool-gallery","bogus"]}"#;
        let dashboards = r#"{"dashboards":[{"id":"a","name":"New Dashboard"},{"id":""}]}"#;
        let items = load(stored, dashboards, true, |k| k.to_string());
        let k = keys(&items);
        assert_eq!(
            &k[..4],
            [
                "dashboard-a",
                "feed",
                "f[search,tool-gallery]",
                "charts-mutual"
            ]
        );
        assert!(!k.contains(&"game-log".to_string()));
        assert!(!k.contains(&"notification".to_string()));
        assert!(k.contains(&"tools".to_string()));
        let MenuItem::Entry(feed) = &items[1] else {
            panic!()
        };
        assert_eq!(feed.icon, "heart");
        let MenuItem::Folder {
            title,
            icon,
            children,
            ..
        } = &items[2]
        else {
            panic!()
        };
        assert_eq!((title.as_str(), icon.as_str()), ("Mine", "folder"));
        assert_eq!(children[1].icon, "star");
        let MenuItem::Entry(d) = &items[0] else {
            panic!()
        };
        assert_eq!(
            (d.label.as_str(), d.icon.as_str(), d.custom_label),
            ("New Dashboard", "layout-dashboard", true)
        );
    }

    #[test]
    fn kebab_names() {
        assert_eq!(kebab("UserRoundCheck"), "user-round-check");
        assert_eq!(kebab("Gamepad2"), "gamepad-2");
    }
}
