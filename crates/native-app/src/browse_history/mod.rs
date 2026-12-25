//! The `browse-history` page (`BrowseHistoryPage`): the filter tabs, the
//! search with its date range, refresh and the overflow menu (clear), then
//! day headings over a grid of cards (`BrowseHistoryCard`), only the rows
//! on screen drawn (`getVisibleKnownSizeRows`) and older pages loaded as
//! the end nears. Rows come from `browse_history_query`
//! (`appBrowseHistoryQuery`).

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{Local, NaiveDateTime, TimeZone};
use gpui::{
    div, prelude::*, AnyElement, Context, Entity, FontWeight, ScrollHandle, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use serde_json::json;
use vrcx_0_contracts::browse_history::{
    BrowseHistoryCursor, BrowseHistoryEntityKind, BrowseHistoryItemOutput, BrowseHistoryQueryInput,
    BrowseHistoryRecordInput,
};
use vrcx_0_core::OwnerId;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::date_time_range::{DateTimeRangePicker, DateTimeRangeValue, PickerLabels};
use vrcx_0_native_kit::dates::{
    format_clock, format_compact_date_time, format_date_filter, local_day_key, DateFilter,
    DatePrefs, DateValue,
};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::{image_state_hinted, RemoteImage};
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, MenuItem};
use vrcx_0_native_kit::page::{
    loading_state, page_body, page_scaffold, page_toolbar, page_toolbar_row,
    search_date_range_trigger, toolbar_actions, toolbar_overflow_menu, toolbar_refresh_button,
    toolbar_tabs, toolbar_views, SegmentOption, ToolbarSearch,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{text, theme, Palette};
use vrcx_0_native_kit::tile::TileShell;

use crate::entity::actions::{self, AvatarTarget, WorldTarget};
use crate::entity::modal::{confirm, Confirm};
use crate::entity::text::date_prefs;
use crate::revisions::Visit;
use crate::session::Session;

/// `PAGE_LIMIT`.
const PAGE_LIMIT: i64 = 120;
/// `CARD_MIN_WIDTH`.
const CARD_MIN_WIDTH: f32 = 232.;
/// `BROWSE_HISTORY_CARD_HEIGHT`, `BROWSE_HISTORY_GRID_GAP`,
/// `BROWSE_HISTORY_HEADING_HEIGHT` (`browseHistoryRows.ts`).
const CARD_HEIGHT: f32 = 64.;
const GRID_GAP: f32 = 8.;
const HEADING_HEIGHT: f32 = 32.;
/// The media box of `.object-row__media` (`w-16`).
const MEDIA_WIDTH: f32 = 64.;
/// How far past the viewport rows are drawn, and past that only have their
/// images loaded: every scroll frame draws the rows again.
const DRAWN_MARGIN: f32 = 120.;
const IMAGE_MARGIN: f32 = 520.;
/// How close to a row the pointer has to be for its hover-only button to be
/// built, so it is there by the time the pointer is.
const POINTER_MARGIN: f32 = 80.;

/// Bumped after [`record`] stored something; the page merges the newest
/// entries in when next drawn.
static RECORDED: AtomicU64 = AtomicU64::new(0);

/// `recordEntityHistory` (`dialogService.ts`), fire and forget:
/// `record_visit` when a dialog opens, false when its profile fills in the
/// title and image. The store skips your own profile and keeps nothing while
/// retention is off.
pub fn record(
    session: &Entity<Session>,
    entity_kind: BrowseHistoryEntityKind,
    entity_id: &str,
    title: &str,
    image_url: &str,
    record_visit: bool,
    cx: &mut gpui::App,
) {
    let s = session.read(cx);
    let (backend, owner) = (s.backend.clone(), s.user_id.trim().to_string());
    let entity_id = entity_id.trim().to_string();
    let Some(backend) = backend.filter(|_| !owner.is_empty() && !entity_id.is_empty()) else {
        return;
    };
    let input = BrowseHistoryRecordInput {
        owner_user_id: OwnerId::new(owner),
        entity_kind,
        entity_id,
        title: title.trim().to_string(),
        image_url: image_url.trim().to_string(),
        record_visit,
    };
    cx.spawn(async move |cx| {
        match backend
            .call(move |h| h.local_data().browse_history_record(input))
            .await
        {
            Some(Ok(())) => {
                RECORDED.fetch_add(1, Ordering::AcqRel);
                cx.update(|cx| cx.refresh_windows());
            }
            Some(Err(error)) => tracing::warn!("failed to record browse history: {error}"),
            None => {}
        }
    })
    .detach();
}

/// The newest page over the loaded entries: its entries move to the front,
/// the older loaded ones stay.
fn merge_newest(items: &mut Vec<BrowseHistoryItemOutput>, newest: Vec<BrowseHistoryItemOutput>) {
    let key = |i: &BrowseHistoryItemOutput| (kind_name(i.entity_kind), i.entity_id.clone());
    let known: HashSet<(&'static str, String)> = newest.iter().map(key).collect();
    items.retain(|i| !known.contains(&key(i)));
    items.splice(0..0, newest);
}

/// `HistoryFilter`: the tabs in order.
const FILTERS: [(&str, Option<BrowseHistoryEntityKind>); 5] = [
    ("browse_history.filter.all", None),
    (
        "browse_history.filter.user",
        Some(BrowseHistoryEntityKind::User),
    ),
    (
        "browse_history.filter.world",
        Some(BrowseHistoryEntityKind::World),
    ),
    (
        "browse_history.filter.avatar",
        Some(BrowseHistoryEntityKind::Avatar),
    ),
    (
        "browse_history.filter.group",
        Some(BrowseHistoryEntityKind::Group),
    ),
];

fn kind_name(kind: BrowseHistoryEntityKind) -> &'static str {
    match kind {
        BrowseHistoryEntityKind::User => "user",
        BrowseHistoryEntityKind::World => "world",
        BrowseHistoryEntityKind::Avatar => "avatar",
        BrowseHistoryEntityKind::Group => "group",
    }
}

/// `iconByKind`.
fn kind_icon(kind: BrowseHistoryEntityKind) -> &'static str {
    match kind {
        BrowseHistoryEntityKind::User => "user-round",
        BrowseHistoryEntityKind::World => "globe-2",
        BrowseHistoryEntityKind::Avatar => "person-standing",
        BrowseHistoryEntityKind::Group => "users-round",
    }
}

