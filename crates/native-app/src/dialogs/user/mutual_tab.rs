//! The user dialog's Mutual friends tab: `UserDialogMutualTab` (list view)
//! with `UserDialogSearchHeader`, `EntityList` of users and
//! `EntityListState`. Rows come from `getAllMutualFriends`
//! (`appUserMutualFriendsListGet`), hydrated with the friend roster
//! (`hydrateMutualFriendRows`), filtered (`filterRows`) and sorted
//! (`sortMutualFriendRows`).
//!
//! The list / graph toggle (`readUserDialogMutualView`) switches to
//! `UserDialogMutualGraph`, the ego graph of the shown rows
//! (`mutual_graph::ego`), with the "build the graph" hint.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};
use serde_json::{json, Value};
use vrcx_0_native_kit::components::{icon, spinner_sized};
use vrcx_0_native_kit::dates::{now_ms, time_to_text, TimeUnitLabels};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::{user_facing_error, Empty};
use vrcx_0_native_kit::page::{
    toolbar_refresh_button, toolbar_search_state, toolbar_segmented, toolbar_status, SegmentOption,
    ToolbarSearch,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, theme};

use super::activity_tab::select_control;
use super::UserDialog;
use crate::dialogs::group::{cached, windowed_grid};
use crate::entity::actions::open_user;
use crate::entity::user::{image_url, status_dot, trust_color, UserListItem};
use crate::mutual_graph::ego::{EgoGraph, EgoRow, NODE_IMAGE_RESOLUTION};
use crate::revisions::{Seen, Topic};
use crate::roster::{locale_compare, status_of, Kind, Presence, Section, Trust};
use crate::session::Session;

/// `STORAGE_KEYS.userDialogMutualView`.
const VIEW_KEY: &str = "VRCX_0_UserDialogMutualView";

/// `UserDialogMutualView`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MutualView {
    List,
    Graph,
}

impl MutualView {
    /// `readUserDialogMutualView`: anything but `graph` is the list.
    fn parse(raw: &str) -> MutualView {
        if raw.trim() == "graph" {
            MutualView::Graph
        } else {
            MutualView::List
        }
    }

    fn stored(self) -> &'static str {
        match self {
            MutualView::List => "list",
            MutualView::Graph => "graph",
        }
    }
}

/// `UNDISCLOSED_MUTUAL_FRIEND_ID`.
const UNDISCLOSED_MUTUAL_FRIEND_ID: &str = "usr_00000000-0000-0000-0000-000000000000";

/// The tab's panel (`EntityDialogTabContent`).
pub(super) fn mutual_tab(
    d: &mut UserDialog,
    window: &mut Window,
    cx: &mut Context<UserDialog>,
) -> AnyElement {
    let view = match d.tab_views.mutual.clone() {
        Some(view) => view,
        None => {
            let (session, user_id, profile) =
                (d.session.clone(), d.user_id.clone(), d.profile.clone());
            let view = cx.new(|cx| MutualTab::new(session, user_id, profile.as_ref(), window, cx));
            d.tab_views.mutual = Some(view.clone());
            view
        }
    };
    // A column, so the graph view can fill the tab (`flex min-h-0 flex-col`).
    entity_dialog_tab_content("user-dialog-mutual", window, cx)
        .flex()
        .flex_col()
        .child(view)
        .into_any_element()
}

/// `UserDialogMutualFriendSort`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Alphabetical,
    LastActive,
    FriendOrder,
}

impl Sort {
    const ALL: [Sort; 3] = [Sort::Alphabetical, Sort::LastActive, Sort::FriendOrder];

