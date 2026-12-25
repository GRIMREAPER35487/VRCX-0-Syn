//! `FavoritesContentPanel`: the group's title and share button, the virtual
//! grid of cards (or its skeleton, empty and error states), the order-edit
//! grid and the selection bar.

use std::rc::Rc;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{
    canvas, div, list, prelude::*, AnyElement, Context, FontWeight, ListOffset, SharedString,
    Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use vrcx_0_native_kit::components::{skeleton, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_count, t_with};
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::overlay::{
    popover_header, Align, DropdownMenu, MenuEntry, MenuItem, Popover,
};
use vrcx_0_native_kit::page::empty_state;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::sortable::{SortableArea, SortableItem};
use vrcx_0_native_kit::theme::{text, theme};

use super::card::{favorite_card, CardEnv};
use super::density::{self, Config};
use super::model::{GroupView, Source};
use super::transfer::{is_over_capacity, Mode};
use super::{act, kept_top, FavoritesPage, Kind, LoadStatus};

/// Width used before the grid has been measured.
const DEFAULT_WIDTH: f32 = 880.;
/// The grid's right padding (`pr-2`), the scrollbar's lane.
const LANE: f32 = 8.;

/// `favoriteMoveTargetLabel`.
fn target_label(target: &GroupView) -> String {
    if target.capacity > 0 {
        format!("{} ({}/{})", target.label, target.count, target.capacity)
    } else if target.count > 0 {
        format!("{} ({})", target.label, target.count)
    } else {
        target.label.clone()
    }
}

impl FavoritesPage {
    /// The columns and the card width for `width` of grid.
    fn columns(config: &Config, width: f32) -> (usize, f32) {
        let (min, gap) = (config.grid_min_width(), config.grid_gap());
        let cols = (((width + gap) / (min + gap)).floor() as usize).max(1);
        let col_w = ((width - gap * (cols as f32 - 1.)) / cols as f32).max(1.);
        (cols, col_w)
    }

    fn card_env(&self, config: Config, col_w: f32, card_h: f32, cx: &Context<Self>) -> CardEnv {
        CardEnv {
            page: cx.weak_entity(),
            session: self.session.clone(),
            config,
            col_w,
            card_h,
            items: self.content.clone(),
            selection_active: !self.selected.is_empty() || self.order_editing(),
            selected: self.selected.clone(),
            show_group_label: self.search_active(),
            removing: self.removing.clone(),
            editing_order: self.order_editing(),
            current_avatar: super::current_avatar(self.session.read(cx)),
        }
    }

    pub(crate) fn content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let searching = self.search_active();
        let group = self.selected_group().cloned();
        let title: String = if searching {
            super::data::page_config(self.kind, &|key| t(key, cx).to_string()).search_placeholder
        } else if let Some(group) = &group {
            group.label.clone()
        } else {
            t("view.favorites.empty.no_group_selected", cx).to_string()
        };
        let subtitle = if searching {
            let count = self.content.len();
            t_with(
                if count == 1 {
                    "view.favorites.dynamic.search_results_singular"
                } else {
                    "view.favorites.dynamic.search_results_plural"
                },
                &[("count", count.to_string())],
                cx,
            )
            .to_string()
        } else if let Some(group) = &group {
            if group.capacity > 0 {
                format!("{}/{}", group.count, group.capacity)
            } else {
                group.count.to_string()
            }
        } else {
            String::new()
        };

        let share = group
            .clone()
            .filter(|_| self.kind == Kind::World)
            .map(|group| self.share_button(group, cx));
        let header = div()
            .flex()
            .flex_none()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .mb(px(12.))
            .pl(px(2.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(text::BASE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .when(!subtitle.is_empty(), |el| {
                        el.child(
                            div()
                                .truncate()
                                .text_size(px(text::XS))
                                .text_color(muted)
                                .child(subtitle),
                        )
                    }),
            )
            .children(share);

        let body = self.content_body(window, cx);
        let bar = (!self.selected.is_empty()).then(|| self.selection_bar(cx));
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .pl(px(26.))
            .child(header)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(body)
                    .children(bar),
            )
            .into_any_element()
    }

    /// `ShareCollectionButton` with its first-use coachmark.
    fn share_button(&self, group: GroupView, cx: &mut Context<Self>) -> AnyElement {
        let button = Button::new(
            "favorites-share",
            t("view.favorite.share_collection.action.menu", cx),
        )
        .variant(ButtonVariant::Outline)
        .size(ButtonSize::Sm)
        .icon("share-2")
        .on_click(cx.listener(move |page, _, window, cx| {
            if page.coachmark_open {
                page.dismiss_coachmark(cx);
            }
            page.open_share(Some(group.clone()), window, cx);
        }));
        let (title, description, dismiss) = (
            t("view.favorite.share_collection.coachmark.title", cx),
            t("view.favorite.share_collection.coachmark.description", cx),
            t("view.favorite.share_collection.coachmark.dismiss", cx),
        );
        let page = cx.weak_entity();
        Popover::new("favorites-share-coachmark", button)
            .default_open(self.coachmark_open)
            .align(Align::End)
            .content(move |close, _window, cx| {
                let dismiss_button = Button::new("favorites-coachmark-dismiss", dismiss)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, window, cx| {
                        let _ = page.update(cx, |page, cx| page.dismiss_coachmark(cx));
                        close(window, cx);
                    });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(popover_header(title, description, cx))
                    .child(div().flex().justify_end().child(dismiss_button))
            })
            .into_any_element()
    }

    /// The grid, or the state that stands in for it.
    fn content_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let config = density::config(self.kind, self.density);
        let width = if self.content_width > 0. {
            self.content_width
        } else {
            DEFAULT_WIDTH
        };
        let grid_width = (width - LANE).max(1.);
        let (cols, col_w) = Self::columns(&config, grid_width);
        let measure = {
            let page = cx.weak_entity();
            canvas(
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
            .size_full()
        };
        let show_group_label = self.search_active();
        let card_h = density::card_height(&config, col_w, show_group_label);

        let inner: AnyElement = if self.status == LoadStatus::Running && self.content.is_empty() {
            self.skeleton_grid(cols, col_w, card_h, &config, cx)
        } else if let LoadStatus::Error(detail) = &self.status {
            empty_state(
                t("view.favorite.error.favorites_failed_to_load", cx),
                Some(detail),
                EmptyVariant::Panel,
                cx,
            )
            .icon("triangle-alert")
            .into_any_element()
        } else if self.content.is_empty() {
            self.empty_content(cx)
        } else if self.order_editing() {
            self.order_grid(&config, col_w, card_h, window, cx)
        } else {
            self.virtual_grid(&config, cols, col_w, card_h, window, cx)
        };
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(measure)
            .child(inner)
            .into_any_element()
    }

    fn skeleton_grid(
        &self,
        cols: usize,
        col_w: f32,
        card_h: f32,
        config: &Config,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let gap = config.grid_gap();
        let rows = 6;
        let cell = |row: usize, col: usize, cx: &mut Context<Self>| {
            skeleton(
                format!("favorites-sk-{row}-{col}"),
                col_w,
                card_h,
                false,
                cx,
            )
        };
        div()
            .flex()
            .flex_col()
            .gap(px(gap))
            .overflow_hidden()
            .size_full()
            .children((0..rows).map(|row| {
                div()
                    .flex()
                    .gap(px(gap))
                    .children((0..cols).map(|col| cell(row, col, cx)))
            }))
            .into_any_element()
    }

    /// The empty and no-group states.
    fn empty_content(&self, cx: &mut Context<Self>) -> AnyElement {
        let kind = self.kind.key();
        let searching = self.search_active();
        let (title, description) = if searching {
            (
                t("common.no_matching_records", cx),
                t("view.favorite.label.try_a_different_search_term", cx),
            )
        } else if self.selected_group().is_none() {
            (
                t("view.favorites.empty.no_group_selected", cx),
                t("empty_state.favorite_choose_group_description", cx),
            )
        } else {
            (
                t(&format!("empty_state.favorite_{kind}s_title"), cx),
                t(&format!("empty_state.favorite_{kind}s_description"), cx),
            )
        };
        let mut empty = empty_state(title, Some(&description), EmptyVariant::Panel, cx)
            .icon(if searching { "search-x" } else { "star" });
        if searching {
            empty = empty.child(
                Button::new("favorites-clear-search", t("empty_state.clear_search", cx))
                    .variant(ButtonVariant::Link)
                    .on_click(cx.listener(|page, _, window, cx| {
                        page.search.update(cx, |s, cx| s.set_value("", window, cx));
                        page.query.clear();
                        page.rebuild(cx);
                    })),
            );
        } else if self.selected_group().is_some() {
            empty = empty.child(
                Button::new(
                    "favorites-find-more",
                    t(&format!("empty_state.find_more_{kind}s"), cx),
                )
                .variant(ButtonVariant::Link)
                .on_click(cx.listener(|page, _, window, cx| page.open_search(window, cx))),
            );
        }
        empty.into_any_element()
    }

    /// The virtualised grid: one list item per row of cards.
    fn virtual_grid(
        &mut self,
        config: &Config,
        cols: usize,
        col_w: f32,
        card_h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let gap = config.grid_gap();
        let rows = self.content.len().div_ceil(cols);
        // A change to any of these starts from the top.
        let context = format!(
            "{cols}|{}|{:?}|{:?}|{}|{}|{}|{}",
            self.density.key(),
            self.sort,
            self.source,
            self.group_key,
            self.search_active(),
            self.tag_mode,
            self.query,
        );
        let same = context == self.list_context;
        let resized = col_w.round() != self.list_col_w;
        // The content is replaced, never changed in place: most frames hold
        // the one the keys came from.
        let keys: Option<Vec<String>> =
            (!same || resized || !Rc::ptr_eq(&self.content, &self.list_content)).then(|| {
                self.list_content = self.content.clone();
                self.content.iter().map(|i| i.key.clone()).collect()
            });
        if let Some(keys) = keys.filter(|keys| !same || resized || *keys != self.list_keys) {
            let top = self.list.logical_scroll_top();
            self.list.reset(rows);
            // The card that led the top row keeps its row. At the very top
            // the view stays there, so that new cards show.
            if same && (top.item_ix > 0 || top.offset_in_item > gpui::px(0.)) {
                if let Some((index, found)) = kept_top(&self.list_keys, &keys, top.item_ix * cols) {
                    self.list.scroll_to(ListOffset {
                        item_ix: index / cols,
                        offset_in_item: if found {
                            top.offset_in_item
                        } else {
                            gpui::px(0.)
                        },
                    });
                }
            }
            self.list_context = context;
            self.list_keys = keys;
            self.list_col_w = col_w.round();
        }
        let env = Rc::new(self.card_env(*config, col_w, card_h, cx));
        let rows_list = list(self.list.clone(), move |ix, _, cx| {
            let start = ix * cols;
            let end = (start + cols).min(env.items.len());
            div()
                .flex()
                .w_full()
                .gap(px(gap))
                .h(px(card_h))
                .mb(px(gap))
                .children((start..end).map(|index| favorite_card(&env, index, cx).flex_none()))
                .into_any_element()
        })
        .size_full();
        let thumb = theme(cx).palette().get("border");
        let bar = Scrollbar::new(&self.list)
            .axis(ScrollbarAxis::Vertical)
            .id("favorites-grid-bar")
            .mode(ScrollbarMode::Always)
            .viewport_from_layout()
            .styles(move |s| {
                let t = move |t: gpui_component::scroll::ScrollbarThumbStyle| {
                    t.bg(thumb).width(px(7.)).inset(px(1.)).radius(px(3.5))
                };
                s.track(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                    .track_hover(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                    .track_active(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                    .thumb(t)
                    .thumb_hover(t)
                    .thumb_active(t)
            });
        div()
            .id("favorites-grid")
            .relative()
            .size_full()
            .overflow_hidden()
            .child(div().size_full().pr(px(LANE)).child(rows_list))
            .child(div().absolute().inset_0().child(bar))
            .child(smooth_wheel(
                "favorites-grid-smooth",
                ScrollTarget::List(self.list.clone()),
                window,
                cx,
            ))
            .into_any_element()
    }

    /// The order-edit grid (`SortableContext` with `rectSortingStrategy`).
    fn order_grid(
        &self,
        config: &Config,
        col_w: f32,
        card_h: f32,

        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let gap = config.grid_gap();
        let env = Rc::new(self.card_env(*config, col_w, card_h, cx));
        let ids: Vec<SharedString> = self
            .content
            .iter()
            .map(|i| SharedString::from(i.key.clone()))
            .collect();
        let mut area = SortableArea::new(&self.sortable, ids)
            .flex()
            .flex_wrap()
            .gap(px(gap))
            .pr(px(LANE));
        for (index, item) in self.content.iter().enumerate() {
            let cell = favorite_card(&env, index, cx);
            area = area.child(
                SortableItem::new(&self.sortable, SharedString::from(item.key.clone()), cell)
                    .whole(),
            );
        }
        div()
            .id("favorites-order-grid")
            .size_full()
            .smooth_scroll_y(window, cx)
            .child(area)
            .into_any_element()
    }

    // ------------------------------------------------------------ Selection bar

    /// `FavoritesSelectionBar` as `SelectionActionBar`.
    fn selection_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let selected = self.selected_items();
        let count = selected.len();
        let disabled = self.avatar_actions_disabled() || self.busy;
        let all = self.all_selected();
        let copy_targets = self.copy_targets(&selected);
        let move_targets = self.move_targets(&selected);

        let ghost = |id: &'static str, label: SharedString| {
            Button::new(id, label)
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
        };
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(px(4.));
        if self.can_save_order() {
            actions = actions
                .child(
                    ghost(
                        "favorites-bar-top",
                        t("view.favorite.order.move_to_top", cx),
                    )
                    .icon("arrow-up-to-line")
                    .on_click(cx.listener(|page, _, _, cx| page.move_selection_to_edge(true, cx))),
                )
                .child(
                    ghost(
                        "favorites-bar-bottom",
                        t("view.favorite.order.move_to_bottom", cx),
                    )
                    .icon("arrow-down-to-line")
                    .on_click(cx.listener(|page, _, _, cx| page.move_selection_to_edge(false, cx))),
                );
        }
        actions = actions
            .child(
                ghost(
                    "favorites-bar-copy-ids",
                    t("view.favorite.action.copy_ids", cx),
                )
                .icon("copy")
                .disabled(disabled)
                .on_click(cx.listener(|page, _, _, cx| page.copy_ids(cx))),
            )
            .child(Self::targets_menu(
                "favorites-bar-copy-to",
                "copy",
                t("view.favorite.action.copy_to", cx),
                Some(t("view.favorite.label.online_favorites_copy_hint", cx)),
                t("view.favorite.action.copy_to", cx),
                copy_targets,
                Mode::Copy,
                count,
                disabled,
                cx,
            ))
            .child(Self::targets_menu(
                "favorites-bar-move",
                "move-right",
                t("view.favorite.action.move", cx),
                None,
                t("view.favorite.action.move_to", cx),
                move_targets,
                Mode::Move,
                count,
                disabled,
                cx,
            ))
            .child(
                ghost(
                    "favorites-bar-remove",
                    t("view.favorite.bulk_unfavorite", cx),
                )
                .icon("trash-2")
                .disabled(disabled)
                .on_click(cx.listener(|page, _, window, cx| page.bulk_remove(window, cx))),
            );
        let pill = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .max_w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("popover"))
            .shadow_md()
            .px(px(8.))
            .py(px(4.))
            .child(div().px(px(8.)).text_size(px(text::SM)).child(t_count(
                "view.favorite.selection.count",
                count as i64,
                &[("count", count.to_string())],
                cx,
            )))
            .child(
                ghost(
                    "favorites-bar-select-all",
                    if all {
                        t("view.favorite.deselect_all", cx)
                    } else {
                        t("view.favorite.select_all", cx)
                    },
                )
                .on_click(cx.listener(|page, _, _, cx| page.toggle_select_all(cx))),
            )
            .child(
                ghost("favorites-bar-clear", t("common.actions.clear", cx))
                    .on_click(cx.listener(|page, _, _, cx| page.clear_selection(cx))),
            )
            .child(actions);
        div()
            .absolute()
            .bottom(px(16.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .px(px(8.))
            .child(pill)
            .into_any_element()
    }

    /// `FavoriteTransferTargetsMenu`: the remote targets, a separator, the
    /// local ones; a target the selection would overfill is disabled.
    #[allow(clippy::too_many_arguments)]
    fn targets_menu(
        id: &'static str,
        glyph: &'static str,
        label: SharedString,
        hint: Option<SharedString>,
        list_label: SharedString,
        targets: Vec<GroupView>,
        mode: Mode,
        count: usize,
        disabled: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut button = Button::new((id, 1usize), label)
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .icon(glyph)
            .disabled(disabled || targets.is_empty());
        if let Some(hint) = hint {
            button = button.title(hint);
        }
        let mut menu = DropdownMenu::new(id, button)
            .align(Align::Center)
            .width(256.)
            .label(list_label);
        let remote = targets.iter().filter(|g| g.source == Source::Remote);
        let local = targets.iter().filter(|g| g.source == Source::Local);
        let entry = |target: &GroupView| -> MenuEntry {
            let picked = target.clone();
            MenuItem::new(target_label(target))
                .disabled(is_over_capacity(target, count as i64))
                .on_select(act(cx, move |page, _, cx| {
                    page.transfer_selection(picked.clone(), mode, cx)
                }))
                .into()
        };
        let remote: Vec<MenuEntry> = remote.map(entry).collect();
        let local: Vec<MenuEntry> = local.map(entry).collect();
        let separate = !remote.is_empty() && !local.is_empty();
        menu = menu.entries(remote);
        if separate {
            menu = menu.separator();
        }
        menu.entries(local).into_any_element()
    }
}