/// `BrowseHistoryVirtualRow`, positioned (`positionKnownSizeRows`).
enum Row {
    Heading { day: String },
    Cards { items: Vec<usize> },
}

struct Positioned {
    row: Row,
    top: f32,
    height: f32,
}

/// `browseHistoryDayKey`: the local day of the time, the text itself when
/// it is not a time.
fn day_key_of(value: &str) -> String {
    let key = local_day_key(value);
    if key.is_empty() {
        value.to_string()
    } else {
        key
    }
}

/// `buildBrowseHistoryRows`.
fn build_rows(items: &[BrowseHistoryItemOutput], columns: usize) -> (Vec<Positioned>, f32) {
    let columns = columns.max(1);
    let mut rows: Vec<(Row, f32)> = Vec::new();
    let mut current = String::new();
    let mut day_items: Vec<usize> = Vec::new();
    let append_day = |rows: &mut Vec<(Row, f32)>, day: &str, day_items: &[usize]| {
        if day.is_empty() || day_items.is_empty() {
            return;
        }
        rows.push((
            Row::Heading {
                day: day.to_string(),
            },
            HEADING_HEIGHT,
        ));
        for chunk in day_items.chunks(columns) {
            rows.push((
                Row::Cards {
                    items: chunk.to_vec(),
                },
                CARD_HEIGHT + GRID_GAP,
            ));
        }
    };
    for (ix, item) in items.iter().enumerate() {
        let day = day_key_of(&item.last_viewed_at);
        if !current.is_empty() && current != day {
            append_day(&mut rows, &current, &day_items);
            day_items.clear();
        }
        current = day;
        day_items.push(ix);
    }
    append_day(&mut rows, &current, &day_items);

    let mut top = 0.;
    let positioned = rows
        .into_iter()
        .map(|(row, height)| {
            let p = Positioned { row, top, height };
            top += height;
            p
        })
        .collect();
    (positioned, top)
}

/// The stretch of the list within `margin` of the viewport. A scroll left
/// past the end by a shrunken list counts from the end it will clamp to.
fn stretch(scroll_top: f32, viewport: f32, total: f32, margin: f32) -> (f32, f32) {
    let top = scroll_top.min((total - viewport).max(0.));
    (top - margin, scroll_top + viewport + margin)
}

impl Positioned {
    fn touches(&self, (start, end): (f32, f32)) -> bool {
        self.top + self.height >= start && self.top <= end
    }
}

/// What the positioned rows were built from.
#[derive(Clone, PartialEq, Eq)]
struct RowsKey {
    /// The entries' revision.
    revision: u64,
    columns: usize,
    /// The local day, whose keys group the rows.
    today: String,
}

/// The positioned rows and their total height.
type Built = Rc<(Vec<Positioned>, f32)>;

/// [`build_rows`], kept until `key` changes: a scroll must not parse every
/// entry's time again.
fn cached_rows(
    cache: &mut Option<(RowsKey, Built)>,
    key: RowsKey,
    items: &[BrowseHistoryItemOutput],
) -> Built {
    if let Some((_, built)) = cache.as_ref().filter(|(k, _)| *k == key) {
        return built.clone();
    }
    let built = Rc::new(build_rows(items, key.columns));
    *cache = Some((key, built.clone()));
    built
}

/// `dateRange.from?.toISOString()`: a local wall time as UTC ISO text.
fn iso(time: Option<NaiveDateTime>) -> String {
    time.and_then(|t| Local.from_local_datetime(&t).earliest())
        .map(|t| {
            t.with_timezone(&chrono::Utc)
                .format("%Y-%m-%dT%H:%M:%S%.3fZ")
                .to_string()
        })
        .unwrap_or_default()
}

