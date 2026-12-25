//! The `tools` page (`ToolsPage.tsx`, `ToolsPageContent.tsx`,
//! `useToolsPageState.ts`): the tool catalog as cards with status
//! summaries, a quick access list (drag to arrange), the recently used
//! tools and a section rail.
//!
//! [`defs`] is the catalog (`shared/constants/tools.ts`) with its pure
//! helpers, [`status`] the card summaries (`useToolStatusSummaries.ts`),
//! [`view`] the drawing and [`backup`] the confirmed switch-off of the
//! automatic profile backup. [`run_app_api`] runs a tool by key
//! (`triggerToolByKey`).

mod backup;
pub mod defs;
pub mod status;
mod view;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gpui::{prelude::*, App, Context, Entity, ScrollHandle, SharedString, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};
use serde_json::{json, Value};
use vrcx_0_contracts::{resolve_config_key, ConfigWriteEntry};
use vrcx_0_host_desktop::host_capabilities::{current_host_capabilities, CapabilityStatus};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::sortable::{DragEnd, SortableState, Strategy};

use self::defs::{Action, AppApi, Capabilities, Capability, CapabilityState};
use self::status::{Raw, ToggleAction};
use crate::entity::actions::{self, toast};
use crate::revisions::{self, ConfigSeen, Seen, Topic};
use crate::session::Session;

/// A page left unrendered for this long counts as unmounted: the TSX
/// page reloads its recent tools and status cards when it mounts.
const REMOUNT_AFTER: Duration = Duration::from_millis(800);

/// `useInventoryBundleStore.bundleIds.length`: the unopened inventory
/// bundles. The inventory check (`startInventoryBundleWatch`) calls
/// [`set_unopened_bundles`]; the tools card reads it.
static UNOPENED_BUNDLES: AtomicUsize = AtomicUsize::new(0);

/// Sets the unopened bundle count shown on the Inventory tool card.
pub fn set_unopened_bundles(count: usize) {
    UNOPENED_BUNDLES.store(count, Ordering::Relaxed);
}

/// `hostCapabilities` as the tools read it.
fn host_capabilities() -> Capabilities {
    let host = current_host_capabilities();
    let state = |status: &CapabilityStatus| CapabilityState {
        supported: status.supported,
        enabled: status.enabled,
        available: status.available,
        reason: status.reason.clone(),
    };
    Capabilities::new(|capability| match capability {
        Capability::GameLaunch => state(&host.game_launch),
        Capability::GameProcessMonitor => state(&host.game_process_monitor),
        Capability::RegistryPrefs => state(&host.registry_prefs),
        Capability::ScreenshotCache => state(&host.screenshot_cache),
        Capability::VrchatPathDiscovery => state(&host.vrchat_path_discovery),
    })
}

