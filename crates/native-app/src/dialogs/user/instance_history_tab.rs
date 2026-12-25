//! `UserDialogInstanceHistoryTab` (`UserDialogDataTabs.tsx`) with
//! `DialogInstanceHistoryList variant="user"`: the instances the user shared
//! with you (`gameLogRepository.getPreviousInstancesByUserId` with
//! `DIALOG_INSTANCE_HISTORY_LIMIT`), reached from "Show previous instances"
//! and the Info tab's play time and join count. It is a hidden tab: the
//! strip does not list it. A row opens the instance's details
//! (`PreviousInstanceDetailsPanel`, the instance history dialog's panel); a
//! row's menu copies the instance id or deletes the visit (by its game log
//! events, `deleteGameLogInstance`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Context, ElementId, Entity, FontWeight, MouseButton,
    SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::json;
use vrcx_0_native_kit::components::{
    alert, spinner_sized, AlertVariant, Button, ButtonSize, ButtonVariant,
};
use vrcx_0_native_kit::dates::{
    format_date_filter_or_fallback, format_date_time, DateFilter, DateOptions, MonthStyle, Numeric,
};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::{Empty, ScrollArea};
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, DropdownMenu, MenuItem};
use vrcx_0_native_kit::page::{
    page_back_button, toolbar_actions, toolbar_icon_button, toolbar_search_state, toolbar_status,
    ToolbarSearch,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_md, text, text_features, theme};

use super::parts::call;
use super::UserDialog;
use crate::dialogs::group::windowed_rows;
use crate::dialogs::instance_history::details::DetailsPanel;
use crate::dialogs::instance_history::rows::{format_count, matches_search, InstanceRow, LIMIT};
use crate::dialogs::instance_history::{displayed_text, UserNames};
use crate::entity::actions::{self, copy_text, toast};
use crate::entity::instance::{InstanceActionBar, InstanceTarget};
use crate::entity::location::Location;
use crate::entity::text::date_prefs;
use crate::revisions::{self, Seen, Topic};
use crate::session::Session;

/// The list's columns: `grid-cols-[9rem_minmax(0,1fr)_8rem_auto_auto]`.
const DATE_W: f32 = 144.;
const CREATOR_W: f32 = 128.;
const TIME_W: f32 = 64.;
const ACTIONS_W: f32 = 96.;
const COLUMN_GAP: f32 = 12.;
/// `min-h-9`.
const ROW_HEIGHT: f32 = 36.;
/// `max-h-[33rem]`.
const LIST_MAX_HEIGHT: f32 = 528.;
/// `DATA_TABLE_EMPTY_VALUE`.
const EMPTY_VALUE: &str = "\u{2014}";

/// `ROW_DATE_FORMAT`.
const ROW_DATE_FORMAT: DateOptions = DateOptions::new()
    .year(Numeric::Numeric)
    .month(MonthStyle::TwoDigit)
    .day(Numeric::TwoDigit)
    .hour(Numeric::TwoDigit)
    .minute(Numeric::TwoDigit);

thread_local! {
    /// `cachePreviousInstances` / `readCachedPreviousInstances`: how many
    /// visits the user's history held when last loaded (the Info tab shows
    /// its history button only for a user with some).
    static COUNTS: RefCell<HashMap<String, usize>> = RefCell::new(HashMap::new());
}

/// `openFullHistory(search)`: close the dialog and open the instance
/// history page for the user (with the search, when there is one).
fn open_full_history(user_id: &str, query: &str, window: &mut Window, cx: &mut App) {
    super::super::host::close(super::DIALOG_ID, window, cx);
    let mut params = vec![("userId", user_id)];
    if !query.is_empty() {
        params.push(("search", query));
    }
    crate::route_params::navigate_with("instance-history", &params, window, cx);
}

/// `previousInstances.length` of the cached history.
pub(super) fn cached_count(user_id: &str) -> usize {
    COUNTS.with(|c| c.borrow().get(user_id).copied().unwrap_or(0))
}

#[derive(Clone, Debug, PartialEq)]
enum Status {
    Running,
    Ready,
    Error(String),
}

/// One visit: the row and the game log events it groups.
#[derive(Debug)]
struct Visit {
    uid: u64,
    row: InstanceRow,
    events: Vec<i64>,
}

