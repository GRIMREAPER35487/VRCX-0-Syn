//! The `tool-my-groups` page (`MyGroupsPage.tsx`): the groups of the
//! signed-in user in ownership or visibility sections beside their
//! invitations, join requests and blocked groups. Browse mode selects
//! groups (Escape clears) and runs leave and visibility batches over the
//! selection; reorder mode drags a draft of the in-game order and saves it
//! on Done.
//!
//! `useMyGroupsPageState` is [`MyGroupsPage`] itself, the membership lists
//! are in [`membership`], the batch controller in [`batch`], the cards in
//! [`cards`], the reorder list in [`reorder`] and the pure rules in
//! [`rows`].
//!
//! The batch progress event is read from `Session::ancillary` under
//! [`batch::PROGRESS_EVENT`] (the session keeps runtime events there).

mod api;
mod batch;
mod cards;
mod membership;
mod reorder;
mod rows;

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{
    canvas, div, prelude::*, AnyElement, App, Context, Entity, FocusHandle, Focusable,
    KeyDownEvent, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_application::social::VrchatGroupUserGroupsInput;
use vrcx_0_contracts::{resolve_config_key, ConfigWriteEntry};
use vrcx_0_host_desktop::host_capabilities::{require_host_capability, HostCapability};
use vrcx_0_host_desktop::vrchat_registry::get_group_order;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::overlay::Tooltip;
use vrcx_0_native_kit::page::{
    empty_state, loading_state, page_back_button, page_body, page_scaffold, page_title,
    page_toolbar, page_toolbar_row, toolbar_actions, toolbar_refresh_button, toolbar_status,
    toolbar_views, ToolbarSearch,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::sortable::{SortableState, Strategy};
use vrcx_0_native_kit::theme::{text, theme};

pub(crate) use self::api::response_json;
use self::api::user_error;
use self::batch::Batch;
use self::membership::Membership;
use self::rows::{
    group_sections, matches_search, normalize_group_order, sort_rows, GroupBy, GroupRow,
    SectionKey, Sort,
};
use crate::entity::actions;
use crate::entity::table_prefs::grid_columns;
use crate::gallery::model::Selection;
use crate::revisions::{Seen, Topic, Visit};
use crate::session::Session;

/// Bumped by [`notify_changed`] (`useMyGroupsRevisionStore.bumpRevision`).
static REVISION: AtomicU64 = AtomicU64::new(0);

/// A group dialog that joined or left a group calls this; the page
/// reloads its groups the next time it is drawn.
pub fn notify_changed() {
    REVISION.fetch_add(1, Ordering::AcqRel);
}

/// `GROUP_GRID_CLASS_NAME`: `minmax(14rem, 1fr)` cells with `gap-2`.
const CARD_MIN: f32 = 224.;
const CARD_GAP: f32 = 8.;

/// `LoadStatus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Load {
    Idle,
    Running,
    Ready,
    Error,
}

pub struct MyGroupsPage {
    session: Entity<Session>,
    search: Entity<InputState>,
    query: String,
    groups: Vec<GroupRow>,
    status: Load,
    error: String,
    sort: Sort,
    sort_manual: bool,
    /// `useTileSelectionState` over the open sections' groups.
    selection: Selection,
    in_game_order: Vec<String>,
    order_saving: bool,
    /// `registryPrefs.available` and its reason.
    order_capable: bool,
    order_reason: String,
    /// `useMyGroupsSectionPreferences`.
    group_by: GroupBy,
    open_sections: [bool; 7],
    /// `reorderMode`, `draftOrder`, `reorderSearch`.
    reorder_mode: bool,
    draft_order: Option<Vec<String>>,
    reorder_search: Entity<InputState>,
    reorder_query: String,
    /// `reorderSequenceRef`.
    reorder_seq: u64,
    sortable: Entity<SortableState>,
    /// Takes the keys for `useClearSelectionOnEscape`.
    focus: FocusHandle,
    content_width: f32,
    /// The user the data was requested for.
    loaded_for: String,
    load_seq: u64,
    order_seq: u64,
    membership: Membership,
    batch: Batch,
    /// Your groups or your place in one changed.
    groups_seen: Seen,
    /// Invitations, roles and the in-game order also change outside the app.
    visit: Visit,
    _subs: Vec<Subscription>,
}

impl MyGroupsPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = vrcx_0_native_kit::input::localized_input_state(
            "dialog.user.action.search_groups",
            window,
            cx,
        );
        let reorder_search = vrcx_0_native_kit::input::localized_input_state(
            "dialog.user.action.search_groups",
            window,
            cx,
        );
        let page = cx.entity().downgrade();
        let sortable = cx.new(|_| {
            SortableState::new(Strategy::Rect)
                .distance(4.)
                .on_drag_end(move |end, _, cx| {
                    let Some(over) = end.over.clone().filter(|_| !end.canceled) else {
                        return;
                    };
                    let active = end.active.to_string();
                    let _ = page.update(cx, |page, cx| page.move_group(&active, &over, cx));
                })
        });
        let subs = vec![
            cx.observe(&session, |page, _, cx| page.on_session(cx)),
            cx.subscribe_in(&search, window, |page, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    if page.query != value {
                        page.query = value;
                        cx.notify();
                    }
                }
            }),
            cx.subscribe_in(
                &reorder_search,
                window,
                |page, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = input.read(cx).value().to_string();
                        if page.reorder_query != value {
                            page.reorder_query = value;
                            cx.notify();
                        }
                    }
                },
            ),
        ];
        let mut page = Self {
            session,
            search,
            query: String::new(),
            groups: Vec::new(),
            status: Load::Idle,
            error: String::new(),
            sort: Sort::Alphabetical,
            sort_manual: false,
            selection: Selection::default(),
            in_game_order: Vec::new(),
            order_saving: false,
            order_capable: false,
            order_reason: String::new(),
            group_by: GroupBy::Ownership,
            open_sections: SectionKey::ALL.map(|key| key.default_open()),
            reorder_mode: false,
            draft_order: None,
            reorder_search,
            reorder_query: String::new(),
            reorder_seq: 0,
            sortable,
            focus: cx.focus_handle(),
            content_width: 0.,
            loaded_for: String::new(),
            load_seq: 0,
            order_seq: 0,
            membership: Membership::default(),
            batch: Batch::default(),
            groups_seen: Seen::new(Topic::Groups),
            visit: Visit::preloaded(Duration::from_secs(60)),
            _subs: subs,
        };
        page.load_preferences(cx);
        page.on_session(cx);
        page
    }

    pub(crate) fn current_user(&self, cx: &App) -> String {
        let s = self.session.read(cx);
        if s.ready() {
            s.user_id.to_string()
        } else {
            String::new()
        }
    }

    /// `useEffect` keyed by `currentUserId`.
    fn on_session(&mut self, cx: &mut Context<Self>) {
        self.update_batch_progress(cx);
        let user = self.current_user(cx);
        if user != self.loaded_for {
            self.loaded_for = user;
            // The account changed: no selection (`resetToken`), no reorder
            // mode.
            self.selection.clear();
            self.exit_reorder(cx);
            self.batch.run += 1;
            self.batch.busy = false;
            self.batch.progress = None;
            // The other account's groups go before the new ones arrive.
            self.groups.clear();
            self.in_game_order.clear();
            self.visit.mark();
            self.reset_membership();
            self.load_groups(false, cx);
            self.load_membership(cx);
            self.probe_order(cx);
        }
    }

    // ------------------------------------------------------- Preferences

    /// `useMyGroupsSectionPreferences`: the saved grouping and open states.
    fn load_preferences(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let saved = backend
                .call(|h| {
                    (
                        h.config_string(GroupBy::CONFIG_KEY, GroupBy::Ownership.value()),
                        SectionKey::ALL
                            .map(|key| h.config_bool(key.config_key(), key.default_open())),
                    )
                })
                .await;
            if let Some((group_by, open)) = saved {
                let _ = this.update(cx, |page, cx| {
                    page.group_by = GroupBy::from_config(&group_by);
                    page.open_sections = open;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// `setGroupBy`.
    fn set_group_by(&mut self, group_by: GroupBy, cx: &mut Context<Self>) {
        self.group_by = group_by;
        cx.notify();
        self.session.update(cx, |s, cx| {
            s.set_config(
                vec![(GroupBy::CONFIG_KEY, group_by.value().to_string())],
                cx,
            )
        });
    }

    fn toggle_section(&mut self, key: SectionKey, cx: &mut Context<Self>) {
        let open = !self.open_sections[key.index()];
        self.open_sections[key.index()] = open;
        cx.notify();
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let entries = vec![ConfigWriteEntry {
            key: resolve_config_key(key.config_key()),
            value: if open { "true" } else { "false" }.into(),
        }];
        cx.background_spawn(async move {
            if let Some(Err(error)) = backend.call(move |h| h.config_set_values(entries)).await {
                tracing::warn!("config write failed: {error}");
            }
        })
        .detach();
    }

    // -------------------------------------------------------------- Data

    /// `load(force)`.
    fn load_groups(&mut self, _force: bool, cx: &mut Context<Self>) {
        self.load_seq += 1;
        let seq = self.load_seq;
        let user_id = self.current_user(cx);
        let backend = self.session.read(cx).backend.clone();
        let (false, Some(backend)) = (user_id.is_empty(), backend) else {
            self.groups.clear();
            self.status = Load::Idle;
            cx.notify();
            return;
        };
        self.status = Load::Running;
        self.error.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let response = h
                        .groups()
                        .user_groups(VrchatGroupUserGroupsInput { user_id })
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "VRChat group request failed")
                })
                .await
                .unwrap_or_else(|| Err("The runtime stopped.".to_string()));
            let _ = this.update(cx, |page, cx| {
                if page.load_seq != seq {
                    return;
                }
                match result {
                    Ok(json) => {
                        page.groups = json
                            .as_array()
                            .map(|rows| rows.iter().filter_map(GroupRow::from_value).collect())
                            .unwrap_or_default();
                        page.status = Load::Ready;
                    }
                    Err(message) => {
                        let fallback = t("common.error.failed_to_load_data", cx);
                        let text = user_error(&message, &fallback);
                        // A reload that fails keeps the groups shown.
                        if page.groups.is_empty() {
                            page.error = text;
                            page.status = Load::Error;
                        } else {
                            page.status = Load::Ready;
                            actions::toast(ToastKind::Error, text, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `registryPrefs`: whether the in-game order can be read, and then
    /// the order itself.
    fn probe_order(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let status = backend
                .call(|_| {
                    require_host_capability(HostCapability::RegistryPrefs)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |page, cx| {
                page.order_capable = status.is_ok();
                page.order_reason = status.err().unwrap_or_default();
                // The effect that selects the in-game sort once it can.
                if page.order_capable && !page.sort_manual {
                    page.sort = Sort::InGame;
                }
                page.refresh_order(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `refreshInGameOrder`.
    fn refresh_order(&mut self, cx: &mut Context<Self>) {
        self.order_seq += 1;
        let seq = self.order_seq;
        let user_id = self.current_user(cx);
        let backend = self.session.read(cx).backend.clone();
        let (true, false, Some(backend)) = (self.order_capable, user_id.is_empty(), backend) else {
            self.in_game_order.clear();
            cx.notify();
            return;
        };
        cx.spawn(async move |this, cx| {
            let order = backend
                .call(move |_| get_group_order(&user_id).map_err(|e| e.to_string()))
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.order_seq != seq {
                    return;
                }
                // A read that fails keeps the order shown.
                if let Some(Ok(order)) = order {
                    page.in_game_order = order;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ------------------------------------------------------ Derived data

    fn group_ids(&self) -> Vec<String> {
        self.groups
            .iter()
            .map(|g| g.id.clone())
            .filter(|id| !id.is_empty())
            .collect()
    }

    fn normalized_order(&self) -> Vec<String> {
        normalize_group_order(&self.in_game_order, &self.group_ids())
    }

    /// `visibleGroups`.
    pub(crate) fn visible_groups(&self) -> Vec<GroupRow> {
        let filtered: Vec<GroupRow> = self
            .groups
            .iter()
            .filter(|g| matches_search(g, &self.query))
            .cloned()
            .collect();
        sort_rows(&filtered, self.sort, &self.normalized_order())
    }

    /// `sections`: the groups in the layout of `groupBy`, with their open
    /// state.
    fn sections(&self) -> Vec<(SectionKey, Vec<GroupRow>, bool)> {
        group_sections(&self.visible_groups(), &self.loaded_for, self.group_by)
            .into_iter()
            .map(|(key, groups)| (key, groups, self.open_sections[key.index()]))
            .collect()
    }

    /// `selectableIds`: the groups of the open sections, in their order.
    pub(crate) fn selectable_ids(&self) -> Vec<String> {
        self.sections()
            .into_iter()
            .filter(|(_, _, open)| *open)
            .flat_map(|(_, groups, _)| groups)
            .map(|g| g.id)
            .filter(|id| !id.is_empty())
            .collect()
    }

    /// `selectedGroups`.
    pub(crate) fn selected_groups(&self) -> Vec<GroupRow> {
        self.visible_groups()
            .into_iter()
            .filter(|g| self.selection.contains(&g.id))
            .collect()
    }

    // ----------------------------------------------------------- Actions

    /// `selection.selectItem(groupId, checked, { shift })`.
    pub(crate) fn select_item(
        &mut self,
        id: &str,
        checked: bool,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        let keys = self.selectable_ids();
        self.selection.select_item(&keys, id, checked, shift);
        cx.notify();
    }

    /// `selection.toggleSelectAll`.
    fn toggle_select_all(&mut self, cx: &mut Context<Self>) {
        let keys = self.selectable_ids();
        self.selection.toggle_select_all(&keys);
        cx.notify();
    }

    /// `selection.clearSelection`.
    pub(crate) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selection.clear();
        cx.notify();
    }

    fn set_sort(&mut self, sort: Sort, cx: &mut Context<Self>) {
        self.sort_manual = true;
        self.sort = sort;
        cx.notify();
    }

    fn refresh_all(&mut self, cx: &mut Context<Self>) {
        self.load_groups(true, cx);
        self.load_membership(cx);
        // A reorder draft is compared with the order it started from.
        if !self.reorder_mode {
            self.refresh_order(cx);
        }
    }
}

// ------------------------------------------------------------- Drawing

impl MyGroupsPage {
    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let back = page_back_button(
            "my-groups-back",
            t("nav_tooltip.tools", cx),
            |_, window, cx| actions::navigate("tools".to_string(), window, cx),
            cx,
        );
        let header = page_toolbar().child(
            page_toolbar_row()
                .items_center()
                .child(back)
                .child(page_title(t("view.tools.group.my_groups", cx), cx)),
        );
        let row = if self.reorder_mode {
            self.reorder_toolbar_row(cx)
        } else {
            self.browse_toolbar_row(cx)
        };
        let mut toolbar = page_toolbar().child(row);
        if self.reorder_mode {
            let hint = if self.session.read(cx).game_running {
                t("view.my_groups.order_game_running", cx)
            } else if self.reorder_drag_enabled() {
                t("view.my_groups.order_hint", cx)
            } else {
                t("view.my_groups.order_search_hint", cx)
            };
            toolbar = toolbar.child(
                div()
                    .px(px(6.))
                    .text_size(px(text::XS))
                    .text_color(theme(cx).palette().get("muted-foreground"))
                    .child(hint),
            );
        }
        div().child(header).child(toolbar).into_any_element()
    }

    /// The reorder toolbar: the title, the reorder search, Cancel and Done.
    fn reorder_toolbar_row(&self, cx: &mut Context<Self>) -> gpui::Div {
        let page = cx.weak_entity();
        let loading = self.reorder_loading();
        let cancel_page = page.clone();
        let cancel = Button::new("my-groups-reorder-cancel", t("common.actions.cancel", cx))
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .disabled(self.order_saving)
            .on_click(move |_, _, cx| {
                let _ = cancel_page.update(cx, |page, cx| page.cancel_reorder(cx));
            });
        let done = Button::new(
            "my-groups-reorder-done",
            t("view.my_groups.reorder_done", cx),
        )
        .size(ButtonSize::Sm)
        .disabled(self.order_saving || loading)
        .on_click(move |_, _, cx| {
            let _ = page.update(cx, |page, cx| page.save_reorder(cx));
        });
        page_toolbar_row()
            .child(
                toolbar_views().min_w_0().child(
                    toolbar_status(t("view.my_groups.reorder_title", cx), cx)
                        .min_w_0()
                        .truncate(),
                ),
            )
            .child(
                div().ml_auto().child(
                    ToolbarSearch::new("my-groups-reorder-search", &self.reorder_search)
                        .disabled(loading),
                ),
            )
            .child(toolbar_actions().child(cancel).child(done))
    }

    /// The browse toolbar: sort, group by, count, search, refresh and
    /// Reorder.
    fn browse_toolbar_row(&self, cx: &mut Context<Self>) -> gpui::Div {
        let page = cx.weak_entity();

        // The sort select: the in-game option needs the registry.
        let selected = Sort::ALL.iter().position(|s| *s == self.sort).unwrap_or(0);
        let sort_page = page.clone();
        let mut select = Select::new(
            "my-groups-sort",
            Sort::ALL.iter().map(|s| t(s.label_key(), cx)),
            selected,
            200.,
        )
        .small()
        .leading_icon("arrow-up-down")
        .on_change(move |index, _, cx| {
            if let Some(sort) = Sort::ALL.get(index).copied() {
                let _ = sort_page.update(cx, |page, cx| page.set_sort(sort, cx));
            }
        });
        if !self.order_capable {
            if let Some(index) = Sort::ALL.iter().position(|s| *s == Sort::InGame) {
                select = select.disabled_options([index]);
            }
        }
        let select = div().relative().flex_none().child(select);

        // The group-by select (`groupByOptions`).
        let group_by_page = page.clone();
        let group_by = Select::new(
            "my-groups-group-by",
            GroupBy::ALL.iter().map(|g| t(g.label_key(), cx)),
            GroupBy::ALL
                .iter()
                .position(|g| *g == self.group_by)
                .unwrap_or(0),
            200.,
        )
        .leading_icon("layers")
        .small()
        .on_change(move |index, _, cx| {
            if let Some(group_by) = GroupBy::ALL.get(index).copied() {
                let _ = group_by_page.update(cx, |page, cx| page.set_group_by(group_by, cx));
            }
        });
        // `aria-label={t('view.my_groups.group_by')}` on the trigger.
        let group_by = div()
            .id("my-groups-group-by-field")
            .aria_label(t("view.my_groups.group_by", cx))
            .relative()
            .flex_none()
            .child(group_by);

        let refresh_page = page.clone();
        let refresh = toolbar_refresh_button(
            "my-groups-refresh",
            self.status == Load::Running,
            self.batch.busy,
            move |_, cx| {
                let _ = refresh_page.update(cx, |page, cx| page.refresh_all(cx));
            },
            cx,
        );
        let reorder_page = page;
        let reorder_button = Button::new("my-groups-reorder", t("view.my_groups.reorder_mode", cx))
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .disabled(self.batch.busy || !self.order_capable || self.groups.is_empty())
            .on_click(move |_, window, cx| {
                let _ = reorder_page.update(cx, |page, cx| page.enter_reorder_mode(window, cx));
            });
        // `Tooltip disabled={orderCapable}`: why the order can't be set.
        let reorder: AnyElement = if self.order_capable {
            reorder_button.into_any_element()
        } else {
            let reason = if self.order_reason.is_empty() {
                t("view.my_groups.order_unavailable_reason_fallback", cx).to_string()
            } else {
                self.order_reason.clone()
            };
            Tooltip::new(
                "my-groups-reorder-unavailable",
                reorder_button,
                t_with(
                    "view.my_groups.order_unavailable",
                    &[("reason", reason)],
                    cx,
                ),
            )
            .into_any_element()
        };

        page_toolbar_row()
            .child(
                toolbar_views()
                    .min_w_0()
                    .flex_wrap()
                    .child(select)
                    .child(group_by)
                    .child(toolbar_status(
                        t_with(
                            "view.my_groups.group_count",
                            &[("count", self.groups.len().to_string())],
                            cx,
                        ),
                        cx,
                    )),
            )
            .child(
                div()
                    .ml_auto()
                    .child(ToolbarSearch::new("my-groups-search", &self.search)),
            )
            .child(toolbar_actions().child(refresh).child(reorder))
    }

    /// The content width the grids lay out in.
    pub(super) fn layout_width(&self) -> f32 {
        if self.content_width > 0. {
            self.content_width
        } else {
            600.
        }
    }

    /// The page's scroll area around `body`, measuring its width.
    pub(super) fn scroll_area(
        &self,
        id: &'static str,
        body: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = cx.weak_entity();
        let measure = canvas(
            move |bounds, _, cx| {
                let width = css(bounds.size.width);
                let _ = page.update(cx, |page, cx| {
                    if (page.content_width - width).abs() > 0.5 {
                        page.content_width = width;
                        cx.notify();
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        div()
            .id(id)
            .flex_1()
            .min_h_0()
            .min_w_0()
            .smooth_scroll_y(window, cx)
            .p(px(2.))
            .child(div().relative().w_full().child(measure).child(body))
            .into_any_element()
    }

    /// The scrolling content of browse mode: the pending sections, the
    /// group sections of `groupBy`, and the blocked section.
    fn content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pending = self.membership.lists.pending();
        let blocked = self.membership.lists.blocked.clone();
        let (cols, cell) = grid_columns(self.layout_width(), CARD_MIN, CARD_GAP);

        let mut sections = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .w_full()
            // `selection.hasSelection && 'pb-14'`: room for the bar.
            .when(self.selection.has_selection(), |el| el.pb(px(56.)));
        if !pending.is_empty() {
            let cards = pending.iter().map(|row| self.membership_card(row, cx));
            let section = self.card_section(SectionKey::Pending, cards.collect(), cols, cx);
            sections = sections.child(section);
        }
        for (key, groups, _) in self.sections() {
            let cards = groups.iter().map(|g| self.group_card(g, cell, cx));
            let section = self.card_section(key, cards.collect(), cols, cx);
            sections = sections.child(section);
        }
        if !blocked.is_empty() {
            let cards = blocked.iter().map(|row| self.membership_card(row, cx));
            let section = self.card_section(SectionKey::Blocked, cards.collect(), cols, cx);
            sections = sections.child(section);
        }
        self.scroll_area("my-groups-scroll", sections.into_any_element(), window, cx)
    }

    /// A section whose content is a grid of `cards`.
    fn card_section(
        &self,
        key: SectionKey,
        cards: Vec<AnyElement>,
        cols: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = cards.len();
        let grid = self.grid(cards, cols).into_any_element();
        self.section(key, count, Some(grid), cx)
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.reorder_mode {
            return self.reorder_body(window, cx);
        }
        let has_pending = !self.membership.lists.pending().is_empty()
            || !self.membership.lists.blocked.is_empty();
        let has_groups = !self.visible_groups().is_empty();
        if self.status == Load::Running && self.groups.is_empty() {
            return loading_state(
                "my-groups-loading",
                t("common.loading", cx),
                EmptyVariant::Page,
                cx,
            )
            .into_any_element();
        }
        if self.status == Load::Error {
            let page = cx.weak_entity();
            return empty_state(
                String::new(),
                Some(&self.error.clone()),
                EmptyVariant::Page,
                cx,
            )
            .child(
                Button::new("my-groups-retry", t("common.action.retry", cx))
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, _, cx| {
                        let _ = page.update(cx, |page, cx| page.load_groups(true, cx));
                    }),
            )
            .into_any_element();
        }
        if has_groups || has_pending {
            return self.content(window, cx);
        }
        let description = if self.query.is_empty() {
            t("view.my_groups.empty_description", cx)
        } else {
            t("view.my_groups.empty_search", cx)
        };
        vrcx_0_native_kit::layout::Empty::new(t("view.my_groups.empty_title", cx))
            .variant(EmptyVariant::Page)
            .icon("users-round")
            .description(description)
            .into_any_element()
    }
}

impl Render for MyGroupsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The memberships changed on another screen, or the page was opened
        // again.
        let changed = self.groups_seen.changed();
        let reopened = self.visit.reopened() && self.status != Load::Running;
        if changed || reopened {
            self.refresh_all(cx);
        }
        // `useTileSelectionState`: selected groups that are no longer
        // listed (searched away, in a closed section, gone) drop out.
        if self.selection.has_selection() {
            let keys = self.selectable_ids();
            self.selection.retain_available(&keys);
        }
        let toolbar = self.toolbar(cx);
        let body = self.body(window, cx);
        let bar = (!self.reorder_mode && (self.selection.has_selection() || self.batch.busy))
            .then(|| self.selection_bar(cx));
        page_scaffold(false)
            .relative()
            .track_focus(&self.focus)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|page, _, window, cx| {
                    // Take the keys unless something inside (a search
                    // field) already has them.
                    if !page.focus.contains_focused(window, cx) {
                        window.focus(&page.focus, cx);
                    }
                }),
            )
            .on_key_down(cx.listener(|page, event: &KeyDownEvent, window, cx| {
                // `useClearSelectionOnEscape`: not while a text field has
                // the keys.
                if event.keystroke.key == "escape"
                    && page.selection.has_selection()
                    && !page.search.read(cx).focus_handle(cx).is_focused(window)
                    && !page
                        .reorder_search
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                {
                    page.clear_selection(cx);
                }
            }))
            .child(toolbar)
            .child(page_body().child(body))
            .children(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::membership::Kind;
    use super::rows::is_own_group;
    use super::*;

    #[test]
    fn grid_fits_whole_columns() {
        assert_eq!(grid_columns(600., 224., 8.).0, 2);
        assert_eq!(grid_columns(100., 224., 8.), (1, 100.));
        let (cols, cell) = grid_columns(1000., 224., 8.);
        assert_eq!(cols, 4);
        assert!((cell * 4. + 24. - 1000.).abs() < 0.01);
    }

    #[test]
    fn membership_kinds_are_distinct() {
        assert_ne!(Kind::Invited, Kind::Requested);
        assert!(is_own_group(
            &GroupRow::from_value(&serde_json::json!({"id": "grp_1", "ownerId": "usr_1"})).unwrap(),
            "usr_1"
        ));
    }
}
