//! `FavoritesGroupRail`: the VRChat, local and (for avatars) history groups
//! with their menus, the sortable local list and the new-group field.

use gpui::{div, prelude::*, AnyElement, Context, FontWeight, SharedString, Window};
use vrcx_0_native_kit::components::{icon, skeleton, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuEntry, MenuItem, SubMenu};
use vrcx_0_native_kit::panels::count_badge;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::sortable::{SortableArea, SortableItem};
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::model::{GroupView, Source};
use super::{act, FavoritesPage, Kind, LoadStatus};

const VISIBILITY: [(&str, &str, &str); 3] = [
    ("public", "view.favorite.visibility.public", "globe"),
    ("friends", "view.favorite.visibility.friends", "users"),
    ("private", "view.favorite.visibility.private", "lock"),
];

impl FavoritesPage {
    /// `FavoritesGroupRailPanel`.
    pub(crate) fn rail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let config = super::data::page_config(self.kind, &|key| t(key, cx).to_string());
        let remote_loading = self.status == LoadStatus::Running;
        let mut rail = div()
            .id("favorites-rail")
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .gap(px(12.))
            .p(px(8.))
            .smooth_scroll_y(window, cx)
            .child(self.rail_section(
                Source::Remote,
                config.remote_section_title,
                self.view.remote_groups.clone(),
                remote_loading,
                cx,
            ))
            .child(self.rail_section(
                Source::Local,
                config.local_section_title,
                self.view.local_groups.clone(),
                self.refreshing,
                cx,
            ));
        if self.kind == Kind::Avatar {
            rail = rail.child(self.rail_section(
                Source::History,
                t("view.favorite.avatars.local_history", cx).to_string(),
                self.view.history_groups.clone(),
                self.history_loading,
                cx,
            ));
        }
        rail.into_any_element()
    }

    fn rail_section(
        &mut self,
        source: Source,
        title: String,
        groups: Vec<GroupView>,
        loading: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let name = source.key();
        let (glyph, empty_title, empty_description) = match source {
            Source::Remote => (
                "cloud",
                "empty_state.favorite_remote_groups_title",
                "empty_state.favorite_remote_groups_description",
            ),
            Source::Local => (
                "hard-drive",
                "empty_state.favorite_local_groups_title",
                "empty_state.favorite_local_groups_description",
            ),
            Source::History => (
                "history",
                "empty_state.avatar_history_title",
                "empty_state.avatar_history_description",
            ),
        };

        let refresh = (source != Source::Local).then(|| {
            Button::new(format!("favorites-refresh-{name}"), "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("refresh-cw")
                .title(t("common.actions.refresh", cx))
                .loading(loading)
                .disabled(loading)
                .on_click(cx.listener(move |page, _, _, cx| {
                    if source == Source::History {
                        page.load_history(cx);
                    } else {
                        page.refresh(cx);
                    }
                }))
        });
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .mb(px(4.))
            .text_size(px(text::SM))
            .font_weight(FontWeight::SEMIBOLD)
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.))
                    .child(icon(glyph, 16., muted))
                    .child(div().min_w_0().truncate().child(title))
                    .when(!groups.is_empty(), |el| {
                        el.child(count_badge(groups.len(), &p))
                    }),
            )
            .children(refresh);

        let body: AnyElement = if loading && groups.is_empty() {
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .children((0..5).map(|i| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(8.))
                        .py(px(6.))
                        .child(skeleton(
                            format!("rail-sk-icon-{name}-{i}"),
                            16.,
                            16.,
                            true,
                            cx,
                        ))
                        .child(skeleton(
                            format!("rail-sk-text-{name}-{i}"),
                            120.,
                            14.,
                            false,
                            cx,
                        ))
                }))
                .into_any_element()
        } else if groups.is_empty() {
            Empty::new(t(empty_title, cx))
                .description(t(empty_description, cx))
                .variant(EmptyVariant::Inline)
                .into_any_element()
        } else if source == Source::Local {
            let ids: Vec<SharedString> = groups
                .iter()
                .map(|g| SharedString::from(g.key.clone()))
                .collect();
            let mut area = SortableArea::new(&self.rail_sortable, ids)
                .flex()
                .flex_col()
                .gap(px(2.));
            for group in &groups {
                let id = SharedString::from(group.key.clone());
                area = area.child(
                    SortableItem::new(&self.rail_sortable, id, self.rail_row(group, true, cx))
                        .whole(),
                );
            }
            area.into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(groups.iter().map(|g| self.rail_row(g, false, cx)))
                .into_any_element()
        };

        let new_group = (source == Source::Local).then(|| {
            let label = super::data::page_config(self.kind, &|key| t(key, cx).to_string())
                .local_new_group_label;
            if self.creating_group {
                // `onKeyDown`: Escape drops the name, so the blur that
                // follows creates nothing.
                div()
                    .on_key_down(cx.listener(|page, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" {
                            page.cancel_create_group(window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(TextInput::new(&self.new_group).compact(32., 14., 20.))
                    .into_any_element()
            } else {
                Button::new("favorites-new-group", label)
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Default)
                    .icon("plus")
                    .disabled(loading)
                    .on_click(
                        cx.listener(|page, _, window, cx| page.start_create_group(window, cx)),
                    )
                    .into_any_element()
            }
        });

        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(header)
            .child(body)
            .children(new_group)
            .into_any_element()
    }

    /// One group's row (`renderGroupRow`).
    fn rail_row(&self, group: &GroupView, sortable: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let active =
            !self.has_search_input() && self.source == group.source && self.group_key == group.key;
        let hover = if active {
            p.get("state-selected-hover-surface")
        } else {
            p.get("state-hover-surface")
        };
        let surface = active.then(|| p.get("state-selected-surface"));
        let row_id = format!("favorites-rail-{}-{}", group.source.key(), group.key);
        let hover_group: SharedString =
            format!("rail-row-{}-{}", group.source.key(), group.key).into();

        let lead: AnyElement = if sortable && group.visibility.is_empty() {
            div()
                .flex()
                .size(px(16.))
                .flex_none()
                .items_center()
                .justify_center()
                .opacity(0.)
                .group_hover(hover_group.clone(), |s| s.opacity(1.))
                .child(icon("grip-vertical", 16., muted))
                .into_any_element()
        } else if let Some((_, _, glyph)) = VISIBILITY
            .iter()
            .find(|(value, _, _)| *value == group.visibility)
        {
            div()
                .flex_none()
                .child(icon(glyph, 16., muted))
                .into_any_element()
        } else if !group.visibility.is_empty() {
            div()
                .flex_none()
                .text_size(px(text::XS))
                .text_color(muted)
                .child(group.visibility.clone())
                .into_any_element()
        } else {
            div().size(px(16.)).flex_none().into_any_element()
        };
        let count = if group.capacity > 0 {
            format!("{}/{}", group.count, group.capacity)
        } else {
            group.count.to_string()
        };
        let (source, key) = (group.source, group.key.clone());
        let select = div()
            .id(row_id)
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(6.))
            .rounded(radius_md())
            .cursor_pointer()
            .on_click(cx.listener(move |page, _, window, cx| {
                page.select_group(source, key.clone(), window, cx);
            }))
            .child(lead)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(text::SM))
                    .font_weight(FontWeight::MEDIUM)
                    .child(group.label.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(count),
            );

        let menu_id: SharedString =
            format!("favorites-group-menu-{}-{}", group.source.key(), group.key).into();
        let menu = self.group_menu(group, &menu_id, cx);
        div()
            .group(hover_group.clone())
            .flex()
            .w_full()
            .items_center()
            .gap(px(4.))
            .rounded(radius_md())
            .when_some(surface, |el, bg| el.bg(bg))
            .hover(move |s| s.bg(hover))
            .child(select)
            .child(
                div()
                    .flex_none()
                    .pr(px(4.))
                    .when(!active, |el| {
                        el.opacity(0.).group_hover(hover_group, |s| s.opacity(1.))
                    })
                    .child(menu),
            )
            .into_any_element()
    }

    /// `GroupMenu`.
    fn group_menu(
        &self,
        group: &GroupView,
        id: &SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let button = Button::new(
            format!(
                "favorites-group-menu-button-{}-{}",
                group.source.key(),
                group.key
            ),
            "",
        )
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::IconXs)
        .icon("ellipsis")
        .title(t("common.actions.configure", cx));
        let (page, target) = (cx.weak_entity(), group.clone());
        DropdownMenu::deferred(id.clone(), button, move |_, cx| {
            page.update(cx, |page, cx| page.group_menu_entries(&target, cx))
                .unwrap_or_default()
        })
        .align(Align::Start)
        .width(if group.source == Source::Remote {
            208.
        } else {
            192.
        })
        .into_any_element()
    }

    fn group_menu_entries(&self, group: &GroupView, cx: &mut Context<Self>) -> Vec<MenuEntry> {
        let share = self.kind == Kind::World && group.source != Source::History;
        let mut entries: Vec<MenuEntry> = Vec::new();
        let target = group.clone();
        if share {
            let g = target.clone();
            entries.push(
                MenuItem::new(t("view.favorite.share_collection.action.menu", cx))
                    .icon("share-2")
                    .on_select(act(cx, move |page, window, cx| {
                        page.open_share(Some(g.clone()), window, cx)
                    }))
                    .into(),
            );
        }
        match group.source {
            Source::History => {
                entries.push(
                    MenuItem::new(t("common.actions.clear", cx))
                        .destructive()
                        .on_select(act(cx, |page, window, cx| page.clear_history(window, cx)))
                        .into(),
                );
            }
            Source::Remote => {
                let g = target.clone();
                entries.push(
                    MenuItem::new(t("view.favorite.rename_tooltip", cx))
                        .on_select(act(cx, move |page, window, cx| {
                            page.rename_remote_group(g.clone(), window, cx)
                        }))
                        .into(),
                );
                let options: Vec<MenuEntry> = VISIBILITY
                    .iter()
                    .map(|(value, key, _)| {
                        let g = target.clone();
                        let value = *value;
                        MenuItem::new(t(key, cx))
                            .checked(group.visibility == value)
                            .on_select(act(cx, move |page, _, cx| {
                                page.set_group_visibility(g.clone(), value, cx)
                            }))
                            .into()
                    })
                    .collect();
                entries.push(
                    SubMenu::new(t("view.favorite.label.visibility", cx), options)
                        .width(160.)
                        .into(),
                );
                entries.push(MenuEntry::Separator);
                let g = target;
                entries.push(
                    MenuItem::new(t("common.actions.clear", cx))
                        .destructive()
                        .on_select(act(cx, move |page, window, cx| {
                            page.clear_remote_group(g.clone(), window, cx)
                        }))
                        .into(),
                );
            }
            Source::Local => {
                let g = target.clone();
                entries.push(
                    MenuItem::new(t("view.favorite.rename_tooltip", cx))
                        .on_select(act(cx, move |page, window, cx| {
                            page.rename_local_group(g.clone(), window, cx)
                        }))
                        .into(),
                );
                let g = target;
                entries.push(
                    MenuItem::new(t("common.actions.delete", cx))
                        .destructive()
                        .on_select(act(cx, move |page, window, cx| {
                            page.delete_local_group(g.clone(), window, cx)
                        }))
                        .into(),
                );
            }
        }
        entries
    }
}
