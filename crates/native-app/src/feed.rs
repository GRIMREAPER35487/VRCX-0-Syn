//! The Feed page (`FeedPage` in table mode): the toolbar (view mode, type
//! filter, search), then `FeedVirtualListShell` — the column header, day
//! headings, one row per friend event (time, user, type, detail), an
//! expandable detail under GPS / status / avatar / bio changes, and older
//! rows loaded as the end comes near.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, relative, AnyElement, App, Context, Entity, FontWeight, Hsla,
    SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_contracts::feed::{
    FeedCursorInput, FeedFilter, FeedLatestQueryInput, FeedQueryMode, FeedRowOutput,
    FeedRowsQueryInput, FeedSearchQueryInput,
};
use vrcx_0_native_kit::components::{
    icon, spinner, Button, ButtonSize, ButtonVariant, ToggleGroup,
};
use vrcx_0_native_kit::dates::{
    day_key, format_date_filter, local_day_key, today, DateFilter, DatePrefs,
};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::overlay::{DropdownMenu, MenuItem};
use vrcx_0_native_kit::theme::{text, theme, Palette};
use vrcx_0_native_kit::virtual_list::{row_content, VirtualList, VirtualListState};

use crate::entity::location::region_badge;
use crate::roster::{status_of, Place};
use crate::session::Session;

/// `FEED_PAGE_SIZE`.
const PAGE_SIZE: usize = 80;
/// `searchLimit`'s default.
const SEARCH_LIMIT: i64 = 50_000;

/// The type filters in menu order (`feedFilterTypes`).
const TYPES: [(&str, FeedFilter); 6] = [
    ("GPS", FeedFilter::Gps),
    ("Online", FeedFilter::Online),
    ("Offline", FeedFilter::Offline),
    ("Status", FeedFilter::Status),
    ("Avatar", FeedFilter::Avatar),
    ("Bio", FeedFilter::Bio),
];

/// The list columns (`useFeedColumns`): expander 40, date 96 (150 when
/// searching), user 180, type 150, detail `minmax(150px, 1fr)`.
fn column_widths(search: bool) -> [f32; 4] {
    [40., if search { 150. } else { 96. }, 180., 150.]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Idle,
    Running,
    Ready,
    Error,
}

/// `FeedListEntry`.
#[derive(Clone)]
enum Entry {
    Day(String),
    Row(usize),
}

pub struct FeedPage {
    session: Entity<Session>,
    list: VirtualListState,
    rows: Rc<RefCell<Vec<FeedRowOutput>>>,
    entries: Rc<RefCell<Vec<Entry>>>,
    expanded: Rc<RefCell<HashSet<String>>>,
    search: Entity<InputState>,
    /// The committed search (Enter), as `deferredSearchQuery`.
    query: String,
    filters: Vec<FeedFilter>,
    favorites_only: bool,
    load: Load,
    has_more: bool,
    loading_older: bool,
    cursor: Option<FeedCursorInput>,
    request: u64,
    /// What the rows were loaded for: user, feed revision.
    loaded_for: Option<(SharedString, u64)>,
    requery_pending: bool,
    reset_key: u64,
    _subs: Vec<Subscription>,
}

