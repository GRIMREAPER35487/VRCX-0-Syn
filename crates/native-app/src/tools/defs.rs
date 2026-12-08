//! The tool catalog (`shared/constants/tools.ts`: `toolCategories`,
//! `toolDefinitions`, the key normalisers) and the pure parts of
//! `toolsPageHelpers.ts` / `toolActionService.ts` (drag ids, layout key
//! collection, nav item insert and remove, capability gating).

use std::collections::HashSet;

use serde_json::{json, Value};

/// `ToolCategoryKey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Image,
    Shortcuts,
    Automation,
    Group,
    Vrchat,
    Data,
    Debug,
    Other,
}

/// `toolCategories`, in page order.
pub const CATEGORIES: [Category; 8] = [
    Category::Image,
    Category::Shortcuts,
    Category::Automation,
    Category::Group,
    Category::Vrchat,
    Category::Data,
    Category::Debug,
    Category::Other,
];

impl Category {
    pub fn key(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Shortcuts => "shortcuts",
            Self::Automation => "automation",
            Self::Group => "group",
            Self::Vrchat => "vrchat",
            Self::Data => "data",
            Self::Debug => "debug",
            Self::Other => "other",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Image => "view.tools.pictures.header",
            Self::Shortcuts => "view.tools.shortcuts.header",
            Self::Automation => "view.tools.category.automation",
            Self::Group => "view.tools.group.header",
            Self::Vrchat => "view.tools.category.vrchat",
            Self::Data => "view.tools.category.data",
            Self::Debug => "view.tools.category.debug",
            Self::Other => "view.tools.other.header",
        }
    }
}

/// `ToolHostCapabilityKey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    GameLaunch,
    GameProcessMonitor,
    RegistryPrefs,
    ScreenshotCache,
    VrchatPathDiscovery,
}

impl Capability {
    const ALL: [Capability; 5] = [
        Self::GameLaunch,
        Self::GameProcessMonitor,
        Self::RegistryPrefs,
        Self::ScreenshotCache,
        Self::VrchatPathDiscovery,
    ];

    fn index(self) -> usize {
        Self::ALL.iter().position(|c| *c == self).unwrap_or(0)
    }

    /// The `hostCapabilities` key, for the fallback reason text.
    fn name(self) -> &'static str {
        match self {
            Self::GameLaunch => "gameLaunch",
            Self::GameProcessMonitor => "gameProcessMonitor",
            Self::RegistryPrefs => "registryPrefs",
            Self::ScreenshotCache => "screenshotCache",
            Self::VrchatPathDiscovery => "vrchatPathDiscovery",
        }
    }
}

/// `CapabilityStatus` as the tools read it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CapabilityState {
    pub supported: bool,
    pub enabled: bool,
    pub available: bool,
    pub reason: Option<String>,
}

/// The host's capability table (`hostCapabilities`).
#[derive(Clone, Debug, Default)]
pub struct Capabilities([CapabilityState; 5]);

impl Capabilities {
    pub fn new(mut status: impl FnMut(Capability) -> CapabilityState) -> Self {
        Self(Capability::ALL.map(&mut status))
    }

    fn get(&self, capability: Capability) -> &CapabilityState {
        &self.0[capability.index()]
    }
}

/// `ToolAppApiMethod`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppApi {
    VrcPhotosFolder,
    VrcScreenshotsFolder,
    VrcxAppDataFolder,
    VrcAppDataFolder,
    CrashDumps,
}