    /// `userDialogMutualFriendSortingOptions[*].name`.
    fn key(self) -> &'static str {
        match self {
            Sort::Alphabetical => "dialog.user.mutual_friends.sorting.alphabetical",
            Sort::LastActive => "dialog.user.mutual_friends.sorting.last_active",
            Sort::FriendOrder => "dialog.user.mutual_friends.sorting.friend_order",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Running,
    Ready,
    Error,
}

pub struct MutualTab {
    session: Entity<Session>,
    user_id: String,
    /// The profile's own list, shown until the tab's load is ready.
    rows: Vec<Value>,
    status: Status,
    error: String,
    sort: Sort,
    view: MutualView,
    /// The graph view's entity, made when it is first shown.
    graph: Option<Entity<EgoGraph>>,
    query: String,
    search: Entity<InputState>,
    /// `$friendNumber` of the friends, from the runtime's roster snapshot.
    friend_numbers: HashMap<String, f64>,
    generation: u64,
    /// Bumped by each change of `rows` or `friend_numbers`.
    data_revision: u64,
    /// The rows as shown, and what they were built from.
    shown: Option<(ViewKey, Rc<Shown>)>,
    /// The mutual friends graph was fetched again.
    graph_seen: Seen,
    _subscriptions: Vec<Subscription>,
}

/// `isUserMutualFriendRow`.
fn is_row(value: &Value) -> bool {
    value
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| !id.is_empty())
}

/// `$friendNumber` / `friendNumber`, a number or a numeric string.
fn friend_number(record: &Value) -> Option<f64> {
    ["$friendNumber", "friendNumber"].iter().find_map(|k| {
        record.get(*k).and_then(|v| match v {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        })
    })
}

impl MutualTab {
    fn new(
        session: Entity<Session>,
        user_id: String,
        profile: Option<&Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // `firstArray(profile.mutualFriends, profile.$mutualFriends)`.
        let initial: Vec<Value> = profile
            .and_then(|p| {
                [p.get("mutualFriends"), p.get("$mutualFriends")]
                    .into_iter()
                    .flatten()
                    .find_map(Value::as_array)
            })
            .map(|rows| rows.iter().filter(|r| r.is_object()).cloned().collect())
            .unwrap_or_default();
        let placeholder = t("dialog.user.action.search_mutual_friends", cx).to_string();
        let search = toolbar_search_state(Some(&placeholder), window, cx);
        let subscriptions = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe_in(&search, window, |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
        ];
        let mut tab = Self {
            session,
            user_id,
            rows: initial,
            status: Status::Running,
            error: String::new(),
            sort: Sort::Alphabetical,
            view: MutualView::List,
            graph: None,
            query: String::new(),
            search,
            friend_numbers: HashMap::new(),
            generation: 0,
            data_revision: 0,
            shown: None,
            graph_seen: Seen::new(Topic::MutualGraph),
            _subscriptions: subscriptions,
        };
        tab.load(cx);
        tab.load_view(cx);
        tab
    }

