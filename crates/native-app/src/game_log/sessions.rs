//! The Game Log's Sessions view (`GameLogSessionsView`,
//! `GameLogSessionSegment`, `SessionEventGroups` and the rows of
//! `GameLogSessionEventRow`): sessions grouped under day dividers, each a
//! header (world, friends, duration) and, when open, its join / leave
//! rows, expandable groups of players and the videos played.
//!
//! The web draws every session in one scrolling column and lets the
//! browser skip what is off screen (`content-visibility`). Here the
//! sessions are flattened into entries (`Entry`) in a measured list, so
//! only the visible ones are drawn.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{
    div, list, prelude::*, AnyElement, App, Entity, FontWeight, ListAlignment, ListOffset,
    ListState, SharedString, WeakEntity, Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use vrcx_0_native_kit::components::{
    icon, spinner, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
};
use vrcx_0_native_kit::data_table::{log_filter_entries, log_filter_menu_items, LogFilterTarget};
use vrcx_0_native_kit::dates::{
    format_date_filter, local_day_key, parse_date, time_to_text, DateFilter, TimeUnitLabels,
};
use vrcx_0_native_kit::i18n::{t, t_count, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{Align, ContextMenu, HoverCard, MenuItem, Side, Tooltip};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{text, text_features, theme, Palette};

use super::rows::{self, Durations, Event, Member, SessionDto, SessionFriend};
use super::{open_game_log_user, table_commands, GameLogPage};
use crate::entity::actions;
use crate::entity::hover_card::UserHoverCard;
use crate::entity::text::{date_prefs, TimestampText};
use crate::entity::user::{affinity_badge, image_url};
use crate::session::Session;
use vrcx_0_native_kit::dates::now_ms;

/// `FACEPILE_AVATAR_LIMIT`.
const FACEPILE_LIMIT: usize = 5;
/// `max-h-48` of the video lane: six rows of 32px before "Show all".
const VIDEO_LANE_ROWS: usize = 6;
/// `SessionDayDivider`'s height (`h-7`).
const DAY_H: f32 = 28.;

/// One session with what its header and rows read.
pub struct SessionView {
    /// Shared with the page's loaded sessions (one copy of the events).
    pub dto: Rc<SessionDto>,
    pub key: String,
    pub durations: Durations,
    /// The times of the oldest and the newest event (empty: none).
    span: (String, String),
}

impl SessionView {
    pub fn new(dto: Rc<SessionDto>, index: usize) -> Self {
        let key = rows::session_key(&dto);
        Self {
            durations: rows::build_durations(&dto.player_duration_rows),
            span: event_span(&dto.events),
            key: if key.is_empty() {
                format!("session:{index}")
            } else {
                key
            },
            dto,
        }
    }

    /// The key of event `ei`, counted from the oldest: events are newest
    /// first, so a new one would shift a count from the top.
    fn event_key(&self, ei: usize) -> String {
        format!("{}:{}", self.key, self.dto.events.len() - 1 - ei)
    }

    /// The events drawn as player rows (`SessionEventGroups`).
    fn player_events(&self) -> impl Iterator<Item = (usize, &Event)> {
        self.dto.events.iter().enumerate().filter(|(_, e)| {
            matches!(
                e.kind.as_str(),
                "JoinGroup" | "LeftGroup" | "OnPlayerJoined" | "OnPlayerLeft"
            )
        })
    }

    fn video_events(&self) -> impl Iterator<Item = (usize, &Event)> {
        self.dto
            .events
            .iter()
            .enumerate()
            .filter(|(_, e)| e.kind == "VideoPlay")
    }
}

/// `useGameLogSessionExpansion` and the rows' own open states.
#[derive(Default)]
pub struct OpenState {
    /// `defaultOpen` (true until "Collapse all").
    pub collapsed_all: bool,
    pub overrides: HashMap<String, bool>,
    /// Group rows (`GroupActivityRow`) that are expanded.
    pub groups: HashSet<String>,
    /// Video lanes closed, and shown in full (`SessionVideoLane`).
    pub videos_closed: HashSet<String>,
    pub videos_all: HashSet<String>,
}

impl OpenState {
    pub fn default_open(&self) -> bool {
        !self.collapsed_all
    }

    pub fn is_open(&self, key: &str) -> bool {
        self.overrides
            .get(key)
            .copied()
            .unwrap_or_else(|| self.default_open())
    }
}

/// What a list item is.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// `SessionDayDivider` of the session at this index.
    Day(usize),
    Header(usize),
    /// A join / leave row or a group row (session, event).
    Event(usize, usize),
    /// A member of an expanded group (session, event, member).
    Member(usize, usize, usize),
    VideosHeader(usize),
    Video(usize, usize),
    VideosMore(usize),
    /// The border under an open session.
    End(usize),
}

/// `groupSessionsByDay` and the open sessions' rows, flattened; the keys
/// are stable across reloads so the list keeps its place.
pub fn build_entries(views: &[SessionView], open: &OpenState) -> (Vec<Entry>, Vec<SharedString>) {
    let mut entries: Vec<Entry> = Vec::new();
    let mut keys: Vec<SharedString> = Vec::new();
    let mut push = |entry: Entry, key: String| {
        entries.push(entry);
        keys.push(key.into());
    };
    let mut previous_day = String::new();
    for (si, view) in views.iter().enumerate() {
        let day = local_day_key(view.dto.created_at.as_str());
        if !day.is_empty() && day != previous_day {
            push(Entry::Day(si), format!("day:{day}:{}", view.key));
        }
        previous_day = day;
        push(Entry::Header(si), format!("h:{}", view.key));
        if !open.is_open(&view.key) {
            continue;
        }
        let mut any = false;
        for (ei, event) in view.player_events() {
            any = true;
            let ek = view.event_key(ei);
            push(Entry::Event(si, ei), format!("e:{ek}"));
            if matches!(event.kind.as_str(), "JoinGroup" | "LeftGroup") && open.groups.contains(&ek)
            {
                for mi in 0..group_members(event).len() {
                    push(Entry::Member(si, ei, mi), format!("m:{ek}:{mi}"));
                }
            }
        }
        let videos: Vec<usize> = view.video_events().map(|(i, _)| i).collect();
        if !videos.is_empty() {
            any = true;
            push(Entry::VideosHeader(si), format!("vh:{}", view.key));
            if !open.videos_closed.contains(&view.key) {
                let all = open.videos_all.contains(&view.key);
                let shown = if all { videos.len() } else { VIDEO_LANE_ROWS };
                for ei in videos.iter().take(shown) {
                    push(Entry::Video(si, *ei), format!("v:{}", view.event_key(*ei)));
                }
                if all || videos.len() > VIDEO_LANE_ROWS {
                    push(Entry::VideosMore(si), format!("vm:{}", view.key));
                }
            }
        }
        if any && si + 1 < views.len() {
            push(Entry::End(si), format!("end:{}", view.key));
        }
    }
    (entries, keys)
}