/// `ToolAction`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
pub enum Action {
    /// `route`: the page of `tool-<key>`.
    Route,
    /// `app-api`: success and error message keys follow in [`Tool`].
    AppApi(AppApi),
    /// `store-action`: a system dialog (`vrchat-config`, `launch-options`,
    /// `registry-backup`), opened by the tool key.
    StoreAction,
    /// `dialog` with its `dialogKey`.
    Dialog(&'static str),
}

/// `ToolDefinition`.
#[derive(Clone, Copy, Debug)]
pub struct Tool {
    pub key: &'static str,
    pub category: Category,
    /// `navIcon` without the `lucide:` prefix.
    pub nav_icon: &'static str,
    pub title_key: &'static str,
    pub description_key: &'static str,
    pub nav_eligible: bool,
    pub capabilities: &'static [Capability],
    /// `requiredCapabilityMode: 'supported'`.
    pub supported_mode: bool,
    pub action: Action,
}

const FOLDER_OPENED: &str = "message.file.folder_opened";
const FOLDER_MISSING: &str = "message.file.folder_missing";

impl Tool {
    /// The `successMessageKey` and `errorMessageKey` of an `app-api` tool.
    pub fn app_api_messages(&self) -> (&'static str, &'static str) {
        (FOLDER_OPENED, FOLDER_MISSING)
    }
}

const fn tool(
    key: &'static str,
    category: Category,
    nav_icon: &'static str,
    title_key: &'static str,
    description_key: &'static str,
    capabilities: &'static [Capability],
    action: Action,
) -> Tool {
    Tool {
        key,
        category,
        nav_icon,
        title_key,
        description_key,
        nav_eligible: true,
        capabilities,
        supported_mode: false,
        action,
    }
}

use Capability as C;

/// `toolDefinitions`.
pub const TOOLS: &[Tool] = &[
    tool(
        "screenshot-metadata",
        Category::Image,
        "Camera",
        "view.tools.pictures.screenshot",
        "view.tools.pictures.screenshot_description",
        &[C::ScreenshotCache],
        Action::Route,
    ),
    tool(
        "gallery",
        Category::Image,
        "Images",
        "view.tools.pictures.gallery",
        "view.tools.pictures.gallery_description",
        &[C::ScreenshotCache],
        Action::Route,
    ),
    tool(
        "inventory",
        Category::Image,
        "Package",
        "view.tools.pictures.inventory",
        "view.tools.pictures.inventory_description",
        &[],
        Action::Route,
    ),
    tool(
        "vrc-photos",
        Category::Shortcuts,
        "Folder",
        "view.tools.pictures.pictures.vrc_photos",
        "view.tools.pictures.pictures.vrc_photos_description",
        &[C::VrchatPathDiscovery],
        Action::AppApi(AppApi::VrcPhotosFolder),
    ),
    tool(
        "steam-screenshots",
        Category::Shortcuts,
        "Image",
        "view.tools.pictures.pictures.steam_screenshots",
        "view.tools.pictures.pictures.steam_screenshots_description",
        &[C::ScreenshotCache],
        Action::AppApi(AppApi::VrcScreenshotsFolder),
    ),
    tool(
        "vrcx-data",
        Category::Shortcuts,
        "Database",
        "view.tools.shortcuts.vrcx_data",
        "view.tools.shortcuts.vrcx_data_description",
        &[],
        Action::AppApi(AppApi::VrcxAppDataFolder),
    ),
    tool(
        "vrchat-data",
        Category::Shortcuts,
        "ServerCog",
        "view.tools.shortcuts.vrchat_data",
        "view.tools.shortcuts.vrchat_data_description",
        &[C::VrchatPathDiscovery],
        Action::AppApi(AppApi::VrcAppDataFolder),
    ),
    tool(
        "vrchat-log",
        Category::Debug,
        "FileText",
        "view.tools.system_tools.vrchat_log",
        "view.tools.system_tools.vrchat_log_description",
        &[C::VrchatPathDiscovery],
        Action::Route,
    ),
    tool(
        "profile-backup",
        Category::Data,
        "DatabaseBackup",
        "profile_backup.header",
        "profile_backup.tools_description",
        &[],
        Action::Dialog("profile-backup"),
    ),
    tool(
        "offline-record",
        Category::Data,
        "Server",
        "offline_record.header",
        "offline_record.tools_description",
        &[],
        Action::Dialog("offline-record"),
    ),
    tool(
        "llm-endpoints",
        Category::Other,
        "Plug",
        "view.tools.system_tools.llm_endpoints",
        "view.tools.system_tools.llm_endpoints_description",
        &[],
        Action::Dialog("llm-endpoints"),
    ),
    tool(
        "crash-dumps",
        Category::Shortcuts,
        "Archive",
        "view.tools.shortcuts.crash_dumps",
        "view.tools.shortcuts.crash_dumps_description",
        &[C::VrchatPathDiscovery],
        Action::AppApi(AppApi::CrashDumps),
    ),
    tool(
        "vrchat-config",
        Category::Vrchat,
        "SlidersHorizontal",
        "view.tools.system_tools.vrchat_config",
        "view.tools.system_tools.vrchat_config_description",
        &[C::VrchatPathDiscovery],
        Action::StoreAction,
    ),
    Tool {
        supported_mode: true,
        ..tool(
            "launch-options",
            Category::Vrchat,
            "SquareTerminal",
            "view.settings.advanced.advanced.launch_options",
            "view.tools.system_tools.launch_options_description",
            &[C::GameLaunch],
            Action::StoreAction,
        )
    },
    tool(
        "chatbox",
        Category::Vrchat,
        "MessageSquareText",
        "view.tools.chatbox.title",
        "view.tools.chatbox.description",
        &[C::GameProcessMonitor],
        Action::Route,
    ),
    tool(
        "app-launcher",
        Category::Automation,
        "Rocket",
        "view.tools.system_tools.app_launcher",
        "view.tools.system_tools.app_launcher_description",
        &[C::GameProcessMonitor, C::GameLaunch],
        Action::Dialog("app-launcher"),
    ),
    tool(
        "registry-backup",
        Category::Data,
        "Archive",
        "view.settings.advanced.advanced.vrc_registry_backup",
        "view.tools.system_tools.registry_backup_description",
        &[C::RegistryPrefs],
        Action::StoreAction,
    ),
    tool(
        "presence-schedule",
        Category::Automation,
        "CalendarDays",
        "view.tools.social_automation.status_schedule",
        "view.tools.social_automation.status_schedule_description",
        &[],
        Action::Dialog("presence-schedule"),
    ),
    tool(
        "presence-room-rules",
        Category::Automation,
        "UsersRound",
        "view.tools.social_automation.room_status_rules",
        "view.tools.social_automation.room_status_rules_description",
        &[],
        Action::Dialog("presence-room-rules"),
    ),
    tool(
        "presence-invite-requests",
        Category::Automation,
        "MessageSquareText",
        "view.tools.social_automation.invite_request_auto_reply",
        "view.tools.social_automation.invite_request_auto_reply_description",
        &[],
        Action::Dialog("presence-invite-requests"),
    ),
    tool(
        "group-calendar",
        Category::Group,
        "CalendarDays",
        "view.tools.group.calendar",
        "view.tools.group.calendar_description",
        &[],
        Action::Dialog("group-calendar"),
    ),
    tool(
        "my-groups",
        Category::Group,
        "UsersRound",
        "view.tools.group.my_groups",
        "view.tools.group.my_groups_description",
        &[],
        Action::Route,
    ),
    tool(
        "group-moderation",
        Category::Group,
        "ShieldUser",
        "view.tools.group.moderation",
        "view.tools.group.moderation_description",
        &[],
        Action::Route,
    ),
    tool(
        "discord-names",
        Category::Data,
        "Users",
        "view.tools.export.discord_names",
        "view.tools.user.discord_names_description",
        &[],
        Action::Dialog("export-discord-names"),
    ),
    tool(
        "export-notes",
        Category::Data,
        "FileText",
        "view.tools.export.export_notes",
        "view.tools.export.export_notes_description",
        &[],
        Action::Dialog("note-export"),
    ),
    tool(
        "export-friend-list",
        Category::Data,
        "Contact",
        "view.tools.export.export_friend_list",
        "view.tools.user.export_friend_list_description",
        &[],
        Action::Dialog("export-friends-list"),
    ),
    tool(
        "export-own-avatars",
        Category::Data,
        "Download",
        "view.tools.export.export_own_avatars",
        "view.tools.user.export_own_avatars_description",
        &[],
        Action::Dialog("export-avatars-list"),
    ),
    tool(
        "edit-invite-message",
        Category::Other,
        "MessageSquareText",
        "view.tools.other.edit_invite_message",
        "view.tools.other.edit_invite_message_description",
        &[],
        Action::Dialog("edit-invite-messages"),
    ),
    tool(
        "moderation-reports",
        Category::Other,
        "Flag",
        "view.tools.other.moderation_reports",
        "view.tools.other.moderation_reports_description",
        &[],
        Action::Dialog("moderation-reports"),
    ),
    tool(
        "purchase-history",
        Category::Other,
        "Receipt",
        "view.tools.other.purchase_history",
        "view.tools.other.purchase_history_description",
        &[],
        Action::Dialog("purchase-history"),
    ),
];

/// `quickAccessConfigKey`.
pub const QUICK_ACCESS_CONFIG_KEY: &str = "VRCX_toolsQuickAccessList";
/// `recentToolsConfigKey`.
pub const RECENT_TOOLS_CONFIG_KEY: &str = "VRCX_toolsRecentList";
/// `RECENT_TOOLS_LIMIT`.
pub const RECENT_TOOLS_LIMIT: usize = 3;

/// `quickAccessDropId`.
pub const QUICK_ACCESS_DROP_ID: &str = "tools-quick-access-drop-zone";
/// `toolCatalogDropId`.
pub const TOOL_CATALOG_DROP_ID: &str = "tools-catalog-drop-zone";
const QUICK_ACCESS_DRAG_PREFIX: &str = "tools-quick-access-tool:";
const CATALOG_DRAG_PREFIX: &str = "tools-catalog-tool:";

/// `toolDefinitionMap.get`.
pub fn find(key: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.key == key)
}