pub struct BrowseHistoryPage {
    session: Entity<Session>,
    search: Entity<InputState>,
    scroll: ScrollHandle,
    filter: usize,
    query: String,
    date_range: DateTimeRangeValue,
    items: Vec<BrowseHistoryItemOutput>,
    /// Bumped by every change of `items`.
    revision: u64,
    /// The rows last built from `items`.
    rows: Option<(RowsKey, Built)>,
    cursor: Option<BrowseHistoryCursor>,
    loading: bool,
    refreshing: bool,
    loading_more: bool,
    load_error: bool,
    /// `requestVersionRef`.
    request: u64,
    /// `loadedOwnerRef`.
    loaded_owner: String,
    /// What the query was last started for (user), to reload on a new one.
    started_for: Option<String>,
    /// The column count the grid was last drawn with.
    columns: usize,
    /// Cards whose remove is running (`removing`).
    removing: HashSet<(&'static str, String)>,
    /// Pages are asked for once per cursor.
    more_for: Option<String>,
    /// [`RECORDED`] as of the shown entries.
    seen_recorded: u64,
    /// The retention setting (Settings) removes entries while the page is
    /// not open.
    visit: Visit,
    drawn: bool,
    /// Bumped by removals, so that a re-read started before one is dropped.
    removals: u64,
    _subs: Vec<Subscription>,
}

impl BrowseHistoryPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = vrcx_0_native_kit::input::localized_input_state(
            "browse_history.search_placeholder",
            window,
            cx,
        );
        let subs = vec![
            cx.observe(&session, |page, _, cx| page.on_session(cx)),
            cx.subscribe_in(&search, window, |page, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    if page.query != value {
                        page.query = value;
                        page.reload(cx);
                    }
                }
            }),
        ];
        let mut page = Self {
            session,
            search,
            scroll: ScrollHandle::new(),
            filter: 0,
            query: String::new(),
            date_range: DateTimeRangeValue::default(),
            items: Vec::new(),
            revision: 0,
            rows: None,
            cursor: None,
            loading: true,
            refreshing: false,
            loading_more: false,
            load_error: false,
            request: 0,
            loaded_owner: String::new(),
            started_for: None,
            columns: 1,
            removing: HashSet::new(),
            more_for: None,
            seen_recorded: 0,
            visit: Visit::new(Duration::ZERO),
            drawn: false,
            removals: 0,
            _subs: subs,
        };
        page.on_session(cx);
        page
    }

    fn owner(&self, cx: &gpui::App) -> String {
        let s = self.session.read(cx);
        if s.ready() {
            s.user_id.to_string()
        } else {
            String::new()
        }
    }

    fn on_session(&mut self, cx: &mut Context<Self>) {
        let owner = self.owner(cx);
        if self.started_for.as_deref() != Some(owner.as_str()) && !owner.is_empty() {
            self.reload(cx);
        }
    }

    fn items_changed(&mut self) {
        self.revision += 1;
    }

    fn entity_kind(&self) -> Option<BrowseHistoryEntityKind> {
        FILTERS[self.filter].1
    }

    fn query_input(
        &self,
        owner: &str,
        cursor: Option<BrowseHistoryCursor>,
    ) -> BrowseHistoryQueryInput {
        BrowseHistoryQueryInput {
            owner_user_id: OwnerId::new(owner),
            entity_kind: self.entity_kind(),
            search: self.query.trim().to_string(),
            cursor,
            limit: PAGE_LIMIT,
            date_from: iso(self.date_range.from),
            date_to: iso(self.date_range.to),
        }
    }

    /// The load effect: a fresh first page for the filter, search, date
    /// range and user (`reloadNonce` is a call to this).
    fn reload(&mut self, cx: &mut Context<Self>) {
        let owner = self.owner(cx);
        let backend = self.session.read(cx).backend.clone();
        self.started_for = Some(owner.clone());
        self.request += 1;
        let request = self.request;
        self.seen_recorded = RECORDED.load(Ordering::Acquire);
        self.loading_more = false;
        self.more_for = None;
        let Some(backend) = backend.filter(|_| !owner.is_empty()) else {
            self.items.clear();
            self.items_changed();
            self.cursor = None;
            self.loading = false;
            cx.notify();
            return;
        };
        if self.loaded_owner == owner {
            self.refreshing = true;
        } else {
            self.items.clear();
            self.items_changed();
            self.loading = true;
        }
        self.load_error = false;
        self.cursor = None;
        let input = self.query_input(&owner, None);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| h.local_data().browse_history_query(input))
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                match result {
                    Some(Ok(out)) => {
                        page.items = out.items;
                        page.cursor = out.next_cursor;
                        // `resetScrollTop`.
                        page.scroll.set_offset(gpui::point(px(0.), px(0.)));
                    }
                    _ => {
                        page.items.clear();
                        page.load_error = true;
                    }
                }
                page.items_changed();
                page.loaded_owner = owner;
                page.loading = false;
                page.refreshing = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// New visits since the entries were read: the newest page is merged in,
    /// keeping the scroll position and the older pages.
    fn merge_recorded(&mut self, cx: &mut Context<Self>) {
        let recorded = RECORDED.load(Ordering::Acquire);
        if recorded == self.seen_recorded || self.loading || self.refreshing {
            return;
        }
        self.seen_recorded = recorded;
        let owner = self.owner(cx);
        let Some(backend) = self
            .session
            .read(cx)
            .backend
            .clone()
            .filter(|_| !owner.is_empty() && owner == self.loaded_owner)
        else {
            return;
        };
        let request = self.request;
        let input = self.query_input(&owner, None);
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| h.local_data().browse_history_query(input))
                .await;
            let _ = this.update(cx, |page, cx| {
                let Some(Ok(out)) = result else {
                    return;
                };
                if page.request != request {
                    return;
                }
                if page.items.len() > out.items.len() {
                    merge_newest(&mut page.items, out.items);
                } else {
                    page.items = out.items;
                    page.cursor = out.next_cursor;
                }
                page.items_changed();
                page.load_error = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// The page was opened again: reads the loaded stretch again, keeping
    /// the rows and the scroll until the answer is there.
    fn reread_on_open(&mut self, cx: &mut Context<Self>) {
        let reopened = self.visit.reopened();
        let first = !std::mem::replace(&mut self.drawn, true);
        if !(first || reopened) || self.loading || self.refreshing || self.loading_more {
            return;
        }
        let owner = self.owner(cx);
        let Some(backend) = self
            .session
            .read(cx)
            .backend
            .clone()
            .filter(|_| !owner.is_empty() && owner == self.loaded_owner)
        else {
            return;
        };
        let want = self.items.len().max(PAGE_LIMIT as usize);
        let (request, removals) = (self.request, self.removals);
        let input = self.query_input(&owner, None);
        self.seen_recorded = RECORDED.load(Ordering::Acquire);
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    let data = h.local_data();
                    let mut items = Vec::new();
                    let mut cursor = None;
                    loop {
                        let out = data.browse_history_query(BrowseHistoryQueryInput {
                            owner_user_id: input.owner_user_id.clone(),
                            entity_kind: input.entity_kind,
                            search: input.search.clone(),
                            cursor: cursor.clone(),
                            limit: input.limit,
                            date_from: input.date_from.clone(),
                            date_to: input.date_to.clone(),
                        })?;
                        items.extend(out.items);
                        if items.len() >= want || out.next_cursor.is_none() {
                            return Ok::<_, vrcx_0_runtime_host_desktop::Error>((
                                items,
                                out.next_cursor,
                            ));
                        }
                        cursor = out.next_cursor;
                    }
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                let Some(Ok((items, cursor))) = result else {
                    return;
                };
                if page.request != request || page.removals != removals {
                    return;
                }
                page.items = items;
                page.cursor = cursor;
                page.more_for = None;
                page.items_changed();
                page.load_error = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// `loadMore`.
    fn load_more(&mut self, cx: &mut Context<Self>) {
        let owner = self.owner(cx);
        let Some(cursor) = self.cursor.clone() else {
            return;
        };
        let Some(backend) = self
            .session
            .read(cx)
            .backend
            .clone()
            .filter(|_| !owner.is_empty())
        else {
            return;
        };
        if self.loading_more {
            return;
        }
        // The lock: one request per cursor.
        let marker = format!(
            "{}:{}:{}",
            cursor.last_viewed_at,
            kind_name(cursor.entity_kind),
            cursor.entity_id
        );
        if self.more_for.as_deref() == Some(marker.as_str()) {
            return;
        }
        self.more_for = Some(marker);
        self.loading_more = true;
        let request = self.request;
        let input = self.query_input(&owner, Some(cursor));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| h.local_data().browse_history_query(input))
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request == request {
                    match result {
                        Some(Ok(out)) => {
                            page.items.extend(out.items);
                            page.items_changed();
                            page.cursor = out.next_cursor;
                        }
                        _ => {
                            page.cursor = None;
                            actions::toast(
                                ToastKind::Error,
                                t("browse_history.load_error", cx),
                                cx,
                            );
                        }
                    }
                }
                page.loading_more = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn set_filter(&mut self, filter: usize, cx: &mut Context<Self>) {
        if self.filter != filter {
            self.filter = filter;
            self.reload(cx);
        }
    }

    fn set_date_range(&mut self, range: DateTimeRangeValue, cx: &mut Context<Self>) {
        if self.date_range != range {
            self.date_range = range;
            self.reload(cx);
        }
    }

    /// `removeItem`: deletes the entry, then drops its card.
    fn remove_item(&mut self, item: &BrowseHistoryItemOutput, cx: &mut Context<Self>) {
        let owner = self.owner(cx);
        let Some(backend) = self
            .session
            .read(cx)
            .backend
            .clone()
            .filter(|_| !owner.is_empty())
        else {
            return;
        };
        let key = (kind_name(item.entity_kind), item.entity_id.clone());
        self.removing.insert(key.clone());
        cx.notify();
        let (kind, id) = (item.entity_kind, item.entity_id.clone());
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.local_data()
                        .browse_history_delete(OwnerId::new(owner), kind, id)
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                page.removing.remove(&key);
                match result {
                    Some(Ok(_)) => {
                        page.removals += 1;
                        page.items
                            .retain(|c| kind_name(c.entity_kind) != key.0 || c.entity_id != key.1);
                        page.items_changed();
                    }
                    _ => {
                        actions::toast(ToastKind::Error, t("browse_history.remove_failed", cx), cx)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `clearHistory`: confirms, then clears the filter's kind (all kinds on
    /// the All tab).
    fn clear_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let owner = self.owner(cx);
        if owner.is_empty() || self.items.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let kind = self.entity_kind();
        let options = Confirm {
            details: String::new(),
            title: t("browse_history.confirmation.title", cx).to_string(),
            description: t("browse_history.confirmation.description", cx).to_string(),
            confirm_text: t("common.actions.clear", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let page = cx.entity().downgrade();
        confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                cx.spawn(async move |cx| {
                    let result = backend
                        .call(move |h| {
                            h.local_data()
                                .browse_history_clear(OwnerId::new(owner), kind)
                        })
                        .await;
                    let _ = page.update(cx, |page, cx| {
                        match result {
                            Some(Ok(_)) => {
                                page.removals += 1;
                                page.items.clear();
                                page.items_changed();
                                page.cursor = None;
                            }
                            _ => actions::toast(
                                ToastKind::Error,
                                t("browse_history.clear_failed", cx),
                                cx,
                            ),
                        }
                        cx.notify();
                    });
                })
                .detach();
            },
            window,
            cx,
        );
    }
}

/// `openHistoryItem`.
fn open_history_item(item: &BrowseHistoryItemOutput, window: &mut Window, cx: &mut gpui::App) {
    let id = item.entity_id.clone();
    let title = item.title.clone();
    match item.entity_kind {
        BrowseHistoryEntityKind::User => actions::open_user((id, title), window, cx),
        BrowseHistoryEntityKind::World => crate::dialogs::world::open_seeded(
            WorldTarget {
                target: id.clone(),
                title: title.clone(),
                ..Default::default()
            },
            Some(history_seed(&id, &title, &item.image_url)),
            window,
            cx,
        ),
        BrowseHistoryEntityKind::Avatar => actions::open_avatar(
            AvatarTarget {
                seed: Some(history_seed(&id, &title, &item.image_url)),
                avatar_id: id,
                title,
            },
            window,
            cx,
        ),
        BrowseHistoryEntityKind::Group => crate::dialogs::group::open_seeded(
            (id.clone(), title.clone()),
            Some(history_seed(&id, &title, &item.image_url)),
            window,
            cx,
        ),
    }
}

/// `openHistoryItem`'s `seedData`.
fn history_seed(id: &str, title: &str, image_url: &str) -> serde_json::Value {
    json!({
        "id": id,
        "name": title,
        "displayName": title,
        "thumbnailImageUrl": image_url,
        "iconUrl": image_url,
    })
}

// ---------------------------------------------------------------- Drawing

impl BrowseHistoryPage {
    /// The toolbar of `BrowseHistoryPage`.
    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.entity().downgrade();
        let options: Vec<SegmentOption> = FILTERS
            .iter()
            .map(|(key, _)| SegmentOption::new(t(key, cx)))
            .collect();
        let tabs = {
            let page = page.clone();
            toolbar_tabs("bh-filter", &options, self.filter, move |ix, _, cx| {
                let _ = page.update(cx, |p, cx| p.set_filter(ix, cx));
            })
        };

        // `DateTimeRangePicker` in the search's `trailing`.
        let prefs = date_prefs(self.session.read(cx));
        let today = chrono::Local::now().date_naive();
        let week_start = self.session.read(cx).week_start();
        let labels = PickerLabels {
            placeholder: t("browse_history.date_range", cx),
            start: t("browse_history.date_range_start", cx),
            end: t("browse_history.date_range_end", cx),
            clear: t("common.actions.clear", cx),
            confirm: t("common.actions.confirm", cx),
        };
        let picker = {
            let page = page.clone();
            DateTimeRangePicker::new("bh-range", self.date_range, labels, today, |state| {
                search_date_range_trigger("bh-range-trigger", state.label.clone(), state.active)
            })
            .align(Align::End)
            .format(move |time| {
                format_compact_date_time(
                    DateValue::Text(&time.format("%Y-%m-%dT%H:%M:%S").to_string()),
                    &prefs,
                )
            })
            .minute_step(15)
            .disabled_after(today)
            .week_start(week_start)
            .on_change(move |range, _, cx| {
                let _ = page.update(cx, |p, cx| p.set_date_range(range, cx));
            })
        };
        let search = ToolbarSearch::new("bh-search", &self.search).trailing(picker);

        let owner_missing = self.owner(cx).is_empty();
        let refresh = {
            let page = page.clone();
            toolbar_refresh_button(
                "bh-refresh",
                self.loading || self.refreshing,
                owner_missing,
                move |_, cx| {
                    let _ = page.update(cx, |p, cx| p.reload(cx));
                },
                cx,
            )
        };
        let clear_key = if self.filter == 0 {
            "browse_history.actions.clear_all"
        } else {
            "browse_history.actions.clear_kind"
        };
        let overflow = toolbar_overflow_menu("bh-overflow", cx).entry(
            MenuItem::new(t(clear_key, cx))
                .icon("trash-2")
                .destructive()
                .disabled(self.items.is_empty())
                .on_select(move |window, cx| {
                    let _ = page.update(cx, |p, cx| p.clear_history(window, cx));
                }),
        );

        page_toolbar()
            .child(
                page_toolbar_row()
                    .child(toolbar_views().flex_wrap().child(tabs))
                    .child(search)
                    .child(toolbar_actions().child(refresh).child(overflow)),
            )
            .into_any_element()
    }

    /// The image a card draws (empty: none).
    fn card_image(&self, ix: usize, cx: &gpui::App) -> SharedString {
        let endpoint = &self.session.read(cx).endpoint;
        crate::entity::user::image_url(&self.items[ix].image_url, 128, endpoint).into()
    }

    /// `BrowseHistoryCard`. `pointer_near`: the pointer may be over it.
    fn card(
        &self,
        ix: usize,
        pointer_near: bool,
        p: &Palette,
        prefs: &DatePrefs,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item = Rc::new(self.items[ix].clone());
        let (muted, muted_fg) = (p.get("muted"), p.get("muted-foreground"));
        let removing = self
            .removing
            .contains(&(kind_name(item.entity_kind), item.entity_id.clone()));
        let name = format!("bh-{}-{}", kind_name(item.entity_kind), item.entity_id);
        let group: SharedString = format!("{name}-g").into();
        let kind_icon_name = kind_icon(item.entity_kind);

        let image = self.card_image(ix, cx);
        let fallback = div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(muted)
            .child(icon(
                if item.image_url.is_empty() {
                    kind_icon_name
                } else {
                    "image-off"
                },
                16.,
                muted_fg,
            ));
        let media = div()
            .relative()
            .flex_none()
            .w(px(MEDIA_WIDTH))
            .h_full()
            .overflow_hidden()
            .bg(muted)
            .child(if image.is_empty() {
                fallback.into_any_element()
            } else {
                // `FadeInImage`; rounds its own corners (GPUI's clip is the
                // box), so the right corners are rounded as well.
                RemoteImage::new(image)
                    .size_hint(MEDIA_WIDTH)
                    .rounded(11.)
                    .fallback(fallback)
                    .into_any_element()
            });

        let title = if item.title.is_empty() {
            t(
                &format!("browse_history.unknown.{}", kind_name(item.entity_kind)),
                cx,
            )
            .to_string()
        } else {
            item.title.clone()
        };
        let mut meta = format_clock(item.last_viewed_at.as_str(), prefs, false);
        if item.view_count > 1 {
            meta.push_str(&format!(" · ×{}", item.view_count));
        }
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .justify_center()
            .gap(px(2.))
            .pl(px(10.))
            .pr(px(32.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(icon(kind_icon_name, 12., muted_fg))
                    .child(
                        div()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.get("content-primary"))
                            .child(title),
                    ),
            )
            .child(
                div()
                    .truncate()
                    .text_size(px(text::XS))
                    .text_color(p.get("content-tertiary"))
                    .child(meta),
            );

        let open_item = item.clone();
        let pressable = div()
            .id(SharedString::from(format!("{name}-open")))
            .flex()
            .items_stretch()
            .size_full()
            .min_w(px(0.))
            .cursor_pointer()
            .on_click(move |_, window, cx| open_history_item(&open_item, window, cx))
            .child(media)
            .child(body);

        let remove = pointer_near.then(|| {
            let page = cx.entity().downgrade();
            hint_tooltip(
                format!("{name}-rm-tip"),
                Button::new(format!("{name}-rm"), "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconSm)
                    .icon("x")
                    .text_color(muted_fg)
                    .on_click(move |_, _, cx| {
                        let _ = page.update(cx, |p, cx| p.remove_item(&item, cx));
                    }),
                t("browse_history.actions.remove", cx),
            )
        });
        // `object-row__context-action`: shown while the card is hovered.
        let action = div()
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(4.))
            .flex()
            .items_center()
            .opacity(0.)
            .group_hover(group.clone(), |s| s.opacity(1.))
            .children(remove);

        let tile = TileShell::new(SharedString::from(name), false, cx)
            .group(group)
            .child(pressable)
            .child(action);
        div()
            .h(px(CARD_HEIGHT))
            .flex_1()
            .min_w(px(0.))
            .when(removing, |el| el.opacity(0.))
            .child(tile)
            .into_any_element()
    }

    /// The list of day headings and card rows.
    fn list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let bounds = self.scroll.bounds();
        let (width, viewport) = (css(bounds.size.width), css(bounds.size.height));
        let scroll_top = -css(self.scroll.offset().y);

        // `columnCount`: from the width less the scrollbar's gutter.
        let safe = (width - 8.).max(0.);
        let columns = (((safe + GRID_GAP) / (CARD_MIN_WIDTH + GRID_GAP)).floor() as usize).max(1);
        if columns != self.columns {
            self.columns = columns;
            cx.notify();
        }
        let today = local_day_key(DateValue::Millis(crate::session::now_ms()));
        let key = RowsKey {
            revision: self.revision,
            columns,
            today: today.clone(),
        };
        let built = cached_rows(&mut self.rows, key, &self.items);
        let (rows, total) = (&built.0, built.1);

        // Older pages as the end nears.
        let remaining = total - scroll_top - viewport;
        if !self.loading && self.cursor.is_some() && remaining < 700. {
            self.load_more(cx);
        }

        // `getVisibleKnownSizeRows`.
        let loaded = stretch(scroll_top, viewport, total, IMAGE_MARGIN.max(viewport));
        // Tab reaches the buttons of the rows around, so all are built then.
        let keyboard = window.last_input_was_keyboard();
        let drawn = if keyboard {
            loaded
        } else {
            // The measured height is the last frame's: the list may have grown.
            let room = css(window.viewport_size().height - bounds.origin.y);
            stretch(scroll_top, viewport.max(room), total, DRAWN_MARGIN)
        };
        let pointer = css(window.mouse_position().y - bounds.origin.y) + scroll_top;
        let pointer = (pointer - POINTER_MARGIN, pointer + POINTER_MARGIN);
        let yesterday = local_day_key(DateValue::Millis(crate::session::now_ms() - 86_400_000.));
        let prefs = date_prefs(self.session.read(cx));
        let muted = p.get("muted-foreground");

        let mut visible: Vec<AnyElement> = Vec::new();
        for (ix, pos) in rows.iter().enumerate() {
            if !pos.touches(drawn) {
                if let Row::Cards { items } = &pos.row {
                    if pos.touches(loaded) {
                        for &i in items {
                            let image = self.card_image(i, cx);
                            if !image.is_empty() {
                                image_state_hinted(&image, Some(MEDIA_WIDTH), window, cx);
                            }
                        }
                    }
                }
                continue;
            }
            let el = match &pos.row {
                Row::Heading { day } => {
                    let label = if *day == today {
                        t("browse_history.date.today", cx).to_string()
                    } else if *day == yesterday {
                        t("browse_history.date.yesterday", cx).to_string()
                    } else {
                        format_date_filter(
                            format!("{day}T12:00:00").as_str(),
                            DateFilter::Date,
                            &prefs,
                        )
                    };
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(4.))
                        .h_full()
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(text::XS))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted)
                                .child(label),
                        )
                        .child(div().flex_1().h(px(1.)).bg(p.get("border")).opacity(0.6))
                        .into_any_element()
                }
                Row::Cards { items } => {
                    let near = keyboard || pos.touches(pointer);
                    let mut cells: Vec<AnyElement> = items
                        .iter()
                        .map(|&i| self.card(i, near, &p, &prefs, cx))
                        .collect();
                    // Grid cells keep the column width in a short row.
                    while cells.len() < columns {
                        cells.push(div().flex_1().min_w(px(0.)).into_any_element());
                    }
                    div()
                        .flex()
                        .items_start()
                        .gap(px(GRID_GAP))
                        .h_full()
                        .children(cells)
                        .into_any_element()
                }
            };
            visible.push(
                div()
                    .id(SharedString::from(format!("bh-row-{ix}")))
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(pos.top))
                    .h(px(pos.height))
                    .child(el)
                    .into_any_element(),
            );
        }

        let handle = self.scroll.clone();
        let thumb = p.get("border");
        let loading_more = self.loading_more.then(|| {
            div()
                .py(px(8.))
                .flex()
                .justify_center()
                .text_size(px(text::XS))
                .text_color(muted)
                .child(t("browse_history.loading", cx))
        });
        let scroller = div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("bh-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&handle)
                    .pr(px(4.))
                    .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                    .child(div().relative().h(px(total)).children(visible))
                    .children(loading_more),
            )
            .child(smooth_wheel(
                "bh-smooth",
                ScrollTarget::Handle(handle.clone()),
                window,
                cx,
            ))
            .child(
                div().absolute().inset_0().child(
                    Scrollbar::new(&handle)
                        .axis(ScrollbarAxis::Vertical)
                        .id("bh-bar")
                        .mode(ScrollbarMode::Always)
                        .viewport_from_layout()
                        .styles(|s| {
                            let t = move |t: gpui_component::scroll::ScrollbarThumbStyle| {
                                t.bg(thumb).width(px(7.)).inset(px(1.)).radius(px(3.5))
                            };
                            s.track(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                                .track_hover(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                                .track_active(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                                .thumb(t)
                                .thumb_hover(t)
                                .thumb_active(t)
                        }),
                ),
            );
        div()
            .size_full()
            .min_h(px(0.))
            .when(self.refreshing, |el| el.opacity(0.6))
            .child(scroller)
            .into_any_element()
    }

    /// The loading, error and empty states, else the list.
    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.loading {
            return loading_state(
                "bh-loading",
                t("browse_history.loading", cx),
                EmptyVariant::Table,
                cx,
            )
            .into_any_element();
        }
        if self.load_error {
            let page = cx.entity().downgrade();
            return Empty::new(t("browse_history.load_error", cx))
                .variant(EmptyVariant::Table)
                .icon("footprints")
                .child(
                    Button::new("bh-retry", t("common.action.retry", cx))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_click(move |_, _, cx| {
                            let _ = page.update(cx, |p, cx| p.reload(cx));
                        }),
                )
                .into_any_element();
        }
        if self.items.is_empty() {
            let filtered = !self.query.trim().is_empty()
                || self.date_range.from.is_some()
                || self.date_range.to.is_some();
            let (title, description) = if filtered {
                (
                    "browse_history.no_results_title",
                    "browse_history.no_results_description",
                )
            } else {
                (
                    "browse_history.empty_title",
                    "browse_history.empty_description",
                )
            };
            return Empty::new(t(title, cx))
                .variant(EmptyVariant::Table)
                .icon("footprints")
                .description(t(description, cx))
                .into_any_element();
        }
        self.list(window, cx)
    }
}

