//! The `player-list` page (`PlayerListPage`): the current world's header
//! (`PlayerListWorldHeader`), the scope tabs, search, group-role selector
//! and column menu (`PlayerListToolbar`), and the table of the players in
//! the instance (`PlayerListTableSection`).
//!
//! The roster is `appPlayerListCurrentSnapshot` (rebuilt whenever the game
//! log moves), each player's profile is fetched like `usePlayerListProfileData`
//! does, and the rows are enriched as `enrichPlayerListRows` does. The
//! mutual-friends column and its scan are in [`mutuals`].

mod cells;
mod header;
mod mutuals;
mod rows;

pub(crate) use rows::platform_meta;

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FocusHandle, SharedString, Subscription,
    Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_application::social::{
    VrchatGroupProfileInput, VrchatGroupUserGroupsInput, VrchatGroupUserInput,
};
use vrcx_0_contracts::resolve_config_key;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::data_table::{
    table_column_visibility_menu, Column, ColumnLabel, DataTable, DataTableState, Sort,
};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::layout::{user_facing_error, Empty};
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuItem};
use vrcx_0_native_kit::page::{
    loading_state, page_scaffold, page_toolbar, page_toolbar_row, toolbar_actions,
    toolbar_icon_button, toolbar_tabs, toolbar_views, SegmentOption, ToolbarSearch,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::theme;

use self::header::{instance_capacity, world_header, HeaderInput};
use self::rows::{
    build_source_rows, count_scopes, current_name, decorate_current_user, enrich, filter_rows,
    group_role_order, group_roles, group_roster, is_live_location, parse_ms, sort_players,
    EnrichInput, GroupRoster, Player, RosterContext, Row, Scope, SourceInput, SCOPES,
};
use crate::entity::actions::{self, toast};
use crate::mutual_graph::context::GraphContext;
use crate::revisions::{ConfigSeen, MembersSeen, Seen, Topic};
use crate::roster::{locale_compare, Place};
use crate::session::{now_ms, Session};

/// The saved table layout. The WebView keeps it in localStorage
/// (`getDataTableStorageKey('playerList')`); the native app keeps it in
/// config under its own key.
const LAYOUT_KEY: &str = "VRCX_nativePlayerListState";
/// `usePlayerListClock`.
const CLOCK_MS: u64 = 30_000;
/// How many lookups run at once.
const PARALLEL: usize = 3;
/// Fetched profiles kept before only the current players' are.
const PROFILE_KEEP: usize = 200;
/// `PLAYER_LIST_COLUMN_IDS` (then `note`).
const COLUMN_IDS: [&str; 11] = [
    "avatar",
    "timer",
    "displayName",
    "mutualFriends",
    "rank",
    "groupRoles",
    "status",
    "icon",
    "platform",
    "language",
    "bioLink",
];
const COL_NOTE: usize = 11;
const COL_MUTUAL: usize = 3;
const COL_GROUP_ROLES: usize = 5;
/// All the columns' ids: `COLUMN_IDS` then `note`.
fn column_id(c: usize) -> &'static str {
    COLUMN_IDS.get(c).copied().unwrap_or("note")
}
const COLUMN_COUNT: usize = COL_NOTE + 1;
/// `PLAYER_LIST_SORTABLE_COLUMN_IDS`.
const SORTABLE: [&str; 6] = [
    "mutualFriends",
    "groupRoles",
    "timer",
    "displayName",
    "rank",
    "platform",
];

/// `loadStatus` of `useCurrentInstanceRoster`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Load {
    Idle,
    Running,
    Ready,
    Error,
}

/// What the roster was loaded for: running, location, start, game-log tail,
/// user.
#[derive(Clone, Debug, PartialEq)]
struct LoadKey {
    running: bool,
    location: String,
    started: i64,
    tail: i64,
    user: String,
}

/// `LogLocationSnapshot` (`logWatcherGetCurrentLocation`).
#[derive(Clone, Debug, Default)]
struct LogLocation {
    location: String,
    created_at: String,
    world_name: String,
}

/// The table's saved layout.
#[derive(Clone, Debug, PartialEq)]
struct Layout {
    sort: Option<(String, bool)>,
    hidden: Vec<bool>,
    widths: Vec<f32>,
    locked: bool,
    /// `columnOrder`: the column ids in display order.
    order: Vec<String>,
}

/// `usePlayerListGroupRoles`' state.
#[derive(Default)]
struct GroupRoles {
    /// `auto` or a group id, for `context`.
    selection: String,
    context: String,
    rosters: HashMap<String, GroupRoster>,
    profiles: HashMap<String, Value>,
    roster_requested: HashSet<String>,
    members: HashMap<(String, String), Option<Vec<String>>>,
    members_requested: HashSet<(String, String)>,
    queue: VecDeque<(String, String)>,
    /// How often a member changed: a lookup sent before is dropped.
    changes: HashMap<(String, String), u32>,
    inflight: usize,
    /// `getUserGroups` for the picker: id, name, icon url.
    options: Vec<(String, String, String)>,
    options_for: String,
}

impl GroupRoles {
    /// Your groups or one of their rosters changed: reads the group list and
    /// the roster again. The players' role ids are kept (one request each)
    /// but for the `members` that changed, whose old ones stay shown until
    /// the new ones arrive.
    fn groups_changed(&mut self, members: Vec<(String, String)>) {
        self.options_for.clear();
        self.roster_requested.clear();
        for member in members {
            if self.members_requested.remove(&member) {
                self.queue.retain(|queued| *queued != member);
                *self.changes.entry(member).or_default() += 1;
            }
        }
    }

    fn change_of(&self, member: &(String, String)) -> u32 {
        self.changes.get(member).copied().unwrap_or_default()
    }
}

/// What the page reads from the runtime (`usePlayerListRuntime`).
struct Runtime {
    game_running: bool,
    user_id: String,
    endpoint: String,
    current_user: Value,
    current_location: String,
    started_ms: f64,
    tail: f64,
}

pub struct PlayerListPage {
    session: Entity<Session>,
    focus: FocusHandle,
    search: Entity<InputState>,
    query: String,
    scope: Scope,
    table: Entity<DataTableState<Row>>,
    // The roster.
    load: Load,
    detail: String,
    context: RosterContext,
    players: Vec<Player>,
    loaded_for: Option<LoadKey>,
    request: u64,
    log_location: Option<LogLocation>,
    log_requested: bool,
    log_tail: i64,
    // What enriches the rows.
    profiles: HashMap<String, Value>,
    profile_requested: HashSet<String>,
    profile_queue: VecDeque<String>,
    profile_inflight: usize,
    moderation: HashMap<String, (bool, bool)>,
    moderation_for: String,
    /// Blocks and mutes changed elsewhere.
    moderation_seen: Seen,
    /// Notes, worlds and groups changed elsewhere.
    notes_seen: Seen,
    worlds_seen: Seen,
    groups_seen: Seen,
    members_seen: MembersSeen,
    /// Whether the group roles column was shown when last looked at.
    roles_shown: bool,
    /// Stored profile links by user id, and the load they were read for.
    bio_links: HashMap<String, Vec<String>>,
    bio_links_for: String,
    clock_now: f64,
    // The rows.
    all_rows: Vec<Row>,
    shown_rows: Vec<Row>,
    counts: [usize; 4],
    source_len: usize,
    unavailable: bool,
    parsed: Place,
    location: String,
    started_ms: f64,
    // The header.
    world: Option<Value>,
    world_for: String,
    capacity: Option<i64>,
    capacity_for: String,
    description_open: bool,
    // The group-role column.
    roles: GroupRoles,
    // The mutual-friends column and its scan.
    mutuals: mutuals::MutualScan,
    // The saved layout.
    layout_saved: Option<Layout>,
    layout_requested: bool,
    layout_gen: u64,
    /// Writes of the layout by the other instance of this page.
    config_seen: ConfigSeen,
    /// The search field is emptied on the next frame (it needs the window).
    clear_search: bool,
    _subs: Vec<Subscription>,
}

