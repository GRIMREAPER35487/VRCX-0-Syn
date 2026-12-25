//! The Notification page (`VrcNotificationPage`, route `notification`): the
//! toolbar (quick filter tabs with counts, the type filter menu, search,
//! refresh and mark-all-read), then the feed: day headings, one row per
//! notification (consecutive rows with the same group key fold into an
//! expandable summary), older rows loaded as the end nears. Rows come from
//! `notification_list_query`, the same read `loadVrcNotificationsForCurrentUser`
//! makes. The row actions are in `actions.rs`, the row drawing in `rows.rs`,
//! the data rules in `model.rs`.

mod actions;
mod center;
mod center_model;
mod emoji;
mod feed;
mod media;
mod model;
mod rows;
mod tracker;
mod translation;

#[cfg(feature = "harness")]
pub use center::set_open;
pub use center::{drawer, drawer_recent_local_count, hide_drawer_group_changes, install, toggle};

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, AnyElement, Context, Entity, FocusHandle, FontWeight, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_application::social::plan_mark_all_seen;
use vrcx_0_contracts::notifications::{NotificationListCursor, NotificationListQueryInput};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::data_table::table_surface;
use vrcx_0_native_kit::dates::{format_date_filter, local_day_key, DateFilter};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::{user_facing_error, Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::MenuItem;
use vrcx_0_native_kit::page::{
    loading_state, page_body, page_scaffold, page_toolbar, page_toolbar_row, toolbar_actions,
    toolbar_filter_menu, toolbar_icon_button, toolbar_search_state, toolbar_tabs, toolbar_views,
    SegmentOption, ToolbarSearch,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::sidebar_list::SidebarList;
use vrcx_0_native_kit::theme::{text, theme};
use vrcx_0_native_kit::virtual_list::VirtualListState;

use self::feed::{FeedEntry, Held};
use self::model::{Quick, Row};
use crate::entity::text::date_prefs;
use crate::revisions::{self, ConfigSeen, Topic};
use crate::session::Session;

/// `NOTIFICATION_LIST_LOAD_LIMIT`.
const NOTIFICATION_LIST_LOAD_LIMIT: i64 = 500;
/// `PROGRESS_FINISH_MS` (`useFinishingProgress`).
const PROGRESS_FINISH_MS: u64 = 600;
/// `NOTIFICATION_OLDER_PAGE_SIZE`.
const NOTIFICATION_OLDER_PAGE_SIZE: i64 = 100;
/// A list row's height before it is measured. The list measures eight of
/// these past the viewport, `NOTIFICATION_SHOW_MORE_THRESHOLD_PX` (600px).
const ESTIMATED_ROW: f32 = 75.;
/// The rows at the end of the list that ask for older pages once drawn
/// (about the same 600px).
const NEAR_END_ROWS: usize = 8;
/// Safety-net re-read while the page is open. The rows normally follow
/// `realtimeNotificationProjection` (the session's `notifications_revision`,
/// like the WebView's store).
const POLL: Duration = Duration::from_secs(30);
/// The wait between a projection and the re-read (the runtime's write
/// lands first).
const SETTLE: Duration = Duration::from_millis(400);

const TYPES_KEY: &str = "VRCX_notificationTableFilters";
const QUICK_KEY: &str = "VRCX_notificationQuickFilter";

/// The cursor for the page after `rows`, when `full` says there may be one.
fn next_cursor(rows: &[Row], full: bool) -> Option<NotificationListCursor> {
    full.then(|| rows.last())
        .flatten()
        .filter(|r| !r.id.is_empty() && !r.created_at.is_empty())
        .map(|r| NotificationListCursor {
            created_at: r.created_at.clone(),
            id: r.id.clone(),
        })
}

/// Notifications were marked seen, dismissed or deleted: the other lists,
/// the bell and the tray dot read the local rows again
/// (`notifications_revision`).
pub(crate) fn notify_changed(session: &Entity<Session>, cx: &mut gpui::App) {
    revisions::bump(Topic::Notifications, cx);
    session.update(cx, |s, cx| {
        s.notifications_revision += 1;
        cx.notify();
    });
}

/// Everything was marked as read: the menu's "notification" dot goes too
/// (`removeShellMenuNotify('notification')`).
pub(crate) fn clear_menu_mark(session: &Entity<Session>, cx: &mut gpui::App) {
    session.update(cx, |s, cx| {
        if s.notified_menus.iter().any(|key| key == "notification") {
            s.notified_menus.retain(|key| key != "notification");
            cx.notify();
        }
    });
}

/// What a failed list read reports: the error, else the generic message.
fn load_failure<T, E: ToString>(result: Option<Result<T, E>>, cx: &gpui::App) -> String {
    let message = match result {
        Some(Err(e)) => e.to_string(),
        _ => String::new(),
    };
    if message.is_empty() {
        t("view.notifications.toast.failed_to_load_notifications", cx).to_string()
    } else {
        message
    }
}

/// Whether two reads hold the same rows, to skip no-change reloads. Every
/// field counts: VRChat rewrites a notification's text under its id.
fn same_rows(a: &[Rc<Row>], b: &[Rc<Row>]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_row(a, b))
}

fn same_row(a: &Row, b: &Row) -> bool {
    a.id == b.id
        && a.version == b.version
        && a.seen == b.seen
        && a.expired == b.expired
        && a.created_at == b.created_at
        && a.created_at_legacy == b.created_at_legacy
        && a.updated_at == b.updated_at
        && a.expires_at == b.expires_at
        && a.r#type == b.r#type
        && a.link == b.link
        && a.link_text == b.link_text
        && a.message == b.message
        && a.title == b.title
        && a.image_url == b.image_url
        && a.sender_user_id == b.sender_user_id
        && a.sender_username == b.sender_username
        && a.receiver_user_id == b.receiver_user_id
        && a.location == b.location
        && a.group_key == b.group_key
        && a.data == b.data
        && a.responses == b.responses
        && a.details == b.details
}

/// Whether `plan_mark_all_seen` has anything to read or dismiss
/// (`targetRows`).
fn has_mark_all_targets(rows: &[Rc<Row>]) -> bool {
    let plain: Vec<Row> = rows.iter().map(|r| (**r).clone()).collect();
    let plan = plan_mark_all_seen(&plain, vrcx_0_native_kit::dates::now_ms());
    !plan.read.is_empty() || !plan.dismiss.is_empty()
}

/// `selectCanMarkAllSeen`: something to read or dismiss, or group changes
/// still in the drawer (`recentLocalCount`).
fn can_mark_all_of(rows: &[Rc<Row>], hidden: &HashSet<String>) -> bool {
    has_mark_all_targets(rows)
        || center_model::recent_local_count(rows, hidden, vrcx_0_native_kit::dates::now_ms()) > 0
}

/// `drawerHiddenIds` (`vrcNotificationStore`): notifications cleared from
/// the drawer (mark all read, a group change's Clear). They stay in the
/// loaded rows and on the Notification page, and stay cleared across list
/// reloads; a new sign-in starts empty (`reset`).
#[derive(Default)]
struct DrawerHidden {
    owner: String,
    ids: HashSet<String>,
}

impl gpui::Global for DrawerHidden {}

/// Runs `f` with `owner`'s cleared ids (none for another user).
fn with_drawer_hidden<R>(owner: &str, cx: &gpui::App, f: impl FnOnce(&HashSet<String>) -> R) -> R {
    match cx.try_global::<DrawerHidden>() {
        Some(hidden) if hidden.owner == owner => f(&hidden.ids),
        _ => f(&HashSet::new()),
    }
}

/// `hideFromDrawer` with `normalizeNotificationIds` (trimmed, blanks
/// dropped); nothing happens without an id.
fn hide_from_drawer(owner: &str, ids: Vec<String>, cx: &mut gpui::App) {
    let ids: Vec<String> = ids
        .into_iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect();
    if ids.is_empty() || owner.is_empty() {
        return;
    }
    let hidden = cx.default_global::<DrawerHidden>();
    if hidden.owner != owner {
        hidden.owner = owner.to_string();
        hidden.ids.clear();
    }
    hidden.ids.extend(ids);
}

/// `reset` on sign-out: the cleared ids go.
fn reset_drawer_hidden(cx: &mut gpui::App) {
    if cx
        .try_global::<DrawerHidden>()
        .is_some_and(|hidden| !hidden.owner.is_empty() || !hidden.ids.is_empty())
    {
        cx.set_global(DrawerHidden::default());
    }
}

/// `NotificationLoadStatus`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Idle,
    Running,
    Ready,
    Error,
}