/// `getGroupMembers`: the event's members, else the event's own player.
fn group_members(event: &Event) -> Vec<Member> {
    match &event.members {
        Some(m) if !m.is_empty() => m.clone(),
        _ => {
            let name = event.display_name.clone().unwrap_or_default();
            let id = event.user_id.clone().unwrap_or_default();
            if name.is_empty() && id.is_empty() {
                Vec::new()
            } else {
                vec![Member {
                    display_name: name,
                    user_id: id,
                    created_at: event.created_at.clone(),
                    is_favorite: false,
                }]
            }
        }
    }
}

// ------------------------------------------------------------ The list

/// The measured list of entries with its scroll anchoring
/// (`useSessionScrollAnchor`, as `VirtualListState::set_rows` does).
#[derive(Clone)]
pub struct SessionList {
    pub list: ListState,
    keys: Rc<RefCell<Vec<SharedString>>>,
    reset_key: Rc<RefCell<SharedString>>,
    requested_at: Rc<Cell<Option<usize>>>,
}

const ESTIMATED_ROW: f32 = 32.;

impl SessionList {
    pub fn new() -> Self {
        Self {
            list: ListState::new(0, ListAlignment::Top, px(ESTIMATED_ROW * 8.)),
            keys: Default::default(),
            reset_key: Default::default(),
            requested_at: Default::default(),
        }
    }

    pub fn len(&self) -> usize {
        self.keys.borrow().len()
    }

    pub fn scroll_top(&self) -> f32 {
        -css(self.list.scroll_px_offset_for_scrollbar().y)
    }

    pub fn scroll_to_start(&self) {
        self.list.scroll_to(ListOffset::default());
    }