impl PlayerListPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = vrcx_0_native_kit::input::localized_input_state(
            "view.player_list.label.search_placeholder",
            window,
            cx,
        );
        let columns = Self::columns(&session);
        let table = cx.new(|_| {
            let mut state = DataTableState::new(columns, Vec::new())
                .sort_by("timer", true)
                .order_lock(false)
                .same_row(|a, b| a.key == b.key);
            // `sanitizePlayerListColumnVisibility({})`: group roles are off.
            state.set_hidden(COL_GROUP_ROLES, true);
            // The mutual-friends column joins the table with the scan.
            state.set_hidden(COL_MUTUAL, true);
            state
        });
        // `useMutualFriendGraphContext(.., { withCommunities: true })`, off
        // until the scan is used.
        let mutual_context = {
            let session = session.clone();
            cx.new(|cx| GraphContext::new(session, true, false, cx))
        };
        let subs = vec![
            cx.observe(&session, |page, _, cx| page.on_session(cx)),
            cx.observe(&table, |page, _, cx| {
                page.on_table(cx);
                page.sync_mutual_column(cx);
                page.sync_roles_column(cx);
                cx.notify();
            }),
            cx.observe(&mutual_context, |page, _, cx| page.rebuild(cx)),
            cx.subscribe_in(&search, window, |page, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    page.query = input.read(cx).value().to_string();
                    page.refilter(cx);
                }
            }),
        ];
        let mut page = Self {
            session,
            focus: cx.focus_handle(),
            search,
            query: String::new(),
            scope: Scope::All,
            table,
            load: Load::Idle,
            detail: String::new(),
            context: RosterContext::default(),
            players: Vec::new(),
            loaded_for: None,
            request: 0,
            log_location: None,
            log_requested: false,
            log_tail: -1,
            profiles: HashMap::new(),
            profile_requested: HashSet::new(),
            profile_queue: VecDeque::new(),
            profile_inflight: 0,
            moderation: HashMap::new(),
            moderation_for: String::new(),
            moderation_seen: Seen::new(Topic::Moderation),
            notes_seen: Seen::new(Topic::Notes),
            worlds_seen: Seen::new(Topic::Worlds),
            groups_seen: Seen::new(Topic::Groups),
            members_seen: MembersSeen::new(),
            roles_shown: false,
            bio_links: HashMap::new(),
            bio_links_for: String::new(),
            clock_now: now_ms(),
            all_rows: Vec::new(),
            shown_rows: Vec::new(),
            counts: [0; 4],
            source_len: 0,
            unavailable: false,
            parsed: Place::default(),
            location: String::new(),
            started_ms: 0.,
            world: None,
            world_for: String::new(),
            capacity: None,
            capacity_for: String::new(),
            description_open: false,
            roles: GroupRoles::default(),
            mutuals: mutuals::MutualScan::new(mutual_context),
            layout_saved: None,
            layout_requested: false,
            layout_gen: 0,
            config_seen: ConfigSeen::new(&[LAYOUT_KEY]),
            clear_search: false,
            _subs: subs,
        };
        // `usePlayerListClock`.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(CLOCK_MS))
                .await;
            let alive = this.update(cx, |page, cx| {
                page.clock_now = now_ms();
                page.rebuild(cx);
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();
        page.on_session(cx);
        page
    }

    // -------------------------------------------------------- Columns

    /// `usePlayerListColumns`.
    fn columns(session: &Entity<Session>) -> Vec<Column<Row>> {
        let text_of = |f: fn(&Row) -> String| move |r: &Row| SharedString::from(f(r));
        let by_f64 = |f: fn(&Row) -> f64| {
            move |a: &Row, b: &Row| f(a).partial_cmp(&f(b)).unwrap_or(std::cmp::Ordering::Equal)
        };
        let s_avatar = session.clone();
        let s_name = session.clone();
        let s_rank = session.clone();
        vec![
            Column::new(
                "avatar",
                ColumnLabel::Key("table.playerList.avatar"),
                72.,
                text_of(|r| r.avatar_url.clone()),
            )
            .min(72.)
            .max(72.)
            .unsortable()
            .cell(move |row, _, _, cx| cells::avatar(row, &s_avatar, cx)),
            Column::new(
                "timer",
                ColumnLabel::Key("table.playerList.timer"),
                96.,
                text_of(|r| r.timer_ms.to_string()),
            )
            .desc_first()
            .compare(by_f64(|r| r.timer_ms))
            .cell(|row, _, _, _| cells::timer(row)),
            Column::new(
                "displayName",
                ColumnLabel::Key("table.playerList.displayName"),
                280.,
                text_of(|r| r.display_name.clone()),
            )
            .always_shown()
            .primary()
            .compare(|a, b| locale_compare(&a.display_name, &b.display_name))
            .cell(move |row, _, _, cx| cells::display_name(row, &s_name, cx)),
            Column::new(
                "mutualFriends",
                ColumnLabel::Key("table.playerList.mutualFriends"),
                140.,
                text_of(|r| {
                    r.mutuals
                        .as_ref()
                        .and_then(mutuals::Mutuals::sort_count)
                        .map(|c| c.to_string())
                        .unwrap_or_default()
                }),
            )
            .always_shown()
            .desc_first()
            // `sortUndefined: 'last'`: cells without a count sort below any.
            .compare(|a, b| {
                let key = |r: &Row| {
                    r.mutuals
                        .as_ref()
                        .and_then(mutuals::Mutuals::sort_count)
                        .map_or(-1., |c| c as f64)
                };
                key(a)
                    .partial_cmp(&key(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .cell(|row, _, _, cx| cells::mutual_friends(row, cx)),
            Column::new(
                "rank",
                ColumnLabel::Key("table.playerList.rank"),
                120.,
                text_of(|r| r.trust_sort.to_string()),
            )
            .desc_first()
            .compare(by_f64(|r| r.trust_sort))
            .cell(move |row, _, _, cx| cells::rank(row, &s_rank, cx)),
            Column::new(
                "groupRoles",
                ColumnLabel::Key("table.playerList.groupRoles"),
                180.,
                text_of(|r| r.display_name.clone()),
            )
            .compare(|a, b| {
                let key = |r: &Row| group_role_order(r.group_roles.as_ref()).unwrap_or(f64::MAX);
                key(a)
                    .partial_cmp(&key(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .cell(|row, _, _, cx| cells::group_roles(row, cx)),
            Column::new(
                "status",
                ColumnLabel::Key("table.playerList.status"),
                220.,
                text_of(|r| r.status_description.clone()),
            )
            .unsortable()
            .cell(|row, _, _, cx| cells::status(row, cx)),
            Column::new(
                "icon",
                ColumnLabel::Key("table.playerList.icon"),
                160.,
                text_of(|_| String::new()),
            )
            .unsortable()
            .cell(|row, _, _, cx| cells::flags(row, cx)),
            Column::new(
                "platform",
                ColumnLabel::Key("table.playerList.platform"),
                120.,
                text_of(|r| r.platform_label.clone()),
            )
            .cell(|row, _, _, cx| cells::platform(row, cx)),
            Column::new(
                "language",
                ColumnLabel::Key("table.playerList.language"),
                176.,
                text_of(|r| {
                    r.languages
                        .iter()
                        .map(|l| l.1.as_str())
                        .collect::<Vec<_>>()
                        .join("\0")
                }),
            )
            .unsortable()
            .cell(|row, _, _, cx| cells::languages(row, cx)),
            Column::new(
                "bioLink",
                ColumnLabel::Key("table.playerList.bioLink"),
                120.,
                text_of(|r| r.bio_links.join("\0")),
            )
            .unsortable()
            .cell(|row, _, _, cx| cells::bio_links(row, cx)),
            Column::new(
                "note",
                ColumnLabel::Key("table.playerList.note"),
                180.,
                text_of(|r| r.note.clone()),
            )
            .unsortable()
            .cell(|row, _, _, _| cells::note(row)),
        ]
    }

    // -------------------------------------------------------- Runtime

    /// `usePlayerListRuntime`.
    fn runtime(&self, cx: &App) -> Runtime {
        let s = self.session.read(cx);
        let current_location = s.current_location.trim();
        let user_location = s
            .current_user
            .get("location")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        Runtime {
            game_running: s.game_running,
            user_id: s.user_id.to_string(),
            endpoint: s.endpoint.clone(),
            current_user: s.current_user.clone(),
            current_location: if current_location.is_empty() {
                user_location
            } else {
                current_location.to_string()
            },
            started_ms: s.status.location_started_ms,
            tail: s.status.last_game_log_ms,
        }
    }

    /// Everything the session drives: the layout read, the log location,
    /// the roster, the world, the moderation, then the rows.
    fn on_session(&mut self, cx: &mut Context<Self>) {
        if !self.session.read(cx).ready() {
            return;
        }
        if !self.layout_requested {
            self.read_layout(cx);
        }
        let rt = self.runtime(cx);

        if self.follow_account(&rt.user_id, cx) {
            self.profiles.clear();
            self.profile_requested.clear();
            self.profile_queue.clear();
            self.roles.context.clear();
            self.roles.options_for.clear();
            self.roles.members.clear();
            self.roles.members_requested.clear();
            self.roles.queue.clear();
        }

        // `usePlayerListLogLocation`.
        if rt.tail as i64 != self.log_tail {
            self.log_tail = rt.tail as i64;
            self.log_requested = false;
        }
        if !rt.current_location.is_empty() || !rt.game_running {
            self.log_location = None;
            self.log_requested = false;
        } else if self.log_location.is_none() && !self.log_requested {
            self.log_requested = true;
            self.load_log_location(cx);
        }
        let location = if rt.current_location.is_empty() {
            self.log_location
                .as_ref()
                .map(|l| l.location.clone())
                .unwrap_or_default()
        } else {
            rt.current_location.clone()
        };
        let started_ms = if rt.started_ms > 0. {
            rt.started_ms
        } else {
            self.log_location
                .as_ref()
                .map_or(0., |l| parse_ms(&l.created_at))
        };
        self.location = location.clone();
        self.started_ms = started_ms;

        let key = LoadKey {
            running: rt.game_running,
            location,
            started: started_ms as i64,
            tail: rt.tail as i64,
            user: rt.user_id.clone(),
        };
        if self.loaded_for.as_ref() != Some(&key) {
            let new_location = self.loaded_for.as_ref().map(|k| &k.location) != Some(&key.location);
            self.loaded_for = Some(key);
            if new_location {
                // `usePlayerListTableSection`'s `filterContextKey` reset.
                self.reset_filters(cx);
            }
            self.reload_roster(&rt, cx);
        }
        self.load_moderation(&rt, cx);
        self.load_bio_links(&rt, cx);
        self.ensure_header(&rt, cx);
        self.rebuild(cx);
    }

    /// `setQuery('')` and `setFilterScope('all')` for a new location.
    fn reset_filters(&mut self, cx: &mut Context<Self>) {
        // The scan of the room that was left is dropped.
        self.stop_mutual_scan(cx);
        self.scope = Scope::All;
        self.query.clear();
        self.clear_search = true;
        self.profile_requested.clear();
        cx.notify();
    }

    /// `logWatcherGetCurrentLocation`.
    fn load_log_location(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let snapshot = backend
                .call(|h| {
                    h.current_log_location_snapshot().map(|l| LogLocation {
                        location: l.location,
                        created_at: l.created_at,
                        world_name: l.world_name,
                    })
                })
                .await
                .flatten()
                .filter(|l| is_live_location(&l.location));
            let _ = this.update(cx, |page, cx| {
                if snapshot.as_ref().map(|l| &l.location)
                    != page.log_location.as_ref().map(|l| &l.location)
                {
                    page.log_location = snapshot;
                    page.on_session(cx);
                }
            });
        })
        .detach();
    }

    // -------------------------------------------------------- Roster

    /// `useCurrentInstanceRoster`'s effect.
    fn reload_roster(&mut self, rt: &Runtime, cx: &mut Context<Self>) {
        self.request += 1;
        let request = self.request;
        let location = self
            .loaded_for
            .as_ref()
            .map(|k| k.location.clone())
            .unwrap_or_default();
        let empty = |page: &mut Self, location: &str, detail: &str| {
            page.load = Load::Idle;
            page.detail = detail.to_string();
            page.context = RosterContext {
                location: location.to_string(),
                ..RosterContext::default()
            };
            page.players.clear();
        };
        if !rt.game_running {
            empty(self, &location, "");
            return;
        }
        if location.is_empty() {
            empty(self, "", "Waiting for the current runtime location.");
            return;
        }
        if location == "traveling" {
            empty(self, "traveling", "");
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        if !(self.load == Load::Ready && self.context.location == location) {
            self.load = Load::Running;
            self.detail.clear();
        }
        let (user_id, user_name) = (rt.user_id.clone(), current_name(&rt.current_user));
        let started = self.started_ms;
        let requested = location.clone();
        cx.spawn(async move |this, cx| {
            let snapshot = backend
                .call(move |h| {
                    let out = h.current_player_list_snapshot(&requested);
                    let context = RosterContext {
                        created_at: out.context.created_at,
                        group_name: out.context.group_name,
                        location: out.context.location,
                        player_count: out.context.player_count.unwrap_or(0),
                        player_facts_known: out.context.player_facts_known,
                        world_id: out.context.world_id,
                        world_name: out.context.world_name,
                    };
                    let players: Vec<Player> = out
                        .players
                        .into_iter()
                        .map(|p| Player {
                            id: p.id,
                            user_id: p.user_id,
                            display_name: p.display_name,
                            joined_at_ms: p.joined_at_ms as f64,
                            is_master: false,
                            is_moderator: false,
                        })
                        .collect();
                    (context, players)
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                match snapshot {
                    None => {
                        page.players.clear();
                        page.load = Load::Error;
                        page.detail =
                            "Failed to reconstruct current players for the current instance."
                                .into();
                    }
                    Some((mut context, mut players)) => {
                        sort_players(&mut players);
                        let roster_location = if context.location.is_empty() {
                            location.clone()
                        } else {
                            context.location.clone()
                        };
                        let place = Place::parse(&roster_location);
                        if context.player_facts_known == Some(true) && place.is_real_instance {
                            let joined = if context.created_at.is_empty() && started > 0. {
                                started.to_string()
                            } else {
                                context.created_at.clone()
                            };
                            players = decorate_current_user(players, &user_name, &user_id, &joined);
                        }
                        context.player_count = if players.is_empty() {
                            context.player_count
                        } else {
                            players.len() as i64
                        };
                        if let Some(log) = &page.log_location {
                            if log.location == context.location {
                                if context.created_at.is_empty() {
                                    context.created_at = log.created_at.clone();
                                }
                                if context.world_name.is_empty() {
                                    context.world_name = log.world_name.clone();
                                }
                            }
                        }
                        page.context = context;
                        page.players = players;
                        page.prune_profiles();
                        page.load = Load::Ready;
                        page.detail = if page.context.player_facts_known == Some(true) {
                            "Current instance roster is ready.".into()
                        } else {
                            "Waiting for current game-log player events.".into()
                        };
                    }
                }
                let rt = page.runtime(cx);
                page.ensure_header(&rt, cx);
                page.rebuild(cx);
            });
        })
        .detach();
        self.rebuild(cx);
    }

    /// `usePlayerListModeration`: the local blocks and mutes.
    fn load_moderation(&mut self, rt: &Runtime, cx: &mut Context<Self>) {
        if rt.user_id.is_empty() {
            self.moderation.clear();
            self.moderation_for.clear();
            return;
        }
        let key = format!("{}|{}", rt.user_id, self.request);
        if self.moderation_for == key {
            return;
        }
        self.moderation_for = key;
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let owner = rt.user_id.clone();
        cx.spawn(async move |this, cx| {
            let rows = backend
                .call(move |h| {
                    h.local_data()
                        .local_moderation_list(vrcx_0_core::OwnerId::new(owner))
                        .ok()
                })
                .await
                .flatten()
                .unwrap_or_default();
            let map: HashMap<String, (bool, bool)> = rows
                .into_iter()
                .filter(|r| !r.user_id.trim().is_empty())
                .map(|r| (r.user_id.trim().to_string(), (r.block, r.mute)))
                .collect();
            let _ = this.update(cx, |page, cx| {
                if page.moderation != map {
                    page.moderation = map;
                    page.rebuild(cx);
                }
            });
        })
        .detach();
    }

    /// `usePlayerListProfileData`'s `bioLinksByUserId`. The WebView reads
    /// them again on each visit; this page stays alive, so each new roster
    /// load reads them again.
    fn load_bio_links(&mut self, rt: &Runtime, cx: &mut Context<Self>) {
        if rt.user_id.is_empty() {
            self.bio_links.clear();
            self.bio_links_for.clear();
            return;
        }
        let key = format!("{}|{}", rt.user_id, self.request);
        if self.bio_links_for == key {
            return;
        }
        self.bio_links_for = key;
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let owner = rt.user_id.clone();
        let user = owner.clone();
        cx.spawn(async move |this, cx| {
            let rows = backend
                .call(move |h| {
                    h.local_data()
                        .profile_bio_list(vrcx_0_core::OwnerId::new(owner))
                        .ok()
                })
                .await
                .flatten();
            let Some(rows) = rows else {
                return;
            };
            let map: HashMap<String, Vec<String>> =
                rows.into_iter().map(|r| (r.user_id, r.bio_links)).collect();
            let _ = this.update(cx, |page, cx| {
                let current = page.bio_links_for.split('|').next() == Some(user.as_str());
                if current && page.bio_links != map {
                    page.bio_links = map;
                    page.rebuild(cx);
                }
            });
        })
        .detach();
    }

    // -------------------------------------------------------- Header

    /// The roster's location, or the page's own while the roster has none.
    fn place_location(&self) -> &str {
        if self.context.location.is_empty() {
            &self.location
        } else {
            &self.context.location
        }
    }

    /// `PlayerListWorldHeader`'s two fetches: the world's profile and the
    /// instance's capacity.
    fn ensure_header(&mut self, rt: &Runtime, cx: &mut Context<Self>) {
        let place = Place::parse(self.place_location());
        let world_id = if place.world_id.is_empty() {
            self.context.world_id.clone()
        } else {
            place.world_id.clone()
        };
        let backend = self.session.read(cx).backend.clone();
        if !rt.game_running || world_id.is_empty() {
            self.world = None;
            self.world_for.clear();
        } else if self.world_for != world_id {
            self.world = None;
            self.world_for = world_id.clone();
            self.description_open = false;
            if let Some(backend) = backend.clone() {
                let id = world_id.clone();
                cx.spawn(async move |this, cx| {
                    let target = id.clone();
                    let world = backend
                        .call_async(move |h| async move {
                            let input = vrcx_0_runtime_host_desktop::local_data::WorldGetInput {
                                world_id: id,
                                force: false,
                                full: true,
                            };
                            let response = h.local_data().world_get(input).await.ok()?;
                            if !(200..300).contains(&response.status) {
                                return None;
                            }
                            serde_json::from_str::<Value>(&response.data)
                                .ok()
                                .filter(Value::is_object)
                        })
                        .await
                        .flatten();
                    let _ = this.update(cx, |page, cx| {
                        if page.world_for == target {
                            page.world = world;
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
        let capacity_key = if rt.game_running && place.is_real_instance && !world_id.is_empty() {
            format!("{world_id}:{}", place.instance_id)
        } else {
            String::new()
        };
        if self.capacity_for != capacity_key {
            self.capacity = None;
            self.capacity_for = capacity_key.clone();
            if let (false, Some(backend)) = (capacity_key.is_empty(), backend) {
                let instance = place.instance_id;
                cx.spawn(async move |this, cx| {
                    let (world, key) = (world_id, capacity_key);
                    let json = backend
                        .call_async(move |h| async move {
                            h.vrchat_remote()
                                .instance_get(world, instance)
                                .await
                                .ok()
                                .filter(|r| (200..300).contains(&r.status))
                                .and_then(|r| serde_json::from_str::<Value>(&r.data).ok())
                        })
                        .await
                        .flatten();
                    let _ = this.update(cx, |page, cx| {
                        if page.capacity_for == key {
                            page.capacity = json.as_ref().and_then(instance_capacity);
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
    }

    // -------------------------------------------------------- Rows

    /// `usePlayerListSourceRows`, `usePlayerListViewData` and the group
    /// roles: the rows the table shows.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let rt = self.runtime(cx);
        let players = build_source_rows(&SourceInput {
            players: &self.players,
            context: &self.context,
            game_running: rt.game_running,
            current_user_id: &rt.user_id,
            current_user: &rt.current_user,
            current_location: &self.location,
            started_ms: self.started_ms,
        });
        self.source_len = players.len();
        let mut rows = {
            let s = self.session.read(cx);
            enrich(
                &players,
                &EnrichInput {
                    clock_now: self.clock_now,
                    current_user_id: &rt.user_id,
                    current_user: &rt.current_user,
                    roster: &s.roster,
                    favorite_group_items: &s.favorite_group_items,
                    endpoint: &rt.endpoint,
                    profiles: &self.profiles,
                    moderation: &self.moderation,
                    bio_links: &self.bio_links,
                },
            )
        };
        if !rt.game_running {
            rows.clear();
        }
        self.parsed = Place::parse(self.place_location());
        self.unavailable = rt.game_running
            && self.load == Load::Ready
            && self.context.player_facts_known != Some(true)
            && players.is_empty()
            && !self.parsed.is_traveling
            && !self.parsed.is_offline;
        self.request_profiles(&players, &rt, cx);
        self.apply_group_roles(&mut rows, &rt, cx);
        self.apply_mutuals(&mut rows, cx);
        self.counts = count_scopes(&rows);
        self.all_rows = rows;
        self.refilter(cx);
    }

    /// `filterPlayerListRows` over the enriched rows.
    fn refilter(&mut self, cx: &mut Context<Self>) {
        let visible = filter_rows(&self.all_rows, &self.query, self.scope);
        if visible != self.shown_rows {
            self.shown_rows = visible.clone();
            self.table.update(cx, |table, cx| {
                table.set_rows(visible);
                cx.notify();
            });
        }
        cx.notify();
    }

    /// Keeps the fetched profiles from growing with every player met all
    /// night: past [`PROFILE_KEEP`] only the current players' stay (the
    /// others are fetched again if they come back).
    fn prune_profiles(&mut self) {
        if self.profiles.len() <= PROFILE_KEEP {
            return;
        }
        let here: HashSet<&str> = self.players.iter().map(|p| p.user_id.trim()).collect();
        self.profiles.retain(|id, _| here.contains(id.as_str()));
        self.profile_requested
            .retain(|id| here.contains(id.as_str()));
    }

    /// `usePlayerListProfileData`: each player's profile, three at a time.
    fn request_profiles(&mut self, players: &[Player], rt: &Runtime, cx: &mut Context<Self>) {
        for player in players {
            let id = player.user_id.trim();
            if id.is_empty()
                || !id.starts_with("usr_")
                || id == rt.user_id
                || !self.profile_requested.insert(id.to_string())
            {
                continue;
            }
            self.profile_queue.push_back(id.to_string());
        }
        self.pump_profiles(cx);
    }

    fn pump_profiles(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        while self.profile_inflight < PARALLEL {
            let Some(id) = self.profile_queue.pop_front() else {
                break;
            };
            self.profile_inflight += 1;
            let is_friend = self.session.read(cx).roster.friends.contains_key(&id);
            let backend = backend.clone();
            cx.spawn(async move |this, cx| {
                let target = id.clone();
                let profile = backend
                    .call_async(move |h| async move {
                        h.get_user_via_cache(id, false, false, Some(is_friend))
                            .await
                            .ok()
                            .filter(|r| (200..300).contains(&r.status))
                            .and_then(|r| serde_json::from_str::<Value>(&r.data).ok())
                            .filter(Value::is_object)
                    })
                    .await
                    .flatten();
                let _ = this.update(cx, |page, cx| {
                    page.profile_inflight = page.profile_inflight.saturating_sub(1);
                    if let Some(profile) = profile {
                        page.profiles.insert(target, profile);
                        page.rebuild(cx);
                    }
                    page.pump_profiles(cx);
                });
            })
            .detach();
        }
    }

    // -------------------------------------------------------- Group roles

    fn group_roles_visible(&self, cx: &App) -> bool {
        !self.table.read(cx).is_hidden(COL_GROUP_ROLES)
    }

    /// Turning the group roles column on reads the roles at once.
    fn sync_roles_column(&mut self, cx: &mut Context<Self>) {
        let shown = self.group_roles_visible(cx);
        if std::mem::replace(&mut self.roles_shown, shown) != shown && shown {
            self.rebuild(cx);
        }
    }

    /// Reloads what another screen changed since the page was last drawn;
    /// what is shown stays until the new data arrives.
    fn reload_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let notes = self.notes_seen.changed();
        let groups = self.groups_seen.changed();
        if self.worlds_seen.changed() {
            self.world_for.clear();
            let rt = self.runtime(cx);
            let (world, open) = (self.world.clone(), self.description_open);
            self.ensure_header(&rt, cx);
            if rt.game_running && self.world.is_none() {
                self.world = world;
                self.description_open = open;
            }
        }
        if notes {
            // The edited user's profile is no longer cached; the rest are
            // answered from the cache.
            self.profile_requested.clear();
            self.profile_queue.clear();
        }
        if groups {
            let members = self.members_seen.take();
            self.roles.groups_changed(members);
        }
        if notes || groups {
            cx.defer_in(window, |page, _, cx| page.rebuild(cx));
        }
    }

    /// `usePlayerListGroupRoles`: the selected group (`auto` is the
    /// instance's own group), its roles and each player's role ids.
    fn apply_group_roles(&mut self, rows: &mut [Row], rt: &Runtime, cx: &mut Context<Self>) {
        let context = format!("{}|{}|{}", rt.user_id, rt.endpoint, self.location);
        if self.roles.context != context {
            self.roles.context = context;
            self.roles.selection = "auto".into();
        }
        if self.roles.selection.is_empty() {
            self.roles.selection = "auto".into();
        }
        let enabled = rt.game_running && self.group_roles_visible(cx);
        let group_id = self.group_id();
        if !enabled || rt.user_id.is_empty() || group_id.is_empty() {
            return;
        }
        if self.roles.options_for != rt.user_id {
            self.roles.options_for = rt.user_id.clone();
            self.load_group_options(&rt.user_id, cx);
        }
        if self.roles.roster_requested.insert(group_id.clone()) {
            self.load_group_roster(&group_id, cx);
        }
        if let Some(roster) = self.roles.rosters.get(&group_id) {
            for row in rows.iter_mut() {
                if row.user_id.is_empty() {
                    continue;
                }
                let key = (group_id.clone(), row.user_id.clone());
                if self.roles.members_requested.insert(key.clone()) {
                    self.roles.queue.push_back(key.clone());
                }
                let ids = self.roles.members.get(&key).and_then(|v| v.as_deref());
                row.group_roles = group_roles(roster, ids, &row.user_id);
            }
            self.pump_members(cx);
        }
    }

    /// `groupId`: the selection, or the instance's group for `auto`.
    fn group_id(&self) -> String {
        if self.roles.selection == "auto" || self.roles.selection.is_empty() {
            Place::parse(&self.location).group_id
        } else {
            self.roles.selection.clone()
        }
    }

    /// `groupProfileRepository.getGroupProfile({ includeRoles: true })`.
    fn load_group_roster(&mut self, group_id: &str, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let id = group_id.to_string();
        cx.spawn(async move |this, cx| {
            let target = id.clone();
            let group = backend
                .call_async(move |h| async move {
                    h.groups()
                        .get(VrchatGroupProfileInput {
                            group_id: id,
                            include_roles: true,
                        })
                        .await
                        .ok()
                        .filter(|r| (200..300).contains(&r.status))
                        .and_then(|r| serde_json::from_str::<Value>(&r.data).ok())
                        .filter(Value::is_object)
                })
                .await
                .flatten();
            let _ = this.update(cx, |page, cx| {
                if let Some(group) = group {
                    page.roles
                        .rosters
                        .insert(target.clone(), group_roster(&group));
                    page.roles.profiles.insert(target, group);
                    page.rebuild(cx);
                }
            });
        })
        .detach();
    }

    /// `appVrchatGroupMemberRoleIdsGet` for each player, three at a time.
    fn pump_members(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        while self.roles.inflight < PARALLEL {
            let Some((group, user)) = self.roles.queue.pop_front() else {
                break;
            };
            self.roles.inflight += 1;
            let change = self.roles.change_of(&(group.clone(), user.clone()));
            let backend = backend.clone();
            cx.spawn(async move |this, cx| {
                let key = (group.clone(), user.clone());
                let ids = backend
                    .call_async(move |h| async move {
                        h.groups()
                            .member_role_ids(VrchatGroupUserInput {
                                group_id: group,
                                user_id: user,
                            })
                            .await
                            .ok()
                            .flatten()
                    })
                    .await
                    .flatten();
                let _ = this.update(cx, |page, cx| {
                    page.roles.inflight = page.roles.inflight.saturating_sub(1);
                    // A lookup that failed stays unknown (no retry).
                    if page.roles.change_of(&key) == change {
                        page.roles.members.insert(key, ids);
                    }
                    page.rebuild(cx);
                });
            })
            .detach();
        }
    }

    /// `PlayerListGroupCombobox`'s `getUserGroups`.
    fn load_group_options(&mut self, user_id: &str, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let user = user_id.to_string();
        cx.spawn(async move |this, cx| {
            let groups = backend
                .call_async(move |h| async move {
                    h.groups()
                        .user_groups(VrchatGroupUserGroupsInput { user_id: user })
                        .await
                        .ok()
                        .filter(|r| (200..300).contains(&r.status))
                        .and_then(|r| serde_json::from_str::<Value>(&r.data).ok())
                })
                .await
                .flatten();
            let _ = this.update(cx, |page, cx| {
                let text = |g: &Value, k: &str| {
                    g.get(k)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string()
                };
                let mut options: Vec<(String, String, String)> = groups
                    .as_ref()
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter(|g| g.is_object() && !text(g, "id").is_empty())
                            .map(|g| {
                                let id = text(g, "id");
                                let name = text(g, "name");
                                (
                                    id.clone(),
                                    if name.is_empty() { id } else { name },
                                    text(g, "iconUrl"),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                options.sort_by(|a, b| locale_compare(&a.1, &b.1));
                page.roles.options = options;
                cx.notify();
            });
        })
        .detach();
    }

    /// `refresh`: forgets the group's roster and members.
    fn refresh_group(&mut self, cx: &mut Context<Self>) {
        let group_id = self.group_id();
        self.roles.rosters.remove(&group_id);
        self.roles.profiles.remove(&group_id);
        self.roles.roster_requested.remove(&group_id);
        self.roles.members.retain(|(g, _), _| *g != group_id);
        self.roles.members_requested.retain(|(g, _)| *g != group_id);
        self.roles.queue.retain(|(g, _)| *g != group_id);
        self.rebuild(cx);
    }

    fn select_group(&mut self, value: &str, cx: &mut Context<Self>) {
        self.roles.selection = value.to_string();
        self.rebuild(cx);
    }

    // -------------------------------------------------------- Layout

    /// The saved layout (`readPersistedPlayerListState`), applied once.
    fn read_layout(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.layout_requested = true;
        cx.spawn(async move |this, cx| {
            let values = backend
                .call(|h| h.local_data().config_list_values())
                .await
                .and_then(Result::ok)
                .unwrap_or_default();
            let key = resolve_config_key(LAYOUT_KEY);
            let saved: Option<Value> = values
                .iter()
                .find(|e| e.key == key)
                .and_then(|e| serde_json::from_str(&e.value).ok());
            let _ = this.update(cx, |page, cx| {
                page.apply_layout(saved.as_ref(), cx);
            });
        })
        .detach();
    }

    /// `sanitizePlayerListSorting`, `...ColumnVisibility` and the sizes.
    fn apply_layout(&mut self, saved: Option<&Value>, cx: &mut Context<Self>) {
        let saved = saved.cloned().unwrap_or(Value::Null);
        let hidden: Vec<String> = match saved.get("hidden").and_then(Value::as_array) {
            Some(list) => list
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
            None => vec!["groupRoles".into()],
        };
        let sort = saved
            .get("sorting")
            .and_then(Value::as_array)
            .and_then(|list| {
                list.iter().find_map(|entry| {
                    let id = entry.get("id")?.as_str()?;
                    let desc = entry.get("desc").and_then(Value::as_bool).unwrap_or(false);
                    SORTABLE.contains(&id).then(|| (id.to_string(), desc))
                })
            })
            .unwrap_or_else(|| ("timer".into(), true));
        let locked = saved
            .get("columnOrderLocked")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let widths = saved.get("widths").and_then(Value::as_object);
        self.table.update(cx, |table, cx| {
            for c in 0..COLUMN_COUNT {
                let id = column_id(c);
                table.set_hidden(c, hidden.iter().any(|h| h == id));
                if let Some(width) = widths
                    .and_then(|w| w.get(id))
                    .and_then(Value::as_f64)
                    .filter(|w| w.is_finite() && *w > 0.)
                {
                    table.set_width(c, width as f32);
                }
            }
            if let Some(c) = (0..COLUMN_COUNT).find(|c| column_id(*c) == sort.0) {
                table.set_sort(c, Some(if sort.1 { Sort::Desc } else { Sort::Asc }));
            }
            table.set_order_locked(locked);
            // `sanitizeTableColumnOrder`: the known ids, in the stored order.
            let order: Vec<&str> = saved
                .get("columnOrder")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .filter(|id| (0..COLUMN_COUNT).any(|c| column_id(c) == *id))
                        .collect()
                })
                .unwrap_or_default();
            if !order.is_empty() {
                table.set_column_order(&order);
            }
            cx.notify();
        });
        self.layout_saved = Some(self.layout_now(cx));
        self.on_session(cx);
    }

    fn layout_now(&self, cx: &App) -> Layout {
        let table = self.table.read(cx);
        Layout {
            sort: table
                .sorting()
                .map(|(id, sort)| (id.to_string(), sort == Sort::Desc)),
            // The mutual-friends column follows the scan, not the saved layout
            // (`sanitizePlayerListColumnVisibility` skips it).
            hidden: (0..COLUMN_COUNT)
                .map(|c| c != COL_MUTUAL && table.is_hidden(c))
                .collect(),
            widths: (0..COLUMN_COUNT).map(|c| table.width(c)).collect(),
            locked: table.order_locked(),
            order: table
                .column_order_ids()
                .iter()
                .map(ToString::to_string)
                .collect(),
        }
    }

    /// Saves the table's layout, a moment after it stops changing.
    fn on_table(&mut self, cx: &mut Context<Self>) {
        let Some(saved) = &self.layout_saved else {
            return;
        };
        let now = self.layout_now(cx);
        if *saved == now {
            return;
        }
        self.layout_saved = Some(now.clone());
        self.layout_gen += 1;
        let generation = self.layout_gen;
        let session = self.session.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            if !this
                .update(cx, |page, _| page.layout_gen == generation)
                .unwrap_or(false)
            {
                return;
            }
            let widths: serde_json::Map<String, Value> = (0..COLUMN_COUNT)
                .map(|c| (column_id(c).to_string(), Value::from(now.widths[c] as f64)))
                .collect();
            let hidden: Vec<&str> = (0..COLUMN_COUNT)
                .filter(|c| now.hidden[*c])
                .map(column_id)
                .collect();
            let sorting: Vec<Value> = now
                .sort
                .iter()
                .map(|(id, desc)| serde_json::json!({ "id": id, "desc": desc }))
                .collect();
            let json = serde_json::json!({
                "sorting": sorting,
                "hidden": hidden,
                "widths": widths,
                "columnOrderLocked": now.locked,
                "columnOrder": now.order,
            })
            .to_string();
            session.update(cx, |s, cx| s.set_config(vec![(LAYOUT_KEY, json)], cx));
            let _ = this.update(cx, |page, _| page.config_seen.mark());
        })
        .detach();
    }

    // -------------------------------------------------------- Actions

    /// `usePlayerListActions.openPlayerRow`.
    fn open_player(session: &Entity<Session>, row: &Row, window: &mut Window, cx: &mut App) {
        let name = row.display_name.trim().to_string();
        if !row.user_id.is_empty() {
            actions::open_user((row.user_id.clone(), name), window, cx);
            return;
        }
        if name.is_empty() || name.starts_with("ID:") {
            return;
        }
        // `resolveUserByDisplayName`: the current user, then the friends.
        let lower = name.to_lowercase();
        let found = {
            let s = session.read(cx);
            if current_name(&s.current_user).to_lowercase() == lower {
                Some(s.user_id.to_string())
            } else {
                s.roster
                    .friends
                    .values()
                    .find(|f| f.display_name.to_lowercase() == lower)
                    .map(|f| f.id.clone())
            }
        };
        match found.filter(|id| !id.is_empty()) {
            Some(id) => actions::open_user((id, name), window, cx),
            None => toast(
                ToastKind::Info,
                t(
                    "view.player_list.empty.no_user_id_was_found_for_this_player_row",
                    cx,
                ),
                cx,
            ),
        }
    }

    // -------------------------------------------------------- Render

    /// `resolvePlayerListEmptyCopy`.
    fn empty_copy(&self, game_running: bool, cx: &App) -> (SharedString, SharedString) {
        if !game_running {
            return (
                t("status_bar.game_stopped", cx),
                t(
                    "view.player_list.empty.start_vrchat_and_let_vrcx_receive_game_log_events_before_this_page_can_rebuild_the_current_instance",
                    cx,
                ),
            );
        }
        if self.unavailable {
            return (
                t("view.dashboard.error.current_players_are_not_available_yet", cx),
                t(
                    "view.player_list.empty.stay_in_the_instance_until_local_join_leave_events_are_recorded",
                    cx,
                ),
            );
        }
        if self.parsed.is_traveling {
            return (
                t(
                    "view.player_list.empty.currently_traveling_between_instances",
                    cx,
                ),
                t(
                    "view.player_list.empty.current_players_follow_live_instance_locations",
                    cx,
                ),
            );
        }
        if self.parsed.is_offline {
            return (
                t("view.player_list.empty.no_current_instance_detected", cx),
                t(
                    "view.player_list.empty.local_join_leave_history_has_no_current_players",
                    cx,
                ),
            );
        }
        (
            t(
                "view.player_list.empty.no_players_reconstructed_for_this_instance_yet",
                cx,
            ),
            t(
                "view.player_list.empty.local_join_leave_history_has_no_current_players",
                cx,
            ),
        )
    }

    /// `PlayerListToolbar`.
    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.entity().downgrade();
        let labels = [
            t("view.player_list.label.all", cx),
            t("view.player_list.label.friends", cx),
            t("view.player_list.label.favorites", cx),
            t("view.player_list.label.restricted", cx),
        ];
        let options: Vec<SegmentOption> = SCOPES
            .iter()
            .enumerate()
            .map(|(i, scope)| {
                SegmentOption::new(labels[i].clone())
                    .count(self.counts[i])
                    .dimmed(*scope != Scope::All && self.counts[i] == 0)
            })
            .collect();
        let selected = SCOPES.iter().position(|s| *s == self.scope).unwrap_or(0);
        let tabs = toolbar_tabs("player-list-scope", &options, selected, move |ix, _, cx| {
            let _ = page.update(cx, |page, cx| {
                page.scope = SCOPES[ix.min(SCOPES.len() - 1)];
                page.refilter(cx);
            });
        });
        let columns = table_column_visibility_menu("player-list-columns", &self.table, cx);
        page_toolbar()
            .child(
                page_toolbar_row()
                    .child(toolbar_views().child(tabs))
                    .child(
                        div()
                            .flex_none()
                            .child(ToolbarSearch::new("player-list-search", &self.search)),
                    )
                    .child(
                        toolbar_actions()
                            .child(self.mutual_scan_strip(cx))
                            .children(self.group_selector(cx))
                            .children(columns),
                    ),
            )
            .into_any_element()
    }

    /// `PlayerListGroupSelector`: the group-roles toggle and, while it is
    /// on, the group picker and a refresh button.
    fn group_selector(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let active = self.group_roles_visible(cx);
        let table = self.table.clone();
        let toggle = toolbar_icon_button(
            "player-list-group-roles",
            "shield-user",
            t("table.playerList.groupRoles", cx),
            active,
            false,
            false,
            move |_, _, cx| {
                table.update(cx, |table, cx| {
                    table.set_hidden(COL_GROUP_ROLES, active);
                    cx.notify();
                });
            },
        )
        .into_any_element();
        let mut out = vec![toggle];
        if !active {
            return out;
        }
        let page = cx.entity().downgrade();
        let group_id = self.group_id();
        let p = theme(cx).palette().clone();
        let instance_group = Place::parse(&self.location).group_id;
        let name_of = |id: &str| -> String {
            self.roles
                .profiles
                .get(id)
                .and_then(|g| g.get("name").and_then(Value::as_str))
                .map(str::to_string)
                .or_else(|| {
                    self.roles
                        .options
                        .iter()
                        .find(|o| o.0 == id)
                        .map(|o| o.1.clone())
                })
                .unwrap_or_else(|| id.to_string())
        };
        let auto_label = t("view.player_list.group_roles.automatic", cx).to_string();
        let current_label = if self.roles.selection == "auto" {
            if instance_group.is_empty() {
                auto_label.clone()
            } else {
                name_of(&instance_group)
            }
        } else {
            name_of(&self.roles.selection)
        };
        let trigger = Button::new("player-list-group-trigger", current_label)
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .icon_end("chevrons-up-down");
        let mut menu = DropdownMenu::new("player-list-group-menu", trigger)
            .align(Align::End)
            .width(288.)
            .max_height(384.);
        let mut choices: Vec<(String, String)> = vec![("auto".into(), auto_label)];
        choices.extend(
            self.roles
                .options
                .iter()
                .map(|o| (o.0.clone(), o.1.clone())),
        );
        if !self.roles.selection.is_empty()
            && self.roles.selection != "auto"
            && !choices.iter().any(|c| c.0 == self.roles.selection)
        {
            choices.push((self.roles.selection.clone(), self.roles.selection.clone()));
        }
        for (id, label) in choices {
            let page = page.clone();
            let picked = id.clone();
            menu = menu.entry(
                MenuItem::new(label)
                    .checked(self.roles.selection == id)
                    .on_select(move |_, cx| {
                        let _ = page.update(cx, |page, cx| page.select_group(&picked, cx));
                    }),
            );
        }
        let icon_url = self
            .roles
            .profiles
            .get(&group_id)
            .and_then(|g| g.get("iconUrl").and_then(Value::as_str))
            .map(|u| crate::entity::user::image_url(u, 128, &self.session.read(cx).endpoint))
            .unwrap_or_default();
        out.push(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .when(!icon_url.is_empty(), |el| {
                    el.child(
                        div()
                            .size(px(20.))
                            .flex_none()
                            .rounded(px(4.))
                            .overflow_hidden()
                            .bg(p.get("muted"))
                            .child(RemoteImage::new(icon_url).size_hint(20.).rounded(4.)),
                    )
                })
                .child(menu)
                .when(!group_id.is_empty(), |el| {
                    let page = page.clone();
                    el.child(toolbar_icon_button(
                        "player-list-group-refresh",
                        "refresh-cw",
                        t("view.player_list.group_roles.refresh", cx),
                        false,
                        false,
                        false,
                        move |_, _, cx| {
                            let _ = page.update(cx, |page, cx| page.refresh_group(cx));
                        },
                    ))
                })
                .into_any_element(),
        );
        out
    }

    /// `PlayerListTableSection`'s body.
    fn body(&self, game_running: bool, cx: &mut Context<Self>) -> AnyElement {
        if self.load == Load::Running && self.source_len == 0 {
            return loading_state(
                "player-list-loading",
                t(
                    "view.player_list.label.rebuilding_the_current_instance_roster_from_game_log_history",
                    cx,
                ),
                EmptyVariant::Bare,
                cx,
            )
            .into_any_element();
        }
        if self.load == Load::Error {
            return Empty::new(t(
                "view.player_list.error.current_players_failed_to_load",
                cx,
            ))
            .icon("gamepad-2")
            .description(user_facing_error(
                &self.detail,
                "Current players could not be rebuilt for the current instance.",
            ))
            .into_any_element();
        }
        if self.all_rows.is_empty() {
            let (title, description) = self.empty_copy(game_running, cx);
            return div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(
                    Empty::new(title)
                        .icon("gamepad-2")
                        .description(description)
                        .size_full(),
                )
                .into_any_element();
        }
        let session = self.session.clone();
        let striped = self.session.read(cx).pref_bool("dataTableStriped", false);
        let table = DataTable::new("player-list-table", &self.table)
            .virtualized()
            .unpaginated()
            .striped(striped)
            .empty_text(t("common.no_matching_records", cx))
            .on_row_click(move |row, window, cx| Self::open_player(&session, row, window, cx))
            .page_keys_scope(&self.focus)
            .size_full();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(self.toolbar(cx))
            .child(div().flex_1().min_h_0().child(table))
            .into_any_element()
    }
}

impl Render for PlayerListPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.clear_search) {
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.reload_changed(window, cx);
        if self.layout_saved.is_some() && self.config_seen.changed() {
            self.read_layout(cx);
        }
        let rt = self.runtime(cx);
        if self.moderation_seen.changed() {
            self.moderation_for.clear();
            self.load_moderation(&rt, cx);
        }
        let page = cx.entity().downgrade();
        let header = world_header(
            HeaderInput {
                session: &self.session,
                context: &self.context,
                location: &self.location,
                game_running: rt.game_running,
                player_count: if rt.game_running {
                    if self.all_rows.is_empty() {
                        self.context.player_count.max(0) as usize
                    } else {
                        self.all_rows.len()
                    }
                } else {
                    0
                },
                started_ms: self.started_ms,
                clock_now: self.clock_now,
                world: self.world.as_ref(),
                capacity: self.capacity,
                description_open: self.description_open,
                on_toggle_description: Rc::new(move |_, cx| {
                    let _ = page.update(cx, |page, cx| {
                        page.description_open = !page.description_open;
                        cx.notify();
                    });
                }),
            },
            window,
            cx,
        );
        let body = self.body(rt.game_running, cx);
        page_scaffold(false)
            .track_focus(&self.focus)
            .children(header)
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_change_keeps_the_role_ids_already_read() {
        let key = ("grp_1".to_string(), "usr_1".to_string());
        let mut roles = GroupRoles::default();
        roles.roster_requested.insert(key.0.clone());
        roles.members_requested.insert(key.clone());
        roles.members.insert(key.clone(), None);
        roles.groups_changed(Vec::new());
        assert!(roles.roster_requested.is_empty());
        assert!(roles.members_requested.contains(&key));
        assert!(roles.members.contains_key(&key));
    }

    #[test]
    fn a_changed_member_is_looked_up_again_and_older_replies_dropped() {
        let changed = ("grp_1".to_string(), "usr_1".to_string());
        let other = ("grp_1".to_string(), "usr_2".to_string());
        let unknown = ("grp_1".to_string(), "usr_3".to_string());
        let mut roles = GroupRoles::default();
        for key in [&changed, &other] {
            roles.members_requested.insert(key.clone());
            roles.members.insert(key.clone(), Some(Vec::new()));
        }
        let sent = roles.change_of(&changed);
        roles.groups_changed(vec![changed.clone(), unknown.clone()]);
        assert!(!roles.members_requested.contains(&changed));
        assert!(roles.members.contains_key(&changed), "shown until then");
        assert_ne!(roles.change_of(&changed), sent);
        assert!(roles.members_requested.contains(&other));
        assert_eq!(roles.change_of(&unknown), 0);
    }
}