/// `knownToolKeys.has`.
pub fn is_known(key: &str) -> bool {
    find(key).is_some()
}

/// `getToolsByCategory`.
pub fn tools_by_category(category: Category) -> impl Iterator<Item = &'static Tool> {
    TOOLS.iter().filter(move |tool| tool.category == category)
}

/// `legacyToolKeyAliases`.
fn legacy_alias(key: &str) -> Option<&'static str> {
    match key {
        "auto-change-status" => Some("presence-room-rules"),
        _ => None,
    }
}

/// `normalizePinnedToolKey`.
pub fn normalize_pinned_key(key: &str) -> String {
    legacy_alias(key).unwrap_or(key).to_string()
}

/// `normalizeQuickAccessToolKeys`: known keys, aliases resolved, no
/// duplicates.
pub fn normalize_quick_access_keys(value: &Value) -> Vec<String> {
    let Some(list) = value.as_array() else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut keys = Vec::new();
    for raw in list {
        let text = match raw {
            Value::String(text) => text.clone(),
            Value::Null | Value::Bool(false) => String::new(),
            Value::Number(n) if n.as_f64() == Some(0.) => String::new(),
            other => other.to_string(),
        };
        let key = normalize_pinned_key(&text);
        if !is_known(&key) || !seen.insert(key.clone()) {
            continue;
        }
        keys.push(key);
    }
    keys
}

