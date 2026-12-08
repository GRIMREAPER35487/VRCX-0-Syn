//! The dashboards' data, as pure logic: `dashboardRepository.ts` (the
//! stored rows and panels, `cloneRows`, `sanitizeDashboard`), the panel
//! registry (`dashboardRegistry.ts`), the config helpers
//! (`dashboardConfig.ts`) and the preview model
//! (`dashboardPanelPreviewModel.ts`).

use serde_json::{json, Map, Value};

/// `DEFAULT_DASHBOARD_ICON`.
pub const DEFAULT_ICON: &str = "lucide:LayoutDashboard";

// ------------------------------------------------------------ Repository

/// `DashboardDirection`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Horizontal,
    Vertical,
}

impl Direction {
    pub fn key(self) -> &'static str {
        match self {
            Direction::Horizontal => "horizontal",
            Direction::Vertical => "vertical",
        }
    }
}

/// `DashboardPanel`: a page key, or a key with its config.
#[derive(Clone, Debug, PartialEq)]
pub enum Panel {
    Key(String),
    Config {
        key: String,
        config: Map<String, Value>,
    },
}

impl Panel {
    /// `resolveDashboardPanelKey`.
    pub fn key(&self) -> &str {
        match self {
            Panel::Key(key) | Panel::Config { key, .. } => key,
        }
    }

    /// `getDashboardPanelConfig`.
    pub fn config(&self) -> Map<String, Value> {
        match self {
            Panel::Key(_) => Map::new(),
            Panel::Config { config, .. } => config.clone(),
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            Panel::Key(key) => Value::String(key.clone()),
            Panel::Config { key, config } => json!({ "key": key, "config": config }),
        }
    }

    /// `clonePanel`.
    pub fn from_value(value: &Value) -> Option<Panel> {
        match value {
            Value::String(key) if !key.is_empty() => Some(Panel::Key(key.clone())),
            Value::Object(map) => {
                let key = map
                    .get("key")
                    .and_then(Value::as_str)
                    .filter(|k| !k.is_empty())?;
                let config = match map.get("config") {
                    Some(Value::Object(config)) => config.clone(),
                    _ => Map::new(),
                };
                Some(Panel::Config {
                    key: key.to_string(),
                    config,
                })
            }
            _ => None,
        }
    }
}

/// `DashboardRow`.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: Option<String>,
    pub panels: Vec<Option<Panel>>,
    pub direction: Direction,
}

impl Row {
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        if let Some(id) = &self.id {
            map.insert("id".into(), Value::String(id.clone()));
        }
        map.insert(
            "panels".into(),
            Value::Array(
                self.panels
                    .iter()
                    .map(|p| p.as_ref().map_or(Value::Null, Panel::to_value))
                    .collect(),
            ),
        );
        map.insert(
            "direction".into(),
            Value::String(self.direction.key().into()),
        );
        Value::Object(map)
    }
}

/// `Dashboard`.
#[derive(Clone, Debug, PartialEq)]
pub struct Dashboard {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub rows: Vec<Row>,
}

/// `generateDashboardRowId`: a v4-shaped UUID.
pub fn generate_row_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut bytes = [0u8; 16];
    for chunk in bytes.chunks_mut(8) {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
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

/// `cloneRows` (`dashboardRepository`): at most two panels per row, rows
/// with none dropped; ids are generated only when asked.
pub fn clone_rows(rows: &Value, generate_missing_ids: bool) -> Vec<Row> {
    let Some(rows) = rows.as_array() else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let source = row.as_object()?;
            let panels: Vec<Option<Panel>> = source
                .get("panels")
                .and_then(Value::as_array)
                .map(|p| p.iter().take(2).map(Panel::from_value).collect())
                .unwrap_or_default();
            if panels.is_empty() {
                return None;
            }
            let id = source
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_string)
                .or_else(|| generate_missing_ids.then(generate_row_id));
            Some(Row {
                id,
                panels,
                direction: if source.get("direction").and_then(Value::as_str) == Some("vertical") {
                    Direction::Vertical
                } else {
                    Direction::Horizontal
                },
            })
        })
        .collect()
}

/// `cloneDashboardRows` (`dashboardConfig`).
pub fn clone_dashboard_rows(rows: &Value) -> Vec<Row> {
    clone_rows(rows, false)
}

