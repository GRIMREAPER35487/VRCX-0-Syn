//! The `my-avatars` page (`MyAvatarsPage.tsx`): the signed-in user's own
//! avatars (or the licensed ones) as a grid or a table, with filters, the
//! local tags and the avatar actions.
//!
//! `model` holds the pure logic (filters, sorting, grid geometry, tag
//! colours), `parts` the pieces the views share, `toolbar`, `grid` and
//! `table` the views, `actions` the avatar actions and `tags_dialog` and
//! `local_test` the two dialogs.

mod actions;
mod grid;
pub(crate) mod local_test;
mod model;
mod parts;
mod table;
mod tags_dialog;
mod toolbar;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    prelude::*, App, Context, Entity, FocusHandle, SharedString, Subscription, Task,
    UniformListScrollHandle, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::{json, Value};
use vrcx_0_contracts::vrchat_api::VrchatResponse;
use vrcx_0_native_kit::components::{Button, ButtonVariant};
use vrcx_0_native_kit::data_table::{DataTableState, Sort};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::{user_facing_error, Empty, EmptyVariant};
use vrcx_0_native_kit::page::{loading_state, page_body, page_scaffold, toolbar_search_state};
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use self::model::{
    Avatar, Density, Filters, PlatformFilter, ReleaseFilter, Source, ViewMode, COLUMN_IDS,
};
use self::parts::Dispatch;
use crate::entity::json::response_json;
use crate::entity::table_prefs;
use crate::revisions::{self, ConfigSeen, Seen, Topic, Visit};
use crate::session::Session;

type Host = Arc<DesktopRuntimeHostState>;

/// `MY_AVATARS_TABLE_STATE_KEY`: the table's sorting, columns and page
/// size. The WebView keeps them in localStorage; the native app stores
/// them in config under its own key.
const TABLE_KEY: &str = "VRCX_nativeMyAvatarsTableState";
/// The grid density; the old keys are read once when this is not set.
const DENSITY_KEY: &str = "VRCX_nativeMyAvatarsGridDensity";
/// `configRepository`'s `MyAvatarsViewMode`.
const VIEW_MODE_KEY: &str = "VRCX_MyAvatarsViewMode";
/// `LICENSED_PAGE_SIZE` and the page cap of `collectPages`.
const LICENSED_PAGE_SIZE: i32 = 100;
const LICENSED_MAX_PAGES: i32 = 40;
/// How long a layout change waits before it is stored.
const SAVE_DELAY: Duration = Duration::from_millis(400);

/// `MyAvatarsLoadStatus`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Idle,
    Running,
    Ready,
    Error,
}

/// What an inventory load was started for: a change of any of these
/// loads again (the effect's dependencies).
#[derive(Clone, PartialEq)]
struct LoadKey {
    user: String,
    endpoint: String,
    current_avatar: String,
    swap_time: u64,
    source: Source,
    token: u32,
}

/// The avatar ids with an action running (`savingTagsAvatarId`,
/// `updatingAvatarId`, `uploadingImageAvatarId`), shared with the cells.
#[derive(Default)]
pub(crate) struct Busy {
    pub updating: String,
    pub saving_tags: String,
    pub uploading: String,
}

impl Busy {
    pub fn is_busy(&self, id: &str) -> bool {
        !id.is_empty() && (self.updating == id || self.saving_tags == id || self.uploading == id)
    }
}

