//! The `tool-my-groups` page (`MyGroupsPage.tsx`): the groups of the
//! signed-in user in owned / joined sections beside their invitations,
//! join requests and blocked groups, with an edit mode that drags the
//! in-game order and runs leave and visibility batches over a selection.
//!
//! `useMyGroupsPageState` is [`MyGroupsPage`] itself, the membership lists
//! are in [`membership`], the batch controller in [`batch`], the cards in
//! [`cards`] and the pure rules in [`rows`].
//!
//! The batch progress event is read from `Session::ancillary` under
//! [`batch::PROGRESS_EVENT`] (the session keeps runtime events there).

mod api;
mod batch;
mod cards;
mod membership;
mod rows;

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui::{
    canvas, div, prelude::*, px, AnyElement, App, Context, Entity, SharedString, Subscription,
    Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_application::social::VrchatGroupUserGroupsInput;
use vrcx_0_contracts::{resolve_config_key, ConfigWriteEntry};
use vrcx_0_host_desktop::host_capabilities::{require_host_capability, HostCapability};
use vrcx_0_host_desktop::vrchat_registry::{get_group_order, set_group_order};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::page::{
    empty_state, loading_state, page_back_button, page_body, page_scaffold, page_title,
    page_toolbar, page_toolbar_row, toolbar_actions, toolbar_refresh_button, toolbar_search_state,
    toolbar_status, toolbar_views, ToolbarSearch,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::sortable::{SortableArea, SortableState, Strategy};
use vrcx_0_native_kit::theme::{text, theme};

pub(crate) use self::api::response_json;
use self::api::user_error;
use self::batch::Batch;
use self::membership::Membership;
use self::rows::{
    matches_search, move_group_in_order, normalize_group_order, sort_rows, split_sections,
    GroupRow, SectionKey, Sort,
};
use crate::entity::actions::{self, toast};
use crate::session::Session;

/// Bumped by [`notify_changed`] (`useMyGroupsRevisionStore.bumpRevision`).
static REVISION: AtomicU64 = AtomicU64::new(0);

/// A group dialog that joined or left a group calls this; the page
/// reloads its groups the next time it is drawn.
#[allow(dead_code)] // called by the group dialog once it is ported
pub fn notify_changed() {
    REVISION.fetch_add(1, Ordering::AcqRel);
}

/// `GROUP_GRID_CLASS_NAME`: `minmax(14rem, 1fr)` cells with `gap-2`.
const CARD_MIN: f32 = 224.;
const CARD_GAP: f32 = 8.;

/// The columns of a grid of `minmax(min, 1fr)` cells inside `width`, and
/// the cell width.
fn grid_columns(width: f32, min: f32, gap: f32) -> (usize, f32) {
    let min = min.min(width.max(1.));
    let cols = (((width + gap) / (min + gap)).floor() as usize).max(1);
    (cols, (width - gap * (cols as f32 - 1.)) / cols as f32)
}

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
    edit_mode: bool,
    selected: HashSet<String>,
    in_game_order: Vec<String>,
    order_saving: bool,
    /// `registryPrefs.available` and its reason.
    order_capable: bool,
    order_reason: String,
    open_sections: [bool; 4],
    sortable: Entity<SortableState>,
    content_width: f32,
    /// The user the data was requested for.
    loaded_for: String,
    load_seq: u64,
    order_seq: u64,
    membership: Membership,
    batch: Batch,
    seen_revision: u64,
    _subs: Vec<Subscription>,
}

impl MyGroupsPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search =
            toolbar_search_state(Some(&t("dialog.user.action.search_groups", cx)), window, cx);
        let page = cx.entity().downgrade();
        let sortable = cx.new(|_| {
            SortableState::new(Strategy::Rect)
                .distance(6.)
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
            edit_mode: false,
            selected: HashSet::new(),
            in_game_order: Vec::new(),
            order_saving: false,
            order_capable: false,
            order_reason: String::new(),
            open_sections: SectionKey::ALL.map(|key| key.default_open()),
            sortable,
            content_width: 0.,
            loaded_for: String::new(),
            load_seq: 0,
            order_seq: 0,
            membership: Membership::default(),
            batch: Batch::default(),
            seen_revision: REVISION.load(Ordering::Acquire),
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
            // The account changed: no edit mode, no selection.
            self.edit_mode = false;
            self.selected.clear();
            self.batch.run += 1;
            self.batch.busy = false;
            self.batch.progress = None;
            self.reset_membership();
            self.load_groups(false, cx);
            self.load_membership(cx);
            self.probe_order(cx);
        }
    }

    // ------------------------------------------------------- Preferences

    /// `useMyGroupsSectionPreferences`: the saved open states.
    fn load_preferences(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let saved = backend
                .call(|h| {
                    SectionKey::ALL.map(|key| h.config_bool(key.config_key(), key.default_open()))
                })
                .await;
            if let Some(saved) = saved {
                let _ = this.update(cx, |page, cx| {
                    page.open_sections = saved;
                    cx.notify();
                });
            }
        })
        .detach();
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
                        page.error = user_error(&message, &fallback);
                        page.status = Load::Error;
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
                page.in_game_order = order.and_then(Result::ok).unwrap_or_default();
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------ Derived data

    pub(crate) fn order_editable(&self) -> bool {
        self.edit_mode && self.order_capable
    }

    fn normalized_order(&self) -> Vec<String> {
        let ids: Vec<String> = self
            .groups
            .iter()
            .map(|g| g.id.clone())
            .filter(|id| !id.is_empty())
            .collect();
        normalize_group_order(&self.in_game_order, &ids)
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

    fn all_selected(&self) -> bool {
        let visible = self.visible_groups();
        !visible.is_empty()
            && visible
                .iter()
                .filter(|g| !g.id.is_empty())
                .all(|g| self.selected.contains(&g.id))
    }

    // ----------------------------------------------------------- Actions

    fn toggle_selected(&mut self, id: &str, cx: &mut Context<Self>) {
        if id.is_empty() {
            return;
        }
        if !self.selected.remove(id) {
            self.selected.insert(id.to_string());
        }
        cx.notify();
    }

    fn toggle_select_all(&mut self, cx: &mut Context<Self>) {
        if self.all_selected() {
            self.selected.clear();
        } else {
            self.selected = self
                .visible_groups()
                .into_iter()
                .map(|g| g.id)
                .filter(|id| !id.is_empty())
                .collect();
        }
        cx.notify();
    }

    fn set_sort(&mut self, sort: Sort, cx: &mut Context<Self>) {
        self.sort_manual = true;
        self.sort = sort;
        cx.notify();
    }

    fn enter_edit_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.order_capable {
            self.query.clear();
            self.search
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.sort = Sort::InGame;
        }
        self.edit_mode = true;
        self.refresh_order(cx);
        cx.notify();
    }

    fn exit_edit_mode(&mut self, cx: &mut Context<Self>) {
        self.edit_mode = false;
        self.selected.clear();
        cx.notify();
    }

    /// `moveGroup`: the order is saved to the registry, and put back when
    /// that fails.
    fn move_group(&mut self, id: &str, over: &str, cx: &mut Context<Self>) {
        if !self.order_editable() || self.order_saving {
            return;
        }
        let order = self.normalized_order();
        let Some(to) = order.iter().position(|o| o == over) else {
            return;
        };
        let Some(next) = move_group_in_order(&order, id, to) else {
            return;
        };
        let (Some(backend), user_id) =
            (self.session.read(cx).backend.clone(), self.current_user(cx))
        else {
            return;
        };
        let previous = std::mem::replace(&mut self.in_game_order, next.clone());
        // An in-flight refresh must not undo the move.
        self.order_seq += 1;
        self.order_saving = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let saved = backend
                .call(move |_| {
                    set_group_order(&user_id, &next)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("The runtime stopped.".to_string()));
            let _ = this.update(cx, |page, cx| {
                page.order_saving = false;
                if let Err(message) = saved {
                    page.in_game_order = previous;
                    let fallback = t("view.my_groups.order_save_failed", cx);
                    toast(ToastKind::Error, user_error(&message, &fallback), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_all(&mut self, cx: &mut Context<Self>) {
        self.load_groups(true, cx);
        self.load_membership(cx);
    }
}

// ------------------------------------------------------------- Drawing

impl MyGroupsPage {
    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let back = {
            let page = page.clone();
            page_back_button(
                "my-groups-back",
                t("nav_tooltip.tools", cx),
                move |_, window, cx| {
                    let _ = &page;
                    actions::navigate("tools".to_string(), window, cx);
                },
                cx,
            )
        };
        let header = page_toolbar().child(
            page_toolbar_row()
                .items_center()
                .child(back)
                .child(page_title(t("view.tools.group.my_groups", cx), cx)),
        );

        // The sort select: the in-game option needs the registry.
        let sorts: Vec<Sort> = Sort::ALL
            .into_iter()
            .filter(|s| *s != Sort::InGame || self.order_capable)
            .collect();
        let selected = sorts.iter().position(|s| *s == self.sort).unwrap_or(0);
        let sort_page = page.clone();
        let sorts_for_change = sorts.clone();
        let select = Select::new(
            "my-groups-sort",
            sorts.iter().map(|s| t(s.label_key(), cx)),
            selected,
            200.,
        )
        .small()
        .on_change(move |index, _, cx| {
            if let Some(sort) = sorts_for_change.get(index).copied() {
                let _ = sort_page.update(cx, |page, cx| page.set_sort(sort, cx));
            }
        });
        // `SelectTrigger disabled={editMode}`: dimmed and not pressable.
        let select = div()
            .relative()
            .flex_none()
            .when(self.edit_mode, |el| el.opacity(0.5))
            .child(select)
            .when(self.edit_mode, |el| {
                el.child(div().absolute().size_full().top_0().left_0().occlude())
            });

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
        let edit_page = page;
        let edit_button = Button::new(
            "my-groups-edit",
            if self.edit_mode {
                t("view.my_groups.exit_edit_mode", cx)
            } else {
                t("view.my_groups.edit_mode", cx)
            },
        )
        .variant(ButtonVariant::Outline)
        .size(ButtonSize::Sm)
        .disabled(self.batch.busy || self.order_saving)
        .on_click(move |_, window, cx| {
            let _ = edit_page.update(cx, |page, cx| {
                if page.edit_mode {
                    page.exit_edit_mode(cx);
                } else {
                    page.enter_edit_mode(window, cx);
                }
            });
        });

        let mut toolbar = page_toolbar().child(
            page_toolbar_row()
                .child(
                    toolbar_views()
                        .flex_wrap()
                        .child(select)
                        .child(toolbar_status(
                            t_with(
                                "view.my_groups.group_count",
                                &[("count", self.groups.len().to_string())],
                                cx,
                            ),
                            cx,
                        )),
                )
                .child(div().ml_auto().child(
                    ToolbarSearch::new("my-groups-search", &self.search).disabled(self.edit_mode),
                ))
                .child(toolbar_actions().child(refresh).child(edit_button)),
        );
        if self.edit_mode {
            let hint = if !self.order_capable {
                let reason = if self.order_reason.is_empty() {
                    t("view.my_groups.order_unavailable_reason_fallback", cx).to_string()
                } else {
                    self.order_reason.clone()
                };
                t_with(
                    "view.my_groups.order_unavailable",
                    &[("reason", reason)],
                    cx,
                )
            } else if self.session.read(cx).game_running {
                t("view.my_groups.order_game_running", cx)
            } else {
                t("view.my_groups.order_hint", cx)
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

    /// The scrolling content: the sorted grid in edit mode, else the
    /// pending, own, joined and blocked sections.
    fn content(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let visible = self.visible_groups();
        let pending = self.membership.lists.pending();
        let blocked = self.membership.lists.blocked.clone();
        let width = if self.content_width > 0. {
            self.content_width
        } else {
            600.
        };
        let (cols, cell) = grid_columns(width, CARD_MIN, CARD_GAP);

        let body: AnyElement = if self.edit_mode {
            let order_index: std::collections::HashMap<&str, usize> = visible
                .iter()
                .enumerate()
                .map(|(i, g)| (g.id.as_str(), i))
                .collect();
            let cards: Vec<AnyElement> = visible
                .iter()
                .map(|g| {
                    let card = self.group_card(
                        g,
                        cell,
                        order_index.get(g.id.as_str()).copied().unwrap_or(0),
                        cx,
                    );
                    div().min_w_0().child(card).into_any_element()
                })
                .collect();
            let ids: Vec<SharedString> = visible.iter().map(|g| g.id.clone().into()).collect();
            SortableArea::new(&self.sortable, ids)
                .grid()
                .grid_cols(cols as u16)
                .gap(px(CARD_GAP))
                .w_full()
                .pb(px(56.))
                .children(cards)
                .into_any_element()
        } else {
            let mut sections = div().flex().flex_col().gap(px(4.)).w_full();
            if !pending.is_empty() {
                let cards: Vec<AnyElement> = pending
                    .iter()
                    .map(|row| self.membership_card(row, cx))
                    .collect();
                let grid = self.grid(cards, cols).into_any_element();
                sections = sections.child(self.section(
                    SectionKey::Pending,
                    pending.len(),
                    Some(grid),
                    cx,
                ));
            }
            for (key, groups) in split_sections(&visible, &self.loaded_for) {
                let cards: Vec<AnyElement> = groups
                    .iter()
                    .map(|g| self.group_card(g, cell, 0, cx))
                    .collect();
                let grid = self.grid(cards, cols).into_any_element();
                sections = sections.child(self.section(key, groups.len(), Some(grid), cx));
            }
            if !blocked.is_empty() {
                let cards: Vec<AnyElement> = blocked
                    .iter()
                    .map(|row| self.membership_card(row, cx))
                    .collect();
                let grid = self.grid(cards, cols).into_any_element();
                sections = sections.child(self.section(
                    SectionKey::Blocked,
                    blocked.len(),
                    Some(grid),
                    cx,
                ));
            }
            sections.into_any_element()
        };

        let page = cx.weak_entity();
        let measure = canvas(
            move |bounds, _, cx| {
                let width = f32::from(bounds.size.width);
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
            .id("my-groups-scroll")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_y_scroll()
            .p(px(2.))
            .child(div().relative().w_full().child(measure).child(body))
            .into_any_element()
    }

    fn body(&mut self, cx: &mut Context<Self>) -> AnyElement {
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
        if has_groups || (!self.edit_mode && has_pending) {
            return self.content(cx);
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A group dialog changed the memberships while this page was away.
        let revision = REVISION.load(Ordering::Acquire);
        if revision != self.seen_revision {
            self.seen_revision = revision;
            self.load_groups(true, cx);
            self.load_membership(cx);
        }
        let toolbar = self.toolbar(cx);
        let body = self.body(cx);
        let bar =
            (self.edit_mode && !self.visible_groups().is_empty()).then(|| self.selection_bar(cx));
        page_scaffold(false)
            .relative()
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