    /// Replaces the entries; the unchanged runs at both ends stay measured
    /// and the top visible entry keeps its place, unless the list is
    /// within a row of the top (new sessions push in from above). A new
    /// `reset_key` starts at the top.
    pub fn set_rows(&self, keys: Vec<SharedString>, reset_key: impl Into<SharedString>) {
        let reset_key = reset_key.into();
        let reset = *self.reset_key.borrow() != reset_key;
        let old = std::mem::replace(&mut *self.keys.borrow_mut(), keys);
        let keys = self.keys.borrow();
        // The footer is one more item, after the entries.
        let (old_items, new_items) = (old.len() + 1, keys.len() + 1);
        if reset {
            *self.reset_key.borrow_mut() = reset_key;
            self.requested_at.set(None);
            self.list.reset(new_items);
            self.list.scroll_to(ListOffset::default());
            return;
        }
        if old.len() != keys.len() {
            self.requested_at.set(None);
        }
        let top = self.list.logical_scroll_top();
        let scrolled = self.scroll_top();
        let anchor = old.get(top.item_ix).cloned();
        let prefix = old
            .iter()
            .zip(keys.iter())
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = old[prefix..]
            .iter()
            .rev()
            .zip(keys[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        self.list.splice(
            prefix..old_items - 1 - suffix,
            new_items - 1 - suffix - prefix,
        );
        if scrolled <= ESTIMATED_ROW {
            self.list.scroll_to(ListOffset {
                item_ix: 0,
                offset_in_item: px(scrolled.max(0.)),
            });
        } else if let Some(ix) = anchor.and_then(|key| keys.iter().position(|k| *k == key)) {
            self.list.scroll_to(ListOffset {
                item_ix: ix,
                offset_in_item: top.offset_in_item,
            });
        }
    }
}

impl Default for SessionList {
    fn default() -> Self {
        Self::new()
    }
}

/// Everything the entries read when drawn.
#[derive(Clone)]
pub struct Ctx {
    pub session: Entity<Session>,
    pub page: WeakEntity<GameLogPage>,
    pub views: Rc<RefCell<Vec<SessionView>>>,
    pub entries: Rc<RefCell<Vec<Entry>>>,
    pub open: Rc<RefCell<OpenState>>,
}

/// The view's inputs from the page.
pub struct ViewArgs {
    pub list: SessionList,
    pub ctx: Ctx,
    pub has_more: bool,
    pub loading_more: bool,
}

/// `GameLogSessionsView`: the bordered list, its load-more footer and the
/// "Latest" pill.
pub fn sessions_view(args: ViewArgs, window: &mut Window, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let ViewArgs {
        list: state,
        ctx,
        has_more,
        loading_more,
    } = args;
    let count = state.len();

    // The footer's sentinel: load more once it is within 240px of the
    // viewport (`rootMargin: '240px'`).
    if has_more && !loading_more {
        let bounds = state.list.viewport_bounds();
        let near_end = bounds.size.height > px(0.)
            && css(state.list.max_offset_for_scrollbar().y) - state.scroll_top() <= 240.;
        if near_end && state.requested_at.get() != Some(count) {
            state.requested_at.set(Some(count));
            let page = ctx.page.clone();
            window.defer(cx, move |_, cx| {
                let _ = page.update(cx, |page, cx| page.load_more_sessions(cx));
            });
        }
    }

    let footer_ctx = ctx;
    let footer_palette = p.clone();
    let body = list(state.list.clone(), move |ix, _, cx| {
        if ix >= count {
            return footer(&footer_palette, has_more, loading_more, cx);
        }
        let entry = footer_ctx.entries.borrow().get(ix).cloned();
        match entry {
            Some(entry) => render_entry(&entry, &footer_ctx, cx),
            None => div().into_any_element(),
        }
    })
    .size_full();

    let scrolled_away = state.scroll_top() > 37.;
    let latest = scrolled_away.then(|| {
        let list = state.clone();
        let fg = p.get("secondary-foreground");
        let hover = p.get("secondary-hover");
        div()
            .absolute()
            .top(px(72.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .id("gl-latest")
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(px(28.))
                    .pl(px(6.))
                    .pr(px(12.))
                    .rounded_full()
                    .border_1()
                    .border_color(p.get("border"))
                    .bg(p.alpha("popover", 95.))
                    .text_size(px(text::XS))
                    .text_color(fg)
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(move |_, window, _| {
                        list.scroll_to_start();
                        window.refresh();
                    })
                    .child(icon("arrow-up-to-line", 14., fg))
                    .child(t("view.game_log.sessions.latest", cx)),
            )
    });

    let bar = Scrollbar::new(&state.list)
        .axis(ScrollbarAxis::Vertical)
        .id("gl-sessions-bar")
        .mode(ScrollbarMode::Always)
        .viewport_from_layout()
        .styles({
            let thumb = p.get("border");
            move |s| {
                let t = move |t: gpui_component::scroll::ScrollbarThumbStyle| {
                    t.bg(thumb).width(px(7.)).inset(px(1.)).radius(px(3.5))
                };
                s.track(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                    .track_hover(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                    .track_active(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                    .thumb(t)
                    .thumb_hover(t)
                    .thumb_active(t)
            }
        });
    let smooth = smooth_wheel(
        "gl-sessions-smooth",
        ScrollTarget::List(state.list),
        window,
        cx,
    );
    div()
        .relative()
        .flex()
        .flex_col()
        .size_full()
        .min_h(px(0.))
        .overflow_hidden()
        .rounded_md()
        .border_1()
        .border_color(p.get("border"))
        .child(div().flex_1().min_h(px(0.)).child(body))
        .child(smooth)
        .child(div().absolute().inset_0().child(bar))
        .children(latest)
        .into_any_element()
}

/// The sentinel under the list: a spinner while loading, "Load more", or
/// "No more entries".
fn footer(p: &Palette, has_more: bool, loading: bool, cx: &mut App) -> AnyElement {
    let el = div()
        .flex()
        .w_full()
        .items_center()
        .justify_center()
        .pt(px(16.))
        .pb(px(24.))
        .text_size(px(text::SM))
        .text_color(p.get("muted-foreground"));
    if loading {
        el.gap(px(8.))
            .child(spinner("gl-more", cx))
            .child(format!("{}...", t("common.load_more", cx)))
            .into_any_element()
    } else if has_more {
        el.child(t("common.load_more", cx)).into_any_element()
    } else {
        el.child(t("common.no_more", cx)).into_any_element()
    }
}

// ------------------------------------------------------------ Entries

fn render_entry(entry: &Entry, ctx: &Ctx, cx: &mut App) -> AnyElement {
    let views = ctx.views.borrow();
    let (si, ei) = match entry {
        Entry::Day(si)
        | Entry::Header(si)
        | Entry::VideosHeader(si)
        | Entry::VideosMore(si)
        | Entry::End(si) => (*si, 0),
        Entry::Event(si, ei) | Entry::Video(si, ei) | Entry::Member(si, ei, _) => (*si, *ei),
    };
    let Some(view) = views.get(si) else {
        return div().into_any_element();
    };
    match entry {
        Entry::Day(_) => day_divider(view, ctx, cx),
        Entry::Header(_) => header(si, view, ctx, cx),
        Entry::Event(..) => match view.dto.events.get(ei) {
            Some(event) => padded(event_row(view, ei, event, ctx, cx)),
            None => div().into_any_element(),
        },
        Entry::Member(_, _, mi) => match view.dto.events.get(ei) {
            Some(event) => padded(member_row(view, ei, event, *mi, ctx, cx)),
            None => div().into_any_element(),
        },
        Entry::VideosHeader(_) => padded(videos_header(view, ctx, cx)),
        Entry::Video(..) => match view.dto.events.get(ei) {
            Some(event) => padded(video_row(view, ei, event, ctx, cx)),
            None => div().into_any_element(),
        },
        Entry::VideosMore(_) => padded(videos_more(view, ctx, cx)),
        Entry::End(_) => div()
            .h(px(1.))
            .w_full()
            .bg(theme(cx).palette().get("border"))
            .into_any_element(),
    }
}

/// `@container/session-body px-2`.
fn padded(el: AnyElement) -> AnyElement {
    div()
        .w_full()
        .px(px(8.))
        .py(px(1.))
        .child(el)
        .into_any_element()
}

/// `SessionDayDivider`: the day, then a rule.
fn day_divider(view: &SessionView, ctx: &Ctx, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let prefs = date_prefs(ctx.session.read(cx));
    let label = format_date_filter(
        view.dto.created_at.as_str(),
        DateFilter::WeekdayDate,
        &prefs,
    );
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .w_full()
        .h(px(DAY_H))
        .px(px(12.))
        .bg(p.get("muted"))
        .child(
            div()
                .flex_none()
                .text_size(px(text::XS))
                .font_weight(FontWeight::MEDIUM)
                .font_features(text_features(&["tnum"]))
                .text_color(p.get("muted-foreground"))
                .child(label),
        )
        .child(div().flex_1().h(px(1.)).bg(p.get("border").opacity(0.6)))
        .into_any_element()
}

/// `buildSessionSummary`: the times of the oldest and the newest event.
fn event_span(events: &[Event]) -> (String, String) {
    let epoch = |s: &str| parse_date(s).map(|t| t.as_millisecond());
    let mut first: (&str, Option<i64>) = ("", None);
    let mut last = first;
    for event in events {
        let time = event.created_at.as_str();
        if time.is_empty() {
            continue;
        }
        let at = epoch(time);
        if first.0.is_empty() || matches!((at, first.1), (Some(a), Some(f)) if a < f) {
            first = (time, at);
        }
        if last.0.is_empty() || matches!((at, last.1), (Some(a), Some(l)) if a > l) {
            last = (time, at);
        }
    }
    (first.0.to_string(), last.0.to_string())
}

/// `formatSessionEventRange`.
fn event_range(view: &SessionView, cx: &App) -> String {
    let prefs = date_prefs_of(cx);
    let (first, last) = &view.span;
    if !first.is_empty() && !last.is_empty() && first != last {
        let (a, b) = (local_day_key(first.as_str()), local_day_key(last.as_str()));
        let format = if !a.is_empty() && a == b {
            DateFilter::Time
        } else {
            DateFilter::Short
        };
        return format!(
            "{} \u{2013} {}",
            format_date_filter(first.as_str(), format, &prefs),
            format_date_filter(last.as_str(), format, &prefs)
        );
    }
    let at = if first.is_empty() {
        view.dto.created_at.as_str()
    } else {
        first.as_str()
    };
    format_date_filter(at, DateFilter::Time, &prefs)
}

fn date_prefs_of(cx: &App) -> vrcx_0_native_kit::dates::DatePrefs {
    cx.try_global::<crate::entity::AppSession>()
        .map(|s| date_prefs(s.0.read(cx)))
        .unwrap_or_else(|| vrcx_0_native_kit::dates::DatePrefs::new("en"))
}

fn duration_text(ms: i64) -> String {
    time_to_text(ms as f64, false, &TimeUnitLabels::default(), " ")
}

/// `GameLogSessionSegment`'s header row.
fn header(si: usize, view: &SessionView, ctx: &Ctx, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let s = ctx.session.read(cx);
    let dto = &view.dto;
    let open = ctx.open.borrow().is_open(&view.key);
    let latest = si == 0;
    let game_running = s.game_running;
    let world_target = rows::world_target_of("", &dto.location, "", &dto.world_id);
    let started_ms = parse_date(&dto.created_at).map(|t| t.as_millisecond());

    let effective = rows::session_duration(dto).max(view.durations.max_ms);
    let live = if effective <= 0 && latest && game_running {
        started_ms.map_or(0, |start| (now_ms() - start).max(0))
    } else {
        0
    };
    let duration = if effective > 0 {
        duration_text(effective)
    } else if live > 0 {
        duration_text(live)
    } else {
        String::new()
    };
    let (players, videos) = rows::session_counts(dto);
    let mut meta: Vec<String> = vec![event_range(view, cx)];
    if !duration.is_empty() {
        meta.push(duration.clone());
    }
    if players > 0 {
        meta.push(
            t_count(
                "view.game_log.sessions.players_count",
                players as i64,
                &[("count", players.to_string())],
                cx,
            )
            .to_string(),
        );
    }
    if videos > 0 {
        meta.push(
            t_count(
                "view.game_log.sessions.videos_count",
                videos,
                &[("count", videos.to_string())],
                cx,
            )
            .to_string(),
        );
    }
    meta.retain(|m| !m.is_empty());

    let friends = rows::session_friends(&dto.events, &s.roster.favorites, |id| {
        s.roster.friends.contains_key(id)
    });

    // Live duration: refresh the header every 30s while it counts.
    if live > 0 || (effective <= 0 && latest && game_running) {
        schedule_tick(ctx, cx);
    }

    let id = format!("gl-s-{}", view.key);
    let toggle = if dto.remote {
        div()
            .flex_none()
            .size(px(24.))
            .ml(px(-4.))
            .into_any_element()
    } else {
        let (page, key) = (ctx.page.clone(), view.key.clone());
        Button::new(format!("{id}-toggle"), "")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconXsMd)
            .icon(if open {
                "chevron-down"
            } else {
                "chevron-right"
            })
            .icon_size(14.)
            .title(t(
                if open {
                    "view.game_log.sessions.collapse_session"
                } else {
                    "view.game_log.sessions.expand_session"
                },
                cx,
            ))
            .on_click(move |_, _, cx| {
                let (page, key) = (page.clone(), key.clone());
                let _ = page.update(cx, |p, cx| p.set_session_open(&key, !open, cx));
            })
            .into_any_element()
    };

    let location = (!dto.location.is_empty()).then(|| {
        let commands = table_commands(&ctx.session, cx);
        let extra = log_filter_menu_items(
            &LogFilterTarget {
                world_id: dto.world_id.clone(),
                world_name: dto.world_name.clone(),
                ..Default::default()
            },
            &commands,
            cx,
        );
        div().min_w(px(0.)).text_size(px(text::SM)).child(
            crate::entity::location::Location::new(
                format!("{id}-loc"),
                dto.location.clone(),
                &ctx.session,
            )
            .hint(if dto.world_name.is_empty() {
                world_target.clone()
            } else {
                dto.world_name.clone()
            })
            .group_hint(dto.group_name.clone())
            .context_menu()
            .extra_entries(extra),
        )
    });

    let remote_badge = dto.remote.then(|| {
        Tooltip::new(
            format!("{id}-remote"),
            Badge::new(t("view.game_log.sessions.other_device", cx)).variant(BadgeVariant::Outline),
            t("view.game_log.sessions.other_device_description", cx),
        )
    });
    let current_badge = (duration.is_empty() && latest && game_running)
        .then(|| Badge::new(t("common.current_session", cx)).variant(BadgeVariant::Outline));

    div()
        .id(SharedString::from(id.clone()))
        .flex()
        .items_center()
        .gap(px(8.))
        .w_full()
        .min_h(px(36.))
        .px(px(12.))
        .py(px(6.))
        .bg(p.get("muted"))
        .border_b_1()
        .border_color(p.get("border"))
        .child(toggle)
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .overflow_hidden()
                .children(location),
        )
        .children(remote_badge)
        .when(!friends.is_empty(), |el| {
            el.child(facepile(&id, &friends, ctx, cx))
        })
        .children(current_badge)
        .child(
            div()
                .flex_none()
                .ml_auto()
                .text_size(px(text::XS))
                .font_features(text_features(&["tnum"]))
                .text_color(p.get("muted-foreground"))
                .child(meta.join(" \u{b7} ")),
        )
        .into_any_element()
}

thread_local! {
    static TICKING: Cell<bool> = const { Cell::new(false) };
}

/// Asks the page to redraw in 30 seconds (`setInterval(…, 30_000)`).
fn schedule_tick(ctx: &Ctx, cx: &mut App) {
    if TICKING.with(|t| t.replace(true)) {
        return;
    }
    let page = ctx.page.clone();
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_secs(30))
            .await;
        TICKING.with(|t| t.set(false));
        let _ = page.update(cx, |_, cx| cx.notify());
    })
    .detach();
}

/// `facepileClass`'s palette (Tailwind `*-800` on `*-100`).
const FACEPILE: [(u32, u32); 12] = [
    (0x9f1239, 0xffe4e6),
    (0x9a3412, 0xffedd5),
    (0x92400e, 0xfef3c7),
    (0x065f46, 0xd1fae5),
    (0x115e59, 0xccfbf1),
    (0x155e75, 0xcffafe),
    (0x075985, 0xe0f2fe),
    (0x1e40af, 0xdbeafe),
    (0x3730a3, 0xe0e7ff),
    (0x5b21b6, 0xede9fe),
    (0x86198f, 0xfae8ff),
    (0x9d174d, 0xfce7f3),
];

fn facepile_index(key: &str) -> usize {
    let mut hash: i32 = 0;
    for unit in key.encode_utf16() {
        hash = hash.wrapping_mul(31).wrapping_add(unit as i32);
    }
    (hash.unsigned_abs() as usize) % FACEPILE.len()
}

fn friend_image(friend: &SessionFriend, ctx: &Ctx, cx: &App) -> String {
    let s = ctx.session.read(cx);
    s.roster
        .friends
        .get(&friend.user_id)
        .map(|f| image_url(&f.icon_url, 64, &s.endpoint))
        .unwrap_or_default()
}

/// `SessionFriendFacepile`: up to five avatars (a hover card each, a click
/// opens the user) and "+N" with the full list on hover.
fn facepile(id: &str, friends: &[SessionFriend], ctx: &Ctx, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let label = t_count(
        "view.game_log.sessions.friends_count",
        friends.len() as i64,
        &[("count", friends.len().to_string())],
        cx,
    );
    let shown = friends.iter().take(FACEPILE_LIMIT);
    let extra = friends.len().saturating_sub(FACEPILE_LIMIT);
    let mut group = vrcx_0_native_kit::components::AvatarGroup::new().overlap(4.);
    for friend in shown {
        let url = friend_image(friend, ctx, cx);
        let avatar = div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(20.))
            .rounded_full()
            .overflow_hidden()
            .bg(p.get("muted"))
            .child(if url.is_empty() {
                icon("user", 12., p.get("muted-foreground")).into_any_element()
            } else {
                RemoteImage::new(SharedString::from(url))
                    .size_hint(20.)
                    .rounded(10.)
                    .into_any_element()
            });
        let (session, user_id, name) = (
            ctx.session.clone(),
            friend.user_id.clone(),
            friend.display_name.clone(),
        );
        let click = div()
            .id(SharedString::from(format!("{id}-fp-{}", friend.user_id)))
            .cursor_pointer()
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                open_game_log_user(&user_id, &name, &session, window, cx)
            })
            .child(avatar);
        group = group.child(
            UserHoverCard::new(
                SharedString::from(format!("{id}-fph-{}", friend.user_id)),
                friend.user_id.clone(),
                click,
            )
            .side(Side::Bottom)
            .into_any_element(),
        );
    }
    let more = (extra > 0).then(|| {
        let list_ctx = ctx.clone();
        let list: Vec<SessionFriend> = friends.to_vec();
        let title = label.clone();
        HoverCard::new(
            SharedString::from(format!("{id}-more")),
            div()
                .ml(px(4.))
                .text_size(px(text::XS))
                .font_features(text_features(&["tnum"]))
                .text_color(p.get("muted-foreground"))
                .child(format!("+{extra}")),
        )
        .side(Side::Bottom)
        .align(Align::End)
        .side_offset(6.)
        .delays(Duration::from_millis(250), Duration::from_millis(120))
        .width(256.)
        .padding(6.)
        .content(move |window, cx| friend_list(&title, &list, &list_ctx, window, cx))
    });
    div()
        .flex()
        .flex_none()
        .items_center()
        .child(group)
        .children(more)
        .into_any_element()
}