/// `parseQuickAccessToolKeys`.
pub fn parse_quick_access_keys(value: &str) -> Vec<String> {
    let value = if value.is_empty() { "[]" } else { value };
    serde_json::from_str::<Value>(value)
        .map(|v| normalize_quick_access_keys(&v))
        .unwrap_or_default()
}

/// `normalizeRecentToolKeys`.
pub fn normalize_recent_keys(keys: &[String]) -> Vec<String> {
    let value = Value::Array(keys.iter().cloned().map(Value::String).collect());
    let mut keys = normalize_quick_access_keys(&value);
    keys.truncate(RECENT_TOOLS_LIMIT);
    keys
}

/// `parseRecentToolKeys`.
pub fn parse_recent_keys(value: &str) -> Vec<String> {
    let value = if value.is_empty() { "[]" } else { value };
    serde_json::from_str::<Value>(value)
        .map(|v| {
            let mut keys = normalize_quick_access_keys(&v);
            keys.truncate(RECENT_TOOLS_LIMIT);
            keys
        })
        .unwrap_or_default()
}

/// `recordRecentToolOpen`'s new list: `key` first, the rest after it.
pub fn recent_after_open(current: &[String], key: &str) -> Option<Vec<String>> {
    let key = normalize_recent_keys(&[key.to_string()])
        .into_iter()
        .next()?;
    let mut next = vec![key.clone()];
    next.extend(current.iter().filter(|k| **k != key).cloned());
    Some(normalize_recent_keys(&next))
}