impl FeedPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = input_state(&t("view.feed.search_placeholder", cx), "", window, cx);
        let subs = vec![
            cx.observe(&session, |page, _, cx| page.on_session(cx)),
            cx.subscribe_in(&search, window, |page, input, ev: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    page.query = input.read(cx).value().trim().to_string();
                    page.reload(cx);
                }
                if matches!(ev, InputEvent::Change)
                    && input.read(cx).value().is_empty()
                    && !page.query.is_empty()
                {
                    page.query.clear();
                    page.reload(cx);
                }
            }),
        ];
        let mut page = Self {
            session,
            list: VirtualListState::new(40.),
            rows: Rc::default(),
            entries: Rc::default(),
            expanded: Rc::default(),
            search,
            query: String::new(),
            filters: Vec::new(),
            favorites_only: false,
            load: Load::Idle,
            has_more: false,
            loading_older: false,
            cursor: None,
            request: 0,
            loaded_for: None,
            requery_pending: false,
            reset_key: 0,
            _subs: subs,
        };
        page.on_session(cx);
        page
    }

    fn search_mode(&self) -> bool {
        !self.query.is_empty()
    }

    /// Loads once signed in, and again (latest rows only) when live feed
    /// entries arrive: the backend's `query_feed_latest` merges its live
    /// buffer, as the WebView's `mergeFeedRowsWithLiveEntries` does.
    fn on_session(&mut self, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        if !s.ready() || s.preferences.is_null() {
            return;
        }
        let key = (s.user_id.clone(), s.feed_revision);
        match &self.loaded_for {
            None => self.reload(cx),
            Some((user, _)) if *user != key.0 => self.reload(cx),
            Some((_, rev))
                if *rev != key.1 && !self.search_mode() && self.list.scroll_top() < 1. =>
            {
                self.schedule_requery(cx)
            }
            _ => {}
        }
        cx.notify();
    }

    /// At most one live re-query per 300ms.
    fn schedule_requery(&mut self, cx: &mut Context<Self>) {
        if self.requery_pending {
            return;
        }
        self.requery_pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |page, cx| {
                page.requery_pending = false;
                let count = page.rows.borrow().len().max(PAGE_SIZE);
                page.query_latest(count, false, cx);
            });
        })
        .detach();
    }

    /// The query's user lists: favourites (`useFeedGroupedFriendIds`) and
    /// hidden users (`useFeedHiddenUserFilters`).
    fn user_lists(&self, cx: &App) -> (Vec<String>, Vec<String>, Vec<String>) {
        let s = self.session.read(cx);
        let favorites: Vec<String> = s.roster.favorites.iter().cloned().collect();
        let hidden: Vec<String> = s
            .preferences
            .get("feedHiddenUsers")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let hide_all = s.pref_bool("feedHiddenUsersHideAll", false);
        if hide_all {
            (favorites, hidden, Vec::new())
        } else {
            (favorites, Vec::new(), hidden)
        }
    }

    /// A fresh load: the latest rows, or the search results.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.expanded.borrow_mut().clear();
        self.cursor = None;
        self.has_more = false;
        self.loading_older = false;
        if self.search_mode() {
            self.query_search(cx);
        } else {
            self.query_latest(PAGE_SIZE, true, cx);
        }
    }

    fn query_latest(&mut self, max_rows: usize, reset: bool, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        let Some(backend) = s.backend.clone() else {
            return;
        };
        let user = s.user_id.clone();
        let revision = s.feed_revision;
        let (favorites, excluded, location_hidden) = self.user_lists(cx);
        let input = FeedLatestQueryInput {
            user_id: user.to_string(),
            filters: self.filters.clone(),
            favorite_user_ids: favorites,
            scoped_user_ids: Vec::new(),
            excluded_user_ids: excluded,
            location_hidden_user_ids: location_hidden,
            favorites_only: self.favorites_only,
            max_rows: max_rows as i64,
        };
        self.request += 1;
        let request = self.request;
        if reset {
            self.load = Load::Running;
        }
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| h.local_data().query_feed_latest(input))
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                page.loaded_for = Some((user, revision));
                match result {
                    Some(Ok(out)) => {
                        page.cursor = out.persisted_cursor;
                        page.has_more = out.persisted_has_more && page.cursor.is_some();
                        page.set_rows(out.rows, reset);
                        page.load = Load::Ready;
                    }
                    _ => {
                        page.set_rows(Vec::new(), reset);
                        page.load = Load::Error;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn query_search(&mut self, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        let Some(backend) = s.backend.clone() else {
            return;
        };
        let user = s.user_id.clone();
        let revision = s.feed_revision;
        let (favorites, excluded, location_hidden) = self.user_lists(cx);
        let input = FeedSearchQueryInput {
            user_id: user.to_string(),
            search: self.query.clone(),
            filters: self.filters.clone(),
            favorite_user_ids: favorites,
            scoped_user_ids: Vec::new(),
            excluded_user_ids: excluded,
            location_hidden_user_ids: location_hidden,
            favorites_only: self.favorites_only,
            date_from: String::new(),
            date_to: String::new(),
            max_rows: SEARCH_LIMIT,
        };
        self.request += 1;
        let request = self.request;
        self.load = Load::Running;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| h.local_data().query_feed_search(input))
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                page.loaded_for = Some((user, revision));
                match result {
                    Some(Ok(rows)) => {
                        page.set_rows(rows, true);
                        page.load = Load::Ready;
                    }
                    _ => {
                        page.set_rows(Vec::new(), true);
                        page.load = Load::Error;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `loadOlder`: the next page after the cursor (`lookupFeedDatabase`).
    fn load_older(&mut self, cx: &mut Context<Self>) {
        if self.loading_older || !self.has_more || self.search_mode() {
            return;
        }
        let Some(cursor) = self.cursor.clone() else {
            return;
        };
        let s = self.session.read(cx);
        let Some(backend) = s.backend.clone() else {
            return;
        };
        let (favorites, excluded, location_hidden) = self.user_lists(cx);
        let input = FeedRowsQueryInput {
            user_id: s.user_id.to_string(),
            mode: FeedQueryMode::Lookup,
            search: String::new(),
            filters: self.filters.clone(),
            vip_list: favorites,
            scoped_user_ids: Vec::new(),
            excluded_user_ids: excluded,
            location_hidden_user_ids: location_hidden,
            max_entries: PAGE_SIZE as i64,
            date_from: String::new(),
            date_to: String::new(),
            cursor: Some(cursor),
        };
        let request = self.request;
        self.loading_older = true;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| h.local_data().feed_rows_query(input))
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                page.loading_older = false;
                if let Some(Ok(rows)) = result {
                    page.cursor = rows.iter().rev().find_map(cursor_of);
                    page.has_more = page.cursor.is_some() && rows.len() >= PAGE_SIZE;
                    let mut all = page.rows.borrow().clone();
                    let seen: HashSet<String> = all.iter().map(row_id).collect();
                    all.extend(rows.into_iter().filter(|r| !seen.contains(&row_id(r))));
                    page.set_rows(all, false);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Stores the rows and rebuilds the entries (`buildFeedListEntries`): a
    /// day heading before each day's first row, but not today's.
    fn set_rows(&mut self, rows: Vec<FeedRowOutput>, reset: bool) {
        let today = day_key(today());
        let mut seen: HashSet<String> = HashSet::from([today]);
        let mut entries = Vec::new();
        let mut keys = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let created = row.created_at.clone().unwrap_or_default();
            let day = local_day_key(created.as_str());
            if !day.is_empty() && seen.insert(day.clone()) {
                keys.push(SharedString::from(format!("day:{day}")));
                entries.push(Entry::Day(created));
            }
            keys.push(row_id(row).into());
            entries.push(Entry::Row(i));
        }
        let ids: HashSet<String> = rows.iter().map(row_id).collect();
        self.expanded.borrow_mut().retain(|k| ids.contains(k));
        *self.rows.borrow_mut() = rows;
        *self.entries.borrow_mut() = entries;
        // A new query starts at the top; live updates and older pages keep
        // the scroll position.
        if reset {
            self.reset_key += 1;
        }
        self.list.set_rows(keys, format!("feed-{}", self.reset_key));
    }

    fn toggle_filter(&mut self, filter: Option<FeedFilter>, cx: &mut Context<Self>) {
        match filter {
            None => self.filters.clear(),
            Some(f) => {
                if let Some(i) = self.filters.iter().position(|x| *x == f) {
                    self.filters.remove(i);
                } else {
                    self.filters.push(f);
                }
            }
        }
        self.reload(cx);
        cx.notify();
    }
}

/// `getFeedRowId`.
fn row_id(row: &FeedRowOutput) -> String {
    let kind = row.r#type.as_deref().unwrap_or("");
    match row.row_id {
        Some(id) => format!(
            "row:{kind}:{}:{id}",
            row.source_rank.map(|r| r.to_string()).unwrap_or_default()
        ),
        None => format!(
            "{kind}:{}:{}:{}",
            row.created_at.as_deref().unwrap_or(""),
            row.user_id.as_deref().unwrap_or(""),
            row.location.as_deref().unwrap_or("")
        ),
    }
}

/// `resolveFeedCursor`.
fn cursor_of(row: &FeedRowOutput) -> Option<FeedCursorInput> {
    Some(FeedCursorInput {
        created_at: row.created_at.clone()?,
        source_rank: row.source_rank?,
        row_id: row.row_id?,
    })
}

/// `canExpandFeedRow`.
fn can_expand(row: &FeedRowOutput) -> bool {
    let s = |v: &Option<String>| v.as_deref().unwrap_or("").to_string();
    match row.r#type.as_deref().unwrap_or("") {
        "GPS" => !s(&row.previous_location).is_empty(),
        "Status" => s(&row.status_description) != s(&row.previous_status_description),
        "Avatar" => [
            &row.previous_current_avatar_thumbnail_image_url,
            &row.previous_current_avatar_image_url,
            &row.current_avatar_thumbnail_image_url,
            &row.current_avatar_image_url,
        ]
        .iter()
        .any(|v| !s(v).is_empty()),
        "Bio" => !s(&row.bio).is_empty() || !s(&row.previous_bio).is_empty(),
        _ => false,
    }
}

// ---------------------------------------------------------------- Cells

fn date_prefs(session: &Session) -> DatePrefs {
    DatePrefs {
        iso: session.pref_bool("dtIsoFormat", false),
        hour12: session.pref_bool("dtHour12", false),
        ..DatePrefs::new("en")
    }
}

/// `FeedTypeIndicator`: the type's 14px icon and its muted label.
fn type_cell(kind: &str, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let muted = p.get("muted-foreground");
    let (name, color): (&str, Hsla) = match kind {
        "GPS" => ("map-pin", gpui::rgb(0x0ea5e9).into()),
        "Online" => ("log-in", p.get("status-online")),
        "Offline" => ("log-out", gpui::rgb(0x94a3b8).into()),
        "Status" => ("pencil-line", muted.opacity(0.7)),
        "Avatar" => ("person-standing", muted.opacity(0.7)),
        "Bio" => ("file-text", muted.opacity(0.7)),
        _ => ("", muted),
    };
    let label = if kind.is_empty() {
        SharedString::default()
    } else {
        t(&format!("view.feed.filters.{kind}"), cx)
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .min_w(px(0.))
        .when(!name.is_empty(), |el| el.child(icon(name, 14., color)))
        .child(div().truncate().text_color(muted).child(label))
        .into_any_element()
}

/// `resolveFeedStatusMeta`'s dot colour.
fn status_color(status: &str, p: &Palette) -> Option<Hsla> {
    match status_of(status) {
        "active" => Some(p.get("status-online")),
        "join me" => Some(p.get("status-joinme")),
        "ask me" => Some(p.get("status-askme")),
        "busy" => Some(p.get("status-busy")),
        _ => None,
    }
}

/// `userStatusLabel` for a status string.
fn status_label(status: &str, cx: &App) -> String {
    let key = match status_of(status) {
        "active" => "dialog.user.status.online",
        "join me" => "dialog.user.status.join_me",
        "ask me" => "dialog.user.status.ask_me",
        "busy" => "dialog.user.status.busy",
        "offline" => "dialog.user.status.offline",
        _ => return status.to_string(),
    };
    t(key, cx).to_string()
}

/// `FeedStatusBadge`: a `size-2.5` dot and an optional muted label.
fn status_badge(status: &str, label: Option<String>, p: &Palette) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .min_w(px(0.))
        .when_some(status_color(status, p), |el, c| {
            el.child(div().flex_none().size(px(10.)).rounded_full().bg(c))
        })
        .when_some(label, |el, label| {
            el.child(
                div()
                    .truncate()
                    .text_color(p.get("muted-foreground"))
                    .child(label),
            )
        })
        .into_any_element()
}

/// `translateAccessType` (shared with the side panel).
fn access_label(name: &str, cx: &App) -> String {
    crate::entity::location::access_label(name, cx)
}

/// `Location` as the feed draws it: region badge, the world name
/// (`text-foreground/85`), " · access" and "(group)" muted; private,
/// traveling and offline as muted words.
fn location_cell(
    location: &str,
    world_name: &str,
    group_name: &str,
    session: &Entity<Session>,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let place = Place::parse(location);
    let word = |key: &str, cx: &App| {
        div()
            .truncate()
            .text_color(muted)
            .child(t(key, cx))
            .into_any_element()
    };
    if location.is_empty() && world_name.is_empty() {
        return div().into_any_element();
    }
    if place.is_offline {
        return word("location.offline", cx);
    }
    if place.is_private {
        return word("location.private", cx);
    }
    if place.is_traveling {
        return word("location.traveling", cx);
    }
    // The row's name is the hint (`getLocationText` prefers it); without
    // one, the world profile's name (`useLocationMetadata`), the id until
    // it arrives.
    let names = session.read(cx).names.clone();
    // A stored name that is only the world's id counts as none.
    let name = if world_name.is_empty() || world_name == place.world_id {
        names
            .world(&place.world_id, session, cx)
            .unwrap_or_else(|| place.world_id.clone())
    } else {
        world_name.to_string()
    };
    // `metadata.groupName` from the group profile; a stored name that is
    // only the id waits for it.
    let group = names
        .group(&place.group_id, session, cx)
        .or_else(|| {
            (!group_name.is_empty() && !group_name.starts_with("grp_"))
                .then(|| group_name.to_string())
        })
        .unwrap_or_default();
    let access = (!place.instance_id.is_empty()).then(|| access_label(&place.access_type_name, cx));
    let badge = place
        .is_real_instance
        .then(|| region_badge(&place.region, &p))
        .flatten();
    div()
        .flex()
        .items_center()
        .min_w(px(0.))
        .overflow_hidden()
        .children(badge)
        .child(
            div()
                .flex_none()
                .max_w(relative(0.8))
                .truncate()
                .text_color(p.get("foreground").opacity(0.85))
                .child(name),
        )
        .when_some(access, |el, access| {
            el.child(
                div()
                    .flex_none()
                    .text_color(muted)
                    .child(format!(" · {access}")),
            )
        })
        .when(!group.is_empty(), |el| {
            el.child(
                div()
                    .ml(px(2.))
                    .truncate()
                    .text_color(muted)
                    .child(format!("({group})")),
            )
        })
        .into_any_element()
}

/// `FeedDetailCell`.
fn detail_cell(row: &FeedRowOutput, session: &Entity<Session>, cx: &mut App) -> AnyElement {
    let p = &theme(cx).palette().clone();
    let s = |v: &Option<String>| v.clone().unwrap_or_default();
    match row.r#type.as_deref().unwrap_or("") {
        kind @ ("GPS" | "Online" | "Offline") => {
            // `resolveFeedLocationForDisplay`: an Online row's "offline" is
            // shown as nothing.
            let mut location = s(&row.location);
            if kind == "Online" && location == "offline" {
                location.clear();
            }
            location_cell(
                &location,
                &s(&row.world_name),
                &s(&row.group_name),
                session,
                cx,
            )
        }
        "Status" => {
            if s(&row.status_description) == s(&row.previous_status_description) {
                let (prev, next) = (s(&row.previous_status), s(&row.status));
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w(px(0.))
                    .child(status_badge(&prev, Some(status_label(&prev, cx)), p))
                    .child(icon("arrow-right", 16., p.get("muted-foreground")))
                    .child(status_badge(&next, Some(status_label(&next, cx)), p))
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w(px(0.))
                    .child(status_badge(&s(&row.status), None, p))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .child(s(&row.status_description)),
                    )
                    .into_any_element()
            }
        }
        "Avatar" => {
            // `AvatarInfoLine`: the name, a lock when it is the user's own
            // (private) avatar.
            let name = s(&row.avatar_name);
            let own = !s(&row.owner_id).is_empty() && row.owner_id == row.user_id;
            let muted = p.get("muted-foreground");
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .min_w(px(0.))
                .text_color(muted)
                .child(div().truncate().child(if name.is_empty() {
                    t("dialog.user.info.unknown_avatar", cx).to_string()
                } else {
                    name
                }))
                .when(own, |el| el.child(icon("lock", 16., muted)))
                .into_any_element()
        }
        "Bio" => div()
            .truncate()
            .child(s(&row.bio).replace('\n', " "))
            .into_any_element(),
        _ => div().into_any_element(),
    }
}