/// `createBaseDefaultNavLayout`, for pinning into a layout nobody saved yet.
fn default_layout() -> Vec<Value> {
    json!([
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

/// The stored `VRCX_customNavMenuLayoutList` as its layout and hidden keys
/// (an empty or broken value is the default layout).
fn stored_layout(stored: &str) -> (Vec<Value>, Vec<Value>) {
    if stored.is_empty() {
        return (default_layout(), Vec::new());
    }
    match serde_json::from_str::<Value>(stored) {
        Ok(Value::Array(list)) => (list, Vec::new()),
        Ok(Value::Object(map)) if map.get("layout").is_some_and(Value::is_array) => (
            map["layout"].as_array().cloned().unwrap_or_default(),
            map.get("hiddenKeys")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        ),
        _ => (default_layout(), Vec::new()),
    }
}

/// The new stored layout (`saveNavMenuModel`'s `{ layout, hiddenKeys }`);
/// tool entries are never hidden keys.
fn layout_value(layout: Vec<Value>, hidden: Vec<Value>) -> String {
    let hidden: Vec<Value> = hidden
        .into_iter()
        .filter(|key| !key.as_str().is_some_and(|k| k.starts_with("tool-")))
        .collect();
    json!({ "layout": layout, "hiddenKeys": hidden }).to_string()
}

/// The tool keys pinned to the nav (`pinnedToolKeys`).
fn pinned_tool_keys(stored: &str) -> HashSet<String> {
    let (layout, _) = stored_layout(stored);
    defs::collect_layout_keys(&layout)
        .into_iter()
        .filter_map(|key| key.strip_prefix("tool-").map(defs::normalize_pinned_key))
        .collect()
}

pub struct ToolsPage {
    session: Entity<Session>,
    search: Entity<InputState>,
    query: String,
    capabilities: Capabilities,
    /// `useToolsQuickAccessState`.
    quick_access: Vec<String>,
    /// The other instance (dashboard panel) writes the list too.
    quick_seen: ConfigSeen,
    /// A tool's dialog saved what a status card shows.
    status_seen: Seen,
    editing: bool,
    /// `useRecentTools`.
    recent: Vec<String>,
    /// What the status cards were built from.
    raw: Raw,
    /// The `feedLoggerHealth` and `profileBackupStatus` values the cards
    /// were last read at or after.
    events: (Value, Value),
    /// `useNavigationCacheStore.toolRows`: a row's detail list is open
    /// unless set to false.
    rows_open: HashMap<String, bool>,
    /// The tool whose menu opened last: it stays drawn wherever the pointer
    /// and the scroll go.
    menu_opened: Rc<Cell<Option<&'static str>>>,
    sortable: Entity<SortableState>,
    scroll: ScrollHandle,
    /// The top (window y) of each section, measured while drawing.
    section_tops: Rc<RefCell<HashMap<String, f32>>>,
    /// The rail's pinned section after a click (`pinnedRef`), and the
    /// scroll offset it scrolled to.
    pinned_section: Option<(String, f32)>,
    /// The width of the quick access zone, measured while drawing.
    zone_width: f32,
    /// The stored nav layout and its pinned tool keys.
    pinned_cache: (String, HashSet<String>),
    loaded: bool,
    /// When the page was last drawn or its statuses last arrived.
    last_render: Option<Instant>,
    /// A status load is running; `statuses_stale` asks for one more after it.
    statuses_loading: bool,
    statuses_stale: bool,
    _subscriptions: Vec<Subscription>,
}

impl ToolsPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = vrcx_0_native_kit::input::localized_input_state(
            "view.tools.filter_placeholder",
            window,
            cx,
        );
        let page = cx.weak_entity();
        let sortable = cx.new(|_| {
            SortableState::new(Strategy::Rect)
                .distance(6.)
                .on_drag_end(move |end, _, cx| {
                    let _ = page.update(cx, |page, cx| page.drag_end(end, cx));
                })
        });
        let subscriptions = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe_in(&search, window, |page, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    if page.query != value {
                        page.query = value;
                        cx.notify();
                    }
                }
            }),
        ];
        Self {
            session,
            search,
            query: String::new(),
            capabilities: host_capabilities(),
            quick_access: Vec::new(),
            quick_seen: ConfigSeen::new(&[defs::QUICK_ACCESS_CONFIG_KEY]),
            status_seen: Seen::new(Topic::ToolsStatus),
            editing: false,
            recent: Vec::new(),
            raw: Raw::default(),
            events: Default::default(),
            rows_open: HashMap::new(),
            menu_opened: Rc::default(),
            sortable,
            scroll: ScrollHandle::new(),
            section_tops: Rc::new(RefCell::new(HashMap::new())),
            pinned_section: None,
            zone_width: 0.,
            pinned_cache: (String::new(), HashSet::new()),
            loaded: false,
            last_render: None,
            statuses_loading: false,
            statuses_stale: false,
            _subscriptions: subscriptions,
        }
    }

    /// The first reads, once the backend is up.
    fn load_initial(&mut self, cx: &mut Context<Self>) {
        if self.session.read(cx).backend.is_none() {
            return;
        }
        self.loaded = true;
        self.quick_seen.mark();
        self.status_seen.mark();
        self.refresh_quick_access(cx);
        self.refresh_recent(cx);
        self.follow_events(cx);
        self.refresh_statuses(cx);
    }

    /// The recorder's status and the automatic backup change on their own.
    /// A new recorder status goes to its card; whether a backup finished,
    /// which needs the cards read again.
    fn follow_events(&mut self, cx: &App) -> bool {
        let ancillary = &self.session.read(cx).ancillary;
        let health = &ancillary["feedLoggerHealth"];
        if *health != self.events.0 {
            self.events.0 = health.clone();
            self.raw.offline_probe = (!health.is_null()).then(|| health.clone());
        }
        let backup = &ancillary["profileBackupStatus"]["outcome"];
        if *backup == self.events.1 {
            return false;
        }
        self.events.1 = backup.clone();
        true
    }

    /// `useToolsQuickAccessState`.
    fn refresh_quick_access(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let stored = backend
                .call(|h| h.config_string(defs::QUICK_ACCESS_CONFIG_KEY, "[]"))
                .await;
            let keys = stored
                .map(|value| defs::parse_quick_access_keys(&value))
                .unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.quick_access = keys;
                cx.notify();
            });
        })
        .detach();
    }

    /// `loadRecentTools`.
    fn refresh_recent(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let stored = backend
                .call(|h| h.config_string(defs::RECENT_TOOLS_CONFIG_KEY, "[]"))
                .await;
            let keys = stored
                .map(|value| defs::parse_recent_keys(&value))
                .unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                if this.recent != keys {
                    this.recent = keys;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `refresh` of `useToolStatusSummaries` (the tools status event).
    fn refresh_statuses(&mut self, cx: &mut Context<Self>) {
        if self.statuses_loading {
            self.statuses_stale = true;
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.statuses_loading = true;
        cx.spawn(async move |this, cx| {
            let raw = status::gather(backend).await;
            let _ = this.update(cx, |this, cx| {
                this.raw = raw;
                this.statuses_loading = false;
                // The redraw below is not a return to the page, however long
                // the load took.
                this.last_render = Some(Instant::now());
                if std::mem::take(&mut this.statuses_stale) {
                    this.refresh_statuses(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `setQuickAccessKeys`: stores and saves the list.
    fn set_quick_access(&mut self, keys: Vec<String>, cx: &mut Context<Self>) {
        let keys = defs::normalize_quick_access_keys(&json!(keys));
        if keys == self.quick_access {
            return;
        }
        let value = serde_json::to_string(&keys).unwrap_or_else(|_| "[]".into());
        self.quick_access = keys;
        self.session.update(cx, |session, cx| {
            session.set_config(vec![(defs::QUICK_ACCESS_CONFIG_KEY, value)], cx)
        });
        self.quick_seen.mark();
        cx.notify();
    }

    /// `addQuickAccessToolByKeyWithFeedback`.
    fn add_quick_access(&mut self, key: &str, cx: &mut Context<Self>) {
        let key = defs::normalize_pinned_key(key);
        if self.quick_access.contains(&key) {
            let title = t("view.tools.quick_access.already_added", cx);
            toast(ToastKind::Info, title, cx);
            return;
        }
        let next = defs::add_quick_access(&self.quick_access, &key, "");
        self.set_quick_access(next, cx);
    }

    /// `removeQuickAccessToolByKey`.
    fn remove_quick_access(&mut self, key: &str, cx: &mut Context<Self>) {
        let key = defs::normalize_pinned_key(key);
        let next = self
            .quick_access
            .iter()
            .filter(|k| **k != key)
            .cloned()
            .collect();
        self.set_quick_access(next, cx);
    }

    /// `handleQuickAccessDragEnd`.
    fn drag_end(&mut self, end: &DragEnd, cx: &mut Context<Self>) {
        if end.canceled {
            return;
        }
        let over = end.over.as_ref().map(SharedString::to_string);
        if let Some(next) =
            defs::quick_access_after_drag(&self.quick_access, &end.active, over.as_deref())
        {
            self.set_quick_access(next, cx);
        }
    }

    /// The pinned tool keys, parsed again only when the layout changed.
    fn pinned(&mut self, cx: &App) -> &HashSet<String> {
        let stored = &self.session.read(cx).nav_layout_raw;
        if self.pinned_cache.0 != *stored {
            self.pinned_cache = (stored.clone(), pinned_tool_keys(stored));
        }
        &self.pinned_cache.1
    }

    /// `pinToolToNav`.
    fn pin_tool(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(tool) = defs::find(key).filter(|tool| tool.nav_eligible) else {
            return;
        };
        let nav_key = format!("tool-{}", tool.key);
        let stored = self.session.read(cx).nav_layout_raw.clone();
        let (layout, hidden) = stored_layout(&stored);
        let layout = defs::insert_tool_nav_item(&layout, &nav_key);
        let hidden = hidden
            .into_iter()
            .filter(|k| k.as_str() != Some(nav_key.as_str()))
            .collect();
        self.save_nav_layout(layout, hidden, "nav_menu.custom_nav.pinned", cx);
    }

    /// `unpinToolFromNav`.
    fn unpin_tool(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(tool) = defs::find(key).filter(|tool| tool.nav_eligible) else {
            return;
        };
        let stored = self.session.read(cx).nav_layout_raw.clone();
        let (layout, hidden) = stored_layout(&stored);
        let layout = defs::remove_tool_nav_items(&layout, &defs::equivalent_nav_keys(tool.key));
        self.save_nav_layout(layout, hidden, "nav_menu.custom_nav.unpinned", cx);
    }

    /// Saves the nav layout and toasts `message_key`.
    fn save_nav_layout(
        &mut self,
        layout: Vec<Value>,
        hidden: Vec<Value>,
        message_key: &str,
        cx: &mut Context<Self>,
    ) {
        let value = layout_value(layout, hidden);
        self.session
            .update(cx, |s, cx| s.set_nav_config(Some(value), None, cx));
        let title = t(message_key, cx);
        toast(ToastKind::Success, title, cx);
        cx.notify();
    }

    /// A status card's `setEnabled`.
    fn set_status_enabled(
        &mut self,
        action: ToggleAction,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = cx.weak_entity();
        if action == ToggleAction::ProfileBackup {
            let skip_sync = status::recorder_is_caught_up(self.raw.offline_probe.as_ref());
            backup::set_auto_backup(&self.session, enabled, skip_sync, window, cx, move |cx| {
                let _ = page.update(cx, |page, cx| {
                    page.status_seen.mark();
                    page.refresh_statuses(cx);
                });
            });
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let written = action.config_key();
        cx.spawn(async move |this, cx| {
            let result = status::set_enabled(backend, action, enabled).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        if let Some(key) = written {
                            revisions::config_written(key);
                        }
                        revisions::bump(Topic::ToolsStatus, cx);
                        this.status_seen.mark();
                    }
                    Err(error) => toast(ToastKind::Error, error, cx),
                }
                this.refresh_statuses(cx);
            });
        })
        .detach();
    }

    /// `useActiveScrollSection`'s `scrollTo`.
    fn scroll_to_section(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(top) = self.section_tops.borrow().get(id).copied() else {
            return;
        };
        let viewport = css(self.scroll.bounds().origin.y);
        let current = -css(self.scroll.offset().y);
        let max = css(self.scroll.max_offset().y).max(0.);
        let target = (top - viewport + current - view::SECTION_SCROLL_OFFSET).clamp(0., max);
        self.pinned_section = Some((id.to_string(), target));
        let x = self.scroll.offset().x;
        self.scroll.set_offset(gpui::point(x, px(-target)));
        cx.notify();
    }
}

impl Render for ToolsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        if !self.loaded {
            self.load_initial(cx);
        } else {
            if self.quick_seen.changed() {
                self.refresh_quick_access(cx);
            }
            let saved = self.status_seen.changed() | self.follow_events(cx);
            let remounted = self
                .last_render
                .is_some_and(|last| now.duration_since(last) > REMOUNT_AFTER);
            if remounted {
                self.refresh_recent(cx);
            }
            // A load already running covers a return to the page.
            if saved || (remounted && !self.statuses_loading) {
                self.refresh_statuses(cx);
            }
        }
        self.last_render = Some(now);
        self.view(window, cx)
    }
}

// ------------------------------------------------------------- trigger

/// `triggerToolByKey`: runs the tool `key` (a route, a dialog, a folder
/// opener); what the tools page, the nav and the quick search call.
pub fn run_app_api(session: &Entity<Session>, tool_key: &str, window: &mut Window, cx: &mut App) {
    trigger_tool(session, tool_key, window, cx);
}

/// `triggerToolByKey`.
fn trigger_tool(session: &Entity<Session>, tool_key: &str, window: &mut Window, cx: &mut App) {
    let resolved = defs::normalize_pinned_key(tool_key);
    let Some(tool) = defs::find(&resolved) else {
        let title = t_with(
            "service.tool_action_service.dynamic.unknown_tool_action_value",
            &[("value", tool_key.to_string())],
            cx,
        );
        toast(ToastKind::Error, title, cx);
        return;
    };
    let capabilities = host_capabilities();
    if !defs::is_capability_available(tool, &capabilities) {
        toast(
            ToastKind::Error,
            defs::capability_unavailable_reason(tool, &capabilities),
            cx,
        );
        return;
    }
    record_recent_open(session, tool.key, cx);
    match tool.action {
        Action::Route => actions::navigate(format!("tool-{}", tool.key), window, cx),
        Action::AppApi(method) => open_folder(session, tool, method, cx),
        Action::Dialog(dialog_key) => {
            if !crate::dialogs::tools::open_dialog(session, dialog_key, window, cx) {
                unsupported(tool_key, cx);
            }
        }
        Action::StoreAction => {
            if !crate::dialogs::tools::open_dialog(session, tool.key, window, cx) {
                unsupported(tool_key, cx);
            }
        }
    }
}

fn unsupported(tool_key: &str, cx: &mut App) {
    let title = t_with(
        "service.tool_action_service.dynamic.unsupported_tool_action_value",
        &[("value", tool_key.to_string())],
        cx,
    );
    toast(ToastKind::Error, title, cx);
}

/// `recordRecentToolOpen`.
fn record_recent_open(session: &Entity<Session>, key: &str, cx: &mut App) {
    static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    let key = key.to_string();
    cx.background_spawn(async move {
        backend
            .call(move |h| {
                let _write = WRITE.lock().unwrap_or_else(|e| e.into_inner());
                let current =
                    defs::parse_recent_keys(&h.config_string(defs::RECENT_TOOLS_CONFIG_KEY, "[]"));
                let Some(next) = defs::recent_after_open(&current, &key) else {
                    return;
                };
                let value = serde_json::to_string(&next).unwrap_or_else(|_| "[]".into());
                let _ = h.config_set_values(vec![ConfigWriteEntry {
                    key: resolve_config_key(defs::RECENT_TOOLS_CONFIG_KEY),
                    value,
                }]);
            })
            .await;
    })
    .detach();
}

/// The `app-api` actions (`toolAppApiCommands`): the folder openers, with
/// the checks of the `app__open_*` commands.
fn open_folder(session: &Entity<Session>, tool: &'static defs::Tool, method: AppApi, cx: &mut App) {
    use vrcx_0_host_desktop::host_capabilities::{require_host_capability, HostCapability};
    use vrcx_0_host_desktop::shell_actions;

    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    let (success_key, error_key) = tool.app_api_messages();
    cx.spawn(async move |cx| {
        let opened = backend
            .call(move |h| -> Result<bool, String> {
                let require =
                    |capability| require_host_capability(capability).map_err(|e| e.to_string());
                let result = match method {
                    AppApi::VrcPhotosFolder => {
                        require(HostCapability::VrchatPathDiscovery)?;
                        shell_actions::open_vrc_photos_folder()
                    }
                    AppApi::VrcScreenshotsFolder => {
                        require(HostCapability::ScreenshotCache)?;
                        shell_actions::open_vrc_screenshots_folder()
                    }
                    AppApi::VrcxAppDataFolder => {
                        shell_actions::open_existing_folder(h.app_data_path())
                    }
                    AppApi::VrcAppDataFolder => {
                        require(HostCapability::VrchatPathDiscovery)?;
                        shell_actions::open_vrc_app_data_folder()
                    }
                    AppApi::CrashDumps => {
                        require(HostCapability::VrchatPathDiscovery)?;
                        shell_actions::open_crash_dumps_folder()
                    }
                };
                result.map_err(|e| e.to_string())
            })
            .await;
        cx.update(|cx| match opened {
            Some(Ok(true)) => {
                let title = t(success_key, cx);
                toast(ToastKind::Success, title, cx);
            }
            Some(Ok(false)) | None => {
                let title = t(error_key, cx);
                toast(ToastKind::Error, title, cx);
            }
            Some(Err(message)) => toast(ToastKind::Error, message, cx),
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unsaved_layout_is_the_default_one() {
        let (layout, hidden) = stored_layout("");
        assert!(hidden.is_empty());
        assert!(defs::collect_layout_keys(&layout).contains("tools"));
        assert_eq!(stored_layout("not json").0, layout);
    }

    #[test]
    fn reads_both_stored_layout_shapes() {
        let (layout, hidden) =
            stored_layout(r#"{"layout":[{"type":"item","key":"feed"}],"hiddenKeys":["search"]}"#);
        assert_eq!(layout.len(), 1);
        assert_eq!(hidden, vec![json!("search")]);
        let (layout, hidden) = stored_layout(r#"[{"type":"item","key":"feed"}]"#);
        assert_eq!(layout.len(), 1);
        assert!(hidden.is_empty());
    }

    #[test]
    fn pinning_saves_the_layout_with_the_tool_before_tools() {
        let (layout, hidden) = stored_layout("");
        let layout = defs::insert_tool_nav_item(&layout, "tool-gallery");
        let saved = layout_value(layout, hidden);
        let pinned = pinned_tool_keys(&saved);
        assert!(pinned.contains("gallery"));
        let value: Value = serde_json::from_str(&saved).unwrap();
        let keys: Vec<&str> = value["layout"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["key"].as_str())
            .collect();
        let at = keys.iter().position(|k| *k == "tool-gallery").unwrap();
        assert_eq!(keys[at + 1], "tools");
    }

    #[test]
    fn hidden_keys_never_hold_tools() {
        let saved = layout_value(Vec::new(), vec![json!("search"), json!("tool-gallery")]);
        let value: Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(value["hiddenKeys"], json!(["search"]));
    }

    #[test]
    fn the_legacy_alias_pins_as_its_target() {
        let saved = r#"[{"type":"item","key":"tool-auto-change-status"}]"#;
        assert!(pinned_tool_keys(saved).contains("presence-room-rules"));
    }
}