/// The tab's state (`useUserDialogSupplementalData`'s `previousInstances`).
pub(super) struct HistoryTab {
    session: Entity<Session>,
    user_id: String,
    dialog: Entity<UserDialog>,
    search: Entity<InputState>,
    query: String,
    status: Status,
    /// Newest first.
    rows: Vec<Rc<Visit>>,
    next_uid: u64,
    detail: Option<(u64, Entity<DetailsPanel>)>,
    users: UserNames,
    generation: u64,
    /// Game log deletes and imports made elsewhere.
    seen: Seen,
    _subs: Vec<Subscription>,
}

/// `sortPreviousInstanceRows(rows, 'date', true)`.
fn newest_first(rows: Vec<Rc<Visit>>) -> Vec<Rc<Visit>> {
    let mut dated: Vec<(f64, Rc<Visit>)> = rows
        .into_iter()
        .map(|visit| (visit.row.created_ms(), visit))
        .collect();
    dated.sort_by(|(a, _), (b, _)| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    dated.into_iter().map(|(_, visit)| visit).collect()
}

impl HistoryTab {
    fn new(
        session: Entity<Session>,
        user_id: String,
        dialog: Entity<UserDialog>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = t("dialog.previous_instances.search_placeholder", cx).to_string();
        let search = toolbar_search_state(Some(&placeholder), window, cx);
        let subs = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe_in(&search, window, |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
        ];
        let mut this = Self {
            session,
            user_id,
            dialog,
            search,
            query: String::new(),
            status: Status::Running,
            rows: Vec::new(),
            next_uid: 0,
            detail: None,
            users: UserNames::default(),
            generation: 0,
            seen: Seen::new(Topic::GameLog),
            _subs: subs,
        };
        this.load(cx);
        this
    }

    /// `loadPreviousInstances`: `appInstanceHistoryQuery` for the user,
    /// the newest `DIALOG_INSTANCE_HISTORY_LIMIT`.
    fn load(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let backend = self.session.read(cx).backend.clone();
        // A reload keeps the shown rows until the new ones arrive.
        if self.rows.is_empty() {
            self.status = Status::Running;
        }
        let user_id = self.user_id.clone();
        if user_id.is_empty() {
            self.status = Status::Ready;
            return;
        }
        let input = json!({
            "userId": user_id,
            "dateFrom": "",
            "dateTo": "",
            "limit": LIMIT,
        });
        cx.spawn(async move |this, cx| {
            let result = call(backend, move |h| async move {
                let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                h.local_data()
                    .instance_history_query(input)
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |tab, cx| {
                if tab.generation != generation {
                    return;
                }
                match result {
                    Ok(rows) => {
                        // `[...rows].reverse()`.
                        let mut visits = Vec::with_capacity(rows.len());
                        for r in rows.into_iter().rev() {
                            let uid = tab.next_uid;
                            tab.next_uid += 1;
                            visits.push(Rc::new(Visit {
                                uid,
                                row: InstanceRow {
                                    id: 0,
                                    created_at: r.created_at,
                                    location: r.location,
                                    world_id: String::new(),
                                    world_name: r.world_name,
                                    group_name: r.group_name,
                                    time: r.time,
                                },
                                events: r.events,
                            }));
                        }
                        tab.set_rows(visits, cx);
                        tab.status = Status::Ready;
                    }
                    Err(error) => {
                        tab.rows.clear();
                        tab.status = Status::Error(if error.trim().is_empty() {
                            t(
                                "view.instance_history.toast.failed_to_load_instance_history",
                                cx,
                            )
                            .to_string()
                        } else {
                            error
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `onRowsChange` / `setPreviousInstances`: the rows, and the cached
    /// count the Info tab reads.
    fn set_rows(&mut self, rows: Vec<Rc<Visit>>, cx: &mut Context<Self>) {
        let count = rows.len();
        self.rows = newest_first(rows);
        self.ask_names(cx);
        let user_id = self.user_id.clone();
        COUNTS.with(|c| c.borrow_mut().insert(user_id, count));
        self.dialog.update(cx, |_, cx| cx.notify());
    }

    /// Asks for every row's creator once: the search matches known names
    /// only, and rows away from the viewport are not drawn, so do not ask.
    fn ask_names(&self, cx: &mut App) {
        let names = self.session.read(cx).names.clone();
        for visit in &self.rows {
            self.users
                .name(&visit.row.owner_user_id(), &self.session, cx);
            names.group(&visit.row.owner_group_id(), &self.session, cx);
        }
    }

    /// `openDetails`.
    fn open_details(&mut self, visit: &Visit, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        #[allow(clippy::type_complexity)]
        let back: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |_, cx| {
            let _ = this.update(cx, |s, cx| {
                s.detail = None;
                cx.notify();
            });
        });
        let (session, users, row) = (self.session.clone(), self.users.clone(), visit.row.clone());
        let panel = cx.new(|cx| DetailsPanel::new(session, users, row, true, Some(back), cx));
        self.detail = Some((visit.uid, panel));
        cx.notify();
    }

    /// `deleteRow` (`variant === 'user'`): confirm, then
    /// `deleteGameLogInstance({ location, events })`.
    fn delete_row(this: &Entity<Self>, visit: Rc<Visit>, window: &mut Window, cx: &mut App) {
        let location = visit.row.location();
        if location.is_empty() {
            return;
        }
        let options = crate::entity::modal::Confirm {
            details: String::new(),
            title: t(
                "dialog.previous_instances_table.modal.delete_instance_record",
                cx,
            )
            .to_string(),
            description: location.clone(),
            confirm_text: t("common.actions.delete", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let this = this.clone();
        crate::entity::modal::confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                if visit.events.is_empty() {
                    toast(
                        ToastKind::Error,
                        t(
                            "dialog.previous_instances.error.this_user_instance_row_cannot_be_deleted_without_event_ids",
                            cx,
                        ),
                        cx,
                    );
                    return;
                }
                let Some(backend) = this.read(cx).session.read(cx).backend.clone() else {
                    return;
                };
                let event_ids: Vec<i64> = visit.events.iter().copied().filter(|e| *e > 0).collect();
                let (this, uid, location) = (this.clone(), visit.uid, location);
                cx.spawn(async move |cx| {
                    let result = if event_ids.is_empty() {
                        Ok(0)
                    } else {
                        backend
                            .call(move |h| {
                                h.local_data()
                                    .game_log_instance_delete(location, event_ids)
                                    .map_err(|e| e.to_string())
                            })
                            .await
                            .unwrap_or_else(|| Err(String::new()))
                    };
                    cx.update(|cx| match result {
                        Ok(_) => {
                            revisions::bump(Topic::GameLog, cx);
                            this.update(cx, |tab, cx| {
                                tab.seen.mark();
                                let rows: Vec<Rc<Visit>> =
                                    tab.rows.iter().filter(|r| r.uid != uid).cloned().collect();
                                tab.set_rows(rows, cx);
                                if tab.detail.as_ref().is_some_and(|(d, _)| *d == uid) {
                                    tab.detail = None;
                                }
                                cx.notify();
                            });
                            toast(
                                ToastKind::Success,
                                t("dialog.previous_instances.success.instance_record_deleted", cx),
                                cx,
                            );
                        }
                        Err(error) => {
                            let title: SharedString = if error.trim().is_empty() {
                                t(
                                    "dialog.previous_instances_table.toast.failed_to_delete_instance_record",
                                    cx,
                                )
                            } else {
                                error.into()
                            };
                            toast(ToastKind::Error, title, cx);
                        }
                    });
                })
                .detach();
            },
            window,
            cx,
        );
    }

    /// `InstanceCreatorCell`: the owning user (or group) as a link to their
    /// dialog, `—` when there is none.
    fn creator_cell(&self, id: SharedString, row: &InstanceRow, cx: &mut App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let user_id = row.owner_user_id();
        let group_id = row.owner_group_id();
        #[allow(clippy::type_complexity)]
        let (name, open): (String, Rc<dyn Fn(&mut Window, &mut App)>) =
            if user_id.is_empty() && !group_id.is_empty() {
                let names = self.session.read(cx).names.clone();
                let name = [
                    row.group_name.clone(),
                    names
                        .group(&group_id, &self.session, cx)
                        .unwrap_or_default(),
                    group_id.clone(),
                ]
                .into_iter()
                .find(|s| !s.is_empty())
                .unwrap_or_default();
                let target = (group_id, name.clone());
                (
                    name,
                    Rc::new(move |window, cx| actions::open_group(target.clone(), window, cx)),
                )
            } else if user_id.is_empty() {
                return div()
                    .text_color(p.get("content-tertiary"))
                    .child(EMPTY_VALUE)
                    .into_any_element();
            } else {
                let name = self
                    .users
                    .name(&user_id, &self.session, cx)
                    .unwrap_or_else(|| user_id.clone());
                let target = (user_id, name.clone());
                (
                    name,
                    Rc::new(move |window, cx| actions::open_user(target.clone(), window, cx)),
                )
            };
        div()
            .id(id)
            .max_w_full()
            .min_w_0()
            .truncate()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                open(window, cx)
            })
            .child(name)
            .into_any_element()
    }

    /// One `InstanceHistoryListRow`.
    fn list_row(&self, index: usize, visit: &Rc<Visit>, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let row = &visit.row;
        let key = row.key(index);
        let id = |part: &str| SharedString::from(format!("uih-{part}-{key}"));
        let location = row.location();
        let prefs = date_prefs(self.session.read(cx));
        let date = format_date_time(row.created_at.as_str(), &ROW_DATE_FORMAT, &prefs, None, "");
        let date = if date.is_empty() {
            "-".to_string()
        } else {
            date
        };
        let long = format_date_filter_or_fallback(
            row.created_at.as_str(),
            DateFilter::Long,
            &prefs,
            "-",
            "-",
        );
        let this = cx.entity();
        let open_visit = visit.clone();
        let copy_location = location.clone();
        let delete_visit = visit.clone();
        let more_label = t("dialog.previous_instances.action.more_actions", cx);
        let more = DropdownMenu::new(
            id("more"),
            Button::new(id("more-trigger"), "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconXsMd)
                .icon("more-horizontal"),
        )
        .align(Align::End)
        .entry(
            MenuItem::new(t("dialog.previous_instances.action.copy_instance_id", cx))
                .icon("copy")
                .disabled(location.is_empty())
                .on_select(move |_, cx| {
                    if copy_location.is_empty() {
                        return;
                    }
                    copy_text(
                        &copy_location,
                        t("dialog.previous_instances.success.instance_id_copied", cx),
                        cx,
                    );
                }),
        )
        .separator()
        .entry(
            MenuItem::new(t("common.actions.delete", cx))
                .icon("trash-2")
                .destructive()
                .disabled(location.is_empty())
                .on_select(move |window, cx| {
                    HistoryTab::delete_row(&this, delete_visit.clone(), window, cx)
                }),
        );
        let target = InstanceTarget {
            world_name: row.world_name.clone(),
            ..InstanceTarget::new(location.clone())
        };
        let creator = self.creator_cell(id("creator"), row, cx);
        // `StaticLocation` (`showGroupLink={false}`, no tooltip).
        let summary = if location.is_empty() {
            div().child("-").into_any_element()
        } else {
            Location::new(id("location"), location, &self.session)
                .hint(row.world_name.clone())
                .link(false)
                .group_link(false)
                .disable_tooltip()
                .into_any_element()
        };
        let tnum = text_features(&["tnum"]);
        div()
            .id(id("row"))
            .flex()
            .items_center()
            .gap(px(COLUMN_GAP))
            .min_h(px(ROW_HEIGHT))
            .px(px(8.))
            .rounded(radius_md())
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .cursor_pointer()
            .hover(|s| s.bg(p.get("state-hover-surface")))
            .on_click(cx.listener(move |this, _, _, cx| this.open_details(&open_visit, cx)))
            .child(
                div()
                    .id(id("date"))
                    .w(px(DATE_W))
                    .flex_none()
                    .truncate()
                    .text_color(p.get("muted-foreground"))
                    .font_features(tnum.clone())
                    .tooltip(vrcx_0_native_kit::components::title_tip(long))
                    .child(date),
            )
            .child(div().flex_1().min_w_0().child(summary))
            .child(
                div()
                    .w(px(CREATOR_W))
                    .flex_none()
                    .min_w_0()
                    .flex()
                    .child(creator),
            )
            .child(
                div()
                    .w(px(TIME_W))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .whitespace_nowrap()
                    .font_features(tnum)
                    .child(row.duration()),
            )
            .child(
                div()
                    .w(px(ACTIONS_W))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(2.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        InstanceActionBar::new(id("bar"), target)
                            .show_refresh(false)
                            .show_info(false),
                    )
                    .child(hint_tooltip(id("more-tip"), more, more_label)),
            )
            .into_any_element()
    }

    /// `PageBackButton` and the heading, `ToolbarStatus`, `ToolbarSearch`
    /// and the open-full-history button.
    fn toolbar(&self, matched: usize, cx: &App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let dialog = self.dialog.clone();
        let back = page_back_button(
            "user-history-back",
            t("dialog.user.info.header", cx),
            move |_, _, cx| {
                dialog.update(cx, |d, cx| {
                    d.tab = "info".into();
                    cx.notify();
                })
            },
            cx,
        );
        let status = if self.query.trim().is_empty() {
            String::new()
        } else {
            format!("{matched}/{}", self.rows.len())
        };
        let open_label = t("view.instance_history.action.open_full", cx);
        // `closeDialog(); navigate('/instance-history?scope=user&id=…&q=…')`.
        let user_id = self.user_id.clone();
        let query = self.query.trim().to_string();
        let open_full = toolbar_icon_button(
            "user-history-open-full",
            "arrow-up-right",
            open_label,
            false,
            false,
            false,
            move |_, window, cx| open_full_history(&user_id, &query, window, cx),
        );
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(back)
            .child(
                div()
                    .text_size(px(text::SM))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.get("muted-foreground"))
                    .child(t("dialog.previous_instances.header", cx)),
            )
            .child(
                div()
                    .mr_auto()
                    .font_features(text_features(&["tnum"]))
                    .child(toolbar_status(status, cx)),
            )
            .child(ToolbarSearch::new("user-history-search", &self.search))
            .when(!self.user_id.is_empty(), |el| {
                el.child(toolbar_actions().child(open_full))
            })
            .into_any_element()
    }

    /// `DialogInstanceHistoryList`.
    fn list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let query = self.query.trim().to_string();
        let matched: Vec<Rc<Visit>> = if query.is_empty() {
            self.rows.clone()
        } else {
            self.rows
                .iter()
                .filter(|v| {
                    let displayed = displayed_text(&v.row, &self.session, &self.users, cx);
                    matches_search(&v.row, &query, &displayed)
                })
                .cloned()
                .collect()
        };
        let capped = matched.len() > LIMIT;
        // `isTruncated`: the loaded history hit its limit.
        let truncated = !self.user_id.is_empty() && self.rows.len() >= LIMIT;
        let toolbar = self.toolbar(matched.len(), cx);
        let body: AnyElement = if matched.is_empty() {
            Empty::new(t("dialog.previous_instances.empty.no_instance_records", cx))
                .description(if query.is_empty() {
                    SharedString::default()
                } else {
                    t("empty_state.search_no_results", cx)
                })
                .bordered()
                .min_h(px(160.))
                .into_any_element()
        } else {
            let head = |w: Option<f32>, label: SharedString, right: bool| {
                let cell = div().truncate();
                let cell = match w {
                    Some(w) => cell.w(px(w)).flex_none(),
                    None => cell.flex_1().min_w_0(),
                };
                if right {
                    cell.flex().justify_end().whitespace_nowrap().child(label)
                } else {
                    cell.child(label)
                }
            };
            let header = div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(COLUMN_GAP))
                .h(px(32.))
                .px(px(12.))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("muted-foreground"))
                .child(head(
                    Some(DATE_W),
                    t("table.previous_instances.date", cx),
                    false,
                ))
                .child(head(None, t("table.previous_instances.world", cx), false))
                .child(head(
                    Some(CREATOR_W),
                    t("table.previous_instances.instance_creator", cx),
                    false,
                ))
                .child(head(
                    Some(TIME_W),
                    t("table.previous_instances.time", cx),
                    true,
                ))
                .child(div().w(px(ACTIONS_W)).flex_none());
            let count = matched.len().min(LIMIT);
            // Header, rows and the `pb-1` / border.
            let height = (32. + count as f32 * ROW_HEIGHT + 6.).min(LIST_MAX_HEIGHT);
            let this = cx.entity();
            let rows = windowed_rows(
                "user-history-list",
                count,
                ROW_HEIGHT,
                move |i, _, cx| this.update(cx, |tab, cx| tab.list_row(i, &matched[i], cx)),
                window,
                cx,
            );
            div()
                .flex()
                .flex_col()
                .h(px(height))
                .min_h_0()
                .border_1()
                .border_color(p.get("border"))
                .rounded(radius_md())
                .child(header)
                .child(
                    ScrollArea::new("user-history-rows")
                        .flex_1()
                        .min_h_0()
                        .child(div().px(px(4.)).pb(px(4.)).child(rows)),
                )
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .min_h_0()
            .child(toolbar)
            .child(body)
            .when(truncated, |el| {
                let key = if query.is_empty() {
                    "dialog.previous_instances.label.showing_recent_only"
                } else {
                    "dialog.previous_instances.label.search_limited_to_recent"
                };
                let label = t_with(key, &[("count", self.rows.len().to_string())], cx);
                let (user_id, search) = (self.user_id.clone(), query.clone());
                el.child(
                    div()
                        .id("user-history-truncated")
                        .text_center()
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .text_color(p.get("muted-foreground"))
                        .rounded(radius_md())
                        .cursor_pointer()
                        .hover(|s| s.text_color(p.get("foreground")))
                        .on_click(move |_, window, cx| {
                            open_full_history(&user_id, &search, window, cx)
                        })
                        .child(label),
                )
            })
            .when(!truncated && capped, |el| {
                el.child(
                    div()
                        .text_center()
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .text_color(p.get("muted-foreground"))
                        .child(t_with(
                            "dialog.previous_instances.label.showing_recent_count",
                            &[("count", format_count(LIMIT))],
                            cx,
                        )),
                )
            })
            .into_any_element()
    }
}

impl Render for HistoryTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.seen.changed() {
            self.load(cx);
        }
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let body: AnyElement = match self.status.clone() {
            Status::Running => div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .min_h(px(208.))
                .text_size(px(text::SM))
                .text_color(muted)
                .child(spinner_sized("user-history-spinner", 16., muted))
                .child(t("common.loading", cx))
                .into_any_element(),
            Status::Error(message) => {
                alert("", message, AlertVariant::Destructive, cx).into_any_element()
            }
            Status::Ready => match &self.detail {
                Some((_, panel)) => {
                    // `max-h-[90vh]`, less the dialog's chrome and tab strip.
                    let max = (css(window.viewport_size().height) * 0.9 - 32. - 96.).max(240.);
                    panel.update(cx, |p, _| p.set_max_height(max));
                    panel.clone().into_any_element()
                }
                None => self.list(window, cx),
            },
        };
        entity_dialog_tab_content("user-dialog-instance-history", window, cx)
            .flex()
            .flex_col()
            .min_h_0()
            .child(body)
    }
}

/// `UserDialogInstanceHistoryTab` for the dialog's user.
pub(super) fn history_tab(
    d: &UserDialog,
    this: &Entity<UserDialog>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (session, user_id, dialog) = (d.session.clone(), d.user_id.clone(), this.clone());
    let key =
        ElementId::Name(format!("user-dialog-history-state:{user_id}:{}", d.history_epoch).into());
    window
        .use_keyed_state(key, cx, |window, cx| {
            HistoryTab::new(session, user_id, dialog, window, cx)
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_count_defaults_to_none() {
        assert_eq!(cached_count("usr_unknown"), 0);
        COUNTS.with(|c| c.borrow_mut().insert("usr_a".into(), 3));
        assert_eq!(cached_count("usr_a"), 3);
    }

    #[test]
    fn visits_sort_newest_first_and_keep_ties_in_order() {
        let visit = |uid: u64, created_at: &str| {
            Rc::new(Visit {
                uid,
                row: InstanceRow {
                    id: 0,
                    created_at: created_at.into(),
                    location: String::new(),
                    world_id: String::new(),
                    world_name: String::new(),
                    group_name: String::new(),
                    time: 0,
                },
                events: Vec::new(),
            })
        };
        let rows = newest_first(vec![
            visit(1, "2024-01-01T00:00:00Z"),
            visit(2, "2024-03-01T00:00:00Z"),
            visit(3, "2024-01-01T00:00:00Z"),
        ]);
        let uids: Vec<u64> = rows.iter().map(|v| v.uid).collect();
        assert_eq!(uids, [2, 1, 3]);
    }
}