/// `FeedExpandedRow`: what changed, before → after.
fn expanded_cell(row: &FeedRowOutput, session: &Entity<Session>, cx: &mut App) -> AnyElement {
    let p = &theme(cx).palette().clone();
    let s = |v: &Option<String>| v.clone().unwrap_or_default();
    let muted = p.get("muted-foreground");
    let pair = |before: AnyElement, after: AnyElement| {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w(px(0.))
            .child(div().min_w(px(0.)).flex_1().child(before))
            .child(icon("arrow-right", 16., muted))
            .child(div().min_w(px(0.)).flex_1().child(after))
            .into_any_element()
    };
    let text_block = |v: String| div().text_color(muted).child(v).into_any_element();
    let body = match row.r#type.as_deref().unwrap_or("") {
        "GPS" => pair(
            location_cell(&s(&row.previous_location), "", "", session, cx),
            location_cell(
                &s(&row.location),
                &s(&row.world_name),
                &s(&row.group_name),
                session,
                cx,
            ),
        ),
        "Status" => pair(
            text_block(s(&row.previous_status_description)),
            text_block(s(&row.status_description)),
        ),
        "Bio" => pair(text_block(s(&row.previous_bio)), text_block(s(&row.bio))),
        "Avatar" => {
            let image = |url: String| {
                div()
                    .w(px(160.))
                    .h(px(120.))
                    .rounded(px(8.))
                    .overflow_hidden()
                    .bg(p.get("muted"))
                    .child(
                        vrcx_0_native_kit::images::RemoteImage::new(SharedString::from(url))
                            .rounded(8.),
                    )
                    .into_any_element()
            };
            let prev = s(&row.previous_current_avatar_thumbnail_image_url);
            let next = s(&row.current_avatar_thumbnail_image_url);
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .when(!prev.is_empty(), |el| {
                    el.child(image(prev)).child(icon("arrow-right", 16., muted))
                })
                .child(image(next))
                .into_any_element()
        }
        _ => div().into_any_element(),
    };
    div()
        .py(px(8.))
        .pl(px(40. + 12.))
        .text_size(px(text::SM))
        .child(body)
        .into_any_element()
}

