//! Reorder mode of `useMyGroupsPageState` (`enterReorderMode`,
//! `cancelReorder`, `saveReorder`, `moveGroup`, `moveGroupToOrderEdge`)
//! and `MyGroupsReorderList`: a draft of the in-game order that is only
//! written to the registry on Done.

use gpui::{div, prelude::*, AnyElement, Context, FontWeight, SharedString, Window};
use vrcx_0_host_desktop::vrchat_registry::{get_group_order, set_group_order};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::Tooltip;
use vrcx_0_native_kit::page::loading_state;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::sortable::{SortableArea, SortableItem};
use vrcx_0_native_kit::theme::{text, text_features, theme};
use vrcx_0_native_kit::tile::object_radius;

use super::api::user_error;
use super::rows::{
    matches_search, move_group_in_order, move_group_to_edge, normalize_group_order, Edge, GroupRow,
};
use super::MyGroupsPage;
use crate::entity::actions::toast;
use crate::entity::table_prefs::grid_columns;
use crate::entity::user::image_url;

/// The list's `minmax(16rem, 1fr)` cells with `gap-1.5`.
const ROW_MIN: f32 = 256.;
const ROW_GAP: f32 = 6.;

/// `edgeButtons`.
const EDGE_BUTTONS: [(Edge, &str, &str); 2] = [
    (Edge::Top, "arrow-up-to-line", "view.my_groups.move_to_top"),
    (
        Edge::Bottom,
        "arrow-down-to-line",
        "view.my_groups.move_to_bottom",
    ),
];

impl MyGroupsPage {
    // ------------------------------------------------------------ State

    /// `reorderIds`: the draft over the groups the page has.
    pub(super) fn reorder_ids(&self) -> Vec<String> {
        match &self.draft_order {
            Some(draft) => normalize_group_order(draft, &self.group_ids()),
            None => Vec::new(),
        }
    }

    /// `reorderDirty`.
    fn reorder_dirty(&self) -> bool {
        if self.draft_order.is_none() {
            return false;
        }
        let saved = self.normalized_order();
        self.reorder_ids()
            .iter()
            .enumerate()
            .any(|(index, id)| saved.get(index) != Some(id))
    }

    /// `reorderDragEnabled`: dragging only while not searching.
    pub(super) fn reorder_drag_enabled(&self) -> bool {
        self.reorder_query.trim().is_empty()
    }

    /// `reorderLoading`.
    pub(super) fn reorder_loading(&self) -> bool {
        self.reorder_mode && self.draft_order.is_none()
    }

    /// `reorderRows`: the draft's groups that match the reorder search,
    /// with their 1-based position in the whole order.
    fn reorder_rows(&self) -> Vec<(GroupRow, usize)> {
        self.reorder_ids()
            .iter()
            .enumerate()
            .filter_map(|(index, id)| {
                let group = self.groups.iter().find(|g| g.id == *id)?;
                matches_search(group, &self.reorder_query).then(|| (group.clone(), index + 1))
            })
            .collect()
    }

    // ---------------------------------------------------------- Actions

    /// `exitReorder`.
    pub(super) fn exit_reorder(&mut self, cx: &mut Context<Self>) {
        self.reorder_seq += 1;
        self.reorder_mode = false;
        self.draft_order = None;
        cx.notify();
    }