impl Render for BrowseHistoryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.reread_on_open(cx);
        self.merge_recorded(cx);
        let toolbar = self.toolbar(cx);
        let body = self.body(window, cx);
        page_scaffold(false)
            .child(toolbar)
            .child(page_body().child(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, at: &str) -> BrowseHistoryItemOutput {
        BrowseHistoryItemOutput {
            entity_kind: BrowseHistoryEntityKind::User,
            entity_id: id.into(),
            title: String::new(),
            image_url: String::new(),
            first_viewed_at: at.into(),
            last_viewed_at: at.into(),
            view_count: 1,
        }
    }

    #[test]
    fn the_newest_page_merges_over_the_loaded_entries() {
        let mut items = vec![
            item("a", "2026-12-05T12:00:00Z"),
            item("b", "2026-12-04T12:00:00Z"),
            item("c", "2026-12-03T12:00:00Z"),
        ];
        merge_newest(
            &mut items,
            vec![
                item("c", "2026-12-06T12:00:00Z"),
                item("a", "2026-12-05T12:00:00Z"),
            ],
        );
        let ids: Vec<&str> = items.iter().map(|i| i.entity_id.as_str()).collect();
        assert_eq!(ids, ["c", "a", "b"]);
    }

    #[test]
    fn rows_are_built_again_only_when_their_key_changes() {
        let items = vec![item("a", "2026-12-05T12:00:00Z")];
        let key = RowsKey {
            revision: 1,
            columns: 2,
            today: "2026-12-05".into(),
        };
        let mut cache = None;
        let first = cached_rows(&mut cache, key.clone(), &items);
        assert!(Rc::ptr_eq(
            &first,
            &cached_rows(&mut cache, key.clone(), &items)
        ));
        let mut last = first;
        for next in [
            RowsKey {
                revision: 2,
                ..key.clone()
            },
            RowsKey {
                columns: 3,
                ..key.clone()
            },
            RowsKey {
                today: "2026-12-06".into(),
                ..key.clone()
            },
        ] {
            let built = cached_rows(&mut cache, next, &items);
            assert!(!Rc::ptr_eq(&last, &built));
            last = built;
        }
    }

    #[test]
    fn a_stretch_follows_the_scroll_and_a_shrunken_list() {
        assert_eq!(stretch(1000., 500., 5000., 100.), (900., 1600.));
        // Scrolled past the end: the rows it clamps back to are in.
        assert_eq!(stretch(1000., 500., 900., 100.), (300., 1600.));
        assert_eq!(stretch(0., 500., 200., 100.), (-100., 600.));
        let row = Positioned {
            row: Row::Cards { items: vec![0] },
            top: 100.,
            height: 72.,
        };
        assert!(row.touches((172., 200.)) && row.touches((0., 100.)));
        assert!(!row.touches((173., 200.)) && !row.touches((0., 99.)));
    }

    #[test]
    fn rows_group_by_day_and_chunk_by_columns() {
        let items = vec![
            item("a", "2026-12-05T12:00:00Z"),
            item("b", "2026-12-05T11:00:00Z"),
            item("c", "2026-12-05T10:00:00Z"),
            item("d", "2026-12-03T12:00:00Z"),
        ];
        let (rows, total) = build_rows(&items, 2);
        // heading, 2 card rows, heading, 1 card row.
        assert_eq!(rows.len(), 5);
        assert_eq!(total, 2. * HEADING_HEIGHT + 3. * (CARD_HEIGHT + GRID_GAP));
        assert_eq!(rows[1].top, HEADING_HEIGHT);
    }
}