/// `SessionFriendList`: every friend of the session, avatar and name.
fn friend_list(
    title: &str,
    friends: &[SessionFriend],
    ctx: &Ctx,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(8.))
                .pt(px(4.))
                .pb(px(2.))
                .text_size(px(text::XS))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("muted-foreground"))
                .child(title.to_string()),
        )
        .child(
            div()
                .id("gl-friend-list")
                .flex()
                .flex_col()
                .max_h(px(288.))
                .smooth_scroll_y(window, cx)
                .py(px(4.))
                .children(friends.iter().map(|friend| {
                    let name = if friend.display_name.is_empty() {
                        friend.user_id.clone()
                    } else {
                        friend.display_name.clone()
                    };
                    let url = friend_image(friend, ctx, cx);
                    let (bg, fg) = FACEPILE[facepile_index(&friend.user_id)];
                    let initial = name
                        .trim()
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().collect::<String>())
                        .unwrap_or_else(|| "?".into());
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(8.))
                        .py(px(6.))
                        .min_w(px(0.))
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_center()
                                .size(px(24.))
                                .rounded_full()
                                .overflow_hidden()
                                .bg(gpui::rgb(bg))
                                .text_color(gpui::rgb(fg))
                                .text_size(px(10.))
                                .child(if url.is_empty() {
                                    initial.into_any_element()
                                } else {
                                    RemoteImage::new(SharedString::from(url))
                                        .size_hint(24.)
                                        .rounded(12.)
                                        .into_any_element()
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(text::SM))
                                .child(name),
                        )
                })),
        )
        .into_any_element()
}