/// `sanitizeDashboard`: the id and name trimmed, the rows cloned. The icon
/// is kept as stored (the nav reads it through its own normalisation).
pub fn sanitize_dashboard(dashboard: &Value, generate_missing_ids: bool) -> Option<Dashboard> {
    let map = dashboard.as_object()?;
    let text = |key: &str| {
        map.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
    };
    let id = text("id")?.to_string();
    Some(Dashboard {
        id,
        name: text("name").unwrap_or("Dashboard").to_string(),
        icon: text("icon").unwrap_or(DEFAULT_ICON).to_string(),
        rows: clone_rows(
            map.get("rows").unwrap_or(&Value::Null),
            generate_missing_ids,
        ),
    })
}

/// `getDashboards` over the stored `VRCX_dashboardConfigs` text.
pub fn load_dashboards(stored: &str) -> Vec<Dashboard> {
    let Ok(parsed) = serde_json::from_str::<Value>(stored) else {
        return Vec::new();
    };
    parsed
        .get("dashboards")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|d| sanitize_dashboard(d, false))
                .collect()
        })
        .unwrap_or_default()
}

/// `saveDashboards`: the new `VRCX_dashboardConfigs` text; rows without an
/// id get one.
pub fn dashboards_json(dashboards: &[Dashboard]) -> String {
    let list: Vec<Value> = dashboards
        .iter()
        .filter_map(|d| {
            let value = json!({
                "id": d.id,
                "name": d.name,
                "icon": d.icon,
                "rows": d.rows.iter().map(Row::to_value).collect::<Vec<_>>(),
            });
            sanitize_dashboard(&value, true)
        })
        .map(|d| {
            json!({
                "id": d.id,
                "name": d.name,
                "icon": d.icon,
                "rows": d.rows.iter().map(Row::to_value).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({ "dashboards": list }).to_string()
}

// ------------------------------------------------------------ Registry

/// `DashboardPanelDefinition.category`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Widget,
    Page,
}

/// `DashboardPanelDefinition`.
#[derive(Debug, PartialEq)]
pub struct PanelDef {
    pub key: &'static str,
    pub category: Category,
    pub label_key: &'static str,
    pub description_key: Option<&'static str>,
    pub path: Option<&'static str>,
}

impl PanelDef {
    /// `cloneDefaultConfig(definition.defaultConfig)`.
    pub fn default_config(&self) -> Map<String, Value> {
        let value = match self.key {
            "widget:feed" | "widget:game-log" => json!({ "filters": [] }),
            "widget:instance" => json!({ "columns": ["icon", "displayName", "timer"] }),
            _ => json!({}),
        };
        value.as_object().cloned().unwrap_or_default()
    }
}

const fn widget(
    key: &'static str,
    label_key: &'static str,
    description_key: &'static str,
    path: &'static str,
) -> PanelDef {
    PanelDef {
        key,
        category: Category::Widget,
        label_key,
        description_key: Some(description_key),
        path: Some(path),
    }
}

const fn page(
    key: &'static str,
    label_key: &'static str,
    path: &'static str,
    description_key: &'static str,
) -> PanelDef {
    PanelDef {
        key,
        category: Category::Page,
        label_key,
        description_key: Some(description_key),
        path: Some(path),
    }
}

/// `DASHBOARD_WIDGET_DEFINITIONS`.
pub static WIDGET_DEFINITIONS: [PanelDef; 3] = [
    widget(
        "widget:feed",
        "dashboard.registry.feed_widget",
        "dashboard.registry.compact_feed_widget_configuration",
        "/feed",
    ),
    widget(
        "widget:game-log",
        "dashboard.registry.game_log_widget",
        "dashboard.registry.compact_game_log_widget_configuration",
        "/game-log",
    ),
    widget(
        "widget:instance",
        "dashboard.registry.instance_widget",
        "dashboard.registry.compact_in_game_status_widget_configuration",
        "/player-list",
    ),
];

/// `DashboardColumnDefinition`.
pub struct ColumnDef {
    pub key: &'static str,
    pub label_key: &'static str,
    pub required: bool,
}

/// `DASHBOARD_INSTANCE_WIDGET_COLUMN_DEFINITIONS`.
pub static INSTANCE_COLUMNS: [ColumnDef; 7] = [
    ColumnDef {
        key: "icon",
        label_key: "dashboard.registry.icon",
        required: false,
    },
    ColumnDef {
        key: "displayName",
        label_key: "dashboard.registry.display_name",
        required: true,
    },
    ColumnDef {
        key: "rank",
        label_key: "dashboard.registry.rank",
        required: false,
    },
    ColumnDef {
        key: "timer",
        label_key: "dashboard.registry.timer",
        required: false,
    },
    ColumnDef {
        key: "platform",
        label_key: "dashboard.registry.platform",
        required: false,
    },
    ColumnDef {
        key: "language",
        label_key: "dashboard.registry.language",
        required: false,
    },
    ColumnDef {
        key: "status",
        label_key: "dashboard.registry.status",
        required: false,
    },
];

/// `DASHBOARD_INSTANCE_WIDGET_DEFAULT_COLUMNS`.
pub const DEFAULT_INSTANCE_COLUMNS: [&str; 3] = ["icon", "displayName", "timer"];

/// `DASHBOARD_PAGE_DEFINITIONS`.
pub static PAGE_DEFINITIONS: [PanelDef; 16] = [
    page(
        "feed",
        "dashboard.registry.feed",
        "/feed",
        "dashboard.registry.feed_table_page",
    ),
    page(
        "friends-locations",
        "dashboard.registry.friend_locations",
        "/friends-locations",
        "dashboard.registry.live_friend_location_board",
    ),
    page(
        "game-log",
        "dashboard.registry.game_log",
        "/game-log",
        "dashboard.registry.game_log_table_page",
    ),
    page(
        "player-list",
        "dashboard.registry.current_players",
        "/player-list",
        "dashboard.registry.current_instance_player_page",
    ),
    page(
        "search",
        "dashboard.registry.search",
        "/search",
        "dashboard.registry.search_worlds_and_groups",
    ),
    page(
        "favorite-friends",
        "dashboard.registry.favorite_friends",
        "/favorites/friends",
        "dashboard.registry.favorite_friends_page",
    ),
    page(
        "favorite-groups",
        "saved_group_favorites.title",
        "/favorites/groups",
        "saved_group_favorites.description",
    ),
    page(
        "favorite-worlds",
        "dashboard.registry.favorite_worlds",
        "/favorites/worlds",
        "dashboard.registry.favorite_worlds_page",
    ),
    page(
        "favorite-avatars",
        "dashboard.registry.favorite_avatars",
        "/favorites/avatars",
        "dashboard.registry.favorite_avatars_page",
    ),
    page(
        "friend-log",
        "dashboard.registry.friend_history",
        "/social/friend-log",
        "dashboard.registry.friend_history_table_page",
    ),
    page(
        "friend-list",
        "dashboard.registry.friends",
        "/social/friend-list",
        "dashboard.registry.friend_management_page",
    ),
    page(
        "moderation",
        "dashboard.registry.moderation",
        "/social/moderation",
        "dashboard.registry.moderation_table_page",
    ),
    page(
        "notification",
        "dashboard.registry.notification_center",
        "/notification",
        "dashboard.registry.notification_center_page",
    ),
    page(
        "my-avatars",
        "dashboard.registry.my_avatars",
        "/my-avatars",
        "dashboard.registry.avatar_collection_page",
    ),
    page(
        "vrchat-log",
        "dashboard.registry.vrchat_log",
        "/tools/vrchat-log",
        "dashboard.registry.vrchat_log_page",
    ),
    page(
        "tools",
        "dashboard.registry.tools",
        "/tools",
        "dashboard.registry.tools_launcher_page",
    ),
];

/// `DASHBOARD_BLOCKED_PANEL_KEYS`.
const BLOCKED_PANEL_KEYS: [&str; 3] = ["friend-list", "moderation", "tools"];

/// `DASHBOARD_SELECTABLE_PAGE_DEFINITIONS`.
pub fn selectable_pages() -> impl Iterator<Item = &'static PanelDef> {
    PAGE_DEFINITIONS
        .iter()
        .filter(|d| !BLOCKED_PANEL_KEYS.contains(&d.key))
}

/// `normalizeDashboardPanelKey`: trimmed, with the `social/` aliases.
fn normalize_panel_key(key: &str) -> &str {
    match key.trim() {
        "social/friend-log" => "friend-log",
        "social/friend-list" => "friend-list",
        "social/moderation" => "moderation",
        other => other,
    }
}

/// `getDashboardPanelDefinition`.
pub fn panel_definition(key: &str) -> Option<&'static PanelDef> {
    let key = normalize_panel_key(key);
    if key.is_empty() {
        return None;
    }
    WIDGET_DEFINITIONS
        .iter()
        .chain(PAGE_DEFINITIONS.iter())
        .find(|d| d.key == key)
}

/// `createDashboardPanelValue`.
pub fn create_panel_value(key: &str) -> Option<Panel> {
    let key = normalize_panel_key(key);
    if key.is_empty() || key == "__none__" {
        return None;
    }
    Some(match panel_definition(key) {
        None => Panel::Key(key.to_string()),
        Some(def) if def.category == Category::Widget => Panel::Config {
            key: def.key.to_string(),
            config: def.default_config(),
        },
        Some(def) => Panel::Key(def.key.to_string()),
    })
}

/// `translateDashboardKey`: the translation, or `fallback`, or the key.
fn translate_key(tr: Translate, key: Option<&str>, fallback: &str) -> String {
    let Some(key) = key else {
        return fallback.to_string();
    };
    let translated = tr(key, &[]);
    if translated.is_empty() {
        if fallback.is_empty() {
            key.to_string()
        } else {
            fallback.to_string()
        }
    } else {
        translated
    }
}

/// A translator: the key and its `{name}` values.
pub type Translate<'a> = &'a dyn Fn(&str, &[(&str, String)]) -> String;

/// `getDashboardPanelLabel`.
pub fn panel_label(def: Option<&PanelDef>, tr: Translate) -> String {
    translate_key(tr, def.map(|d| d.label_key), def.map_or("", |d| d.key))
}

/// `getDashboardPanelDescription`.
pub fn panel_description(def: Option<&PanelDef>, tr: Translate) -> String {
    translate_key(
        tr,
        def.and_then(|d| d.description_key),
        def.map_or("", |d| d.path.unwrap_or(d.key)),
    )
}

/// `getDashboardInstanceWidgetColumnLabel`.
pub fn column_label(column: &ColumnDef, tr: Translate) -> String {
    translate_key(tr, Some(column.label_key), column.key)
}

// ------------------------------------------------------------ Config

/// `DashboardConfig`.
pub type Config = Map<String, Value>;

/// `getDashboardRowKey`: the id, or a hash of the layout for legacy rows.
pub fn row_key(row: &Row) -> String {
    if let Some(id) = row.id.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
        return id.to_string();
    }
    let source = json!({
        "direction": row.direction.key(),
        "panels": row
            .panels
            .iter()
            .map(|p| p.as_ref().map_or("", Panel::key))
            .collect::<Vec<_>>(),
    })
    .to_string();
    let mut hash: u32 = 0;
    for unit in source.encode_utf16() {
        hash = hash.wrapping_mul(31).wrapping_add(u32::from(unit));
    }
    format!("legacy-{}", base36(hash))
}

