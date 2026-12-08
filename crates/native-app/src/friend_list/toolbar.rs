//! `FriendListToolbar` and its `FriendListFilterDropdown` /
//! `FriendListSearchScopeDropdown` (`FriendListViewParts.tsx`).

use gpui::{div, prelude::*, AnyElement, Context};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::data_table::table_column_visibility_menu;
use vrcx_0_native_kit::i18n::{t, t_count, t_with};
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuItem};
use vrcx_0_native_kit::page::{
    page_toolbar, page_toolbar_row, search_scope_trigger, toolbar_actions, toolbar_filter_menu,
    toolbar_overflow_menu, toolbar_status, toolbar_views, ToolbarSearch,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::text;

use super::state::SEARCH_FILTERS;
use super::FriendListPage;

impl FriendListPage {
    /// `FriendListSearchScopeDropdown`.
    fn scope_menu(&self, cx: &mut Context<Self>) -> DropdownMenu {
        let page = cx.entity().downgrade();
        let mut menu = DropdownMenu::new(
            "fl-scope",
            search_scope_trigger(
                "fl-scope-trigger",
                "list-filter",
                t("view.friend_list.search_scope", cx),
                !self.scopes.is_empty(),
            ),
        )
        .align(Align::End)
        .width(224.);
        for (id, label_key) in SEARCH_FILTERS {
            let page = page.clone();
            menu = menu.entry(
                MenuItem::new(t(label_key, cx))
                    .checked(self.scopes.contains(id))
                    .keep_open()
                    .on_select(move |_, cx| {
                        let _ = page.update(cx, |p, cx| p.toggle_scope(id, cx));
                    }),
            );
        }
        menu
    }

    /// `FriendListToolbar`.
    pub(super) fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.entity().downgrade();
        let (bulk, selected) = {
            let shared = self.shared.borrow();
            (shared.bulk, shared.selected.len())
        };
        let can = self.user_and_endpoint(cx).is_some();
        let fetching = self.is_mutual_fetching(cx);
        let status = fetching.then(|| {
            let (current, total) = self.mutual_progress_now(cx);
            t_with(
                "view.friend_list.loading.loading_mutual_friends_progress",
                &[
                    ("current", current.to_string()),
                    ("total", total.to_string()),
                ],
                cx,
            )
        });

        let row = if bulk {
            let unfriend = {
                let page = page.clone();
                Button::new(
                    "fl-bulk-unfriend",
                    t("view.friend_list.bulk_unfriend_selection", cx),
                )
                .variant(ButtonVariant::Destructive)
                .icon("user-minus")
                .loading(self.bulk_deleting)
                .disabled(selected == 0 || self.bulk_deleting)
                .on_click(move |_, window, cx| {
                    let _ = page.update(cx, |p, cx| p.bulk_unfriend_selected(window, cx));
                })
            };
            let cancel = {
                let page = page.clone();
                Button::new("fl-bulk-cancel", t("common.actions.cancel", cx))
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Default)
                    .disabled(self.bulk_deleting)
                    .on_click(move |_, _, cx| {
                        let _ = page.update(cx, |p, cx| p.set_bulk_mode(false, cx));
                    })
            };
            let count = t_count(
                "view.friend_list.bulk_selected",
                selected as i64,
                &[("count", selected.to_string())],
                cx,
            );
            page_toolbar_row()
                .child(
                    toolbar_views().child(
                        div()
                            .text_size(px(text::SM))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(count),
                    ),
                )
                .child(ToolbarSearch::new("fl-search", &self.search))
                .child(toolbar_actions().child(unfriend).child(cancel))
        } else {
            // `FriendListFilterDropdown`.
            let favorites_loaded = self.favorites_loaded(cx);
            let filter = {
                let page = page.clone();
                toolbar_filter_menu("fl-filter", usize::from(self.favorites_only), cx).entry(
                    MenuItem::new(t("view.friend_list.favorites_only_tooltip", cx))
                        .checked(self.favorites_only)
                        .disabled(!favorites_loaded)
                        .keep_open()
                        .on_select(move |_, cx| {
                            let _ = page.update(cx, |p, cx| p.toggle_favorites_only(cx));
                        }),
                )
            };
            let mutual = {
                let page = page.clone();
                let opted_out = self
                    .session
                    .read(cx)
                    .current_user
                    .get("hasSharedConnectionsOptOut")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                Button::new(
                    "fl-load-mutual",
                    t("view.friend_list.load_mutual_friends", cx),
                )
                .variant(ButtonVariant::Outline)
                .icon("waypoints")
                .loading(fetching)
                .disabled(
                    opted_out
                        || fetching
                        || !can
                        || crate::mutual_graph::context::room_scan_running(),
                )
                .on_click(move |_, _, cx| {
                    let _ = page.update(cx, |p, cx| p.load_mutual_friends(cx));
                })
            };
            let details = {
                let page = page.clone();
                Button::new("fl-load-details", t("view.friend_list.load", cx))
                    .variant(ButtonVariant::Outline)
                    .icon("user-round-search")
                    .loading(self.is_loading_details(cx))
                    .disabled(!can)
                    .on_click(move |_, window, cx| {
                        let _ = page.update(cx, |p, cx| p.load_friend_details(window, cx));
                    })
            };
            let columns = table_column_visibility_menu("fl-columns", &self.table, cx);
            let overflow = {
                let page = page.clone();
                toolbar_overflow_menu("fl-overflow", cx).entry(
                    MenuItem::new(t("view.friend_list.bulk_unfriend", cx))
                        .icon("user-minus")
                        .disabled(!can)
                        .on_select(move |_, cx| {
                            let _ = page.update(cx, |p, cx| p.set_bulk_mode(true, cx));
                        }),
                )
            };
            page_toolbar_row()
                .child(toolbar_views().child(filter))
                .child(ToolbarSearch::new("fl-search", &self.search).trailing(self.scope_menu(cx)))
                .child(
                    toolbar_actions()
                        .child(mutual)
                        .child(details)
                        .children(columns)
                        .child(overflow),
                )
        };
        page_toolbar()
            .child(row)
            .when_some(status, |el, text| el.child(toolbar_status(text, cx)))
            .into_any_element()
    }
}