/// What [`Derived`] was worked out from.
#[derive(PartialEq, Eq)]
struct DeriveKey {
    revision: u64,
    types: Vec<String>,
    query: String,
    quick: Quick,
    scrolled_away: bool,
    has_older: bool,
    expanded: HashSet<String>,
}

/// What the filters leave of the loaded rows.
struct Derived {
    key: DeriveKey,
    /// `quickFilterCounts`: all, action, unread.
    counts: [usize; 3],
    pending: usize,
    /// How many rows are shown (after the hold).
    shown: usize,
    /// The list's rows.
    entries: Vec<FeedEntry>,
}

pub struct NotificationsPage {
    session: Entity<Session>,
    focus: FocusHandle,
    search: Entity<InputState>,
    /// The page's list, or the drawer's on the drawer's copy.
    list: VirtualListState,
    /// `vrcNotificationStore.rows`.
    source: Vec<Rc<Row>>,
    /// Bumped by every change of `source`.
    revision: u64,
    /// The page's rows as last derived.
    derived: Option<Rc<Derived>>,
    /// The drawer's rows as last derived.
    drawer_derived: Option<Rc<center::DrawerDerived>>,
    older_cursor: Option<NotificationListCursor>,
    loaded_limit: i64,
    load: Load,
    detail: String,
    loaded_for: Option<SharedString>,
    request: u64,
    active_types: Vec<String>,
    quick: Quick,
    query: String,
    filters_ready: bool,
    /// The page and its dashboard panel share the saved filters.
    filters_seen: ConfigSeen,
    loading_older: bool,
    show_more_at: Option<usize>,
    held: Option<Held>,
    scrolled_away: bool,
    /// `useSessionUnreadKeys`.
    session_unread: HashSet<String>,
    /// `pendingNotificationKeys`.
    pending: HashSet<String>,
    /// Rows marked seen whose request is still running (`pendingReadIds`).
    pending_read: HashSet<String>,
    /// Expanded group runs (`useExpandedNotificationGroups`).
    expanded: HashSet<String>,
    marking_all: bool,
    can_mark_all: bool,
    /// `useFinishingProgress`'s `isFinishing`: the mark-all bar sits full
    /// for `PROGRESS_FINISH_MS` after the run.
    bar_finishing: bool,
    /// The notification center drawer's list (`VrcNotificationCenterHost`):
    /// reloads go through `refreshVrcNotificationsForCurrentUser`.
    drawer: bool,
    /// Cached profiles' icons by user id (`loadNotificationActorProfile`),
    /// the ids already asked for and the ones the current render lacks.
    profiles: Rc<RefCell<HashMap<String, String>>>,
    requested: HashSet<String>,
    missing: RefCell<Vec<String>>,
    /// A group actor's icon and an inventory boop emoji's image, looked up.
    media: media::Media,
    /// A broadcast row's translation state (`NotificationText`).
    translations: translation::Translations,
    last_render: Instant,
    /// The session's `notifications_revision` the rows were last read for.
    seen_revision: u64,
    _subs: Vec<Subscription>,
}