// ---------------------------------------------------------------- Render

impl Render for FeedPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let widths = column_widths(self.search_mode());
        let min_width: f32 = widths.iter().sum::<f32>() + 150.;
        let session = self.session.read(cx);
        let prefs = date_prefs(session);
        let striped = session.pref_bool("dataTableStriped", false);
        let compact = session.pref_str("tableDensity") == "compact";
        let row_h = if compact { 32. } else { 40. };
        let header_h = if compact { 28. } else { 32. };

        // Toolbar.
        let page = cx.entity().downgrade();
        let view_toggle = ToggleGroup::new("feed-view", ["", ""])
            .icons(["table", "columns-3"])
            .selected(Some(0));
        let active = !self.filters.is_empty() || self.favorites_only;
        let mut types = DropdownMenu::new(
            "feed-types",
            Button::new("feed-types-button", t("view.feed.columns.types", cx))
                .variant(if active {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Outline
                })
                .icon_end("chevron-down"),
        )
        .width(224.);
        {
            let pg = page.clone();
            types = types
                .entry(
                    MenuItem::new(t("view.feed.toolbar.grouped_friends_only", cx))
                        .checked(self.favorites_only)
                        .keep_open()
                        .on_select(move |_, cx| {
                            let _ = pg.update(cx, |page, cx| {
                                page.favorites_only = !page.favorites_only;
                                page.reload(cx);
                                cx.notify();
                            });
                        }),
                )
                .separator()
                .label(t("view.feed.columns.types", cx));
            let pg = page.clone();
            types = types
                .entry(
                    MenuItem::new(t("view.feed.toolbar.all_types", cx))
                        .checked(self.filters.is_empty())
                        .keep_open()
                        .on_select(move |_, cx| {
                            let _ = pg.update(cx, |page, cx| page.toggle_filter(None, cx));
                        }),
                )
                .separator();
            for (key, filter) in TYPES {
                let pg = page.clone();
                types = types.entry(
                    MenuItem::new(t(&format!("view.feed.filters.{key}"), cx))
                        .checked(self.filters.contains(&filter))
                        .keep_open()
                        .on_select(move |_, cx| {
                            let _ = pg.update(cx, |page, cx| page.toggle_filter(Some(filter), cx));
                        }),
                );
            }
        }
        let search = TextInput::new(&self.search)
            .width(256.)
            .prefix(icon("search", 16., p.get("muted-foreground")))
            .suffix(icon("calendar-days", 16., p.get("muted-foreground")));
        let toolbar = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .gap(px(8.))
                    .child(view_toggle)
                    .child(types),
            )
            .child(search)
            .child(
                Button::new("feed-columns", "")
                    .icon("sliders-horizontal")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Icon),
            );

        // Header.
        let header_cell = |label: SharedString, w: Option<f32>| {
            div()
                .px(px(12.))
                .min_w(px(0.))
                .truncate()
                .map(|el| match w {
                    Some(w) => el.w(px(w)).flex_none(),
                    None => el.flex_1(),
                })
                .child(label)
        };
        let header = div()
            .flex()
            .items_center()
            .w_full()
            .h(px(header_h))
            .text_size(px(text::XS))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.get("vrcx-0-table-header-foreground"))
            .child(header_cell("".into(), Some(widths[0])))
            .child(header_cell(t("table.feed.date", cx), Some(widths[1])))
            .child(header_cell(t("table.feed.user", cx), Some(widths[2])))
            .child(header_cell(t("table.feed.type", cx), Some(widths[3])))
            .child(header_cell(t("table.feed.detail", cx), None));

        // Rows.
        let (rows, entries, expanded, session) = (
            self.rows.clone(),
            self.entries.clone(),
            self.expanded.clone(),
            self.session.clone(),
        );
        let search_mode = self.search_mode();
        let pg = page.clone();
        let list = VirtualList::new("feed-list", &self.list, move |ix, _, cx| {
            let Some(entry) = entries.borrow().get(ix).cloned() else {
                return div().into_any_element();
            };
            let p = theme(cx).palette().clone();
            match entry {
                Entry::Day(created) => {
                    let prefs = date_prefs(session.read(cx));
                    let label =
                        format_date_filter(created.as_str(), DateFilter::WeekdayDate, &prefs);
                    div()
                        .flex()
                        .items_end()
                        .h(px(31.))
                        .pb(px(6.))
                        .pl(px(widths[0]))
                        .child(
                            div()
                                .px(px(12.))
                                .text_size(px(text::XS))
                                .line_height(px(text::XS_LINE))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.get("muted-foreground"))
                                .child(label),
                        )
                        .into_any_element()
                }
                Entry::Row(i) => {
                    let Some(row) = rows.borrow().get(i).cloned() else {
                        return div().into_any_element();
                    };
                    let key = row_id(&row);
                    let open = expanded.borrow().contains(&key);
                    let expands = can_expand(&row);
                    let s = session.read(cx);
                    let prefs = date_prefs(s);
                    let created = row.created_at.clone().unwrap_or_default();
                    let time = format_date_filter(
                        created.as_str(),
                        if search_mode {
                            DateFilter::Short
                        } else {
                            DateFilter::Time
                        },
                        &prefs,
                    );
                    let user_id = row.user_id.clone().unwrap_or_default();
                    let name = s
                        .roster
                        .friends
                        .get(&user_id)
                        .map(|f| f.shown_name().to_string())
                        .filter(|n| !n.is_empty() && n != "Unknown")
                        .or_else(|| row.display_name.clone())
                        .unwrap_or_else(|| "Unknown".into());
                    let muted = p.get("muted-foreground");
                    let group = SharedString::from(format!("feed-row-{key}"));
                    let cell = |w: Option<f32>| {
                        div()
                            .px(px(12.))
                            .min_w(px(0.))
                            .overflow_hidden()
                            .map(|el| match w {
                                Some(w) => el.w(px(w)).flex_none(),
                                None => el.flex_1(),
                            })
                    };
                    let toggle = {
                        let (expanded, pg, key) = (expanded.clone(), pg.clone(), key.clone());
                        move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                            {
                                let mut set = expanded.borrow_mut();
                                if !set.remove(&key) {
                                    set.insert(key.clone());
                                }
                            }
                            let _ = pg.update(cx, |_, cx| cx.notify());
                        }
                    };
                    let line = row_content(row_h)
                        .id(SharedString::from(format!("feed-line-{key}")))
                        .group(group.clone())
                        .when(expands, |el| el.cursor_pointer().on_click(toggle))
                        .child(
                            div()
                                .w(px(widths[0]))
                                .flex_none()
                                .flex()
                                .justify_center()
                                .when(expands, |el| {
                                    el.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .size(px(28.))
                                            .rounded(px(6.))
                                            .when(!open, |el| {
                                                el.invisible()
                                                    .group_hover(group.clone(), |s| s.visible())
                                            })
                                            .child(icon(
                                                if open {
                                                    "chevron-down"
                                                } else {
                                                    "chevron-right"
                                                },
                                                16.,
                                                muted,
                                            )),
                                    )
                                }),
                        )
                        .child(
                            cell(Some(widths[1]))
                                .truncate()
                                .text_color(muted)
                                .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                                .child(time),
                        )
                        .child(
                            cell(Some(widths[2]))
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(name),
                        )
                        .child(
                            cell(Some(widths[3]))
                                .child(type_cell(row.r#type.as_deref().unwrap_or(""), cx)),
                        )
                        .child(cell(None).child(detail_cell(&row, &session, cx)));
                    div()
                        .when(open, |el| el.bg(p.get("vrcx-0-table-row-expanded-surface")))
                        .child(line)
                        .when(open, |el| el.child(expanded_cell(&row, &session, cx)))
                        .into_any_element()
                }
            }
        })
        .header(header_h, header)
        .striped(striped)
        .min_width(min_width)
        .footer(if self.loading_older {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(spinner("feed-older", cx))
                .child(format!("{}...", t("common.load_more", cx)))
                .into_any_element()
        } else if self.has_more {
            div().child(t("common.load_more", cx)).into_any_element()
        } else {
            div()
                .child(format!(
                    "{} {} · {}",
                    self.rows.borrow().len(),
                    t("view.feed.label.rows", cx),
                    t("common.no_more", cx)
                ))
                .into_any_element()
        })
        .empty(match self.load {
            Load::Running | Load::Idle => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(spinner("feed-loading", cx))
                .child(t("view.feed.loading.loading_feed_rows", cx))
                .into_any_element(),
            Load::Error => div()
                .child(t("view.feed.error.feed_query_failed", cx))
                .into_any_element(),
            Load::Ready => div()
                .child(t("view.feed.empty.title", cx))
                .into_any_element(),
        })
        .load_older(self.has_more, self.loading_older, move |_, cx| {
            let _ = page.update(cx, |page, cx| page.load_older(cx));
        })
        .latest(t("view.feed.columns.latest", cx), 0, false);
        let _ = (window, prefs);

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .overflow_hidden()
            .child(toolbar)
            .child(div().flex_1().min_h(px(0.)).flex().flex_col().child(list))
    }
}