    /// `readUserDialogMutualView`.
    fn load_view(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let stored = backend.call(|h| h.config_string(VIEW_KEY, "")).await;
            let Some(stored) = stored else {
                return;
            };
            let _ = this.update(cx, |tab, cx| {
                tab.view = MutualView::parse(&stored);
                cx.notify();
            });
        })
        .detach();
    }

    /// `writeUserDialogMutualView`.
    fn set_view(&mut self, view: MutualView, cx: &mut Context<Self>) {
        if self.view == view {
            return;
        }
        self.view = view;
        self.session.update(cx, |s, cx| {
            s.set_config(vec![(VIEW_KEY, view.stored().to_string())], cx)
        });
        cx.notify();
    }

    /// `loadTab('mutual', { force })`.
    fn load(&mut self, cx: &mut Context<Self>) {
        self.load_from(false, cx);
    }

    /// `follows`: the graph changed elsewhere. The read stores what it finds
    /// in the graph, which the other views are told unless they caused it
    /// (two open tabs would keep each other loading).
    fn load_from(&mut self, follows: bool, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.status = Status::Running;
        self.error.clear();
        cx.notify();
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.status = Status::Error;
            self.error = "not signed in".into();
            return;
        };
        let input = json!({ "userId": self.user_id });
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                    let out = h
                        .local_data()
                        .user_mutual_friends_list(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    let out = serde_json::to_value(out).map_err(|e| e.to_string())?;
                    let stored = out.get("persisted").and_then(Value::as_bool) == Some(true);
                    Ok((out.get("rows").cloned().unwrap_or(Value::Null), stored))
                })
                .await
                .unwrap_or_else(|| Err::<_, String>("runtime stopped".into()));
            // The friends' numbers (`hydrateMutualFriendRows`'s `friendsById`).
            let numbers = backend
                .call(|h| {
                    let snapshot =
                        serde_json::to_value(h.backend_runtime_combined_snapshot()).ok()?;
                    let friends = snapshot
                        .pointer("/friendBaseline/snapshot/friendsById")?
                        .as_object()?;
                    Some(
                        friends
                            .iter()
                            .filter_map(|(id, record)| Some((id.clone(), friend_number(record)?)))
                            .collect::<HashMap<_, _>>(),
                    )
                })
                .await
                .flatten()
                .unwrap_or_default();
            // The graph was stored, whether or not this tab is still shown.
            let announce = !follows && matches!(&result, Ok((_, true)));
            if announce {
                cx.update(|cx| crate::revisions::bump(Topic::MutualGraph, cx));
            }
            let _ = this.update(cx, |t, cx| {
                if t.generation != generation {
                    return;
                }
                match result {
                    Ok((rows, stored)) => {
                        if stored && !follows {
                            t.graph_seen.mark();
                        }
                        t.rows = rows
                            .as_array()
                            .map(|a| a.iter().filter(|r| is_row(r)).cloned().collect())
                            .unwrap_or_default();
                        t.friend_numbers = numbers;
                        t.data_revision += 1;
                        t.status = Status::Ready;
                        t.error.clear();
                    }
                    Err(e) => {
                        t.status = Status::Error;
                        t.error = if e.trim().is_empty() {
                            "Failed to load tab data.".into()
                        } else {
                            e
                        };
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

// ------------------------------------------------------------ Rows

/// A mutual friend as the list sees it: the API row over the friend roster's
/// record (`{ ...cachedFriend, ...row }`).
struct Row {
    id: String,
    display_name: Option<String>,
    username: String,
    icon_url: String,
    status: String,
    status_description: String,
    last_activity: Option<String>,
    last_login: Option<String>,
    friend_number: Option<f64>,
    presence: Option<Presence>,
    trust: Option<Trust>,
    /// `$subtitle`, `subtitle`.
    subtitle: String,
    /// `$location_at`, `locationAt`, `joinedAt`, `created_at`, `createdAt`.
    joined_at: String,
    /// `filterRows`' other fields, lower-cased.
    haystack: Vec<String>,
}

fn text(row: &Value, key: &str) -> Option<String> {
    row.get(key).map(|v| match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    })
}

fn first_text(row: &Value, keys: &[&str]) -> String {
    keys.iter()
        .filter_map(|k| text(row, k))
        .map(|s| s.trim().to_string())
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

/// `hydrateMutualFriendRows` for one row.
fn hydrate(raw: &Value, session: &Session, numbers: &HashMap<String, f64>) -> Row {
    let id = first_text(raw, &["id", "userId", "targetUserId"]);
    let friend = session
        .roster
        .friends
        .get(first_text(raw, &["id", "userId"]).as_str());
    let field = |key: &str, from_friend: Option<&str>| -> Option<String> {
        text(raw, key).or_else(|| from_friend.map(str::to_string))
    };
    let number = friend_number(raw).or_else(|| numbers.get(&id).copied());
    let haystack = [
        text(raw, "name"),
        text(raw, "worldName"),
        text(raw, "groupName"),
        text(raw, "avatarName"),
        text(raw, "description"),
        text(raw, "id"),
        text(raw, "$favoriteGroup"),
    ]
    .into_iter()
    .map(|v| v.unwrap_or_default().to_lowercase())
    .collect();
    Row {
        display_name: field("displayName", friend.map(|f| f.display_name.as_str())),
        username: field("username", friend.map(|f| f.username.as_str())).unwrap_or_default(),
        icon_url: field("iconUrl", friend.map(|f| f.icon_url.as_str())).unwrap_or_default(),
        status: field("status", friend.map(|f| f.status.as_str())).unwrap_or_default(),
        status_description: field(
            "statusDescription",
            friend.map(|f| f.status_description.as_str()),
        )
        .unwrap_or_default(),
        last_activity: field("last_activity", friend.map(|f| f.last_activity.as_str())),
        last_login: field("last_login", friend.map(|f| f.last_login.as_str())),
        friend_number: number,
        presence: friend.map(|f| f.presence.clone()),
        trust: friend.map(|f| f.trust),
        subtitle: first_text(raw, &["$subtitle", "subtitle"]),
        joined_at: first_text(
            raw,
            &[
                "$location_at",
                "locationAt",
                "joinedAt",
                "created_at",
                "createdAt",
            ],
        ),
        haystack,
        id,
    }
}

impl Row {
    fn undisclosed(&self) -> bool {
        self.id == UNDISCLOSED_MUTUAL_FRIEND_ID
    }

    /// `row?.displayName || row?.username`.
    fn name(&self) -> String {
        self.display_name
            .as_deref()
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.username.clone())
    }

    fn matches(&self, query: &str) -> bool {
        self.display_name
            .as_deref()
            .is_some_and(|n| n.to_lowercase().contains(query))
            || self.haystack.iter().any(|v| v.contains(query))
    }

    fn online(&self) -> bool {
        self.presence
            .as_ref()
            .is_some_and(|p| p.section() == Section::Online)
    }

    /// `presencePlace(presence)?.location`: online and pending-offline.
    fn place(&self) -> Option<&crate::roster::Place> {
        self.presence
            .as_ref()
            .filter(|p| matches!(p.kind, Kind::Online | Kind::PendingOffline))
            .and_then(|p| p.location.as_ref())
    }
}

/// `compareActivityValues` on `string | undefined`.
fn compare_activity(a: Option<&str>, b: Option<&str>) -> i32 {
    let less = matches!((a, b), (Some(a), Some(b)) if a < b);
    let greater = matches!((a, b), (Some(a), Some(b)) if a > b);
    if less || (a != Some("") && b == Some("")) {
        return 1;
    }
    if greater || (a == Some("") && b != Some("")) {
        return -1;
    }
    0
}

/// `compareByDisplayName`.
fn by_display_name(a: &Row, b: &Row) -> i32 {
    match (&a.display_name, &b.display_name) {
        (Some(a), Some(b)) => locale_compare(a, b) as i32,
        _ => 0,
    }
}

/// `compareByLastActive`.
fn by_last_active(a: &Row, b: &Row) -> i32 {
    if a.online() && b.online() {
        let since = |r: &Row| {
            r.presence
                .as_ref()
                .and_then(|p| p.online_since_ms)
                .unwrap_or(0.)
        };
        let (a_since, b_since) = (since(a), since(b));
        if a_since != 0. && b_since != 0. && a_since == b_since {
            return compare_activity(a.last_login.as_deref(), b.last_login.as_deref());
        }
        return if a_since < b_since {
            1
        } else if a_since > b_since {
            -1
        } else {
            0
        };
    }
    compare_activity(a.last_activity.as_deref(), b.last_activity.as_deref())
}

/// `sortMutualFriendRows`' comparers, with the display name as the
/// fallback when the result is not finite.
fn compare(sort: Sort, a: &Row, b: &Row) -> i32 {
    match sort {
        Sort::Alphabetical => by_display_name(a, b),
        Sort::LastActive => by_last_active(a, b),
        Sort::FriendOrder => match (a.friend_number, b.friend_number) {
            (Some(a), Some(b)) if (b - a).is_finite() => {
                let d = b - a;
                if d > 0. {
                    1
                } else if d < 0. {
                    -1
                } else {
                    0
                }
            }
            _ => by_display_name(a, b),
        },
    }
}

/// A stable merge sort: the comparers above are not a total order, which
/// `slice::sort_by` may reject.
fn stable_sort<T: Clone>(items: &mut Vec<T>, cmp: &dyn Fn(&T, &T) -> i32) {
    let n = items.len();
    if n < 2 {
        return;
    }
    let mut right = items.split_off(n / 2);
    stable_sort(items, cmp);
    stable_sort(&mut right, cmp);
    let left = std::mem::take(items);
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if cmp(&right[j], &left[i]) < 0 {
            items.push(right[j].clone());
            j += 1;
        } else {
            items.push(left[i].clone());
            i += 1;
        }
    }
    items.extend_from_slice(&left[i..]);
    items.extend_from_slice(&right[j..]);
}

/// `userStatusLabel(row, t)`: the presence-aware status name.
fn status_label(row: &Row, cx: &App) -> String {
    let status = status_of(&row.status);
    let key = match &row.presence {
        Some(p) => {
            if matches!(p.kind, Kind::Offline | Kind::PendingOffline) || status == "offline" {
                "dialog.user.status.offline"
            } else {
                match status {
                    "join me" => "dialog.user.status.join_me",
                    "ask me" => "dialog.user.status.ask_me",
                    "busy" => "dialog.user.status.busy",
                    _ if p.kind == Kind::Active => "dialog.user.status.active",
                    _ => "dialog.user.status.online",
                }
            }
        }
        None => match status {
            "active" => "dialog.user.status.online",
            "join me" => "dialog.user.status.join_me",
            "ask me" => "dialog.user.status.ask_me",
            "busy" => "dialog.user.status.busy",
            "offline" => "dialog.user.status.offline",
            _ => return row.status.trim().to_lowercase(),
        },
    };
    t(key, cx).to_string()
}

/// `userRowSubtitle`.
fn row_subtitle(row: &Row, now_ms: f64, cx: &App) -> String {
    if !row.subtitle.is_empty() {
        return row.subtitle.clone();
    }
    let parsed = chrono::DateTime::parse_from_rfc3339(&row.joined_at)
        .map(|d| d.timestamp_millis() as f64)
        .ok();
    if let Some(timestamp) = parsed {
        return time_to_text(now_ms - timestamp, false, &TimeUnitLabels::default(), " ");
    }
    if row.status_description.is_empty() {
        status_label(row, cx)
    } else {
        row.status_description.clone()
    }
}

// ------------------------------------------------------------ View

/// Everything [`Shown`] is built from.
#[derive(PartialEq)]
struct ViewKey {
    /// `MutualTab::data_revision`.
    data: u64,
    /// The session's, for the friends' records.
    roster: u64,
    query: String,
    sort: Sort,
}

/// The rows hydrated, filtered and sorted.
struct Shown {
    total: usize,
    visible: Vec<Rc<Row>>,
}

/// `FriendLocationTimer`'s timer for a traveling friend.
fn timer(since_ms: f64, p: &vrcx_0_native_kit::theme::Palette) -> AnyElement {
    let elapsed = (now_ms() as f64 - since_ms).max(0.);
    let sub_minute = elapsed < 60_000.;
    let step = if sub_minute { 30_000. } else { 60_000. };
    let text = time_to_text(
        (elapsed / step).floor() * step,
        sub_minute,
        &TimeUnitLabels::default(),
        " ",
    );
    div()
        .flex()
        .items_center()
        .min_w_0()
        .child(
            div()
                .mr(px(4.))
                .child(icon("loader-circle", 12., p.get("muted-foreground"))),
        )
        .child(div().truncate().child(text))
        .into_any_element()
}

impl Render for MutualTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.graph_seen.changed() {
            self.load_from(true, cx);
        }
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let running = self.status == Status::Running;
        let now_ms = now_ms() as f64;

        // `hydrateMutualFriendRows`, `filterRows`, `sortMutualFriendRows`.
        let query = self.query.trim().to_lowercase();
        let sort = self.sort;
        let session = self.session.read(cx);
        let key = ViewKey {
            data: self.data_revision,
            roster: session.roster_revision,
            query: query.clone(),
            sort,
        };
        let mut slot = self.shown.take();
        let shown = cached(&mut slot, key, |key| {
            let mut visible: Vec<Rc<Row>> = self
                .rows
                .iter()
                .map(|r| hydrate(r, session, &self.friend_numbers))
                .filter(|r| key.query.is_empty() || r.matches(&key.query))
                .map(Rc::new)
                .collect();
            stable_sort(&mut visible, &|a, b| compare(key.sort, a, b));
            Shown {
                total: self.rows.len(),
                visible,
            }
        });
        self.shown = slot;
        let (endpoint, prefs) = (session.endpoint.clone(), session.preferences.clone());
        let total = shown.total;
        let visible = &shown.visible;

        // The toolbar (`UserDialogSearchHeader`).
        let sort_options: Vec<SharedString> = Sort::ALL.iter().map(|s| t(s.key(), cx)).collect();
        let on_sort = this.clone();
        let sort_select = select_control(
            "user-mutual-sort",
            sort_options,
            Sort::ALL.iter().position(|s| *s == self.sort).unwrap_or(0),
            176.,
            false,
            running,
            move |index, _, cx| {
                if let Some(sort) = Sort::ALL.get(index) {
                    let sort = *sort;
                    on_sort.update(cx, |t, cx| {
                        t.sort = sort;
                        cx.notify();
                    });
                }
            },
        );
        // `ToolbarSegmented` (icon only): list or graph.
        let view_options = [
            SegmentOption::new(t("dialog.user.mutual_friends.view.list", cx)).icon("list"),
            SegmentOption::new(t("view.charts.mutual_friend.tab_label", cx)).icon("waypoints"),
        ];
        let on_view = this.clone();
        let view_toggle = toolbar_segmented(
            "user-mutual-view",
            &view_options,
            Some(usize::from(self.view == MutualView::Graph)),
            true,
            move |index, _, cx| {
                let view = if index == 1 {
                    MutualView::Graph
                } else {
                    MutualView::List
                };
                on_view.update(cx, |t, cx| t.set_view(view, cx));
            },
        );
        let show_graph = self.view == MutualView::Graph
            && (!running || !self.rows.is_empty())
            && self.error.is_empty()
            && !visible.is_empty();
        let show_graph_view = self.view == MutualView::Graph;
        let on_clear = this.clone();
        let on_refresh = this;
        let header = div()
            .flex()
            .flex_wrap()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_auto()
                    .flex_wrap()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .child(view_toggle)
                    .when(!show_graph_view, |el| el.child(sort_select)),
            )
            .when(!query.is_empty(), |el| {
                el.child(toolbar_status(format!("{}/{}", visible.len(), total), cx))
            })
            .child(
                ToolbarSearch::new("user-mutual-search", &self.search).on_clear(move |_, cx| {
                    on_clear.update(cx, |t, cx| {
                        t.query.clear();
                        cx.notify();
                    });
                }),
            )
            .child(div().flex().flex_none().items_center().gap(px(8.)).child(
                toolbar_refresh_button(
                    "user-mutual-refresh",
                    running,
                    false,
                    move |_, cx| {
                        on_refresh.update(cx, |t, cx| t.load(cx));
                    },
                    cx,
                ),
            ));

        // `UserDialogMutualGraph`: the ego graph of the shown rows.
        if show_graph {
            let ego_rows: Vec<EgoRow> = visible
                .iter()
                .map(|r| EgoRow {
                    id: r.id.clone(),
                    name: r.name(),
                    image_url: if r.icon_url.is_empty() {
                        String::new()
                    } else {
                        image_url(&r.icon_url, NODE_IMAGE_RESOLUTION, &endpoint)
                    },
                })
                .collect();
            let graph = match self.graph.clone() {
                Some(graph) => {
                    graph.update(cx, |graph, cx| graph.set_rows(ego_rows, cx));
                    graph
                }
                None => {
                    let session = self.session.clone();
                    // `onBeforeNavigate={closeDialog}`.
                    let before: crate::entity::location::WindowAction = Rc::new(|window, cx| {
                        crate::dialogs::host::close(super::DIALOG_ID, window, cx)
                    });
                    let graph = cx.new(|cx| EgoGraph::new(session, ego_rows, before, cx));
                    self.graph = Some(graph.clone());
                    graph
                }
            };
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap(px(8.))
                .child(header)
                .child(graph)
                .into_any_element();
        }

        // `EntityList` / `EntityListState`.
        let body: AnyElement = if !self.error.is_empty() {
            let message =
                user_facing_error(&self.error, &t("common.error.failed_to_load_data", cx));
            div()
                .px(px(10.))
                .py(px(8.))
                .rounded(radius_lg())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.get("card"))
                .text_size(px(14.))
                .text_color(p.get("destructive/90"))
                .child(message)
                .into_any_element()
        } else if visible.is_empty() {
            if running {
                div()
                    .flex()
                    .min_h(px(128.))
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .text_size(px(14.))
                    .text_color(p.get("muted-foreground"))
                    .child(spinner_sized(
                        "user-mutual-loading",
                        16.,
                        p.get("muted-foreground"),
                    ))
                    .child(t("dialog.user.loading.loading", cx))
                    .into_any_element()
            } else {
                Empty::new(t("dialog.user.empty.no_users", cx))
                    .description(t("common.no_matching_entries", cx))
                    .bordered()
                    .min_h(px(128.))
                    .into_any_element()
            }
        } else {
            let (rows, session) = (shown.clone(), self.session.clone());
            windowed_grid(
                "user-mutual-grid",
                visible.len(),
                Rc::new(Cell::new(false)),
                move |index, _, cx| {
                    user_item(
                        index,
                        &rows.visible[index],
                        &endpoint,
                        &prefs,
                        now_ms,
                        &session,
                        cx,
                    )
                },
                window,
                cx,
            )
        };

        div()
            .flex()
            .flex_col()
            .flex_none()
            .min_h_0()
            .gap(px(8.))
            .child(header)
            .child(body)
            .into_any_element()
    }
}