impl NotificationsPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = toolbar_search_state(None, window, cx);
        let subs = vec![
            cx.observe(&session, |page, _, cx| page.on_session(cx)),
            // Rows cleared from the drawer change what "mark all" can do.
            cx.observe_global::<DrawerHidden>(|page, cx| page.refresh_can_mark_all(cx)),
            cx.subscribe_in(&search, window, |page, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    page.set_query(value, cx);
                }
            }),
        ];
        let seen_revision = session.read(cx).notifications_revision;
        let mut page = Self {
            session,
            focus: cx.focus_handle(),
            search,
            list: VirtualListState::new(ESTIMATED_ROW),
            source: Vec::new(),
            revision: 0,
            derived: None,
            drawer_derived: None,
            older_cursor: None,
            loaded_limit: NOTIFICATION_LIST_LOAD_LIMIT,
            load: Load::Idle,
            detail: String::new(),
            loaded_for: None,
            request: 0,
            active_types: Vec::new(),
            quick: Quick::All,
            query: String::new(),
            filters_ready: false,
            filters_seen: ConfigSeen::new(&[TYPES_KEY, QUICK_KEY]),
            loading_older: false,
            show_more_at: None,
            held: None,
            scrolled_away: false,
            session_unread: HashSet::new(),
            pending: HashSet::new(),
            pending_read: HashSet::new(),
            expanded: HashSet::new(),
            marking_all: false,
            can_mark_all: false,
            bar_finishing: false,
            drawer: false,
            profiles: Rc::default(),
            requested: HashSet::new(),
            missing: RefCell::default(),
            media: media::Media::default(),
            translations: Rc::default(),
            last_render: Instant::now() - Duration::from_secs(3600),
            seen_revision,
            _subs: subs,
        };
        page.on_session(cx);
        page.spawn_poll(cx);
        page
    }

    /// Loads once signed in (after reading the saved filters) and again for
    /// a new user.
    fn on_session(&mut self, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        if !s.ready() {
            reset_drawer_hidden(cx);
            return;
        }
        if s.preferences.is_null() {
            return;
        }
        if !self.filters_ready {
            self.read_saved_filters(cx);
            return;
        }
        let user = s.user_id.clone();
        if self.loaded_for.as_ref() != Some(&user) {
            self.source.clear();
            self.source_changed();
            self.older_cursor = None;
            self.expanded.clear();
            // Another account: the search was the previous one's.
            if self.loaded_for.is_some() && !self.query.is_empty() {
                self.query.clear();
                let search = self.search.clone();
                cx.defer(move |cx| {
                    if let Some(window) = crate::platform::main_window::current(cx) {
                        let _ = window.update(cx, |_, window, cx| {
                            search.update(cx, |s, cx| s.set_value("", window, cx))
                        });
                    }
                });
            }
            self.load_rows(true, true, cx);
            return;
        }
        self.sync_revision(cx);
    }

    /// The end of a mark-all run: the bar shows full for
    /// `PROGRESS_FINISH_MS`.
    fn finish_mark_all_bar(&mut self, cx: &mut Context<Self>) {
        self.bar_finishing = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(PROGRESS_FINISH_MS))
                .await;
            let _ = this.update(cx, |page, cx| {
                page.bar_finishing = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// A notification projection arrived: re-read the rows (once settled)
    /// when the page is on screen. A page that is not drawn catches up on
    /// its next render; a busy one on the render after its load.
    fn sync_revision(&mut self, cx: &mut Context<Self>) {
        let revision = self.session.read(cx).notifications_revision;
        if revision == self.seen_revision
            || self.loaded_for.is_none()
            || self.last_render.elapsed() >= POLL
            || self.load == Load::Running
            || self.loading_older
            || self.marking_all
        {
            return;
        }
        self.seen_revision = revision;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |page, cx| {
                if page.load != Load::Running && !page.loading_older && !page.marking_all {
                    page.load_rows(false, false, cx);
                }
            });
        })
        .detach();
    }

    /// `useNotificationFilters`: `VRCX_notificationTableFilters` and
    /// `VRCX_notificationQuickFilter`.
    fn read_saved_filters(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.filters_ready = true;
        cx.spawn(async move |this, cx| {
            let values = backend
                .call(|h| h.local_data().config_list_values())
                .await
                .and_then(Result::ok)
                .unwrap_or_default();
            let get = |key: &str| {
                let key = vrcx_0_contracts::resolve_config_key(key);
                values
                    .iter()
                    .find(|e| e.key == key)
                    .map(|e| e.value.clone())
            };
            let types = model::sanitize_filters(&get(TYPES_KEY).unwrap_or_else(|| "[]".into()));
            let quick = Quick::parse(&get(QUICK_KEY).unwrap_or_default());
            let _ = this.update(cx, |page, cx| {
                page.active_types = types;
                page.quick = quick;
                page.on_session(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn save_types(&mut self, cx: &mut Context<Self>) {
        let json = serde_json::to_string(&self.active_types).unwrap_or_else(|_| "[]".into());
        self.session
            .update(cx, |s, cx| s.set_config(vec![(TYPES_KEY, json)], cx));
        self.filters_seen.mark();
    }

    fn save_quick(&mut self, cx: &mut Context<Self>) {
        let name = self.quick.name().to_string();
        self.session
            .update(cx, |s, cx| s.set_config(vec![(QUICK_KEY, name)], cx));
        self.filters_seen.mark();
    }

    /// Re-reads the rows while the page is on screen.
    fn spawn_poll(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(POLL).await;
            let alive = this.update(cx, |page, cx| {
                if page.last_render.elapsed() < POLL * 3
                    && page.loaded_for.is_some()
                    && page.load != Load::Running
                    && !page.loading_older
                    && !page.marking_all
                {
                    page.load_rows(false, false, cx);
                }
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();
    }

    fn query_input(
        user: &str,
        limit: i64,
        cursor: Option<NotificationListCursor>,
    ) -> NotificationListQueryInput {
        NotificationListQueryInput {
            user_id: user.to_string(),
            search: String::new(),
            filters: Vec::new(),
            per_table_limit: limit * 2,
            limit,
            include_unseen: cursor.is_none(),
            cursor,
        }
    }

    /// `loadVrcNotificationsForCurrentUser({ fromTop })`; `visible` shows the
    /// loading state, a silent reload (the poll) only swaps changed rows in.
    fn load_rows(&mut self, from_top: bool, visible: bool, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        let user = s.user_id.clone();
        let Some(backend) = s.backend.clone().filter(|_| s.ready() && !user.is_empty()) else {
            self.source.clear();
            self.source_changed();
            self.load = Load::Idle;
            self.detail = t("view.notifications.toast.no_current_user_session", cx).to_string();
            cx.notify();
            return;
        };
        let limit = if from_top {
            NOTIFICATION_LIST_LOAD_LIMIT
        } else {
            NOTIFICATION_LIST_LOAD_LIMIT.max(self.loaded_limit)
        };
        self.request += 1;
        let request = self.request;
        if visible {
            self.load = Load::Running;
            cx.notify();
        }
        let input = Self::query_input(&user, limit, None);
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| h.local_data().notification_list_query(input))
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                // Older rows arrived while this read ran: read them too.
                if !from_top && page.loaded_limit > limit {
                    return page.load_rows(false, visible, cx);
                }
                page.loaded_for = Some(user);
                match result {
                    Some(Ok(rows)) => {
                        let full = rows.len() as i64 >= limit;
                        page.older_cursor = next_cursor(&rows, full);
                        page.loaded_limit = limit;
                        page.load = Load::Ready;
                        page.detail.clear();
                        page.set_source(rows.into_iter().map(Rc::new).collect(), cx);
                    }
                    other => {
                        if !visible {
                            return;
                        }
                        page.source.clear();
                        page.source_changed();
                        page.load = Load::Error;
                        page.detail = load_failure(other, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `reload`: the toolbar's refresh and what an action calls when done.
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        if self.drawer {
            return self.refresh(cx);
        }
        self.load_rows(false, true, cx);
    }

    /// `refreshVrcNotificationsForCurrentUser`: `appNotificationSync` pulls
    /// VRChat's notifications into the database, then the rows are read. A
    /// failed sync still reads them, then reports.
    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        let backend = {
            let s = self.session.read(cx);
            s.backend
                .clone()
                .filter(|_| s.ready() && !s.user_id.is_empty())
        };
        let Some(backend) = backend else {
            return self.load_rows(false, true, cx);
        };
        self.load = Load::Running;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(|h| async move {
                    h.sync_notifications()
                        .await
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                page.load_rows(false, true, cx);
                if let Some(Err(message)) = result {
                    let text = if message.trim().is_empty() {
                        t(
                            "host.vrc_notification_center.toast.failed_to_refresh_notifications",
                            cx,
                        )
                        .to_string()
                    } else {
                        message
                    };
                    crate::entity::actions::toast(
                        vrcx_0_native_kit::panels::ToastKind::Error,
                        text,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    /// `loadOlderVrcNotificationsForCurrentUser`.
    fn load_older(&mut self, cx: &mut Context<Self>) {
        let Some(cursor) = self.older_cursor.clone() else {
            return;
        };
        if self.loading_older {
            return;
        }
        let s = self.session.read(cx);
        let (user, Some(backend)) = (s.user_id.to_string(), s.backend.clone()) else {
            return;
        };
        self.loading_older = true;
        let input = Self::query_input(&user, NOTIFICATION_OLDER_PAGE_SIZE, Some(cursor.clone()));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| h.local_data().notification_list_query(input))
                .await;
            let _ = this.update(cx, |page, cx| {
                page.loading_older = false;
                // Dropped when the list was reloaded meanwhile.
                if page.older_cursor.as_ref().map(|c| &c.id) != Some(&cursor.id) {
                    return cx.notify();
                }
                match result {
                    Some(Ok(rows)) => {
                        let full = rows.len() as i64 >= NOTIFICATION_OLDER_PAGE_SIZE;
                        page.older_cursor = next_cursor(&rows, full);
                        // Later reloads ask for everything shown.
                        page.loaded_limit += rows.len() as i64;
                        let mut next = page.source.clone();
                        next.extend(rows.into_iter().map(Rc::new));
                        page.set_source(next, cx);
                    }
                    other => {
                        let text = load_failure(other, cx);
                        crate::entity::actions::toast(
                            vrcx_0_native_kit::panels::ToastKind::Error,
                            text,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Older rows once the end is near (`showMore`), once per shown length,
    /// and only when the list scrolls.
    fn load_near_end(&mut self, cx: &mut Context<Self>) {
        if self.list.first_visible_index() == 0 && self.list.scroll_top() <= 0. {
            return;
        }
        let shown = self.derived.as_ref().map_or(0, |d| d.shown);
        if self.older_cursor.is_none() || self.loading_older || self.show_more_at == Some(shown) {
            return;
        }
        self.show_more_at = Some(shown);
        self.load_older(cx);
    }

    fn source_changed(&mut self) {
        self.revision += 1;
    }

    /// `markRowsSeen` over the pending reads, then the store's row-derived
    /// state: the session's new rows and what "mark all" can do.
    fn set_source(&mut self, mut rows: Vec<Rc<Row>>, cx: &mut Context<Self>) {
        for row in &mut rows {
            if self.pending_read.contains(&row.id) && !row.seen {
                Rc::make_mut(row).seen = true;
            }
        }
        if same_rows(&rows, &self.source) {
            return;
        }
        for row in &rows {
            if !row.id.is_empty() && model::is_unseen(row) {
                self.session_unread.insert(row.id.clone());
            }
        }
        self.source = rows;
        self.source_changed();
        self.can_mark_all = self.compute_can_mark_all(cx);
        cx.notify();
    }

    /// `selectCanMarkAllSeen` over the loaded rows and the drawer's cleared
    /// ids.
    fn compute_can_mark_all(&self, cx: &gpui::App) -> bool {
        let owner = self.session.read(cx).user_id.to_string();
        with_drawer_hidden(&owner, cx, |hidden| can_mark_all_of(&self.source, hidden))
    }

    fn refresh_can_mark_all(&mut self, cx: &mut Context<Self>) {
        self.can_mark_all = self.compute_can_mark_all(cx);
        cx.notify();
    }

    /// `hideVrcNotificationsFromDrawer(ids)`.
    pub(super) fn hide_from_drawer(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let owner = self.session.read(cx).user_id.to_string();
        hide_from_drawer(&owner, ids, cx);
    }

    /// `markAllVrcNotificationsSeen`'s first step: the group changes in
    /// the drawer's recent lists leave the drawer.
    pub(super) fn hide_recent_group_changes(&mut self, cx: &mut Context<Self>) {
        let owner = self.session.read(cx).user_id.to_string();
        let ids = with_drawer_hidden(&owner, cx, |hidden| {
            center_model::recent_group_change_ids(
                &self.source,
                hidden,
                vrcx_0_native_kit::dates::now_ms(),
            )
        });
        hide_from_drawer(&owner, ids, cx);
    }

    /// `markVrcNotificationsSeen(ids)`: the rows read as seen at once.
    pub(super) fn apply_seen(&mut self, ids: &[String], cx: &mut Context<Self>) {
        for row in &mut self.source {
            if ids.contains(&row.id) && !row.seen {
                Rc::make_mut(row).seen = true;
            }
        }
        self.source_changed();
        self.can_mark_all = self.compute_can_mark_all(cx);
        cx.notify();
    }

    /// `loadNotificationActorProfile`: the cached profiles of users the
    /// roster does not know, asked for once, together.
    fn fetch_profiles(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let ids: Vec<String> = ids
            .into_iter()
            .filter(|id| self.requested.insert(id.clone()))
            .collect();
        if ids.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let found = backend
                .call_async(move |h| async move { h.get_users_via_cache(ids).await })
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |page, cx| {
                let mut profiles = page.profiles.borrow_mut();
                for (id, profile) in found {
                    let icon = model::field(profile.as_value(), "iconUrl");
                    if !icon.is_empty() {
                        profiles.insert(id, icon);
                    }
                }
                drop(profiles);
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Filters

    fn filter_key(&self) -> String {
        format!(
            "{:?}|{}|{}",
            self.active_types,
            self.query,
            self.quick.name()
        )
    }

    fn has_active_filters(&self) -> bool {
        !self.active_types.is_empty() || self.quick != Quick::All || !self.query.trim().is_empty()
    }

    fn reset_window(&mut self) {
        self.show_more_at = None;
    }

    fn set_types(&mut self, types: Vec<String>, cx: &mut Context<Self>) {
        self.active_types = types;
        self.reset_window();
        self.save_types(cx);
        cx.notify();
    }

    fn toggle_type(&mut self, kind: &str, cx: &mut Context<Self>) {
        let mut next = self.active_types.clone();
        match next.iter().position(|t| t == kind) {
            Some(i) => {
                next.remove(i);
            }
            None => next.push(kind.to_string()),
        }
        self.set_types(next, cx);
    }

    fn set_quick(&mut self, quick: Quick, cx: &mut Context<Self>) {
        if self.quick == quick {
            return;
        }
        self.quick = quick;
        self.reset_window();
        self.save_quick(cx);
        cx.notify();
    }

    fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        if self.query == query {
            return;
        }
        self.query = query;
        self.reset_window();
        cx.notify();
    }

    /// `clearFilters`.
    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active_types.clear();
        self.quick = Quick::All;
        self.query.clear();
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.reset_window();
        self.save_types(cx);
        self.save_quick(cx);
        cx.notify();
    }

    /// The rows the filters leave, the quick filter counts, the hold
    /// (`useNotificationRows`' effect) and the list's rows, worked out again
    /// only when what they come from has changed.
    fn derive(&mut self) -> Rc<Derived> {
        let key = DeriveKey {
            revision: self.revision,
            types: self.active_types.clone(),
            query: self.query.clone(),
            quick: self.quick,
            scrolled_away: self.scrolled_away,
            has_older: self.older_cursor.is_some(),
            expanded: self.expanded.clone(),
        };
        if let Some(derived) = self.derived.as_ref().filter(|d| d.key == key) {
            return derived.clone();
        }
        let typed: Vec<usize> = (0..self.source.len())
            .filter(|&i| model::matches_filters(&self.source[i], &self.active_types, &self.query))
            .collect();
        let next: Vec<usize> = typed
            .iter()
            .copied()
            .filter(|&i| model::matches_quick(&self.source[i], self.quick))
            .collect();
        let filters = self.filter_key();
        if !self.scrolled_away {
            self.held = None;
        } else if self.held.as_ref().map(|h| h.key != filters).unwrap_or(true) {
            self.held = Some(Held::new(filters, &self.source, &next));
        }
        let rows = match &self.held {
            Some(held) => held.filter(&self.source, &next),
            None => next.clone(),
        };
        let count = |quick| {
            typed
                .iter()
                .filter(|&&i| model::matches_quick(&self.source[i], quick))
                .count()
        };
        let entries = feed::feed_entries(&self.source, &rows, &key.expanded, key.has_older);
        let owner = self.loaded_for.as_deref().unwrap_or_default();
        self.list.set_rows(
            entries.iter().map(FeedEntry::key).collect(),
            format!("notifications:{owner}"),
        );
        let derived = Rc::new(Derived {
            counts: [typed.len(), count(Quick::Action), count(Quick::Unread)],
            pending: next.len() - rows.len(),
            shown: rows.len(),
            entries,
            key,
        });
        self.derived = Some(derived.clone());
        derived
    }

    /// Asks for the profiles and pictures the rows just drawn lack.
    fn flush_lookups(&mut self, cx: &mut Context<Self>) {
        let missing = std::mem::take(&mut *self.missing.borrow_mut());
        if !missing.is_empty() {
            self.fetch_profiles(missing, cx);
        }
        self.fetch_media(cx);
    }
}

// ---------------------------------------------------------------- Drawing

impl NotificationsPage {
    /// `NotificationPageToolbar`.
    fn toolbar(&self, shown: &Derived, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.entity().downgrade();
        let counts = shown.counts;
        let options = [
            SegmentOption::new(t("view.notification.feed.all", cx)),
            SegmentOption::new(t("side_panel.notification_center.group_action", cx))
                .count(counts[1]),
            SegmentOption::new(t("view.notification.feed.unread", cx)).count(counts[2]),
        ];
        let selected = match self.quick {
            Quick::All => 0,
            Quick::Action => 1,
            Quick::Unread => 2,
        };
        let tabs = {
            let page = page.clone();
            toolbar_tabs("notif-quick", &options, selected, move |ix, _, cx| {
                let quick = [Quick::All, Quick::Action, Quick::Unread][ix.min(2)];
                let _ = page.update(cx, |p, cx| p.set_quick(quick, cx));
            })
        };

        // `NotificationTypeFilterDropdown`.
        let mut types = toolbar_filter_menu("notif-types", self.active_types.len(), cx).width(320.);
        for (label, kinds) in model::sectioned_types() {
            types = types.label(t(label, cx));
            for kind in kinds {
                let page = page.clone();
                types = types.entry(
                    MenuItem::new(actions::type_label(kind, cx))
                        .checked(self.active_types.iter().any(|t| t == kind))
                        .keep_open()
                        .on_select(move |_, cx| {
                            let _ = page.update(cx, |p, cx| p.toggle_type(kind, cx));
                        }),
                );
            }
        }

        let clear = self.has_active_filters().then(|| {
            let page = page.clone();
            Button::new("notif-clear", t("common.actions.clear", cx))
                .variant(ButtonVariant::Ghost)
                .on_click(move |_, window, cx| {
                    let _ = page.update(cx, |p, cx| p.clear_filters(window, cx));
                })
        });

        let search = {
            let page = page.clone();
            ToolbarSearch::new("notif-search", &self.search).on_clear(move |_, cx| {
                let _ = page.update(cx, |p, cx| p.set_query(String::new(), cx));
            })
        };

        let refresh = {
            let page = page.clone();
            toolbar_icon_button(
                "notif-refresh",
                "refresh-cw",
                t("view.notification.refresh_tooltip", cx),
                false,
                false,
                self.load == Load::Running,
                move |_, _, cx| {
                    let _ = page.update(cx, |p, cx| p.reload(cx));
                },
            )
        };
        let mark_all = {
            let page = page;
            toolbar_icon_button(
                "notif-mark-all",
                "check-check",
                t("side_panel.notification_center.mark_all_read", cx),
                false,
                !self.can_mark_all || self.marking_all,
                self.marking_all,
                move |_, _, cx| {
                    let _ = page.update(cx, |p, cx| p.mark_all_seen(cx));
                },
            )
        };

        page_toolbar()
            .child(
                page_toolbar_row()
                    .child(
                        toolbar_views()
                            .flex_wrap()
                            .child(tabs)
                            .child(types)
                            .children(clear),
                    )
                    .child(search)
                    .child(toolbar_actions().child(refresh).child(mark_all)),
            )
            .into_any_element()
    }

    /// `NotificationFeed`'s empty states.
    fn empty(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.load == Load::Running || self.load == Load::Idle && self.loaded_for.is_none() {
            return loading_state(
                "notif-loading",
                t("common.loading", cx),
                EmptyVariant::Table,
                cx,
            )
            .into_any_element();
        }
        let source = self.source.len();
        if self.quick == Quick::Action && source > 0 && self.detail.is_empty() {
            return Empty::new(t("view.notification.feed.action_all_done", cx))
                .variant(EmptyVariant::Table)
                .icon("check-check")
                .description(t("view.notification.feed.action_all_done_description", cx))
                .into_any_element();
        }
        let page = cx.entity().downgrade();
        let filtered = source > 0;
        Empty::new(t(
            if filtered {
                "common.no_matching_entries"
            } else {
                "empty_state.notifications_title"
            },
            cx,
        ))
        .variant(EmptyVariant::Table)
        .icon(if filtered { "search-x" } else { "bell" })
        .description(t(
            if filtered {
                "empty_state.notifications_filter_description"
            } else {
                "empty_state.notifications_description"
            },
            cx,
        ))
        .when(filtered && self.has_active_filters(), |empty| {
            empty.child(
                Button::new(
                    "notif-empty-clear",
                    t("empty_state.clear_search_and_filters", cx),
                )
                .variant(ButtonVariant::Link)
                .on_click(move |_, window, cx| {
                    let _ = page.update(cx, |p, cx| p.clear_filters(window, cx));
                }),
            )
        })
        .into_any_element()
    }

    /// One row of the list.
    fn feed_entry(&mut self, entry: &FeedEntry, cx: &mut Context<Self>) -> AnyElement {
        match entry {
            FeedEntry::Day { ts, .. } => {
                let now = vrcx_0_native_kit::dates::now_ms();
                let day = local_day_key(*ts);
                let label = if day == local_day_key(now) {
                    t("view.notification.feed.today", cx).to_string()
                } else if day == local_day_key(now - 86_400_000) {
                    t("view.notification.feed.yesterday", cx).to_string()
                } else {
                    let prefs = date_prefs(self.session.read(cx));
                    format_date_filter(*ts, DateFilter::Date, &prefs)
                };
                let muted = theme(cx).palette().get("muted-foreground");
                div()
                    .px(px(8.))
                    .pt(px(20.))
                    .pb(px(8.))
                    .text_size(px(text::XS))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted.opacity(0.7))
                    .child(label)
                    .into_any_element()
            }
            FeedEntry::Single { ix, .. } => match self.source.get(*ix).cloned() {
                Some(row) => self.render_row(&row, false, cx),
                None => div().into_any_element(),
            },
            FeedEntry::Summary {
                run_key,
                items,
                open,
                ..
            } => {
                let rows: Vec<Rc<Row>> = items
                    .iter()
                    .filter_map(|&i| self.source.get(i).cloned())
                    .collect();
                if rows.is_empty() {
                    return div().into_any_element();
                }
                self.render_group_summary(&rows, run_key, *open, cx)
            }
            FeedEntry::Branch { ix, last, .. } => match self.source.get(*ix).cloned() {
                Some(row) => self.render_branch_row(&row, *last, cx),
                None => div().into_any_element(),
            },
            FeedEntry::More => {
                let page = cx.entity().downgrade();
                div()
                    .flex()
                    .justify_center()
                    .py(px(8.))
                    .child(
                        Button::new("notif-show-more", t("common.load_more", cx))
                            .variant(ButtonVariant::Ghost)
                            .loading(self.loading_older)
                            .on_click(move |_, _, cx| {
                                let _ = page.update(cx, |p, cx| p.load_older(cx));
                            }),
                    )
                    .into_any_element()
            }
        }
    }

    /// `NotificationFeed`: the day sections of rows and groups.
    fn feed(&mut self, shown: &Rc<Derived>, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let page = cx.entity().downgrade();
        let muted = p.get("muted-foreground");
        let surface = p.get("vrcx-0-main-content-surface");

        let scroller = if shown.entries.is_empty() {
            div()
                .size_full()
                .px(px(8.))
                .pb(px(8.))
                .child(self.empty(cx))
                .into_any_element()
        } else {
            let (entity, derived) = (cx.entity(), shown.clone());
            SidebarList::new("notif-list", &self.list, move |ix, window, cx| {
                let Some(entry) = derived.entries.get(ix) else {
                    return div().into_any_element();
                };
                if ix + NEAR_END_ROWS >= derived.entries.len() {
                    // The list is being laid out: look at its scroll after.
                    let page = entity.downgrade();
                    window.defer(cx, move |_, cx| {
                        let _ = page.update(cx, |p, cx| p.load_near_end(cx));
                    });
                }
                // The list draws its rows after the page's own render.
                entity.update(cx, |page, cx| {
                    let el = page.feed_entry(entry, cx);
                    page.flush_lookups(cx);
                    el
                })
            })
            .padding(0., 8., 8.)
            .into_any_element()
        };

        // `pendingCount`: the pill that scrolls back up and shows the rows
        // that arrived meanwhile.
        let pill = (shown.pending > 0).then(|| {
            let list = self.list.clone();
            let page = page.clone();
            div()
                .absolute()
                .top(px(8.))
                .left(px(0.))
                .right(px(0.))
                .flex()
                .justify_center()
                .child(
                    Button::new(
                        "notif-pending",
                        t_with(
                            "view.notification.feed.pending_count",
                            &[("count", shown.pending.to_string())],
                            cx,
                        ),
                    )
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Sm)
                    .icon("arrow-up-to-line")
                    .on_click(move |_, _, cx| {
                        list.scroll_to_start();
                        let _ = page.update(cx, |p, cx| {
                            p.scrolled_away = false;
                            p.held = None;
                            p.derived = None;
                            cx.notify();
                        });
                    }),
                )
        });

        let detail = (!self.detail.is_empty()).then(|| {
            let page = page.clone();
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(text::SM))
                .text_color(muted)
                .child(user_facing_error(
                    &self.detail,
                    &t("view.notifications.toast.failed_to_load_notifications", cx),
                ))
                .child(
                    Button::new("notif-retry", t("common.action.retry", cx))
                        .variant(ButtonVariant::Link)
                        .size(ButtonSize::Sm)
                        .on_click(move |_, _, cx| {
                            let _ = page.update(cx, |p, cx| p.reload(cx));
                        }),
                )
        });

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .gap(px(12.))
            .children(detail)
            .child(
                table_surface()
                    .bg(surface)
                    .child(div().relative().size_full().child(scroller).children(pill)),
            )
            .into_any_element()
    }
}

impl gpui::Render for NotificationsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.last_render = Instant::now();
        self.sync_revision(cx);
        if self.filters_seen.changed() && self.filters_ready {
            self.read_saved_filters(cx);
        }
        self.missing.borrow_mut().clear();
        self.media.begin_frame();
        // Scrolled away from the top holds new rows back.
        self.scrolled_away = self.list.first_visible_index() > 0 || self.list.scroll_top() > 8.;
        let shown = self.derive();
        let toolbar = self.toolbar(&shown, cx);
        let body = self.feed(&shown, cx);
        page_scaffold(false)
            .pb_0()
            .track_focus(&self.focus)
            .child(toolbar)
            .child(page_body().child(body))
    }
}

/// The page drawn in a window with made-up notifications.
#[cfg(test)]
mod page_tests {
    use gpui::{point, px, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext};

    use super::feed::tests::{row, NOON};
    use super::*;

    #[test]
    fn a_rewritten_row_is_not_the_same() {
        let old = vec![row("a", NOON, None)];
        assert!(same_rows(&old, &old.clone()));
        let mut new = old.clone();
        Rc::make_mut(&mut new[0]).message = "edited".into();
        assert!(!same_rows(&old, &new));
        assert!(!same_rows(&old, &[]));
    }

    fn frames(cx: &mut VisualTestContext) {
        for _ in 0..4 {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        }
    }

    #[gpui::test]
    fn a_long_list_scrolls_settles_and_holds_new_rows(cx: &mut TestAppContext) {
        cx.update(|cx| vrcx_0_native_kit::init(vrcx_0_native_kit::theme::Mode::Dark, cx));
        let session = cx.new(|_| Session::default());
        let (page, cx) =
            cx.add_window_view(|window, cx| NotificationsPage::new(session, window, cx));
        // A page that keeps changing itself redraws for ever.
        let mut changes = 0;
        let _watch = cx.update(|_, cx| {
            cx.observe(&page, move |_, _| {
                changes += 1;
                assert!(changes < 200, "the page keeps drawing");
            })
        });
        let mut rows = vec![row("g1", NOON, Some("g")), row("g2", NOON - 1, Some("g"))];
        rows.extend((0..500).map(|i| row(&format!("n{i}"), NOON - 1000 * (i + 1), None)));
        page.update(cx, |page, cx| page.set_source(rows.clone(), cx));
        frames(cx);
        page.read_with(cx, |page, _| {
            let shown = page.derived.as_ref().expect("drawn");
            assert_eq!((shown.shown, shown.pending), (502, 0));
            assert!(matches!(
                &shown.entries[1],
                FeedEntry::Summary { open: false, .. }
            ));
            assert_eq!(page.list.first_visible_index(), 0);
        });

        page.update(cx, |page, cx| {
            page.expanded.insert("g:g1".into());
            cx.notify();
        });
        frames(cx);
        page.read_with(cx, |page, _| {
            let shown = page.derived.as_ref().unwrap();
            assert!(matches!(
                shown.entries[3],
                FeedEntry::Branch { last: true, .. }
            ));
        });

        cx.simulate_event(ScrollEvent {
            position: point(px(300.), px(400.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-3000.))),
            ..Default::default()
        });
        frames(cx);
        let top = page.read_with(cx, |page, _| page.list.first_visible_index());
        assert!(top > 5, "scrolled to {top}");

        // A new row waits behind the pill and nothing moves.
        rows.insert(0, row("new", NOON + 1000, None));
        page.update(cx, |page, cx| page.set_source(rows, cx));
        frames(cx);
        page.read_with(cx, |page, _| {
            let shown = page.derived.as_ref().unwrap();
            assert_eq!((shown.shown, shown.pending), (502, 1));
            assert_eq!(page.list.first_visible_index(), top);
        });
    }
}