    /// `enterReorderMode`: clears the selection and the reorder search,
    /// reads the in-game order afresh and starts the draft from it.
    pub(super) fn enter_reorder_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.order_capable {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let user_id = self.current_user(cx);
        self.reorder_seq += 1;
        let seq = self.reorder_seq;
        self.selection.clear();
        self.reorder_query.clear();
        self.reorder_search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.draft_order = None;
        self.reorder_mode = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let order = backend
                .call(move |_| get_group_order(&user_id).map_err(|e| e.to_string()))
                .await
                .unwrap_or_else(|| Err("The runtime stopped.".to_string()));
            let _ = this.update(cx, |page, cx| {
                if page.reorder_seq != seq {
                    return;
                }
                match order {
                    Ok(order) => {
                        // A refresh in flight must not undo the fresh read.
                        page.order_seq += 1;
                        page.draft_order = Some(normalize_group_order(&order, &page.group_ids()));
                        page.in_game_order = order;
                        cx.notify();
                    }
                    Err(message) => {
                        page.exit_reorder(cx);
                        let fallback = t("view.my_groups.order_load_failed", cx);
                        toast(ToastKind::Error, user_error(&message, &fallback), cx);
                    }
                }
            });
        })
        .detach();
    }

    /// `cancelReorder`.
    pub(super) fn cancel_reorder(&mut self, cx: &mut Context<Self>) {
        if !self.order_saving {
            self.exit_reorder(cx);
        }
    }

    /// `saveReorder`: Done writes the draft when it changed, then leaves.
    pub(super) fn save_reorder(&mut self, cx: &mut Context<Self>) {
        if self.order_saving || self.draft_order.is_none() {
            return;
        }
        if !self.reorder_dirty() {
            self.cancel_reorder(cx);
            return;
        }
        let (Some(backend), user_id) =
            (self.session.read(cx).backend.clone(), self.current_user(cx))
        else {
            return;
        };
        let seq = self.reorder_seq;
        let ids = self.reorder_ids();
        self.order_saving = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let to_save = ids.clone();
            let saved = backend
                .call(move |_| {
                    set_group_order(&user_id, &to_save)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("The runtime stopped.".to_string()));
            let _ = this.update(cx, |page, cx| {
                page.order_saving = false;
                cx.notify();
                if page.reorder_seq != seq {
                    return;
                }
                match saved {
                    Ok(()) => {
                        page.order_seq += 1;
                        page.in_game_order = ids;
                        page.exit_reorder(cx);
                        crate::revisions::bump(crate::revisions::Topic::Groups, cx);
                        page.groups_seen.mark();
                    }
                    Err(message) => {
                        let fallback = t("view.my_groups.order_save_failed", cx);
                        toast(ToastKind::Error, user_error(&message, &fallback), cx);
                    }
                }
            });
        })
        .detach();
    }

    /// `applyDraft`.
    fn apply_draft(&mut self, next: Option<Vec<String>>, cx: &mut Context<Self>) {
        if let Some(next) = next {
            if !self.order_saving && self.draft_order.is_some() {
                self.draft_order = Some(next);
                cx.notify();
            }
        }
    }

    /// `moveGroup`: a drop of `id` on `over`, while not searching.
    pub(super) fn move_group(&mut self, id: &str, over: &str, cx: &mut Context<Self>) {
        if !self.reorder_drag_enabled() {
            return;
        }
        let ids = self.reorder_ids();
        let next = ids
            .iter()
            .position(|o| o == over)
            .and_then(|to| move_group_in_order(&ids, id, to));
        self.apply_draft(next, cx);
    }

    /// `moveGroupToOrderEdge`.
    fn move_group_to_order_edge(&mut self, id: &str, edge: Edge, cx: &mut Context<Self>) {
        let next = move_group_to_edge(&self.reorder_ids(), id, edge);
        self.apply_draft(next, cx);
    }

    // ---------------------------------------------------------- Drawing

    /// The reorder body: loading, the list, or the empty state.
    pub(super) fn reorder_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.reorder_loading() {
            return loading_state(
                "my-groups-reorder-loading",
                t("common.loading", cx),
                EmptyVariant::Page,
                cx,
            )
            .into_any_element();
        }
        let rows = self.reorder_rows();
        if rows.is_empty() {
            let title = if self.reorder_query.is_empty() {
                t("view.my_groups.empty_title", cx)
            } else {
                t("view.my_groups.empty_search", cx)
            };
            return Empty::new(title)
                .variant(EmptyVariant::Page)
                .icon("users-round")
                .into_any_element();
        }
        let list = self.reorder_list(&rows, cx);
        self.scroll_area("my-groups-reorder-scroll", list, window, cx)
    }

    /// `MyGroupsReorderList`.
    fn reorder_list(&self, rows: &[(GroupRow, usize)], cx: &mut Context<Self>) -> AnyElement {
        let (cols, _) = grid_columns(self.layout_width(), ROW_MIN, ROW_GAP);
        let total = self.reorder_ids().len();
        let drag_enabled = self.reorder_drag_enabled();
        let disabled = self.order_saving;
        let items: Vec<AnyElement> = rows
            .iter()
            .map(|(group, position)| {
                let row = self.reorder_item(group, *position, total, drag_enabled, disabled, cx);
                let name = group.label().to_string();
                SortableItem::new(&self.sortable, group.id.clone(), row)
                    .whole()
                    .disabled(!drag_enabled || disabled)
                    .label(t_with("view.my_groups.drag_handle", &[("name", name)], cx))
                    .into_any_element()
            })
            .collect();
        let ids: Vec<SharedString> = rows.iter().map(|(g, _)| g.id.clone().into()).collect();
        SortableArea::new(&self.sortable, ids)
            .grid()
            .grid_cols(cols.max(1) as u16)
            .gap(px(ROW_GAP))
            .w_full()
            .pb(px(16.))
            .children(items.into_iter().map(|item| div().min_w_0().child(item)))
            .into_any_element()
    }

    /// `MyGroupsReorderItem`: grip, position, icon, name and code, and the
    /// move-to-top / move-to-bottom buttons.
    fn reorder_item(
        &self,
        group: &GroupRow,
        position: usize,
        total: usize,
        drag_enabled: bool,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let endpoint = self.session.read(cx).endpoint.clone();
        let icon_url = image_url(&group.icon_url, 128, &endpoint);
        let id = group.id.clone();
        let name = group.label().to_string();
        let code = group.code();
        let row_group = SharedString::from(format!("my-group-reorder-row-{id}"));

        let grip = div()
            .flex_none()
            .size(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .when(drag_enabled, |el| {
                el.child(icon("grip-vertical", 14., p.alpha("muted-foreground", 60.)))
            });

        let position_label = div()
            .flex_none()
            .w(px(24.))
            .text_right()
            .text_size(px(text::XS))
            .text_color(muted)
            .font_features(text_features(&["tnum"]))
            .child(position.to_string());

        let mut label = div().flex_1().min_w_0().child(
            div()
                .truncate()
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .font_weight(FontWeight::MEDIUM)
                .child(SharedString::from(name.clone())),
        );
        if !code.is_empty() {
            label = label.child(
                div()
                    .truncate()
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(SharedString::from(code)),
            );
        }

        let mut row = div()
            .group(row_group.clone())
            .relative()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(6.))
            .py(px(4.))
            .pr(px(4.))
            .pl(px(2.))
            .rounded(object_radius())
            .border_1()
            .border_color(p.get("object-border"))
            .bg(p.get("object-surface"))
            .hover(|s| {
                s.border_color(p.get("object-border-hover"))
                    .bg(p.get("object-surface-hover"))
            })
            .when(drag_enabled && !disabled, |el| el.cursor_grab())
            .child(grip)
            .child(position_label)
            .child(super::cards::group_avatar(&icon_url, 40., 10., cx))
            .child(label);

        for (edge, icon_name, label_key) in EDGE_BUTTONS {
            let label = t(label_key, cx);
            let at_edge = position
                == match edge {
                    Edge::Top => 1,
                    Edge::Bottom => total,
                };
            let page = cx.weak_entity();
            let move_id = id.clone();
            let button = Button::new(format!("my-group-reorder-{edge:?}-{id}"), "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconXs)
                .icon(icon_name)
                .disabled(disabled || at_edge)
                .on_click(move |_, _, cx| {
                    let id = move_id.clone();
                    let _ =
                        page.update(cx, |page, cx| page.move_group_to_order_edge(&id, edge, cx));
                });
            // `edgeActionsOnHover`: shown on hover while dragging is on.
            let holder = div()
                .flex_none()
                .when(drag_enabled, |el| {
                    el.opacity(0.)
                        .group_hover(row_group.clone(), |s| s.opacity(1.))
                })
                .child(Tooltip::new(
                    format!("my-group-reorder-tip-{edge:?}-{id}"),
                    button,
                    label,
                ));
            row = row.child(holder);
        }
        row.into_any_element()
    }
}