/// One `UserListItem` of `EntityList`'s user rows.
fn user_item(
    index: usize,
    row: &Row,
    endpoint: &str,
    prefs: &Value,
    now_ms: f64,
    session: &Entity<Session>,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let undisclosed = row.undisclosed();
    // The open handler is only wired for disclosed rows.
    let title = row.name();
    let label = if undisclosed {
        t("dialog.user.mutual_friends.undisclosed_friend", cx).to_string()
    } else {
        title.clone()
    };
    let image = if row.icon_url.is_empty() {
        String::new()
    } else {
        image_url(&row.icon_url, 64, endpoint)
    };
    let traveling = row.place().is_some_and(|place| place.is_traveling);
    let subline: String;
    let mut timer_el = None;
    if traveling {
        // `FriendLocationTimer`: the time in the traveling-to instance,
        // else the status text.
        let presence = row.presence.as_ref();
        let location = presence
            .map(|p| p.location_tag(true, false))
            .unwrap_or_default();
        let since = {
            let s = session.read(cx);
            s.roster.location_times.get(&row.id).and_then(|entry| {
                let allowed = entry.source == "gameLog" || row.online();
                (allowed && entry.location == location.trim())
                    .then_some(entry.since_ms)
                    .flatten()
                    .filter(|since| *since > 0.)
            })
        };
        match since {
            Some(since) => {
                timer_el = Some(timer(since, &p));
                subline = String::new();
            }
            None => {
                subline = if row.status_description.trim().is_empty() {
                    status_label(row, cx)
                } else {
                    row.status_description.clone()
                };
            }
        }
    } else {
        subline = row_subtitle(row, now_ms, cx);
    }
    let dot = row
        .presence
        .as_ref()
        .and_then(|presence| status_dot(presence, &row.status, &p));
    let id = row.id.clone();
    let mut item = UserListItem::new(
        ("user-mutual-item", index),
        if label.is_empty() {
            "\u{2014}".to_string()
        } else {
            label
        },
    )
    .image(image)
    .dot(dot)
    .user_id(id.clone())
    .disabled(undisclosed);
    if let Some(trust) = row.trust {
        item = item.name_color(trust_color(trust, prefs));
    }
    if let Some(el) = timer_el {
        item = item.subline(el);
    } else if !subline.is_empty() {
        item = item.subline(div().truncate().child(subline));
    }
    if !undisclosed {
        item =
            item.on_open(move |_, window, cx| open_user((id.clone(), title.clone()), window, cx));
    }
    item.into_any_element()
}
