//! The `friend-list` page (`FriendListPage.tsx`): the friend table with its
//! favourites filter, search and search scopes, the column menu, the
//! mutual-friend and friend-detail loads, and the bulk unfriend mode.
//!
//! Rows come from the roster (`friendRosterStore`) with the record fields
//! of the friend baseline, the local memos and VRChat notes, the profile
//! bios, the game-log stats and the mutual-friend counts
//! (`useFriendListRows`). Unfriending is `appSocialUnfriend` /
//! `appSocialUnfriendSelection` behind the same confirmation as the TSX.

mod actions;
pub(crate) mod cells;
mod data;
pub(crate) mod profile_load;
mod rows;
mod state;
mod toolbar;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui::{div, prelude::*, AnyElement, Context, Entity, SharedString, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::data_table::{Column, ColumnLabel, DataTable, DataTableState, Sort};
use vrcx_0_native_kit::i18n::{t, t_count, t_with};
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::page::{loading_state, page_body, page_scaffold};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use self::rows::{FriendRow, Sources};
use self::state::{COLUMN_IDS, HIDEABLE};
use crate::entity::actions as entity_actions;
use crate::entity::table_prefs;
use crate::revisions::{ConfigSeen, Seen, Topic, Visit};
use crate::session::Session;

/// The saved table layout. The WebView keeps it in localStorage; the
/// native app stores it in config under its own key.
const LAYOUT_KEY: &str = "VRCX_nativeFriendListTable";

/// What the cells read and the page changes (`useFriendListSelection`).
#[derive(Default)]
struct Shared {
    /// `selectedFriendIds`.
    selected: HashSet<String>,
    /// `deletingFriendIds`.
    deleting: HashSet<String>,
    /// `bulkUnfriendMode`.
    bulk: bool,
    /// A signed-in user can unfriend.
    can_unfriend: bool,
}

pub struct FriendListPage {
    session: Entity<Session>,
    search: Entity<InputState>,
    table: Entity<DataTableState<FriendRow>>,
    shared: Rc<RefCell<Shared>>,
    /// `useFriendListFilters`.
    query: String,
    favorites_only: bool,
    scopes: HashSet<String>,
    /// `useFriendListRows`: everything a row is built from.
    sources: Sources,
    memos: HashMap<String, String>,
    notes: HashMap<String, String>,
    /// The roster rows and the rows the filters keep.
    roster_rows: Vec<FriendRow>,
    filtered: usize,
    /// What the rows were last built from.
    built_for: (u64, usize),
    extras_sig: (usize, String),
    /// A hash of each friend's record, to read again the ones a live
    /// profile update changed.
    record_marks: HashMap<String, u64>,
    /// Friends added since the baseline whose record fields were read.
    filled: HashSet<String>,
    /// The roster's ids when last looked at, to drop removed friends'
    /// record fields.
    listed: HashSet<String>,
    /// The friend log got rows: new friends' numbers may be there now.
    friend_log_seen: Seen,
    /// The mutual friends graph was fetched again elsewhere.
    mutual_seen: Seen,
    /// The user the memos, notes and bios were read for.
    loaded_user: String,
    /// The friends the stats were requested for (`friendsKey`).
    stats_key: String,
    /// The friends whose stats are loaded, with the name they had.
    stats_names: HashMap<String, String>,
    /// `isFriendProfileLoadActive`.
    profile_load_active: bool,
    stats_request: u64,
    /// `isBulkDeleting` and the run guarding `bulkUnfriendSelected`.
    bulk_deleting: bool,
    bulk_run: u64,
    /// `mutualProgress`.
    mutual_progress: (u64, u64),
    /// The status the last start returned, until the runtime events say
    /// more.
    mutual_local: Option<Value>,
    profile_local: Option<Value>,
    handled_mutual_run: u64,
    /// `useFriendListTableState`.
    layout_requested: bool,
    saved_layout: Option<state::SavedLayout>,
    /// The layout saved by another instance of the page.
    layout_seen: ConfigSeen,
    /// Memos and notes saved elsewhere.
    notes_seen: Seen,
    /// Game log records deleted or imported: the visit stats change.
    game_log_seen: Seen,
    /// The game log and the stored bios grow while the app runs.
    visit: Visit,
    _subs: Vec<Subscription>,
}

impl FriendListPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = vrcx_0_native_kit::input::localized_input_state(
            "view.friend_list.search_placeholder",
            window,
            cx,
        );
        let shared: Rc<RefCell<Shared>> = Rc::default();
        let columns = Self::columns(&session, &shared, cx);
        let table = cx.new(|_| {
            DataTableState::new(columns, Vec::new())
                .sort_by(state::DEFAULT_SORT.0, state::DEFAULT_SORT.1)
                .order_lock(false)
                .page_size(state::DEFAULT_PAGE_SIZES[1])
        });
        // `columnVisibility.bulkSelect`: shown only in the bulk mode.
        table.update(cx, |t, _| t.set_hidden(1, true));
        let subs = vec![
            cx.observe(&session, |page, _, cx| page.on_session(cx)),
            cx.observe(&table, |page, _, cx| {
                page.save_layout(cx);
                cx.notify()
            }),
            cx.subscribe_in(&search, window, |page, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    if page.query != value {
                        page.query = value;
                        page.filters_changed(cx);
                    }
                }
            }),
        ];
        let mut page = Self {
            session,
            search,
            table,
            shared,
            query: String::new(),
            favorites_only: false,
            scopes: HashSet::new(),
            sources: Sources::default(),
            memos: HashMap::new(),
            notes: HashMap::new(),
            roster_rows: Vec::new(),
            filtered: 0,
            built_for: (u64::MAX, 0),
            extras_sig: (usize::MAX, String::new()),
            record_marks: HashMap::new(),
            filled: HashSet::new(),
            listed: HashSet::new(),
            friend_log_seen: Seen::new(Topic::FriendLog),
            mutual_seen: Seen::new(Topic::MutualGraph),
            loaded_user: String::new(),
            stats_key: String::new(),
            stats_names: HashMap::new(),
            profile_load_active: false,
            stats_request: 0,
            bulk_deleting: false,
            bulk_run: 0,
            mutual_progress: (0, 0),
            mutual_local: None,
            profile_local: None,
            handled_mutual_run: 0,
            layout_requested: false,
            saved_layout: None,
            layout_seen: ConfigSeen::new(&[LAYOUT_KEY]),
            notes_seen: Seen::new(Topic::Notes),
            game_log_seen: Seen::new(Topic::GameLog),
            visit: Visit::preloaded(Duration::from_secs(60)),
            _subs: subs,
        };
        page.on_session(cx);
        page
    }

    /// `useFriendListColumns`, in `COLUMN_IDS` order.
    fn columns(
        session: &Entity<Session>,
        shared: &Rc<RefCell<Shared>>,
        cx: &mut Context<Self>,
    ) -> Vec<Column<FriendRow>> {
        let page = cx.entity().downgrade();
        let blank = |id: &'static str, size: f32| {
            Column::new(id, "", size, |_: &FriendRow| SharedString::default())
        };
        let sel_shared = shared.clone();
        let sel_page = page.clone();
        let un_shared = shared.clone();
        let un_page = page;
        let avatar_session = session.clone();
        let name_session = session.clone();
        let rank_session = session.clone();
        let num = |a: i64, b: i64| a.cmp(&b);
        vec![
            blank("leftSpacer", 20.)
                .min(0.)
                .max(20.)
                .unsortable()
                .fixed()
                .always_shown()
                .cell(|_, _, _, _| div().into_any_element()),
            blank("bulkSelect", 55.)
                .min(55.)
                .max(55.)
                .unsortable()
                .fixed()
                .always_shown()
                .cell(move |row, _, _, _| {
                    let id = row.key();
                    let (checked, disabled) = {
                        let s = sel_shared.borrow();
                        (
                            s.selected.contains(&id),
                            !s.bulk || s.deleting.contains(&id),
                        )
                    };
                    let page = sel_page.clone();
                    let target = id.clone();
                    // `aria-label`: `common.actions.select <name>`.
                    div()
                        .id(SharedString::from(format!("fl-sel-cell-{id}")))
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            Checkbox::new(SharedString::from(format!("fl-sel-{id}")), checked)
                                .disabled(disabled)
                                .on_change(move |_, _, cx| {
                                    cx.stop_propagation();
                                    let target = target.clone();
                                    let _ = page.update(cx, |p, cx| p.toggle_selected(&target, cx));
                                }),
                        )
                        .into_any_element()
                }),
            Column::new(
                "friendNumber",
                ColumnLabel::Key("table.friendList.no"),
                100.,
                |r: &FriendRow| SharedString::from(r.friend_number.to_string()),
            )
            .desc_first()
            .always_shown()
            .compare(move |a, b| num(a.friend_number, b.friend_number))
            .cell(|row, _, _, _| cells::friend_number(row)),
            Column::new(
                "avatar",
                ColumnLabel::Key("table.friendList.avatar"),
                90.,
                |_: &FriendRow| SharedString::default(),
            )
            .min(90.)
            .max(90.)
            .unsortable()
            .cell(move |row, _, _, cx| cells::avatar(row, &avatar_session, cx)),
            Column::new(
                "displayName",
                ColumnLabel::Key("table.friendList.displayName"),
                200.,
                |r: &FriendRow| SharedString::from(r.display_name.clone()),
            )
            .unsortable()
            .always_shown()
            .stretch()
            .primary()
            .cell(move |row, _, _, cx| cells::display_name(row, &name_session, cx)),
            Column::new(
                "rank",
                ColumnLabel::Key("table.friendList.rank"),
                140.,
                |r: &FriendRow| SharedString::from(r.trust_level.clone()),
            )
            .compare(|a, b| {
                a.trust_sort
                    .partial_cmp(&b.trust_sort)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .cell(move |row, _, _, cx| cells::rank(row, &rank_session, cx)),
            Column::new(
                "status",
                ColumnLabel::Key("table.friendList.status"),
                220.,
                |r: &FriendRow| SharedString::from(rows::status_sort_rank(r).to_string()),
            )
            .compare(|a, b| {
                rows::status_sort_rank(a)
                    .cmp(&rows::status_sort_rank(b))
                    .then(a.friend_number.cmp(&b.friend_number))
            })
            .cell(|row, _, _, cx| cells::status(row, cx)),
            Column::new(
                "language",
                ColumnLabel::Key("table.friendList.language"),
                160.,
                |r: &FriendRow| {
                    SharedString::from(
                        r.languages
                            .iter()
                            .map(|(_, name)| name.as_str())
                            .collect::<Vec<_>>()
                            .join("\u{0}"),
                    )
                },
            )
            .cell(|row, _, _, cx| cells::languages(row, cx)),
            Column::new(
                "bioLink",
                ColumnLabel::Key("table.friendList.bioLink"),
                140.,
                |r: &FriendRow| SharedString::from(r.bio_links.join("\u{0}")),
            )
            .unsortable()
            .cell(|row, _, _, cx| cells::bio_links(row, cx)),
            Column::new(
                "joinCount",
                ColumnLabel::Key("table.friendList.joinCount"),
                120.,
                |r: &FriendRow| SharedString::from(r.join_count.to_string()),
            )
            .compare(move |a, b| num(a.join_count, b.join_count))
            .cell(|row, _, _, _| cells::join_count(row)),
            Column::new(
                "timeTogether",
                ColumnLabel::Key("table.friendList.timeTogether"),
                150.,
                |r: &FriendRow| SharedString::from(r.time_spent.to_string()),
            )
            .compare(move |a, b| num(a.time_spent, b.time_spent))
            .cell(|row, _, _, _| cells::time_together(row)),
            Column::new(
                "lastSeen",
                ColumnLabel::Key("table.friendList.lastSeen"),
                180.,
                |r: &FriendRow| SharedString::from(r.last_seen.clone()),
            )
            .cell(|row, _, _, cx| {
                cells::timestamp(format!("fl-seen-{}", row.key()), &row.last_seen, cx)
            }),
            Column::new(
                "mutualFriends",
                ColumnLabel::Key("table.friendList.mutualFriends"),
                140.,
                |r: &FriendRow| SharedString::from(r.mutual_count.to_string()),
            )
            .compare(move |a, b| num(a.mutual_count, b.mutual_count))
            .cell(|row, _, _, cx| cells::mutual_friends(row, cx)),
            Column::new(
                "lastActivity",
                ColumnLabel::Key("table.friendList.lastActivity"),
                200.,
                |r: &FriendRow| SharedString::from(r.last_activity.clone()),
            )
            .cell(|row, _, _, cx| {
                cells::timestamp(format!("fl-act-{}", row.key()), &row.last_activity, cx)
            }),
            Column::new(
                "lastLogin",
                ColumnLabel::Key("table.friendList.lastLogin"),
                200.,
                |r: &FriendRow| SharedString::from(r.last_login.clone()),
            )
            .cell(|row, _, _, cx| {
                cells::timestamp(format!("fl-login-{}", row.key()), &row.last_login, cx)
            }),
            Column::new(
                "dateJoined",
                ColumnLabel::Key("table.friendList.dateJoined"),
                140.,
                |r: &FriendRow| SharedString::from(r.date_joined.clone()),
            )
            .cell(|row, _, _, cx| cells::date_joined(row, cx)),
            Column::new(
                "unfriend",
                ColumnLabel::Key("table.friendList.unfriend"),
                100.,
                |_: &FriendRow| SharedString::default(),
            )
            .min(100.)
            .max(100.)
            .unsortable()
            .cell(move |row, _, _, cx| {
                let id = row.key();
                let (can, deleting) = {
                    let s = un_shared.borrow();
                    (s.can_unfriend, s.deleting.contains(&id))
                };
                let destructive = theme(cx).palette().get("destructive");
                let (page, row) = (un_page.clone(), row.clone());
                let button = Button::new(SharedString::from(format!("fl-unfriend-{id}")), "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconSm)
                    .icon("user-minus")
                    .text_color(destructive)
                    .disabled(!can || deleting)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let row = row.clone();
                        let _ = page.update(cx, |p, cx| p.confirm_delete_friend(row, window, cx));
                    });
                hint_tooltip(
                    SharedString::from(format!("fl-unfriend-tip-{id}")),
                    button,
                    t("table.friendList.unfriend", cx),
                )
                .into_any_element()
            }),
        ]
    }

    /// The footer's "Showing <b>n</b> of <b>m</b> friends".
    fn summary(&self, cx: &mut Context<Self>) -> AnyElement {
        let total = self.filtered;
        let shown = {
            let t = self.table.read(cx);
            shown_on_page(total, t.page(), t.rows_per_page())
        };
        let p = theme(cx).palette().clone();
        let summary = t_count(
            "view.friend_list.label.showing_summary",
            total as i64,
            &[("shown", shown.to_string()), ("count", total.to_string())],
            cx,
        );
        div()
            .flex()
            .text_size(px(text::SM))
            .text_color(p.get("muted-foreground"))
            .children(table_prefs::bold_runs(&summary, &p))
            .into_any_element()
    }

    /// `FriendListTable`.
    fn table_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.session.read(cx);
        let striped = s.pref_bool("dataTableStriped", false);
        let compact = s.pref_str("tableDensity") == "compact";
        let sizes = self.page_sizes(cx);
        self.table.update(cx, |t, _| t.set_compact(compact));
        DataTable::new("friend-list-table", &self.table)
            .page_sizes(sizes)
            .striped(striped)
            .on_row_click(|row, window, cx| {
                entity_actions::open_user((row.key(), row.title()), window, cx)
            })
            .footer_start(self.summary(cx))
            .size_full()
            .into_any_element()
    }
}

