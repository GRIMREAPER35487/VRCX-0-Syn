//! `FavoritesToolbar`: the sort, the search with its world scope, the order
//! button, refresh, the view options and the import, export and share
//! menu.

use gpui::{div, prelude::*, AnyElement, Context};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::overlay::{DropdownMenu, MenuEntry, MenuItem, Select};
use vrcx_0_native_kit::page::{
    page_toolbar, page_toolbar_row, search_scope_trigger, toolbar_actions, toolbar_overflow_menu,
    toolbar_refresh_button, toolbar_view_menu, toolbar_views, ToolbarSearch,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::density::Density;
use super::model::SortValue;
use super::{act, data, FavoritesPage, Kind};

impl FavoritesPage {
    /// The sort options of the page's kind, in menu order.
    fn sort_options(&self) -> Vec<SortValue> {
        let mut options = vec![SortValue::Name, SortValue::Date, SortValue::Custom];
        if self.kind == Kind::World {
            options.push(SortValue::Players);
        }
        options
    }

    fn sort_label(sort: SortValue, cx: &gpui::App) -> gpui::SharedString {
        match sort {
            SortValue::Name => t("view.search.avatar.sort_name", cx),
            SortValue::Date => t("view.favorite.label.sort_by_date", cx),
            SortValue::Custom => t("view.favorite.label.sort_by_custom", cx),
            SortValue::Players => t("view.favorite.label.sort_by_players", cx),
        }
    }

    /// The search field's placeholder for the current mode.
    pub(crate) fn search_placeholder(&self, cx: &gpui::App) -> String {
        if self.kind == Kind::World && self.tag_mode {
            t("view.favorite.worlds.search_tags", cx).to_string()
        } else {
            data::page_config(self.kind, &|key| t(key, cx).to_string()).search_placeholder
        }
    }

    pub(crate) fn toolbar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let editing = self.order_editing();
        let sort_options = self.sort_options();
        let selected = sort_options
            .iter()
            .position(|s| *s == self.sort)
            .unwrap_or(0);
        let page = cx.weak_entity();
        let sort = {
            let labels: Vec<gpui::SharedString> = sort_options
                .iter()
                .map(|s| Self::sort_label(*s, cx))
                .collect();
            Select::new("favorites-sort", labels, selected, 176.)
                .disabled(editing)
                .on_change(move |index, _, cx| {
                    let Some(sort) = sort_options.get(index).copied() else {
                        return;
                    };
                    let _ = page.update(cx, |page, cx| {
                        if !page.order_editing() {
                            page.set_sort(sort, cx);
                        }
                    });
                })
        };

        // The world search scope (name or tags).
        let scope = (self.kind == Kind::World).then(|| {
            let mut menu = DropdownMenu::new(
                "favorites-search-scope",
                search_scope_trigger(
                    "favorites-search-scope-trigger",
                    "list-filter",
                    t("view.favorite.worlds.search_mode", cx),
                    self.tag_mode,
                ),
            )
            .width(160.);
            for (tag, key) in [
                (false, "view.favorite.worlds.search_mode_name"),
                (true, "view.favorite.worlds.search_mode_tag"),
            ] {
                menu = menu.entry(
                    MenuItem::new(t(key, cx))
                        .checked(self.tag_mode == tag)
                        .on_select(act(cx, move |page, window, cx| {
                            page.tag_mode = tag;
                            let placeholder = page.search_placeholder(cx);
                            page.search
                                .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
                            page.rebuild(cx);
                        })),
                );
            }
            menu
        });
        let mut search = ToolbarSearch::new("favorites-search", &self.search)
            .disabled(editing)
            .on_clear(act(cx, |page, _, cx| {
                page.query.clear();
                page.rebuild(cx);
            }));
        if let Some(scope) = scope {
            search = search.trailing(scope);
        }

        // The order button.
        let order = (self.can_save_order() || editing).then(|| {
            Button::new(
                "favorites-order",
                if editing {
                    t("view.favorite.order.exit_edit", cx)
                } else {
                    t("view.favorite.order.edit", cx)
                },
            )
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .on_click(cx.listener(|page, _, _, cx| page.toggle_order_editing(cx)))
        });

        // The view options: the density.
        let mut view =
            toolbar_view_menu("favorites-view", cx).label(t("view.friends_locations.density", cx));
        for density in [Density::Standard, Density::Compact] {
            view = view.entry(
                MenuItem::new(t(density.label_key(), cx))
                    .checked(self.density == density)
                    .keep_open()
                    .on_select(act(cx, move |page, _, cx| page.set_density(density, cx))),
            );
        }

        // Import, export and, for worlds, the shared collections.
        let mut more = toolbar_overflow_menu("favorites-more", cx)
            .entry(
                MenuItem::new(t("view.favorite.import", cx))
                    .icon("upload")
                    .on_select(act(cx, |page, window, cx| page.open_import(window, cx))),
            )
            .entry(
                MenuItem::new(t("view.favorite.export", cx))
                    .icon("download")
                    .on_select(act(cx, |page, window, cx| page.open_export(window, cx))),
            );
        if self.kind == Kind::World {
            more = more.entry(MenuEntry::Separator).entry(
                MenuItem::new(t("view.favorite.share_collection.action.open_manage", cx))
                    .icon("external-link")
                    .on_select(act(cx, |page, _, cx| page.open_manage(cx))),
            );
        }

        let refresh = toolbar_refresh_button(
            "favorites-refresh",
            self.refreshing,
            false,
            act(cx, |page, _, cx| page.refresh(cx)),
            cx,
        );

        let hint = editing.then(|| {
            div()
                .px(px(6.))
                .text_size(px(text::XS))
                .text_color(p.get("muted-foreground"))
                .child(t("view.favorite.order.hint", cx))
        });

        page_toolbar()
            .child(
                page_toolbar_row()
                    .child(toolbar_views().flex_none().child(sort))
                    .child(search)
                    .child(
                        toolbar_actions()
                            .ml_auto()
                            .children(order)
                            .child(refresh)
                            .child(view)
                            .child(more),
                    ),
            )
            .children(hint)
            .into_any_element()
    }
}