fn base36(mut value: u32) -> String {
    if value == 0 {
        return "0".into();
    }
    let mut out = Vec::new();
    while value > 0 {
        out.push(std::char::from_digit(value % 36, 36).unwrap_or('0'));
        value /= 36;
    }
    out.iter().rev().collect()
}

/// A panel option: its key and label.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelOption {
    pub value: String,
    pub label: String,
}

/// `createDashboardPanelSelectOptions`.
pub fn panel_select_options(current_key: &str, tr: Translate) -> Vec<PanelOption> {
    let mut options: Vec<PanelOption> = Vec::new();
    for def in &WIDGET_DEFINITIONS {
        options.push(PanelOption {
            value: def.key.into(),
            label: tr(
                "view.dashboard.dynamic.widget_value",
                &[("value", panel_label(Some(def), tr))],
            ),
        });
    }
    for def in selectable_pages() {
        options.push(PanelOption {
            value: def.key.into(),
            label: tr(
                "view.dashboard.dynamic.page_value",
                &[("value", panel_label(Some(def), tr))],
            ),
        });
    }
    if !current_key.is_empty()
        && current_key != "__none__"
        && !options.iter().any(|o| o.value == current_key)
    {
        let label = panel_label(panel_definition(current_key), tr);
        options.insert(
            0,
            PanelOption {
                value: current_key.into(),
                label: tr(
                    "view.dashboard.dynamic.existing_value",
                    &[(
                        "value",
                        if label.is_empty() {
                            current_key.to_string()
                        } else {
                            label
                        },
                    )],
                ),
            },
        );
    }
    options
}