impl Render for FriendListPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.reload_changed(cx);
        self.follow_roster(cx);
        let toolbar = self.toolbar(cx);
        let (loaded, roster_error) = {
            let s = self.session.read(cx);
            (s.roster.loaded, s.roster_error.clone())
        };
        // `isLoading`: the roster is still loading and nothing is known.
        let is_loading = !loaded && self.roster_rows.is_empty();
        // `isError`: the roster failed to load and nothing is known.
        let is_error = roster_error.is_some() && self.roster_rows.is_empty();
        let body = if is_error {
            Empty::new(t("view.friend_list.error.friend_roster_failed_to_load", cx))
                .variant(EmptyVariant::Table)
                .description(match roster_error.filter(|e| !e.trim().is_empty()) {
                    Some(detail) => SharedString::from(detail),
                    None => t(
                        "view.friend_list.success.roster_bootstrap_did_not_complete",
                        cx,
                    ),
                })
                .into_any_element()
        } else if is_loading {
            loading_state(
                "fl-loading",
                t(
                    "view.friend_list.loading.loading_the_friend_roster_snapshot",
                    cx,
                ),
                EmptyVariant::Table,
                cx,
            )
            .into_any_element()
        } else if self.filtered == 0 {
            Empty::new(t(
                "view.friend_list.empty.no_friends_match_the_current_filters",
                cx,
            ))
            .variant(EmptyVariant::Table)
            .description(if self.favorites_only {
                t(
                    "view.friend_list.label.try_turning_off_favorites_only_or_broadening_the_search_query",
                    cx,
                )
            } else {
                t(
                    "view.friend_list.label.the_current_search_filters_excluded_every_friend_in_the_roster",
                    cx,
                )
            })
            .into_any_element()
        } else {
            self.table_view(cx)
        };
        page_scaffold(false)
            .child(toolbar)
            .child(page_body().child(body))
    }
}