/// `getEquivalentToolNavKeys`: `tool-<key>` and the legacy aliases of it.
pub fn equivalent_nav_keys(key: &str) -> Vec<String> {
    let key = normalize_pinned_key(key);
    let mut keys = vec![key.clone()];
    if key == "presence-room-rules" {
        keys.push("auto-change-status".to_string());
    }
    keys.into_iter().map(|k| format!("tool-{k}")).collect()
}

/// `getQuickAccessDragId`.
pub fn quick_access_drag_id(key: &str) -> String {
    format!("{QUICK_ACCESS_DRAG_PREFIX}{key}")
}

/// `getCatalogDragId`.
pub fn catalog_drag_id(key: &str) -> String {
    format!("{CATALOG_DRAG_PREFIX}{key}")
}

/// Where a drag id comes from (`data.source`) and its tool key.
fn parse_drag_id(id: &str) -> Option<(DragSource, &str)> {
    if let Some(key) = id.strip_prefix(QUICK_ACCESS_DRAG_PREFIX) {
        Some((DragSource::QuickAccess, key))
    } else {
        id.strip_prefix(CATALOG_DRAG_PREFIX)
            .map(|key| (DragSource::Catalog, key))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragSource {
    QuickAccess,
    Catalog,
}

/// `addQuickAccessToolByKey`: `key` before `before` (or at the end), unless
/// it is listed already.
pub fn add_quick_access(current: &[String], key: &str, before: &str) -> Vec<String> {
    let key = normalize_pinned_key(key);
    let before = normalize_pinned_key(before);
    if current.contains(&key) {
        return current.to_vec();
    }
    let mut next = current.to_vec();
    match next.iter().position(|k| *k == before) {
        Some(index) => next.insert(index, key),
        None => next.push(key),
    }
    next
}

/// `reorderQuickAccessTool`: `active` moved to where `over` is.
pub fn reorder_quick_access(current: &[String], active: &str, over: &str) -> Vec<String> {
    let active = normalize_pinned_key(active);
    let over = normalize_pinned_key(over);
    if over.is_empty() || active == over {
        return current.to_vec();
    }
    let (Some(from), Some(to)) = (
        current.iter().position(|k| *k == active),
        current.iter().position(|k| *k == over),
    ) else {
        return current.to_vec();
    };
    let mut next = current.to_vec();
    let item = next.remove(from);
    next.insert(to, item);
    next
}

/// `handleQuickAccessDragEnd`: the new quick access list after `active` was
/// dropped on `over` (drag ids and drop zone ids), or `None` when nothing
/// changes.
pub fn quick_access_after_drag(
    current: &[String],
    active: &str,
    over: Option<&str>,
) -> Option<Vec<String>> {
    let (source, active_key) = parse_drag_id(active)?;
    let active_key = normalize_pinned_key(active_key);
    if !is_known(&active_key) {
        return None;
    }
    let over = over?;
    if source == DragSource::QuickAccess && over == TOOL_CATALOG_DROP_ID {
        return Some(
            current
                .iter()
                .filter(|k| **k != active_key)
                .cloned()
                .collect(),
        );
    }
    let over_key = parse_drag_id(over)
        .filter(|(over_source, _)| *over_source == DragSource::QuickAccess)
        .map(|(_, key)| key);
    if over != QUICK_ACCESS_DROP_ID && over_key.is_none() {
        return None;
    }
    let over_key = over_key.unwrap_or("");
    let next = match source {
        DragSource::Catalog => add_quick_access(current, &active_key, over_key),
        DragSource::QuickAccess => reorder_quick_access(current, &active_key, over_key),
    };
    (next != current).then_some(next)
}

fn folder_item_key(item: &Value) -> &str {
    match item {
        Value::String(text) => text,
        Value::Object(map) => map.get("key").and_then(Value::as_str).unwrap_or(""),
        _ => "",
    }
}

/// `collectLayoutKeys`.
pub fn collect_layout_keys(layout: &[Value]) -> HashSet<String> {
    let mut keys = HashSet::new();
    for entry in layout.iter().filter(|e| e.is_object()) {
        match entry.get("type").and_then(Value::as_str) {
            Some("item") => {
                if let Some(key) = entry.get("key").and_then(Value::as_str) {
                    keys.insert(key.to_string());
                }
            }
            Some("folder") => {
                for item in entry
                    .get("items")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let key = folder_item_key(item);
                    if !key.is_empty() {
                        keys.insert(key.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    keys
}

/// `insertToolNavItem`: before the `tools` (or `direct-access`) entry,
/// else at the end.
pub fn insert_tool_nav_item(layout: &[Value], nav_key: &str) -> Vec<Value> {
    let mut next = layout.to_vec();
    if collect_layout_keys(&next).contains(nav_key) {
        return next;
    }
    let at = next.iter().position(|entry| {
        entry.get("type").and_then(Value::as_str) == Some("item")
            && matches!(
                entry.get("key").and_then(Value::as_str),
                Some("tools") | Some("direct-access")
            )
    });
    let item = json!({ "type": "item", "key": nav_key });
    match at {
        Some(index) => next.insert(index, item),
        None => next.push(item),
    }
    next
}

/// `removeToolNavItem`: drops `nav_keys` from items and folders (an empty
/// folder goes too).
pub fn remove_tool_nav_items(layout: &[Value], nav_keys: &[String]) -> Vec<Value> {
    layout
        .iter()
        .filter_map(|entry| {
            if !entry.is_object() {
                return Some(entry.clone());
            }
            match entry.get("type").and_then(Value::as_str) {
                Some("item") if entry.get("key").and_then(Value::as_str).is_some() => {
                    let key = entry["key"].as_str().unwrap_or("");
                    (!nav_keys.iter().any(|k| k == key)).then(|| entry.clone())
                }
                Some("folder") if entry.get("items").is_some_and(Value::is_array) => {
                    let items: Vec<Value> = entry["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|item| {
                            let key = folder_item_key(item);
                            !nav_keys.iter().any(|k| k == key)
                        })
                        .cloned()
                        .collect();
                    (!items.is_empty()).then(|| {
                        let mut folder = entry.clone();
                        folder["items"] = Value::Array(items);
                        folder
                    })
                }
                _ => Some(entry.clone()),
            }
        })
        .collect()
}

/// `isToolCapabilityAvailable` with a capability table.
pub fn is_capability_available(tool: &Tool, capabilities: &Capabilities) -> bool {
    tool.capabilities.iter().all(|capability| {
        let status = capabilities.get(*capability);
        if tool.supported_mode {
            status.supported && status.enabled
        } else {
            status.available
        }
    })
}

/// `getToolCapabilityUnavailableReason`: the first capability's reason.
pub fn capability_unavailable_reason(tool: &Tool, capabilities: &Capabilities) -> String {
    let Some(capability) = tool.capabilities.first() else {
        return String::new();
    };
    capabilities
        .get(*capability)
        .reason
        .clone()
        .filter(|reason| !reason.is_empty())
        .unwrap_or_else(|| format!("{} is unavailable in the current host.", capability.name()))
}

/// The tools of every category that the host can run
/// (`useToolsPageState`'s `categories`), empty categories left out.
pub fn available_categories(capabilities: &Capabilities) -> Vec<(Category, Vec<&'static Tool>)> {
    CATEGORIES
        .iter()
        .map(|category| {
            (
                *category,
                tools_by_category(*category)
                    .filter(|tool| is_capability_available(tool, capabilities))
                    .collect::<Vec<_>>(),
            )
        })
        .filter(|(_, tools)| !tools.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(list: &[&str]) -> Vec<String> {
        list.iter().map(|k| k.to_string()).collect()
    }

    fn all_available() -> Capabilities {
        Capabilities::new(|_| CapabilityState {
            supported: true,
            enabled: true,
            available: true,
            reason: None,
        })
    }

    #[test]
    fn tool_keys_are_unique_and_nav_keys_cover_them() {
        let mut seen = HashSet::new();
        for tool in TOOLS {
            assert!(seen.insert(tool.key), "duplicate {}", tool.key);
        }
        assert_eq!(TOOLS.len(), 30);
    }

    #[test]
    fn quick_access_keys_drop_unknown_duplicates_and_resolve_aliases() {
        let value = json!(["gallery", "nope", "gallery", "auto-change-status", 3, null]);
        assert_eq!(
            normalize_quick_access_keys(&value),
            keys(&["gallery", "presence-room-rules"])
        );
        assert!(normalize_quick_access_keys(&json!({})).is_empty());
        assert_eq!(parse_quick_access_keys("not json"), Vec::<String>::new());
        assert_eq!(parse_quick_access_keys(""), Vec::<String>::new());
        assert_eq!(
            parse_quick_access_keys("[\"inventory\"]"),
            keys(&["inventory"])
        );
    }

    #[test]
    fn recent_keys_keep_three_and_move_the_opened_tool_first() {
        let current = keys(&["gallery", "inventory", "chatbox"]);
        assert_eq!(
            recent_after_open(&current, "vrchat-log").unwrap(),
            keys(&["vrchat-log", "gallery", "inventory"])
        );
        assert_eq!(
            recent_after_open(&current, "chatbox").unwrap(),
            keys(&["chatbox", "gallery", "inventory"])
        );
        assert!(recent_after_open(&current, "unknown").is_none());
        assert_eq!(
            parse_recent_keys("[\"gallery\",\"inventory\",\"chatbox\",\"my-groups\"]"),
            keys(&["gallery", "inventory", "chatbox"])
        );
    }

    #[test]
    fn equivalent_nav_keys_include_the_legacy_alias() {
        assert_eq!(
            equivalent_nav_keys("auto-change-status"),
            keys(&["tool-presence-room-rules", "tool-auto-change-status"])
        );
        assert_eq!(equivalent_nav_keys("gallery"), keys(&["tool-gallery"]));
    }

    #[test]
    fn adds_before_a_listed_tool_or_at_the_end() {
        let current = keys(&["gallery", "inventory"]);
        assert_eq!(
            add_quick_access(&current, "chatbox", "inventory"),
            keys(&["gallery", "chatbox", "inventory"])
        );
        assert_eq!(
            add_quick_access(&current, "chatbox", ""),
            keys(&["gallery", "inventory", "chatbox"])
        );
        assert_eq!(add_quick_access(&current, "gallery", "inventory"), current);
    }

    #[test]
    fn drag_end_adds_reorders_and_removes() {
        let current = keys(&["gallery", "inventory"]);
        let catalog = catalog_drag_id("chatbox");
        let quick = quick_access_drag_id("inventory");
        assert_eq!(
            quick_access_after_drag(&current, &catalog, Some(QUICK_ACCESS_DROP_ID)),
            Some(keys(&["gallery", "inventory", "chatbox"]))
        );
        assert_eq!(
            quick_access_after_drag(&current, &catalog, Some(&quick_access_drag_id("gallery"))),
            Some(keys(&["chatbox", "gallery", "inventory"]))
        );
        assert_eq!(
            quick_access_after_drag(&current, &quick, Some(&quick_access_drag_id("gallery"))),
            Some(keys(&["inventory", "gallery"]))
        );
        assert_eq!(
            quick_access_after_drag(&current, &quick, Some(TOOL_CATALOG_DROP_ID)),
            Some(keys(&["gallery"]))
        );
        assert_eq!(quick_access_after_drag(&current, &quick, None), None);
        assert_eq!(
            quick_access_after_drag(&current, &catalog, Some(TOOL_CATALOG_DROP_ID)),
            None
        );
        assert_eq!(
            quick_access_after_drag(
                &current,
                "tools-catalog-tool:nope",
                Some(QUICK_ACCESS_DROP_ID)
            ),
            None
        );
    }

    #[test]
    fn collects_keys_of_items_and_folders() {
        let layout = vec![
            json!({"type": "item", "key": "feed"}),
            json!({"type": "folder", "id": "f", "items": ["a", {"key": "b"}, 4]}),
            json!("junk"),
        ];
        let found = collect_layout_keys(&layout);
        assert_eq!(found.len(), 3);
        assert!(found.contains("feed") && found.contains("a") && found.contains("b"));
        assert!(collect_layout_keys(&[]).is_empty());
    }

    #[test]
    fn inserts_a_tool_before_the_tools_entry() {
        let layout = vec![
            json!({"type": "item", "key": "feed"}),
            json!({"type": "item", "key": "tools"}),
        ];
        let next = insert_tool_nav_item(&layout, "tool-gallery");
        assert_eq!(next[1], json!({"type": "item", "key": "tool-gallery"}));
        assert_eq!(insert_tool_nav_item(&next, "tool-gallery"), next);
        let plain = vec![json!({"type": "item", "key": "feed"})];
        assert_eq!(insert_tool_nav_item(&plain, "tool-gallery").len(), 2);
    }

    #[test]
    fn removes_tool_items_and_empties_folders() {
        let layout = vec![
            json!({"type": "item", "key": "tool-gallery"}),
            json!({"type": "folder", "id": "f", "items": ["tool-gallery"]}),
            json!({"type": "folder", "id": "g", "items": ["tool-gallery", "feed"]}),
            json!({"type": "item", "key": "feed"}),
        ];
        let next = remove_tool_nav_items(&layout, &keys(&["tool-gallery"]));
        assert_eq!(
            next,
            vec![
                json!({"type": "folder", "id": "g", "items": ["feed"]}),
                json!({"type": "item", "key": "feed"}),
            ]
        );
    }

    #[test]
    fn capability_gating_follows_the_mode() {
        let launch = find("launch-options").unwrap();
        let photos = find("vrc-photos").unwrap();
        let mut caps = all_available();
        assert!(is_capability_available(launch, &caps));
        caps = Capabilities::new(|c| CapabilityState {
            supported: true,
            enabled: c != Capability::GameLaunch,
            available: c != Capability::VrchatPathDiscovery,
            reason: (c == Capability::VrchatPathDiscovery).then(|| "no path".to_string()),
        });
        assert!(!is_capability_available(launch, &caps));
        assert!(!is_capability_available(photos, &caps));
        assert_eq!(capability_unavailable_reason(photos, &caps), "no path");
        assert_eq!(
            capability_unavailable_reason(launch, &caps),
            "gameLaunch is unavailable in the current host."
        );
        assert!(is_capability_available(find("gallery").unwrap(), &caps));
    }

    #[test]
    fn categories_without_available_tools_are_left_out() {
        let none = Capabilities::default();
        let categories = available_categories(&none);
        assert!(categories.iter().all(|(_, tools)| !tools.is_empty()));
        assert!(!categories.iter().any(|(c, _)| *c == Category::Vrchat));
        assert_eq!(available_categories(&all_available()).len(), 8);
    }
}