/// `avatar.id` as the current user's `currentAvatar`.
pub(crate) fn current_avatar_id(session: &Entity<Session>, cx: &App) -> String {
    session
        .read(cx)
        .current_user
        .get("currentAvatar")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

pub struct MyAvatarsPage {
    session: Entity<Session>,
    focus: FocusHandle,
    search: Entity<InputState>,
    view_mode: ViewMode,
    source: Source,
    query: String,
    release: ReleaseFilter,
    platform: PlatformFilter,
    tags: BTreeSet<String>,
    density: Density,
    /// `useMyAvatarsRows`.
    avatars: Vec<Avatar>,
    load: Load,
    detail: String,
    request: u64,
    loaded_key: Option<LoadKey>,
    refresh_token: u32,
    /// The licensed avatars of the signed-in user, once fetched.
    licensed: Option<(String, Vec<Avatar>)>,
    licensed_requested: Option<String>,
    has_licensed: bool,
    busy: Rc<RefCell<Busy>>,
    table: Entity<DataTableState<Avatar>>,
    dispatch: Dispatch,
    /// The rows the filters keep, in the table's sort order (the grid's).
    grid_rows: Rc<Vec<Avatar>>,
    /// The sort `grid_rows` has (`Some(None)`: unsorted); `None` when the
    /// rows changed.
    grid_sorted_by: Option<Option<(String, bool)>>,
    grid_scroll: UniformListScrollHandle,
    grid_width: f32,
    /// The saved state is read once the session has its preferences.
    state_requested: bool,
    page_sizes: Vec<usize>,
    page_size: usize,
    /// The layout as last stored (or read).
    saved_layout: Option<String>,
    save_task: Option<Task<()>>,
    /// Writes of the saved state by the other instance of this page.
    config_seen: ConfigSeen,
    /// Avatars edited or deleted elsewhere.
    avatars_seen: Seen,
    /// Uploads and edits made outside the app.
    visit: Visit,
    /// Whose rows `avatars` holds, and from which source.
    rows_for: Option<(String, Source)>,
    _subs: Vec<Subscription>,
}

impl MyAvatarsPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = toolbar_search_state(None, window, cx);
        let busy: Rc<RefCell<Busy>> = Rc::default();
        let weak = cx.weak_entity();
        let dispatch: Dispatch = Rc::new(move |action, avatar, window, cx| {
            let _ = weak.update(cx, |page, cx| {
                page.handle_action(action, avatar, window, cx)
            });
        });
        let sizes = Self::configured_page_sizes(&session, cx);
        let columns = table::columns(&session, &busy, &dispatch);
        let initial = sizes.1;
        let table = cx.new(|_| {
            let mut state = DataTableState::new(columns, Vec::new())
                .sort_by("updated_at", true)
                .order_lock(false)
                .page_size(initial);
            for (c, id) in COLUMN_IDS.iter().enumerate() {
                state.set_hidden(c, model::default_hidden(id));
            }
            state
        });
        let subs = vec![
            cx.observe(&session, |page, _, cx| page.on_session(cx)),
            cx.observe(&table, |page, _, cx| {
                page.on_table_changed(cx);
                cx.notify()
            }),
            cx.subscribe_in(&search, window, |page, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    if page.query != value {
                        page.query = value;
                        page.sync_table(cx);
                        cx.notify();
                    }
                }
            }),
        ];
        let mut page = Self {
            session,
            focus: cx.focus_handle(),
            search,
            view_mode: ViewMode::Grid,
            source: Source::Own,
            query: String::new(),
            release: ReleaseFilter::All,
            platform: PlatformFilter::All,
            tags: BTreeSet::new(),
            density: Density::Standard,
            avatars: Vec::new(),
            load: Load::Idle,
            detail: String::new(),
            request: 0,
            loaded_key: None,
            refresh_token: 0,
            licensed: None,
            licensed_requested: None,
            has_licensed: false,
            busy,
            table,
            dispatch,
            grid_rows: Rc::default(),
            grid_sorted_by: None,
            grid_scroll: UniformListScrollHandle::new(),
            grid_width: 0.,
            state_requested: false,
            page_sizes: sizes.0,
            page_size: initial,
            saved_layout: None,
            save_task: None,
            config_seen: ConfigSeen::new(&[VIEW_MODE_KEY, DENSITY_KEY, TABLE_KEY]),
            avatars_seen: Seen::new(Topic::Avatars),
            visit: Visit::preloaded(Duration::from_secs(60)),
            rows_for: None,
            _subs: subs,
        };
        page.on_session(cx);
        page
    }

    // ------------------------------------------------------------ Session

    /// `tablePageSizes` and the starting size (`tablePageSize`).
    fn configured_page_sizes(session: &Entity<Session>, cx: &App) -> (Vec<usize>, usize) {
        table_prefs::page_sizes_and_size(&session.read(cx).preferences, |_| 20)
    }

    /// Takes a changed `tablePageSizes` preference.
    fn sync_page_sizes(&mut self, cx: &mut Context<Self>) {
        let sizes = table_prefs::configured_page_sizes(&self.session.read(cx).preferences);
        if sizes == self.page_sizes {
            return;
        }
        self.page_size =
            table_prefs::resolve_page_size(Some(self.page_size as i64), &sizes, self.page_size);
        self.page_sizes = sizes;
        let size = self.page_size;
        self.table.update(cx, |t, _| t.set_page_size(size));
        cx.notify();
    }

    /// The signed-in user and endpoint.
    fn auth_target(&self, cx: &App) -> Option<(String, String)> {
        let s = self.session.read(cx);
        (s.ready() && !s.user_id.is_empty()).then(|| (s.user_id.to_string(), s.endpoint.clone()))
    }

    fn load_key(&self, cx: &App) -> Option<LoadKey> {
        let (user, endpoint) = self.auth_target(cx)?;
        let own = self.source == Source::Own;
        let s = self.session.read(cx);
        let swap_time = s
            .current_user
            .get("$previousAvatarSwapTime")
            .and_then(Value::as_f64)
            .unwrap_or(0.)
            .max(0.) as u64;
        Some(LoadKey {
            user,
            endpoint,
            current_avatar: if own {
                current_avatar_id(&self.session, cx)
            } else {
                String::new()
            },
            swap_time: if own { swap_time } else { 0 },
            source: self.source,
            token: self.refresh_token,
        })
    }

    /// Loads once the saved state is read and signed in, and again when
    /// anything `useMyAvatarsRows`' effect depends on changes.
    fn on_session(&mut self, cx: &mut Context<Self>) {
        let ready = {
            let s = self.session.read(cx);
            s.ready() && !s.preferences.is_null()
        };
        if !ready {
            if self.auth_target(cx).is_none() && self.loaded_key.is_some() {
                self.loaded_key = None;
                self.clear_unauthenticated(cx);
            }
            return;
        }
        self.sync_page_sizes(cx);
        if !self.state_requested {
            self.read_saved_state(cx);
            return;
        }
        self.fetch_licensed_flag(cx);
        let key = self.load_key(cx);
        if key != self.loaded_key {
            self.load(key, cx);
        }
    }

    /// The saved view mode, density, table layout and page size.
    fn read_saved_state(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.state_requested = true;
        cx.spawn(async move |this, cx| {
            let values = table_prefs::load_config(&backend).await;
            let get = |key: &str| table_prefs::config_value(&values, key);
            let view = ViewMode::parse(&get(VIEW_MODE_KEY).unwrap_or_default());
            let density = match get(DENSITY_KEY).filter(|v| !v.trim().is_empty()) {
                Some(saved) => model::sanitize_density(&saved),
                None => {
                    let persisted = get(model::LEGACY_DENSITY_KEYS[0]).unwrap_or_default();
                    let legacy_density = get(model::LEGACY_DENSITY_KEYS[1]).unwrap_or_default();
                    let legacy_scale = get(model::LEGACY_DENSITY_KEYS[2]).unwrap_or_default();
                    model::resolve_density(&persisted, &legacy_density, &legacy_scale)
                }
            };
            let layout: Option<Value> = get(TABLE_KEY).and_then(|v| serde_json::from_str(&v).ok());
            let _ = this.update(cx, |page, cx| {
                page.view_mode = view;
                page.density = density;
                page.apply_layout(layout.as_ref(), cx);
                page.on_session(cx);
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Layout

    /// `readPersistedTableState` applied to the table: the sorting, the
    /// hidden columns, the widths, the order lock and the page size.
    fn apply_layout(&mut self, layout: Option<&Value>, cx: &mut Context<Self>) {
        let sorting: Vec<(String, bool)> = layout
            .and_then(|l| l.get("sorting"))
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|r| {
                        Some((
                            r.get("id")?.as_str()?.to_string(),
                            r.get("desc").and_then(Value::as_bool).unwrap_or(false),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (sort_id, sort_desc) = model::sanitize_sorting(&sorting);
        let hidden: Option<Vec<String>> = layout
            .and_then(|l| l.get("hidden"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(model::normalize_column_id)
                    .collect()
            });
        let widths = layout
            .and_then(|l| l.get("widths"))
            .and_then(Value::as_object);
        let locked = layout
            .and_then(|l| l.get("locked"))
            .and_then(Value::as_bool);
        let order: Option<Vec<String>> = layout
            .and_then(|l| l.get("order"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect()
            });
        let size = layout
            .and_then(|l| l.get("pageSize"))
            .and_then(Value::as_i64);
        self.page_size = table_prefs::resolve_page_size(size, &self.page_sizes, self.page_size);
        let page_size = self.page_size;
        self.table.update(cx, |t, _| {
            for (c, id) in COLUMN_IDS.iter().enumerate() {
                let hide = match &hidden {
                    Some(list) => list.iter().any(|h| h == id),
                    None => model::default_hidden(id),
                };
                if *id != "name" && *id != "actions" {
                    t.set_hidden(c, hide);
                }
                if let Some(w) = widths.and_then(|w| w.get(*id)).and_then(Value::as_f64) {
                    t.set_width(c, w as f32);
                }
            }
            if let Some(locked) = locked {
                t.set_order_locked(locked);
            }
            if let Some(order) = &order {
                t.set_column_order(order);
            }
            if let Some(c) = COLUMN_IDS.iter().position(|id| *id == sort_id) {
                t.set_sort(c, Some(if sort_desc { Sort::Desc } else { Sort::Asc }));
            }
            t.set_page_size(page_size);
        });
        self.saved_layout = Some(self.layout_json(cx));
        self.refresh_grid_order(cx);
    }

    /// The table's state as stored.
    fn layout_json(&self, cx: &App) -> String {
        let t = self.table.read(cx);
        let sorting: Vec<Value> = t
            .sorting()
            .map(|(id, sort)| json!({ "id": id.to_string(), "desc": sort == Sort::Desc }))
            .into_iter()
            .collect();
        let hidden: Vec<&str> = COLUMN_IDS
            .iter()
            .enumerate()
            .filter(|(c, _)| t.is_hidden(*c))
            .map(|(_, id)| *id)
            .collect();
        let widths: serde_json::Map<String, Value> = COLUMN_IDS
            .iter()
            .enumerate()
            .map(|(c, id)| ((*id).to_string(), json!(t.width(c))))
            .collect();
        json!({
            "sorting": sorting,
            "hidden": hidden,
            "widths": widths,
            "locked": t.order_locked(),
            "order": t.column_order_ids().iter().map(ToString::to_string).collect::<Vec<_>>(),
            "pageSize": self.page_size,
        })
        .to_string()
    }

    /// The table changed: store the layout (debounced), re-sort the
    /// grid and follow the page size.
    fn on_table_changed(&mut self, cx: &mut Context<Self>) {
        if self.saved_layout.is_none() {
            return;
        }
        self.page_size = self.table.read(cx).rows_per_page();
        self.refresh_grid_order(cx);
        let now = self.layout_json(cx);
        if self.saved_layout.as_deref() == Some(now.as_str()) {
            return;
        }
        self.saved_layout = Some(now.clone());
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let _ = this.update(cx, |page, cx| {
                page.session
                    .update(cx, |s, cx| s.set_config(vec![(TABLE_KEY, now)], cx));
                page.config_seen.mark();
            });
        }));
    }

    // ------------------------------------------------------------ Rows

    /// `useMyAvatarsViewData`: the rows the filters keep.
    fn filtered(&self) -> Vec<Avatar> {
        model::filter_avatars(
            &self.avatars,
            &Filters {
                search: &self.query,
                platform: self.platform,
                release: self.release,
                tags: &self.tags,
            },
        )
    }

    fn all_tags(&self) -> Vec<String> {
        model::collect_tags(&self.avatars)
    }

    fn sync_table(&mut self, cx: &mut Context<Self>) {
        let rows = self.filtered();
        self.table.update(cx, |t, _| t.set_rows(rows));
        self.grid_sorted_by = None;
        self.refresh_grid_order(cx);
    }

    /// The grid's rows in the table's sort order.
    fn refresh_grid_order(&mut self, cx: &App) {
        let sorting = self
            .table
            .read(cx)
            .sorting()
            .map(|(id, sort)| (id.to_string(), sort == Sort::Desc));
        let table = self.table.read(cx);
        if !grid_is_stale(
            &self.grid_sorted_by,
            &sorting,
            self.grid_rows.len(),
            table.rows().len(),
        ) {
            return;
        }
        let sorted = model::sorted(
            table.rows(),
            sorting.as_ref().map(|(id, desc)| (id.as_str(), *desc)),
        );
        self.grid_rows = Rc::new(sorted);
        self.grid_sorted_by = Some(sorting);
    }

    /// No signed-in user: the inventory is empty and says why.
    fn clear_unauthenticated(&mut self, cx: &mut Context<Self>) {
        self.avatars.clear();
        self.rows_for = None;
        self.load = Load::Idle;
        self.detail = t(
            "view.my_avatars.empty.no_authenticated_user_is_available_for_the_avatar_inventory",
            cx,
        )
        .to_string();
        self.sync_table(cx);
        cx.notify();
    }

    /// `useMyAvatarsRows`' effect.
    fn load(&mut self, key: Option<LoadKey>, cx: &mut Context<Self>) {
        self.request += 1;
        let request = self.request;
        self.loaded_key = key.clone();
        let (Some(key), Some(backend)) = (key, self.session.read(cx).backend.clone()) else {
            self.clear_unauthenticated(cx);
            return;
        };
        self.load = Load::Running;
        self.detail.clear();
        cx.notify();
        let cached = match (&self.licensed, key.source, key.token) {
            (Some((user, rows)), Source::Licensed, 0) if *user == key.user => Some(rows.clone()),
            _ => None,
        };
        cx.spawn(async move |this, cx| {
            let result: Option<Result<Vec<Avatar>, String>> = match (key.source, cached) {
                (Source::Licensed, Some(rows)) => Some(Ok(rows)),
                (Source::Licensed, None) => {
                    backend
                        .call_async(move |h| async move { fetch_licensed(h).await })
                        .await
                }
                (Source::Own, _) => {
                    let (avatar, swap) = (key.current_avatar.clone(), key.swap_time);
                    backend
                        .call_async(move |h| async move { fetch_own(h, avatar, swap).await })
                        .await
                }
            };
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                match result {
                    Some(Ok(rows)) => {
                        if key.source == Source::Licensed {
                            page.has_licensed = !rows.is_empty();
                            page.licensed = Some((key.user.clone(), rows.clone()));
                        }
                        page.avatars = rows;
                        page.rows_for = Some((key.user.clone(), key.source));
                        page.load = Load::Ready;
                        page.detail.clear();
                    }
                    other => {
                        // A failed reload keeps the rows it was replacing.
                        if page.rows_for != Some((key.user.clone(), key.source)) {
                            page.avatars.clear();
                            page.rows_for = None;
                        }
                        page.load = Load::Error;
                        let message = match other {
                            Some(Err(message)) => message,
                            _ => String::new(),
                        };
                        page.detail = user_facing_error(
                            &message,
                            &t("view.my_avatars.error.avatar_inventory_failed_to_load", cx),
                        );
                    }
                }
                page.sync_table(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `useHasLicensedAvatars`: whether the source switch is shown.
    fn fetch_licensed_flag(&mut self, cx: &mut Context<Self>) {
        let Some((user, _)) = self.auth_target(cx) else {
            self.has_licensed = false;
            self.licensed_requested = None;
            return;
        };
        if self.licensed_requested.as_deref() == Some(user.as_str()) {
            return;
        }
        self.licensed_requested = Some(user.clone());
        if let Some((cached_user, rows)) = &self.licensed {
            if *cached_user == user {
                self.has_licensed = !rows.is_empty();
                return;
            }
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move { fetch_licensed(h).await })
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.licensed_requested.as_deref() != Some(user.as_str()) {
                    return;
                }
                match result {
                    Some(Ok(rows)) => {
                        page.has_licensed = !rows.is_empty();
                        page.licensed = Some((user, rows));
                    }
                    _ => page.has_licensed = false,
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `rowsState.refresh`: the licensed list is fetched again too.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh_token += 1;
        self.licensed = None;
        // A failed or empty licensed check is asked again (the licensed
        // source's own load finds it too).
        if self.source == Source::Own && !self.has_licensed {
            self.licensed_requested = None;
            self.fetch_licensed_flag(cx);
        }
        let key = self.load_key(cx);
        self.load(key, cx);
    }

    /// Loads again when the page was left and opened again, unless a load is
    /// running.
    fn follow_visit(&mut self, cx: &mut Context<Self>) {
        if self.visit.reopened() && self.loaded_key.is_some() && self.load != Load::Running {
            self.refresh(cx);
        }
    }

    /// Tells the other views of your avatars about a change this page
    /// already shows.
    fn publish_change(&mut self, cx: &mut Context<Self>) {
        // A change from elsewhere not yet loaded still loads.
        let pending = self.avatars_seen.changed();
        revisions::bump(Topic::Avatars, cx);
        if !pending {
            self.avatars_seen.mark();
        }
    }

    /// Loads the own avatars again after a change elsewhere. The licensed
    /// ones are other people's (many pages), so they stay.
    fn follow_avatar_changes(&mut self, cx: &mut Context<Self>) {
        if !self.avatars_seen.changed() || self.source != Source::Own || self.loaded_key.is_none() {
            return;
        }
        self.refresh_token += 1;
        let key = self.load_key(cx);
        self.load(key, cx);
    }

    fn clear_filters(&mut self, cx: &mut Context<Self>) {
        self.release = ReleaseFilter::All;
        self.platform = PlatformFilter::All;
        self.tags.clear();
        self.sync_table(cx);
        cx.notify();
    }

    fn set_view_mode(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        if self.view_mode == mode {
            return;
        }
        self.view_mode = mode;
        self.session.update(cx, |s, cx| {
            s.set_config(vec![(VIEW_MODE_KEY, mode.key().to_string())], cx)
        });
        self.config_seen.mark();
        cx.notify();
    }

    fn set_density(&mut self, density: Density, cx: &mut Context<Self>) {
        if self.density == density {
            return;
        }
        self.density = density;
        self.session.update(cx, |s, cx| {
            s.set_config(vec![(DENSITY_KEY, density.key().to_string())], cx)
        });
        self.config_seen.mark();
        cx.notify();
    }

    fn set_source(&mut self, source: Source, cx: &mut Context<Self>) {
        if self.source == source {
            return;
        }
        self.source = source;
        let key = self.load_key(cx);
        self.load(key, cx);
    }

    fn weak(&self, cx: &Context<Self>) -> gpui::WeakEntity<Self> {
        cx.weak_entity()
    }

    /// `MyAvatarsEmptyState`.
    fn empty_state(
        title: impl Into<SharedString>,
        description: impl Into<SharedString>,
        icon: &'static str,
    ) -> Empty {
        Empty::new(title)
            .variant(EmptyVariant::Page)
            .icon(icon)
            .description(description)
    }
}

/// Whether the grid's rows must be sorted again. `sorted_by` is `None` after
/// the rows changed.
fn grid_is_stale(
    sorted_by: &Option<Option<(String, bool)>>,
    sorting: &Option<(String, bool)>,
    grid_len: usize,
    rows: usize,
) -> bool {
    sorted_by.as_ref() != Some(sorting) || grid_len != rows
}

/// `getMyAvatars`: the signed-in user's avatars with their local tags and
/// time spent.
async fn fetch_own(h: Host, current_avatar: String, swap_time: u64) -> Result<Vec<Avatar>, String> {
    let input = serde_json::from_value(json!({
        "currentAvatarId": current_avatar,
        "previousAvatarSwapTime": swap_time as f64,
    }))
    .map_err(|e| e.to_string())?;
    let rows = h
        .avatars()
        .my_avatars(input)
        .await
        .map_err(|e| e.to_string())?;
    Ok(rows.iter().filter_map(Avatar::from_value).collect())
}

/// `getLicensedAvatars`: the licensed avatars, paged, each marked
/// `$licensed`.
async fn fetch_licensed(h: Host) -> Result<Vec<Avatar>, String> {
    let mut out = Vec::new();
    for page in 0..LICENSED_MAX_PAGES {
        let response = h
            .vrchat_remote()
            .licensed_avatars(LICENSED_PAGE_SIZE, page * LICENSED_PAGE_SIZE)
            .await
            .map_err(|e| e.to_string())?;
        let rows = licensed_rows(&response)?;
        let count = rows.len();
        for mut row in rows {
            if let Some(map) = row.as_object_mut() {
                map.insert("$licensed".into(), Value::Bool(true));
            }
            if let Some(avatar) = Avatar::from_value(&row) {
                out.push(avatar);
            }
        }
        if (count as i32) < LICENSED_PAGE_SIZE {
            break;
        }
    }
    Ok(out)
}

/// One page of the licensed avatars; a refused request is an error, not an
/// empty (and so last) page.
fn licensed_rows(response: &VrchatResponse) -> Result<Vec<Value>, String> {
    let json = response_json(response, "VRChat licensed avatar request failed")?;
    Ok(json.as_array().cloned().unwrap_or_default())
}

impl Render for MyAvatarsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.state_requested && self.config_seen.changed() {
            self.read_saved_state(cx);
        }
        self.follow_avatar_changes(cx);
        self.follow_visit(cx);
        let toolbar = self.toolbar(cx);
        let has_avatars = !self.avatars.is_empty();
        let has_rows = !self.table.read(cx).rows().is_empty();
        let body = if self.load == Load::Running && !has_avatars {
            loading_state(
                "my-avatars-loading",
                t("view.my_avatars.loading.loading_the_avatar_inventory", cx),
                EmptyVariant::Page,
                cx,
            )
            .into_any_element()
        } else if self.load == Load::Error && !has_avatars {
            Self::empty_state(
                t("view.my_avatars.error.avatar_inventory_failed_to_load", cx),
                if self.detail.is_empty() {
                    t(
                        "view.my_avatars.success.avatar_request_did_not_complete",
                        cx,
                    )
                } else {
                    self.detail.clone().into()
                },
                "person-standing",
            )
            .into_any_element()
        } else if has_rows {
            match self.view_mode {
                ViewMode::Table => self.table_view(cx),
                ViewMode::Grid => self.grid_view(window, cx),
            }
        } else {
            let page = self.weak(cx);
            let action = Button::new(
                "my-avatars-empty-action",
                t(
                    if has_avatars {
                        "view.my_avatars.action.clear_filters"
                    } else {
                        "common.actions.refresh"
                    },
                    cx,
                ),
            )
            .variant(ButtonVariant::Link)
            .on_click(move |_, window, cx| {
                let search = page.upgrade().map(|p| p.read(cx).search.clone());
                let _ = page.update(cx, |p, cx| {
                    if has_avatars {
                        // `set_value` below emits no change event.
                        p.query.clear();
                        p.clear_filters(cx);
                    } else {
                        p.refresh(cx);
                    }
                });
                if has_avatars {
                    if let Some(search) = search {
                        search.update(cx, |s, cx| s.set_value("", window, cx));
                    }
                }
            });
            Self::empty_state(
                t(
                    if has_avatars {
                        "view.my_avatars.empty.no_avatars_match_the_current_filters"
                    } else {
                        "empty_state.my_avatars_title"
                    },
                    cx,
                ),
                t(
                    if has_avatars {
                        "view.my_avatars.label.broaden_the_filters_or_search_query_to_see_more_avatars"
                    } else {
                        "empty_state.my_avatars_description"
                    },
                    cx,
                ),
                if has_avatars {
                    "search-x"
                } else {
                    "person-standing"
                },
            )
            .child(action)
            .into_any_element()
        };
        gpui::div()
            .id("my-avatars-page")
            .track_focus(&self.focus)
            .size_full()
            .child(
                page_scaffold(false)
                    .child(toolbar)
                    .child(page_body().child(body)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_rows_are_sorted_again_even_with_no_sort() {
        assert!(!grid_is_stale(&Some(None), &None, 2, 2));
        assert!(grid_is_stale(&None, &None, 2, 2));
        let by_name = Some(("name".to_string(), false));
        assert!(grid_is_stale(&Some(None), &by_name, 2, 2));
        assert!(grid_is_stale(&Some(by_name.clone()), &by_name, 2, 3));
    }

    #[test]
    fn a_refused_licensed_page_is_an_error_not_an_empty_one() {
        let page = |status, data: &str| {
            licensed_rows(&VrchatResponse {
                status,
                data: data.into(),
            })
        };
        assert_eq!(page(200, "[{}]").map(|rows| rows.len()), Ok(1));
        assert_eq!(page(200, "[]").map(|rows| rows.len()), Ok(0));
        assert_eq!(
            page(429, r#"{"error":{"message":"slow down"}}"#),
            Err("slow down".to_string())
        );
        assert!(page(500, "").is_err());
    }
}