/// How many of `total` rows page `page` (from 0) shows.
fn shown_on_page(total: usize, page: usize, size: usize) -> usize {
    total.saturating_sub(page * size).min(size)
}

/// The ids of the columns in the column menu, for the saved layout.
fn hidden_columns(table: &DataTableState<FriendRow>) -> Vec<String> {
    COLUMN_IDS
        .iter()
        .enumerate()
        .filter(|(c, id)| HIDEABLE.contains(id) && table.is_hidden(*c))
        .map(|(_, id)| id.to_string())
        .collect()
}

/// The current sort as the saved layout holds it.
fn sort_of(table: &DataTableState<FriendRow>) -> Option<(String, bool)> {
    table
        .sorting()
        .map(|(id, sort)| (id.to_string(), sort == Sort::Desc))
}

/// `t_with` for a count of friends in a toast.
fn friends_text(key: &str, count: usize, cx: &gpui::App) -> String {
    t_with(key, &[("value", count.to_string())], cx).to_string()
}

#[cfg(test)]
mod tests {
    use super::shown_on_page;

    #[test]
    fn the_summary_counts_the_rows_of_the_page() {
        assert_eq!(shown_on_page(200, 0, 100), 100);
        assert_eq!(shown_on_page(45, 2, 20), 5);
        assert_eq!(shown_on_page(12, 0, 20), 12);
        assert_eq!(shown_on_page(0, 0, 20), 0);
    }
}