// ------------------------------------------------------------ Event rows

/// The row's time (`EventTime`).
fn event_time(id: String, value: &str) -> AnyElement {
    div()
        .flex_none()
        .w(px(76.))
        .text_size(px(text::XS))
        .font_features(text_features(&["tnum"]))
        .child(TimestampText::new(id, value.to_string()).format(DateFilter::Time))
        .into_any_element()
}

fn muted_color(cx: &App) -> gpui::Hsla {
    theme(cx).palette().get("muted-foreground")
}

/// `getEventLabel`.
fn event_label(kind: &str, cx: &App) -> SharedString {
    t(
        &format!("view.game_log.filters.{}", rows::resolve_filter_type(kind)),
        cx,
    )
}

/// `PlayerNameButton`: the name opening the user.
fn player_name(id: String, user_id: &str, display_name: &str, ctx: &Ctx, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let name = if display_name.is_empty() {
        t("view.game_log.sessions.unknown_user", cx).to_string()
    } else {
        display_name.to_string()
    };
    let can_open = !user_id.is_empty() || !display_name.is_empty();
    let el = div()
        .id(SharedString::from(id))
        .flex_none()
        .w(px(256.))
        .min_w(px(0.))
        .truncate()
        .text_size(px(text::SM))
        .child(name);
    if !can_open {
        return el.text_color(p.get("muted-foreground")).into_any_element();
    }
    let (session, user_id, display_name) = (
        ctx.session.clone(),
        user_id.to_string(),
        display_name.to_string(),
    );
    el.font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(|s| s.text_color(p.get("content-primary")))
        .on_click(move |_, window, cx| {
            open_game_log_user(&user_id, &display_name, &session, window, cx)
        })
        .into_any_element()
}