/// `getDashboardPanelConfig` over an optional panel.
pub fn panel_config(panel: Option<&Panel>) -> Config {
    panel.map(Panel::config).unwrap_or_default()
}

/// `createDashboardWidgetPanelValue`.
pub fn widget_panel_value(key: &str, config: &Config) -> Panel {
    Panel::Config {
        key: key.to_string(),
        config: config.clone(),
    }
}

/// `getDashboardFilterList`.
pub fn filter_list(config: &Config) -> Vec<Value> {
    config
        .get("filters")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// `isDashboardFilterActive`: no filters means all.
pub fn filter_active(config: &Config, filter_type: &str) -> bool {
    let filters = filter_list(config);
    filters.is_empty() || filters.iter().any(|f| f.as_str() == Some(filter_type))
}

/// `getNextDashboardFilterConfig` / `getNextDashboardWidgetFilterConfig`.
pub fn next_filter_config(config: &Config, filter_type: &str, filter_types: &[&str]) -> Config {
    let current = filter_list(config);
    let has = |list: &[Value], t: &str| list.iter().any(|f| f.as_str() == Some(t));
    let filters: Vec<Value> = if current.is_empty() {
        filter_types
            .iter()
            .filter(|f| **f != filter_type)
            .map(|f| Value::String((*f).into()))
            .collect()
    } else if has(&current, filter_type) {
        current
            .into_iter()
            .filter(|f| f.as_str() != Some(filter_type))
            .collect()
    } else {
        let mut next = current;
        next.push(Value::String(filter_type.into()));
        if next.len() == filter_types.len() {
            Vec::new()
        } else {
            next
        }
    };
    let mut next = config.clone();
    next.insert("filters".into(), Value::Array(filters));
    next
}

fn default_columns() -> Vec<String> {
    DEFAULT_INSTANCE_COLUMNS
        .iter()
        .map(|c| c.to_string())
        .collect()
}

fn is_known_column(key: &str) -> bool {
    INSTANCE_COLUMNS.iter().any(|c| c.key == key)
}

/// `getDashboardInstanceWidgetColumns`.
pub fn instance_columns(config: &Config) -> Vec<String> {
    let source: Vec<Value> = match config.get("columns") {
        Some(Value::Array(list)) => list.clone(),
        _ => default_columns().into_iter().map(Value::String).collect(),
    };
    let mut columns: Vec<String> = Vec::new();
    for column in source.iter().filter_map(Value::as_str) {
        if !column.is_empty() && !columns.iter().any(|c| c == column) {
            columns.push(column.to_string());
        }
    }
    if !columns.iter().any(|c| c == "displayName") {
        columns.insert(0, "displayName".into());
    }
    if columns.is_empty() {
        default_columns()
    } else {
        columns
    }
}

/// `getKnownDashboardInstanceWidgetColumns`.
pub fn known_instance_columns(config: &Config) -> Vec<String> {
    let mut columns: Vec<String> = instance_columns(config)
        .into_iter()
        .filter(|c| is_known_column(c))
        .collect();
    if !columns.iter().any(|c| c == "displayName") {
        columns.insert(0, "displayName".into());
    }
    if columns.is_empty() {
        default_columns()
    } else {
        columns
    }
}

/// `getNextDashboardInstanceColumnConfig`: `None` when the column cannot
/// change (`displayName`).
pub fn next_instance_column_config(config: &Config, column: &str) -> Option<Config> {
    if column == "displayName" {
        return None;
    }
    let unknown: Vec<String> = instance_columns(config)
        .into_iter()
        .filter(|c| !is_known_column(c))
        .collect();
    let known = known_instance_columns(config);
    let mut next: Vec<String> = if known.iter().any(|c| c == column) {
        known.into_iter().filter(|c| c != column).collect()
    } else {
        let mut next = known;
        next.push(column.to_string());
        next
    };
    if !next.iter().any(|c| c == "displayName") {
        next.insert(0, "displayName".into());
    }
    next.extend(unknown);
    let mut out = config.clone();
    out.insert(
        "columns".into(),
        Value::Array(next.into_iter().map(Value::String).collect()),
    );
    Some(out)
}

/// `getActiveColumns` of the instance widget: the known columns only.
pub fn active_columns(config: &Config) -> Vec<String> {
    let Some(list) = config.get("columns").and_then(Value::as_array) else {
        return default_columns();
    };
    if list.is_empty() {
        return default_columns();
    }
    let mut columns: Vec<String> = Vec::new();
    for column in list.iter().filter_map(Value::as_str) {
        if is_known_column(column) && !columns.iter().any(|c| c == column) {
            columns.push(column.to_string());
        }
    }
    if !columns.iter().any(|c| c == "displayName") {
        columns.insert(0, "displayName".into());
    }
    if columns.is_empty() {
        default_columns()
    } else {
        columns
    }
}

// ------------------------------------------------------------ Embedding

/// `canEmbedDashboardPagePanel` (`dashboardPagePanelRegistry.ts`): the
/// page keys the registry maps to a page component.
pub fn can_embed_page(key: &str) -> bool {
    matches!(
        key.trim(),
        "feed"
            | "friends-locations"
            | "game-log"
            | "player-list"
            | "search"
            | "favorite-friends"
            | "favorite-worlds"
            | "favorite-avatars"
            | "social/friend-log"
            | "social/friend-list"
            | "social/moderation"
            | "notification"
            | "my-avatars"
            | "friend-log"
            | "friend-list"
            | "moderation"
            | "vrchat-log"
            | "tools"
    )
}

/// The shell route of a registry path (`navigate(definition.path)`).
pub fn route_of_path(path: &str) -> &'static str {
    match path {
        "/feed" => "feed",
        "/friends-locations" => "friends-locations",
        "/game-log" => "game-log",
        "/player-list" => "player-list",
        "/search" => "search",
        "/favorites/friends" => "favorite-friends",
        "/favorites/groups" => "favorite-groups",
        "/favorites/worlds" => "favorite-worlds",
        "/favorites/avatars" => "favorite-avatars",
        "/social/friend-log" => "friend-log",
        "/social/friend-list" => "friend-list",
        "/social/moderation" => "moderation",
        "/notification" => "notification",
        "/my-avatars" => "my-avatars",
        "/tools/vrchat-log" => "tool-vrchat-log",
        "/tools" => "tools",
        _ => "feed",
    }
}

