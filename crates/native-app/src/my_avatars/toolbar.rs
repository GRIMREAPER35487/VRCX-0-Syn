//! `MyAvatarsToolbar.tsx` with the filter popover and the grid settings
//! (`MyAvatarsViewParts.tsx`).

use gpui::{div, prelude::*, AnyElement, Context, FontWeight, SharedString};
use vrcx_0_host_desktop::host_capabilities::{is_host_capability_available, HostCapability};
use vrcx_0_native_kit::components::{
    Button, ButtonSize, ButtonVariant, ToggleGroup, ToggleGroupVariant,
};
use vrcx_0_native_kit::data_table::{table_column_visibility_menu, Sort};
use vrcx_0_native_kit::i18n::{t, t_count};
use vrcx_0_native_kit::overlay::{Align, Popover, Select};
use vrcx_0_native_kit::page::{
    page_toolbar, page_toolbar_row, toolbar_actions, toolbar_menu_trigger, toolbar_refresh_button,
    toolbar_segmented, toolbar_status, toolbar_views, FilterTrigger, SegmentOption, ToolbarSearch,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::model::{
    active_filter_count, toggle_tag, Density, PlatformFilter, ReleaseFilter, Source, Tag, ViewMode,
    COLUMN_IDS,
};
use super::parts::tag_badge;
use super::{local_test, Load, MyAvatarsPage};

/// `GRID_SORT_COLUMNS`: the column, its label and whether it starts
/// descending.
const GRID_SORT: [(&str, &str, bool); 4] = [
    ("name", "dialog.avatar.info.name", false),
    ("timeSpent", "dialog.avatar.info.time_spent", true),
    ("updated_at", "dialog.avatar.info.last_updated", true),
    ("created_at", "dialog.avatar.info.created_at", true),
];

impl MyAvatarsPage {
    /// `MyAvatarsToolbar`.
    pub(super) fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let mut views = toolbar_views();

        if self.has_licensed || self.source == Source::Licensed {
            let page = page.clone();
            views = views.child(toolbar_segmented(
                "my-avatars-source",
                &[
                    SegmentOption::new(t("view.my_avatars.source.own", cx)),
                    SegmentOption::new(t("view.my_avatars.source.licensed", cx)),
                ],
                Some(usize::from(self.source == Source::Licensed)),
                false,
                move |i, _, cx| {
                    let _ = page.update(cx, |p, cx| {
                        p.set_source(
                            if i == 0 {
                                Source::Own
                            } else {
                                Source::Licensed
                            },
                            cx,
                        )
                    });
                },
            ));
        }

        {
            let page = page.clone();
            views = views.child(toolbar_segmented(
                "my-avatars-view",
                &[
                    SegmentOption::new(t("view.my_avatars.action.show_avatar_grid", cx))
                        .icon("layout-grid"),
                    SegmentOption::new(t("view.my_avatars.action.show_avatar_table", cx))
                        .icon("list"),
                ],
                Some(usize::from(self.view_mode == ViewMode::Table)),
                true,
                move |i, _, cx| {
                    let _ = page.update(cx, |p, cx| {
                        p.set_view_mode(
                            if i == 0 {
                                ViewMode::Grid
                            } else {
                                ViewMode::Table
                            },
                            cx,
                        )
                    });
                },
            ));
        }

        views = views.child(self.filter_popover(cx));
        if self.view_mode == ViewMode::Grid {
            views = views.child(self.grid_sort_select(cx));
        }

        let local_test =
            is_host_capability_available(HostCapability::VrchatPathDiscovery).then(|| {
                let session = self.session.clone();
                Button::new(
                    "my-avatars-local-test",
                    t("view.my_avatars.action.open_local_test_avatars", cx),
                )
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("flask-conical")
                .on_click(move |_, window, cx| local_test::open(&session, window, cx))
            });

        let refresh = {
            let page = page.clone();
            toolbar_refresh_button(
                "my-avatars-refresh",
                self.load == Load::Running,
                self.auth_target(cx).is_none(),
                move |_, cx| {
                    let _ = page.update(cx, |p, cx| p.refresh(cx));
                },
                cx,
            )
        };
        let view_menu: Option<AnyElement> = match self.view_mode {
            ViewMode::Grid => Some(self.grid_settings(cx)),
            ViewMode::Table => table_column_visibility_menu("my-avatars-columns", &self.table, cx)
                .map(IntoElement::into_any_element),
        };

        page_toolbar()
            .child(
                page_toolbar_row()
                    .child(views)
                    .children(local_test)
                    .child(ToolbarSearch::new("my-avatars-search", &self.search))
                    .child(toolbar_actions().child(refresh).children(view_menu)),
            )
            .when(!self.detail.is_empty(), |el| {
                el.child(toolbar_status(self.detail.clone(), cx))
            })
            .into_any_element()
    }

    /// `MyAvatarsGridSortSelect`.
    fn grid_sort_select(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let current = self
            .table
            .read(cx)
            .sorting()
            .map(|(id, _)| id.to_string())
            .unwrap_or_default();
        // None of the options is shown selected when the table is sorted
        // by another column.
        let selected = GRID_SORT
            .iter()
            .position(|(id, _, _)| *id == current)
            .unwrap_or(usize::MAX);
        Select::new(
            "my-avatars-sort",
            GRID_SORT.iter().map(|(_, key, _)| t(key, cx)),
            selected,
            176.,
        )
        .on_change(move |i, _, cx| {
            let Some((id, _, desc)) = GRID_SORT.get(i) else {
                return;
            };
            let Some(column) = COLUMN_IDS.iter().position(|c| c == id) else {
                return;
            };
            let _ = page.update(cx, |p, cx| {
                p.table.update(cx, |t, cx| {
                    t.set_sort(column, Some(if *desc { Sort::Desc } else { Sort::Asc }));
                    cx.notify();
                })
            });
        })
        .into_any_element()
    }

    /// `MyAvatarFilterPopover`.
    fn filter_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let count = active_filter_count(self.release, self.platform, &self.tags);
        let label: SharedString = if count > 0 {
            t_count(
                "common.filter.label_count",
                count as i64,
                &[("count", count.to_string())],
                cx,
            )
        } else {
            t("common.filter.label", cx)
        };
        let release = self.release;
        let platform = self.platform;
        let selected_tags = self.tags.clone();
        let all_tags = self.all_tags();
        let release_labels = [
            t("view.search.avatar.all", cx),
            t("view.search.avatar.public", cx),
            t("view.search.avatar.private", cx),
        ];
        let platform_labels: [SharedString; 4] = [
            t("view.search.avatar.all", cx),
            "PC".into(),
            "Android".into(),
            "iOS".into(),
        ];
        let heading_text = [
            t("view.my_avatars.label.visibility", cx),
            t("view.my_avatars.label.platform", cx),
            t("dialog.avatar.info.tags", cx),
        ];
        let clear_label = t("view.my_avatars.action.clear_filters", cx);
        Popover::new(
            "my-avatars-filter",
            FilterTrigger::new("my-avatars-filter-trigger", label),
        )
        .align(Align::Start)
        .width(320.)
        .content(move |_, window, cx| {
            let p = theme(cx).palette().clone();
            let heading = |label: SharedString| {
                div()
                    .text_size(px(text::XS))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.get("muted-foreground"))
                    .child(label)
            };
            let group = |body: AnyElement, label: SharedString| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(heading(label))
                    .child(body)
            };
            let visibility = {
                let page = page.clone();
                ToggleGroup::new("my-avatars-filter-release", release_labels)
                    .variant(ToggleGroupVariant::Outline)
                    .separators()
                    .selected(Some(release.index()))
                    .on_select(move |i, _, cx| {
                        if let Some(next) = ReleaseFilter::ALL.get(i) {
                            let next = *next;
                            let _ = page.update(cx, |p, cx| {
                                p.release = next;
                                p.sync_table(cx);
                                cx.notify();
                            });
                        }
                    })
                    .into_any_element()
            };
            let platforms = {
                let page = page.clone();
                ToggleGroup::new("my-avatars-filter-platform", platform_labels)
                    .variant(ToggleGroupVariant::Outline)
                    .separators()
                    .selected(Some(platform.index()))
                    .on_select(move |i, _, cx| {
                        if let Some(next) = PlatformFilter::ALL.get(i) {
                            let next = *next;
                            let _ = page.update(cx, |p, cx| {
                                p.platform = next;
                                p.sync_table(cx);
                                cx.notify();
                            });
                        }
                    })
                    .into_any_element()
            };
            let (tags_scroll, tags_glide) = vrcx_0_native_kit::smooth_scroll::smooth_parts(
                "my-avatars-filter-tags",
                window,
                cx,
            );
            let tags = (!all_tags.is_empty()).then(|| {
                let chips = all_tags.iter().enumerate().map(|(i, tag)| {
                    let selected = selected_tags.contains(tag);
                    let (page, name) = (page.clone(), tag.clone());
                    div()
                        .id(("my-avatars-filter-tag", i))
                        .cursor_pointer()
                        .rounded(px(5.))
                        .border_1()
                        .border_color(if selected {
                            p.get("ring")
                        } else {
                            gpui::transparent_black()
                        })
                        .when(!selected, |el| el.opacity(0.8).hover(|s| s.opacity(1.)))
                        .on_click(move |_, _, cx| {
                            let name = name.clone();
                            let _ = page.update(cx, |p, cx| {
                                p.tags = toggle_tag(&p.tags, &name);
                                p.sync_table(cx);
                                cx.notify();
                            });
                        })
                        .child(tag_badge(
                            &Tag {
                                tag: tag.clone(),
                                color: None,
                            },
                            None,
                            false,
                            None,
                            cx,
                        ))
                });
                let list = div()
                    .id("my-avatars-filter-tags")
                    .flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .max_h(px(160.))
                    .overflow_y_scroll()
                    .track_scroll(&tags_scroll)
                    .child(tags_glide)
                    .children(chips)
                    .into_any_element();
                group(list, heading_text[2].clone())
            });
            let clear = (count > 0).then(|| {
                let page = page.clone();
                Button::new("my-avatars-filter-clear", clear_label.clone())
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, _, cx| {
                        let _ = page.update(cx, |p, cx| p.clear_filters(cx));
                    })
            });
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(group(visibility, heading_text[0].clone()))
                .child(group(platforms, heading_text[1].clone()))
                .children(tags)
                .children(clear)
        })
        .into_any_element()
    }

    /// `GridSettingsMenu`: the card density.
    fn grid_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let density = self.density;
        let labels: Vec<SharedString> = Density::ALL.iter().map(|d| t(d.label_key(), cx)).collect();
        let heading = t("view.my_avatars.label.grid_density", cx);
        Popover::new(
            "my-avatars-grid-settings",
            toolbar_menu_trigger(
                "my-avatars-grid-settings-trigger",
                "settings-2",
                t("common.actions.view_options", cx),
            ),
        )
        .align(Align::End)
        .width(288.)
        .content(move |_, _, cx| {
            let p = theme(cx).palette().clone();
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.get("foreground"))
                        .child(heading),
                )
                .child(
                    ToggleGroup::new("my-avatars-density", labels)
                        .variant(ToggleGroupVariant::Outline)
                        .separators()
                        .selected(Some(density.index()))
                        .on_select(move |i, _, cx| {
                            if let Some(next) = Density::ALL.get(i) {
                                let next = *next;
                                let _ = page.update(cx, |p, cx| p.set_density(next, cx));
                            }
                        }),
                )
        })
        .into_any_element()
    }
}