fn affinity(user_id: &str, ctx: &Ctx, cx: &App) -> AnyElement {
    let s = ctx.session.read(cx);
    let is_friend = !user_id.is_empty() && s.roster.friends.contains_key(user_id);
    let is_favorite = !user_id.is_empty() && s.roster.favorites.contains(user_id);
    affinity_badge(is_friend, is_favorite, true, None, cx)
        .unwrap_or_else(|| div().flex_none().size(px(16.)).into_any_element())
}

fn duration_cell(ms: i64) -> AnyElement {
    div()
        .flex_none()
        .w(px(80.))
        .flex()
        .justify_end()
        .text_size(px(text::XS))
        .font_weight(FontWeight::MEDIUM)
        .font_features(text_features(&["tnum"]))
        .child(if ms > 0 {
            duration_text(ms)
        } else {
            String::new()
        })
        .into_any_element()
}

/// `getLogFilterRowAttributes` + `LogFilterContextMenu`: the row's filter
/// menu.
fn with_filter_menu(
    id: String,
    row: impl IntoElement,
    target: LogFilterTarget,
    ctx: &Ctx,
    cx: &App,
) -> AnyElement {
    let commands = table_commands(&ctx.session, cx);
    ContextMenu::deferred(SharedString::from(id), row, move |_, cx| {
        log_filter_entries(&target, &commands, cx)
    })
    .width(224.)
    .into_any_element()
}

fn row_target(user_id: &str, name: &str, kind: &str, cx: &App) -> LogFilterTarget {
    LogFilterTarget {
        user_id: user_id.to_string(),
        user_name: name.to_string(),
        kind: kind.to_string(),
        kind_label: event_label(kind, cx).to_string(),
        ..Default::default()
    }
}

fn row_box(id: &str, min_h: f32, cx: &App) -> gpui::Stateful<gpui::Div> {
    let hover = theme(cx).palette().get("state-hover-surface");
    div()
        .id(SharedString::from(id.to_string()))
        .flex()
        .items_center()
        .gap(px(8.))
        .w_full()
        .min_h(px(min_h))
        .px(px(8.))
        .rounded_md()
        .text_size(px(text::SM))
        .hover(move |s| s.bg(hover))
}

/// `SessionEventRow`.
fn event_row(view: &SessionView, ei: usize, event: &Event, ctx: &Ctx, cx: &mut App) -> AnyElement {
    let key = view.event_key(ei);
    match event.kind.as_str() {
        "JoinGroup" | "LeftGroup" => group_row(&key, event, ctx, cx),
        "OnPlayerJoined" | "OnPlayerLeft" => {
            let leave = event.kind == "OnPlayerLeft";
            let user_id = event.user_id.clone().unwrap_or_default().trim().to_string();
            let name = event.display_name.clone().unwrap_or_default();
            let muted = muted_color(cx);
            let id = format!("gl-e-{key}");
            let row = row_box(&id, 32., cx)
                .py(px(4.))
                .child(event_time(format!("{id}-t"), &event.created_at))
                .child(icon(if leave { "log-out" } else { "log-in" }, 14., muted))
                .child(affinity(&user_id, ctx, cx))
                .child(player_name(format!("{id}-n"), &user_id, &name, ctx, cx))
                .child(
                    div()
                        .flex_none()
                        .w(px(88.))
                        .truncate()
                        .text_size(px(text::XS))
                        .text_color(muted)
                        .child(event_label(&event.kind, cx)),
                )
                .child(duration_cell(if leave {
                    view.durations.of(&user_id, &name)
                } else {
                    0
                }));
            let target = row_target(&user_id, &name, &event.kind, cx);
            with_filter_menu(format!("{id}-m"), row, target, ctx, cx)
        }
        _ => div().into_any_element(),
    }
}

/// `GroupActivityRow`: a count of players that opens to the members.
fn group_row(key: &str, event: &Event, ctx: &Ctx, cx: &mut App) -> AnyElement {
    let s = ctx.session.read(cx);
    let members = group_members(event);
    let count = if !members.is_empty() {
        members.len() as i64
    } else {
        event.count.filter(|c| *c > 0).unwrap_or(0)
    };
    let friend_count = members
        .iter()
        .filter(|m| s.roster.friends.contains_key(m.user_id.trim()))
        .count();
    let expanded = ctx.open.borrow().groups.contains(key);
    let muted = muted_color(cx);
    let id = format!("gl-g-{key}");
    let (page, k) = (ctx.page.clone(), key.to_string());
    let row = row_box(&id, 32., cx)
        .py(px(4.))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let (page, k) = (page.clone(), k.clone());
            let _ = page.update(cx, |p, cx| p.toggle_group(&k, cx));
        })
        .child(event_time(format!("{id}-t"), &event.created_at))
        .child(icon(
            if event.kind == "JoinGroup" {
                "log-in"
            } else {
                "log-out"
            },
            14.,
            muted,
        ))
        .child(div().flex_none().w(px(16.)))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .w(px(256.))
                .min_w(px(0.))
                .text_color(muted)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(4.))
                        .font_features(text_features(&["tnum"]))
                        .child(icon("users", 14., muted))
                        .child(count.to_string()),
                )
                .when(friend_count > 0, |el| {
                    el.child(div().min_w(px(0.)).truncate().child(format!(
                        "\u{b7} {}",
                        t_count(
                            "view.game_log.sessions.friends_count",
                            friend_count as i64,
                            &[("count", friend_count.to_string())],
                            cx,
                        )
                    )))
                }),
        )
        .child(
            div()
                .flex_none()
                .w(px(88.))
                .truncate()
                .text_size(px(text::XS))
                .text_color(muted)
                .child(event_label(&event.kind, cx)),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .w(px(80.))
                .justify_end()
                .child(icon(
                    if expanded {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    14.,
                    muted,
                )),
        );
    let target = LogFilterTarget {
        kind: event.kind.clone(),
        kind_label: event_label(&event.kind, cx).to_string(),
        ..Default::default()
    };
    with_filter_menu(format!("{id}-m"), row, target, ctx, cx)
}