// ------------------------------------------------------------ Preview model

/// `createDashboardPanelPreviewProps`: what a panel resolves to.
pub struct PreviewProps {
    pub panel_key: Option<String>,
    pub definition: Option<&'static PanelDef>,
    pub config: Config,
}

pub fn preview_props(panel: Option<&Panel>) -> PreviewProps {
    let panel_key = panel.map(|p| p.key().to_string());
    let definition = panel_key.as_deref().and_then(panel_definition);
    PreviewProps {
        definition,
        config: panel_config(panel),
        panel_key,
    }
}

impl PreviewProps {
    /// `onConfigChange`: only widgets take one; it builds the panel value.
    #[allow(dead_code)]
    pub fn with_config(&self, config: &Config) -> Option<Panel> {
        let def = self.definition?;
        (def.category == Category::Widget).then(|| widget_panel_value(def.key, config))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(key: &str, args: &[(&str, String)]) -> String {
        let value = args.first().map(|(_, v)| v.clone()).unwrap_or_default();
        match key {
            "dashboard.registry.feed" => "Feed".into(),
            "dashboard.registry.feed_widget" => "Feed Widget".into(),
            "view.dashboard.dynamic.existing_value" => format!("Existing \u{b7} {value}"),
            "view.dashboard.dynamic.page_value" => format!("Page \u{b7} {value}"),
            "view.dashboard.dynamic.widget_value" => format!("Widget \u{b7} {value}"),
            other => other.into(),
        }
    }

    fn config(value: Value) -> Config {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn keeps_saved_rows_editable_without_touching_the_stored_ones() {
        let rows = json!([{
            "id": "row_1",
            "direction": "horizontal",
            "panels": [{ "key": "feed", "config": { "filters": ["friend"] } }]
        }]);
        let mut cloned = clone_dashboard_rows(&rows);
        if let Some(Panel::Config { config, .. }) = cloned[0].panels[0].as_mut() {
            config
                .get_mut("filters")
                .and_then(Value::as_array_mut)
                .unwrap()
                .push(json!("gps"));
        }
        assert_eq!(rows[0]["panels"][0]["config"]["filters"], json!(["friend"]));
        assert!(clone_dashboard_rows(&Value::Null).is_empty());
    }

    #[test]
    fn gives_rows_stable_keys() {
        let row = |id: Option<&str>, direction| Row {
            id: id.map(str::to_string),
            panels: vec![
                Some(Panel::Key("feed".into())),
                Some(Panel::Config {
                    key: "game-log".into(),
                    config: Config::new(),
                }),
            ],
            direction,
        };
        assert_eq!(
            row_key(&row(Some(" row_custom "), Direction::Horizontal)),
            "row_custom"
        );
        let legacy = row(None, Direction::Vertical);
        assert_eq!(row_key(&legacy), row_key(&legacy));
        assert!(row_key(&legacy).starts_with("legacy-"));
        assert_ne!(row_key(&row(None, Direction::Horizontal)), row_key(&legacy));
    }

    #[test]
    fn lets_users_pick_widgets_pages_and_existing_unknown_panels() {
        let options = panel_select_options("legacy-panel", &tr);
        assert_eq!(
            options[0],
            PanelOption {
                value: "legacy-panel".into(),
                label: "Existing \u{b7} legacy-panel".into()
            }
        );
        assert!(options
            .iter()
            .any(|o| o.label == "Widget \u{b7} Feed Widget"));
        assert!(options.iter().any(|o| o.label == "Page \u{b7} Feed"));
        assert!(!panel_select_options("__none__", &tr)
            .iter()
            .any(|o| o.value == "__none__"));
    }

    #[test]
    fn offers_the_vrchat_log_viewer_as_an_embeddable_page() {
        let options = panel_select_options("", &tr);
        assert!(options.contains(&PanelOption {
            value: "vrchat-log".into(),
            label: "Page \u{b7} dashboard.registry.vrchat_log".into()
        }));
        assert!(can_embed_page("vrchat-log"));
        assert!(!can_embed_page("favorite-groups"));
    }

    #[test]
    fn keeps_widget_panel_configs_isolated() {
        let source = config(json!({ "filters": ["friend"], "nested": { "enabled": true } }));
        let panel = Panel::Config {
            key: "widget:feed".into(),
            config: source.clone(),
        };
        assert_eq!(panel_config(Some(&panel)), source);
        assert!(panel_config(Some(&Panel::Key("feed".into()))).is_empty());

        let mut made = widget_panel_value("widget:feed", &source);
        if let Panel::Config { config, .. } = &mut made {
            config
                .get_mut("filters")
                .and_then(Value::as_array_mut)
                .unwrap()
                .push(json!("gps"));
        }
        assert_eq!(source["filters"], json!(["friend"]));
    }

    #[test]
    fn empty_filter_config_means_all_and_toggles_predictably() {
        let types = ["friend", "gps", "avatar"];
        assert_eq!(
            filter_list(&config(json!({ "filters": ["friend"] }))),
            vec![json!("friend")]
        );
        assert!(filter_active(&Config::new(), "friend"));
        assert!(!filter_active(
            &config(json!({ "filters": ["gps"] })),
            "friend"
        ));

        let filters = |c: Config| c["filters"].clone();
        assert_eq!(
            filters(next_filter_config(&Config::new(), "friend", &types)),
            json!(["gps", "avatar"])
        );
        assert_eq!(
            filters(next_filter_config(
                &config(json!({ "filters": ["gps", "avatar"] })),
                "friend",
                &types
            )),
            json!([])
        );
        assert_eq!(
            filters(next_filter_config(
                &config(json!({ "filters": ["friend"] })),
                "friend",
                &types
            )),
            json!([])
        );
    }

    #[test]
    fn keeps_display_name_visible_while_customising_instance_columns() {
        let cols = |v: Value| config(json!({ "columns": v }));
        assert_eq!(
            instance_columns(&cols(json!(["timer", "timer"]))),
            ["displayName", "timer"]
        );
        assert_eq!(
            instance_columns(&cols(json!(["timer", "legacyColumn"]))),
            ["displayName", "timer", "legacyColumn"]
        );
        assert_eq!(
            known_instance_columns(&cols(json!(["timer", "legacyColumn"]))),
            ["displayName", "timer"]
        );
        let next = |c: Config, column: &str| {
            next_instance_column_config(&c, column).map(|c| c["columns"].clone())
        };
        assert_eq!(
            next(
                cols(json!(["displayName", "timer", "legacyColumn"])),
                "timer"
            ),
            Some(json!(["displayName", "legacyColumn"]))
        );
        assert_eq!(
            next(cols(json!(["displayName", "legacyColumn"])), "platform"),
            Some(json!(["displayName", "platform", "legacyColumn"]))
        );
        assert_eq!(
            next_instance_column_config(&cols(json!(["displayName", "timer"])), "displayName"),
            None
        );
    }

    #[test]
    fn widget_columns_fall_back_to_the_defaults() {
        assert_eq!(
            active_columns(&Config::new()),
            ["icon", "displayName", "timer"]
        );
        assert_eq!(
            active_columns(&config(json!({ "columns": ["timer", "nope", "timer"] }))),
            ["displayName", "timer"]
        );
    }

    #[test]
    fn resolves_widget_panels_into_preview_props() {
        let panel = Panel::Config {
            key: "widget:feed".into(),
            config: config(json!({ "showType": true })),
        };
        let props = preview_props(Some(&panel));
        assert_eq!(props.panel_key.as_deref(), Some("widget:feed"));
        assert_eq!(props.definition.map(|d| d.key), Some("widget:feed"));
        assert_eq!(props.config, config(json!({ "showType": true })));
        assert_eq!(
            props.with_config(&config(json!({ "filters": ["GPS"] }))),
            Some(Panel::Config {
                key: "widget:feed".into(),
                config: config(json!({ "filters": ["GPS"] }))
            })
        );
    }

    #[test]
    fn keeps_unsupported_panel_keys_explicit() {
        let props = preview_props(Some(&Panel::Key("legacy-panel".into())));
        assert_eq!(props.panel_key.as_deref(), Some("legacy-panel"));
        assert!(props.definition.is_none());
        assert!(props.config.is_empty());
        assert!(props.with_config(&Config::new()).is_none());
    }

    #[test]
    fn creates_panel_values_from_the_registry() {
        assert_eq!(create_panel_value("__none__"), None);
        assert_eq!(
            create_panel_value("social/friend-log"),
            Some(Panel::Key("friend-log".into()))
        );
        assert_eq!(
            create_panel_value("widget:instance"),
            Some(Panel::Config {
                key: "widget:instance".into(),
                config: config(json!({ "columns": ["icon", "displayName", "timer"] }))
            })
        );
        assert_eq!(
            create_panel_value("legacy"),
            Some(Panel::Key("legacy".into()))
        );
    }

    #[test]
    fn stored_dashboards_round_trip() {
        let stored = r#"{"dashboards":[
            {"id":" a ","name":" ","rows":[
                {"panels":["feed",{"key":"widget:feed","config":{"filters":[]}},"third"]},
                {"panels":[]}
            ]},
            {"id":""}
        ]}"#;
        let dashboards = load_dashboards(stored);
        assert_eq!(dashboards.len(), 1);
        assert_eq!(dashboards[0].id, "a");
        assert_eq!(dashboards[0].name, "Dashboard");
        assert_eq!(dashboards[0].icon, DEFAULT_ICON);
        assert_eq!(dashboards[0].rows.len(), 1);
        assert_eq!(dashboards[0].rows[0].id, None);
        assert_eq!(dashboards[0].rows[0].panels.len(), 2);

        let saved = dashboards_json(&dashboards);
        let again = load_dashboards(&saved);
        assert_eq!(again.len(), 1);
        assert!(again[0].rows[0].id.is_some());
        assert!(load_dashboards("not json").is_empty());
    }
}