/// `GroupMemberRows`: one member of an open group.
fn member_row(
    view: &SessionView,
    ei: usize,
    event: &Event,
    mi: usize,
    ctx: &Ctx,
    cx: &mut App,
) -> AnyElement {
    let Some(member) = group_members(event).get(mi).cloned() else {
        return div().into_any_element();
    };
    let p = theme(cx).palette().clone();
    let user_id = member.user_id.trim().to_string();
    let created = if member.created_at.is_empty() {
        event.created_at.clone()
    } else {
        member.created_at.clone()
    };
    let id = format!("gl-m-{}:{ei}:{mi}", view.key);
    let leave = event.kind == "LeftGroup";
    let row = row_box(&id, 28., cx)
        .py(px(2.))
        .child(event_time(format!("{id}-t"), &created))
        .child(affinity(&user_id, ctx, cx))
        .child(player_name(
            format!("{id}-n"),
            &user_id,
            &member.display_name,
            ctx,
            cx,
        ))
        .child(duration_cell(if leave {
            view.durations.of(&user_id, &member.display_name)
        } else {
            0
        }));
    let target = row_target(&user_id, &member.display_name, &event.kind, cx);
    div()
        .ml(px(24.))
        .pl(px(12.))
        .border_l_1()
        .border_color(p.get("border").opacity(0.7))
        .child(with_filter_menu(format!("{id}-m"), row, target, ctx, cx))
        .into_any_element()
}

// ------------------------------------------------------------ Videos

/// The lane's header (`SessionVideoLane`'s toggle): "Videos · N".
fn videos_header(view: &SessionView, ctx: &Ctx, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let n = view.video_events().count();
    let open = !ctx.open.borrow().videos_closed.contains(&view.key);
    let (page, key) = (ctx.page.clone(), view.key.clone());
    let muted = p.get("muted-foreground");
    div()
        .mt(px(8.))
        .pt(px(8.))
        .border_t_1()
        .border_color(p.get("border"))
        .child(
            div()
                .id(SharedString::from(format!("gl-vh-{}", view.key)))
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(28.))
                .px(px(8.))
                .rounded_md()
                .text_size(px(text::XS))
                .font_weight(FontWeight::MEDIUM)
                .text_color(muted)
                .cursor_pointer()
                .hover({
                    let hover = p.get("state-hover-surface");
                    move |s| s.bg(hover)
                })
                .on_click(move |_, _, cx| {
                    let (page, key) = (page.clone(), key.clone());
                    let _ = page.update(cx, |p, cx| p.toggle_videos(&key, cx));
                })
                .child(icon(
                    if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    14.,
                    muted,
                ))
                .child(format!(
                    "{} \u{b7} {n}",
                    t("view.game_log.sessions.videos", cx)
                )),
        )
        .into_any_element()
}

/// "Show all N" / "Show less".
fn videos_more(view: &SessionView, ctx: &Ctx, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let all = ctx.open.borrow().videos_all.contains(&view.key);
    let n = view.video_events().count();
    let (page, key) = (ctx.page.clone(), view.key.clone());
    div()
        .id(SharedString::from(format!("gl-vm-{}", view.key)))
        .flex()
        .items_center()
        .h(px(28.))
        .px(px(8.))
        .rounded_md()
        .text_size(px(text::XS))
        .text_color(p.get("muted-foreground"))
        .cursor_pointer()
        .hover({
            let hover = p.get("state-hover-surface");
            move |s| s.bg(hover)
        })
        .on_click(move |_, _, cx| {
            let (page, key) = (page.clone(), key.clone());
            let _ = page.update(cx, |p, cx| p.toggle_videos_all(&key, cx));
        })
        .child(if all {
            t("view.game_log.sessions.show_fewer_videos", cx)
        } else {
            t_with(
                "view.game_log.sessions.show_all_videos",
                &[("count", n.to_string())],
                cx,
            )
        })
        .into_any_element()
}

/// `VideoActivityRow`: the time, the title (a link to the video unless it
/// is local media), a play count and who played it; right-click to open,
/// copy or filter.
fn video_row(view: &SessionView, ei: usize, event: &Event, ctx: &Ctx, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let url = event.video_url.clone().unwrap_or_default();
    let name = event.video_name.clone().unwrap_or_default();
    let video_id = event.video_id.clone().unwrap_or_default();
    let label = [name.clone(), url.clone(), video_id.clone()]
        .into_iter()
        .find(|v| !v.is_empty())
        .unwrap_or_else(|| t("view.game_log.sessions.unknown_video", cx).to_string());
    let link = !rows::external_target_of("VideoPlay", &video_id, &name, &url, "").is_empty();
    let id = format!("gl-v-{}:{ei}", view.key);
    let title = if link {
        let open_url = url.clone();
        div()
            .id(SharedString::from(format!("{id}-link")))
            .min_w(px(0.))
            .line_clamp(2)
            .cursor_pointer()
            .hover(|s| s.underline())
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                cx.open_url(&open_url)
            })
            .child(label.clone())
    } else {
        div()
            .id(SharedString::from(format!("{id}-label")))
            .min_w(px(0.))
            .line_clamp(2)
            .child(label.clone())
    };
    let hover = p.get("state-hover-surface");
    let row = div()
        .id(SharedString::from(id.clone()))
        .flex()
        .items_center()
        .gap(px(8.))
        .w_full()
        .min_h(px(32.))
        .px(px(8.))
        .py(px(6.))
        .rounded_md()
        .text_size(px(text::SM))
        .hover(move |s| s.bg(hover))
        .child(
            div()
                .flex_none()
                .w(px(64.))
                .text_size(px(text::XS))
                .font_features(text_features(&["tnum"]))
                .child(
                    TimestampText::new(format!("{id}-t"), event.created_at.clone())
                        .format(DateFilter::Time),
                ),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .items_center()
                .gap(px(6.))
                .min_w(px(0.))
                .child(title)
                .when(event.play_count.unwrap_or(0) > 1, |el| {
                    el.child(
                        Badge::new(t_with(
                            "view.game_log.sessions.play_count",
                            &[("count", event.play_count.unwrap_or(0).to_string())],
                            cx,
                        ))
                        .variant(BadgeVariant::Secondary),
                    )
                }),
        )
        .child(
            match event.display_name.as_deref().filter(|n| !n.is_empty()) {
                Some(name) => div()
                    .flex_none()
                    .max_w(px(160.))
                    .truncate()
                    .text_size(px(text::XS))
                    .text_color(p.get("muted-foreground"))
                    .child(t_with(
                        "view.game_log.sessions.played_by",
                        &[("name", name.to_string())],
                        cx,
                    )),
                None => div().flex_none(),
            },
        );
    let commands = table_commands(&ctx.session, cx);
    let target = LogFilterTarget {
        kind: "VideoPlay".into(),
        kind_label: event_label("VideoPlay", cx).to_string(),
        ..Default::default()
    };
    let (copy_text, open_url) = (if url.is_empty() { label } else { url.clone() }, url);
    ContextMenu::deferred(SharedString::from(format!("{id}-m")), row, move |_, cx| {
        let mut entries: Vec<vrcx_0_native_kit::overlay::MenuEntry> = Vec::new();
        if link {
            let u = open_url.clone();
            entries.push(
                MenuItem::new(t("common.actions.open_link", cx))
                    .icon("external-link")
                    .on_select(move |_, cx| cx.open_url(&u))
                    .into(),
            );
            entries.push(vrcx_0_native_kit::overlay::MenuEntry::Separator);
        }
        let c = copy_text.clone();
        entries.push(
            MenuItem::new(t("common.actions.copy", cx))
                .icon("copy")
                .on_select(move |_, cx| {
                    let message = t("view.game_log.success.copied_game_log_detail", cx);
                    actions::copy_text(&c, message, cx)
                })
                .into(),
        );
        entries.extend(log_filter_menu_items(&target, &commands, cx));
        entries
    })
    .width(224.)
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(key_id: i64, events: Vec<Event>) -> SessionView {
        SessionView::new(
            Rc::new(SessionDto {
                id: Some(key_id),
                created_at: "2026-12-01T10:00:00.000Z".into(),
                location: "wrld_x:1".into(),
                events,
                ..Default::default()
            }),
            0,
        )
    }

    fn ev(kind: &str) -> Event {
        Event {
            kind: kind.into(),
            created_at: "2026-12-01T10:01:00.000Z".into(),
            ..Default::default()
        }
    }

    #[test]
    fn open_sessions_list_their_rows() {
        let views = vec![view(1, vec![ev("OnPlayerJoined"), ev("VideoPlay")])];
        let (entries, keys) = build_entries(&views, &OpenState::default());
        assert_eq!(entries.len(), keys.len());
        assert_eq!(entries[0], Entry::Day(0));
        assert_eq!(entries[1], Entry::Header(0));
        assert!(entries.contains(&Entry::Event(0, 0)));
        assert!(entries.contains(&Entry::Video(0, 1)));
        let collapsed = OpenState {
            collapsed_all: true,
            ..Default::default()
        };
        let (entries, _) = build_entries(&views, &collapsed);
        assert_eq!(entries, vec![Entry::Day(0), Entry::Header(0)]);
    }

    #[test]
    fn groups_open_to_their_members() {
        let mut group = ev("JoinGroup");
        group.members = Some(vec![Member::default(), Member::default()]);
        let views = vec![view(1, vec![group])];
        let mut open = OpenState::default();
        open.groups.insert(views[0].event_key(0));
        let (entries, _) = build_entries(&views, &open);
        assert_eq!(
            entries
                .iter()
                .filter(|e| matches!(e, Entry::Member(..)))
                .count(),
            2
        );
    }

    #[test]
    fn a_new_event_keeps_the_open_group_and_the_keys_below_it() {
        let mut group = ev("JoinGroup");
        group.members = Some(vec![Member::default(), Member::default()]);
        let before = vec![view(1, vec![group.clone(), ev("OnPlayerLeft")])];
        let after = vec![view(
            1,
            vec![ev("OnPlayerJoined"), group, ev("OnPlayerLeft")],
        )];
        let mut open = OpenState::default();
        open.groups.insert(before[0].event_key(0));
        let (_, old) = build_entries(&before, &open);
        let (_, new) = build_entries(&after, &open);
        // Everything from the group down is as it was.
        let group_at = |keys: &[SharedString]| {
            keys.iter()
                .position(|k| k.starts_with("e:"))
                .unwrap_or_default()
        };
        assert_eq!(old[group_at(&old)..], new[group_at(&new) + 1..]);
    }

    #[test]
    fn the_span_runs_from_the_oldest_to_the_newest_event() {
        let at = |time: &str| Event {
            created_at: time.into(),
            ..ev("OnPlayerJoined")
        };
        assert_eq!(event_span(&[]), (String::new(), String::new()));
        let events = [
            at("2026-12-05T12:00:00Z"),
            at(""),
            at("2026-12-05T14:00:00Z"),
            at("2026-12-05T11:00:00Z"),
        ];
        assert_eq!(
            event_span(&events),
            (
                "2026-12-05T11:00:00Z".to_string(),
                "2026-12-05T14:00:00Z".to_string()
            )
        );
    }

    #[test]
    fn long_video_lanes_start_cut() {
        let events: Vec<Event> = (0..9).map(|_| ev("VideoPlay")).collect();
        let views = vec![view(1, events)];
        let (entries, _) = build_entries(&views, &OpenState::default());
        let videos = entries
            .iter()
            .filter(|e| matches!(e, Entry::Video(..)))
            .count();
        assert_eq!(videos, VIDEO_LANE_ROWS);
        assert!(entries.contains(&Entry::VideosMore(0)));
    }

    #[test]
    fn facepile_colours_are_stable() {
        assert_eq!(facepile_index("usr_a"), facepile_index("usr_a"));
        assert!(facepile_index("") < FACEPILE.len());
    }

    fn _unused(_: Palette) {}
}
