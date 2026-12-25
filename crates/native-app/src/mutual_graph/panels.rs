//! The panels over the stage (`components/mutual-friends/`): the HUD
//! (`MutualFriendsHud`), the legend (`MutualFriendsLegend`), the node card
//! (`MutualFriendsNodeCard`), the settings sheet
//! (`MutualFriendsSettingsSheet`, with `MutualFriendsLayoutControls` and
//! `FriendMultiSelectList`) and the stage overlays
//! (`MutualFriendsStageOverlay`).

use std::collections::HashSet;
use std::rc::Rc;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Div, FontWeight, KeyDownEvent, SharedString, Window,
};
use vrcx_0_native_kit::components::{
    icon, separator, spinner_sized, Button, ButtonSize, ButtonVariant,
};
use vrcx_0_native_kit::dates::{format_date_filter, DateFilter};
use vrcx_0_native_kit::forms::Slider;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::input::{addon_icon, TextInput};
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::Tooltip;
use vrcx_0_native_kit::page::{empty_state, loading_state};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::theme;

use super::community::GraphTheme;
use super::model::{
    build_coverage, option_matches, truncate_label, Coverage, LayoutKey, MIN_DEGREE_MAX,
    MIN_DEGREE_MIN,
};
use super::{CoverageCache, MutualGraphPage, Slot, SnapshotStatus};
use crate::entity::text::date_prefs;
use crate::entity::user::{image_url, UserStatusAvatar};

/// `MutualFriendsSurface`: `bg-popover/70 ring-foreground/10 rounded-lg
/// shadow-md`. It takes the pointer so the stage under it does not.
fn surface(cx: &App) -> Div {
    let p = theme(cx).palette().clone();
    div()
        .relative()
        .occlude()
        .rounded(px(8.))
        .border_1()
        .border_color(p.alpha("foreground", 10.))
        .bg(p.alpha("popover", 70.))
        .shadow_md()
}

fn icon_button(id: &'static str, name: &'static str, variant: ButtonVariant) -> Button {
    Button::new(id, "")
        .icon(name)
        .variant(variant)
        .size(ButtonSize::IconSm)
}

impl MutualGraphPage {
    /// The date as `formatDateFilter(value, 'long')`.
    fn long_date(&self, value: &str, cx: &App) -> String {
        format_date_filter(value, DateFilter::Long, &date_prefs(self.session.read(cx)))
    }

    // ---------------------------------------------------------------- HUD

    /// `MutualFriendsHud`.
    pub(super) fn hud(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let progress = self.progress();
        let base_count = self.base.nodes.len();
        let can_fetch = !self.user_id.is_empty() && !super::context::room_scan_running();
        let is_reloading = self.status == SnapshotStatus::Running && base_count > 0;

        let action = if progress.is_fetching {
            Button::new(
                "mf-cancel-fetch",
                if progress.cancel_requested {
                    t("view.charts.mutual_friend.actions.cancelling", cx)
                } else {
                    t("view.charts.mutual_friend.actions.stop_fetching", cx)
                },
            )
            .variant(ButtonVariant::Destructive)
            .size(ButtonSize::Sm)
            .disabled(progress.cancel_requested)
            .on_click(cx.listener(|this, _, _, cx| this.cancel_fetch(cx)))
        } else {
            Button::new(
                "mf-fetch",
                if base_count > 0 {
                    t("view.charts.mutual_friend.actions.fetch_again", cx)
                } else {
                    t("view.charts.mutual_friend.actions.start_fetch", cx)
                },
            )
            .size(ButtonSize::Sm)
            .disabled(!can_fetch)
            .on_click(cx.listener(|this, _, _, cx| this.fetch_graph(cx)))
        };

        let mut toolbar = surface(cx)
            .flex()
            .items_center()
            .gap(px(8.))
            .p(px(6.))
            .child(action);
        if base_count > 0 {
            let mut field = TextInput::new(&self.search)
                .width(224.)
                .compact(32., 14., 20.)
                .prefix(addon_icon("search", cx));
            if !self.filters.search_query.is_empty() {
                field = field.suffix(
                    Button::new("mf-search-clear", "")
                        .icon("x")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::IconXs)
                        .title(t("common.actions.clear", cx))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.search
                                .update(cx, |input, cx| input.set_value("", window, cx));
                            // `set_value` emits no change event.
                            this.set_search_query(String::new(), cx);
                        })),
                );
            }
            toolbar = toolbar.child(field);
        }

        let mut left = div().flex().flex_col().gap(px(8.)).child(toolbar);
        if progress.is_fetching {
            left = left.child(
                surface(cx)
                    .w(px(256.))
                    .px(px(12.))
                    .py(px(10.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(t("view.charts.mutual_friend.progress.fetching", cx)),
                            )
                            .child(
                                div()
                                    .text_color(p.get("muted-foreground"))
                                    .child(format!("{} / {}", progress.processed, progress.total)),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(8.))
                            .h(px(4.))
                            .w_full()
                            .rounded_full()
                            .overflow_hidden()
                            .bg(p.get("muted"))
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(p.get("primary"))
                                    .w(gpui::relative(progress.percent() as f32 / 100.)),
                            ),
                    ),
            );
        }

        let refresh: AnyElement = if is_reloading {
            div()
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .child(spinner_sized(
                    "mf-reloading",
                    16.,
                    p.get("muted-foreground"),
                ))
                .into_any_element()
        } else {
            Tooltip::new(
                "mf-refresh-tip",
                icon_button("mf-refresh", "refresh-ccw", ButtonVariant::Ghost).on_click(
                    cx.listener(|this, _, _, cx| {
                        let owner = this.user_id.clone();
                        this.reload_snapshot(String::new(), owner, cx);
                    }),
                ),
                t("common.actions.refresh", cx),
            )
            .intent()
            .into_any_element()
        };
        let settings = Tooltip::new(
            "mf-settings-tip",
            icon_button("mf-settings", "settings-2", ButtonVariant::Ghost).on_click(cx.listener(
                |this, _, window, cx| {
                    this.settings_open = true;
                    // So Escape reaches the panel.
                    window.focus(&this.settings_focus, cx);
                    cx.notify();
                },
            )),
            t("view.charts.mutual_friend.settings.title", cx),
        )
        .intent();

        div()
            .absolute()
            .top(px(12.))
            .left(px(12.))
            .right(px(12.))
            .flex()
            .items_start()
            .gap(px(12.))
            .child(left)
            .child(
                surface(cx)
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .p(px(6.))
                    .child(refresh)
                    .child(settings),
            )
            .into_any_element()
    }

    /// `MutualFriendsLayoutBadge`.
    pub(super) fn layout_badge(&self, cx: &App) -> Option<AnyElement> {
        if !(self.layout_running && !self.filtered.nodes.is_empty()) {
            return None;
        }
        let p = theme(cx).palette().clone();
        Some(
            div()
                .absolute()
                .top(px(12.))
                .w_full()
                .flex()
                .justify_center()
                .child(
                    surface(cx)
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(12.))
                        .py(px(6.))
                        .child(spinner_sized("mf-layout", 14., p.get("foreground")))
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(p.get("muted-foreground"))
                                .child(t("view.charts.mutual_friend.progress.laying_out", cx)),
                        ),
                )
                .into_any_element(),
        )
    }

    // ------------------------------------------------------------- Legend

    /// A slider that commits a moment after it stops
    /// (`CommitSlider`): `scale` makes the value whole for the kit slider.
    #[allow(clippy::too_many_arguments)]
    fn slider_row(
        &self,
        slot: Slot,
        label: SharedString,
        help: Option<String>,
        (min, max, step, scale): (f64, f64, f64, f64),
        value: f64,
        format: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let id = SharedString::from(format!("mf-slider-{slot:?}-{}", self.slider_epoch));
        let mut column = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(label)
                    .child(div().text_color(p.get("muted-foreground")).child(format)),
            )
            .child(
                Slider::new(id, vec![(value * scale) as f32])
                    .range((min * scale) as f32, (max * scale) as f32)
                    .on_change(cx.listener(move |this, values: &[f32], _, cx| {
                        this.slider_changed(slot, snap(values, scale, step), cx);
                    }))
                    .on_commit(cx.listener(move |this, values: &[f32], _, cx| {
                        this.commit_slider(slot, snap(values, scale, step), cx);
                    })),
            );
        if let Some(help) = help.filter(|h| !h.is_empty()) {
            column = column.child(
                div()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(p.get("muted-foreground"))
                    .child(help),
            );
        }
        column.into_any_element()
    }

    /// `buildMutualFriendsCoverage` of the snapshot and the friends list,
    /// kept until one of them changes: it reads a date for every friend.
    fn coverage(&mut self, cx: &App) -> Rc<Coverage> {
        let friend_ids = self.session.read(cx).roster.order();
        if let Some(kept) = &self.coverage_cache {
            if kept.snapshot == self.snapshot_revision && kept.friend_ids == friend_ids {
                return kept.coverage.clone();
            }
        }
        let coverage = Rc::new(build_coverage(
            &self.snapshot.meta,
            friend_ids,
            parse_time_ms,
        ));
        self.coverage_cache = Some(CoverageCache {
            snapshot: self.snapshot_revision,
            friend_ids: friend_ids.to_vec(),
            coverage: coverage.clone(),
        });
        coverage
    }

    /// `MutualFriendsLegend`.
    pub(super) fn legend(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.base.nodes.is_empty() || self.filtered.nodes.is_empty() {
            return None;
        }
        let p = theme(cx).palette().clone();
        let graph_theme = GraphTheme::new(theme(cx).is_dark());
        let named: Vec<_> = self
            .assignment
            .communities
            .iter()
            .filter(|c| c.is_named)
            .cloned()
            .collect();
        let grouped = self
            .assignment
            .communities
            .iter()
            .filter(|c| !c.is_named && c.size > 1)
            .count();
        let focused = self.filters.focused_community;
        let (isolated, unknown) = (self.isolated, self.unknown);
        let coverage = self.coverage(cx);
        let muted = p.get("muted-foreground");

        let mut communities = div().mt(px(8.)).flex().flex_col().gap(px(2.));
        for community in &named {
            let index = community.index;
            let is_focused = focused == Some(index);
            let dot = super::community::hsla(graph_theme.community_color(index as i64, true));
            let mut row = div()
                .id(("mf-community", index))
                .flex()
                .items_center()
                .gap(px(8.))
                .w_full()
                .px(px(6.))
                .py(px(4.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(p.get("muted")))
                .on_click(
                    cx.listener(move |this, _, _, cx| this.toggle_focused_community(index, cx)),
                )
                .child(div().size(px(10.)).flex_none().rounded_full().bg(dot))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .child(community.label.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(muted)
                        .child(community.size.to_string()),
                );
            if is_focused {
                row = row.bg(p.alpha("foreground", 10.));
            } else if focused.is_some() {
                row = row.opacity(0.5);
            }
            communities = communities.child(row);
        }
        if grouped > 0 {
            communities = communities.child(
                div()
                    .px(px(6.))
                    .py(px(4.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(muted)
                    .child(t_with(
                        "view.charts.mutual_friend.legend.more_circles",
                        &[("count", grouped.to_string())],
                        cx,
                    )),
            );
        }

        let legend_line = |glyph: AnyElement, text: SharedString| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .w(px(16.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(2.))
                        .child(glyph),
                )
                .child(text)
        };
        let dot = |size: f32| {
            div()
                .size(px(size))
                .rounded_full()
                .bg(p.alpha("muted-foreground", 70.))
        };
        let mut notes = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(muted)
            .child(legend_line(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(dot(4.))
                    .child(dot(10.))
                    .into_any_element(),
                t("view.charts.mutual_friend.legend.size_means_degree", cx),
            ));
        if unknown > 0 {
            notes = notes.child(legend_line(
                div()
                    .size(px(10.))
                    .rounded_full()
                    .border_2()
                    .border_color(p.alpha("muted-foreground", 70.))
                    .into_any_element(),
                t("view.charts.mutual_friend.legend.hollow_means_unknown", cx),
            ));
        }
        let cross_only = self.cross_only;
        let cross_row = div()
            .id("mf-cross-only")
            .flex()
            .items_center()
            .gap(px(8.))
            .mx(px(-6.))
            .w_full()
            .px(px(6.))
            .py(px(4.))
            .rounded(px(6.))
            .cursor_pointer()
            .hover(|s| s.bg(p.get("muted")))
            .when(cross_only, |el| el.bg(p.alpha("foreground", 10.)))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_cross_only(cx)))
            .child(
                div()
                    .w(px(16.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .h(px(1.))
                            .w(px(14.))
                            .bg(p.alpha("muted-foreground", 80.)),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(t("view.charts.mutual_friend.legend.cross_edges", cx)),
            );
        notes = notes.child(Tooltip::new(
            "mf-cross-tip",
            cross_row,
            t("view.charts.mutual_friend.legend.cross_edges_only", cx),
        ));

        let stat = |label: SharedString, value: String, truncate: bool| {
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .gap(px(8.))
                .child(div().text_color(muted).child(label))
                .child(div().when(truncate, |el| el.truncate()).child(value))
        };
        let mut coverage_list = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .text_size(px(12.))
            .line_height(px(16.));
        if coverage.friend_count > 0 {
            coverage_list = coverage_list.child(stat(
                t("view.charts.mutual_friend.legend.coverage", cx),
                t_with(
                    "view.charts.mutual_friend.legend.coverage_value",
                    &[
                        ("fetched", coverage.fetched_count.to_string()),
                        ("total", coverage.friend_count.to_string()),
                    ],
                    cx,
                )
                .to_string(),
                false,
            ));
        }
        if coverage.unavailable_count > 0 {
            coverage_list = coverage_list.child(stat(
                t("view.charts.mutual_friend.legend.coverage_unavailable", cx),
                coverage.unavailable_count.to_string(),
                false,
            ));
        }
        if let Some(at) = &coverage.last_fetched_at {
            coverage_list = coverage_list.child(stat(
                t("view.charts.mutual_friend.legend.coverage_updated", cx),
                self.long_date(at, cx),
                true,
            ));
        }

        let help = [
            (isolated.no_connections > 0).then(|| {
                t_with(
                    "view.charts.mutual_friend.legend.isolated_nodes",
                    &[("count", isolated.no_connections.to_string())],
                    cx,
                )
                .to_string()
            }),
            (isolated.unavailable > 0).then(|| {
                t_with(
                    "view.charts.mutual_friend.legend.unavailable_nodes",
                    &[("count", isolated.unavailable.to_string())],
                    cx,
                )
                .to_string()
            }),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let min_degree = self
            .drafts
            .get(&Slot::MinDegree)
            .copied()
            .unwrap_or(f64::from(self.filters.min_degree));
        let slider = self.slider_row(
            Slot::MinDegree,
            t("view.charts.mutual_friend.legend.min_degree", cx),
            Some(help),
            (f64::from(MIN_DEGREE_MIN), f64::from(MIN_DEGREE_MAX), 1., 1.),
            min_degree,
            format!("{min_degree}"),
            cx,
        );

        Some(
            div()
                .absolute()
                .bottom(px(12.))
                .left(px(12.))
                .child(
                    surface(cx)
                        .w(px(256.))
                        .p(px(12.))
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .justify_between()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .child(
                                    div()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(t("view.charts.mutual_friend.legend.circles", cx)),
                                )
                                .child(div().text_color(muted).child(named.len().to_string())),
                        )
                        .child(communities)
                        .child(div().my(px(10.)).child(separator(cx)))
                        .child(notes)
                        .child(div().my(px(10.)).child(separator(cx)))
                        .child(coverage_list)
                        .child(
                            div()
                                .mt(px(12.))
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .child(slider),
                        ),
                )
                .into_any_element(),
        )
    }

    // ---------------------------------------------------------- Node card

    /// `MutualFriendsNodeCard`.
    pub(super) fn node_card(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let node = self.selected_node()?.clone();
        let p = theme(cx).palette().clone();
        let graph_theme = GraphTheme::new(theme(cx).is_dark());
        let community = self
            .assignment
            .community_of
            .get(&node.id)
            .and_then(|i| self.assignment.communities.get(*i))
            .cloned();
        let image = {
            let s = self.session.read(cx);
            s.roster
                .friends
                .get(&node.id)
                .map(|f| image_url(&f.icon_url, 128, &s.endpoint))
                .unwrap_or_default()
        };
        let muted = p.get("muted-foreground");
        let avatar = div()
            .size(px(44.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .overflow_hidden()
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("muted"))
            .child(if image.is_empty() {
                icon("user", 16., muted).into_any_element()
            } else {
                RemoteImage::new(SharedString::from(image))
                    .size_hint(44.)
                    .rounded(22.)
                    .fallback(icon("user", 16., muted))
                    .into_any_element()
            });

        let mut card = surface(cx)
            .w(px(288.))
            .p(px(12.))
            .child(
                div().absolute().top(px(8.)).right(px(8.)).child(
                    Tooltip::new(
                        "mf-card-close-tip",
                        Button::new("mf-card-close", "")
                            .icon("x")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::IconXs)
                            .on_click(cx.listener(|this, _, _, cx| this.select_node(None, cx))),
                        t("common.actions.close", cx),
                    )
                    .intent(),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .pr(px(24.))
                    .child(avatar)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(node.label.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .text_color(muted)
                                    .child(format!(
                                        "{} {}",
                                        node.degree,
                                        t("view.charts.label.connections", cx)
                                    )),
                            ),
                    ),
            );
        if let Some(community) = community {
            let index = community.index;
            card = card.child(
                div()
                    .id("mf-card-community")
                    .mt(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .w_full()
                    .px(px(6.))
                    .py(px(4.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.get("muted")))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.toggle_focused_community(index, cx)),
                    )
                    .child(div().size(px(10.)).flex_none().rounded_full().bg(
                        super::community::hsla(
                            graph_theme.community_color(index as i64, community.is_named),
                        ),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .child(community.label),
                    )
                    .child(icon("scan-search", 14., muted)),
            );
        }
        let fetched = if node.opted_out {
            t("view.charts.mutual_friend.label.mutuals_unavailable", cx).to_string()
        } else if let Some(at) = &node.last_fetched_at {
            format!(
                "{}: {}",
                t("view.charts.mutual_friend.context_menu.last_fetched", cx),
                self.long_date(at, cx)
            )
        } else {
            t("view.charts.mutual_friend.label.never_fetched", cx).to_string()
        };
        let id = node.id.clone();
        let is_refreshing = self.refreshing == node.id;
        let refresh: AnyElement = if is_refreshing {
            div()
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .border_1()
                .border_color(p.get("border"))
                .child(spinner_sized("mf-card-refreshing", 16., muted))
                .into_any_element()
        } else {
            Tooltip::new(
                "mf-card-refresh-tip",
                icon_button("mf-card-refresh", "refresh-ccw", ButtonVariant::Outline)
                    .on_click(cx.listener(|this, _, window, cx| this.refresh_selected(window, cx))),
                t("common.actions.refresh", cx),
            )
            .intent()
            .into_any_element()
        };
        card = card
            .child(
                div()
                    .mt(px(8.))
                    .px(px(6.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(muted)
                    .child(fetched),
            )
            .child(
                div()
                    .mt(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div().flex_1().child(
                            Button::new(
                                "mf-card-open",
                                t("view.charts.mutual_friend.actions.open_profile", cx),
                            )
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(
                                move |this, _, window, cx| this.open_node(&id, window, cx),
                            )),
                        ),
                    )
                    .child(refresh)
                    .child(
                        Tooltip::new(
                            "mf-card-hide-tip",
                            icon_button("mf-card-hide", "eye-off", ButtonVariant::Outline)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(id) = this.selected.clone() {
                                        this.toggle_excluded(&id, cx);
                                    }
                                })),
                            t("view.charts.mutual_friend.actions.hide_from_graph", cx),
                        )
                        .intent(),
                    ),
            );
        Some(
            div()
                .absolute()
                .bottom(px(12.))
                .right(px(12.))
                .child(card)
                .into_any_element(),
        )
    }

    // ------------------------------------------------------ Stage overlay

    /// `MutualFriendsStageOverlay`.
    pub(super) fn stage_overlay(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let base_count = self.base.nodes.len();
        let centred = |content: AnyElement| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(content)
                .into_any_element()
        };
        if self.status == SnapshotStatus::Running && base_count == 0 {
            return Some(centred(
                loading_state(
                    "mf-loading",
                    t("view.charts.loading.loading_mutual_graph_snapshot", cx),
                    EmptyVariant::Page,
                    cx,
                )
                .into_any_element(),
            ));
        }
        if self.status == SnapshotStatus::Error {
            let description = if self.detail.is_empty() {
                t("view.charts.error.mutual_graph_cache_unreadable", cx).to_string()
            } else {
                self.detail.clone()
            };
            return Some(centred(
                div()
                    .max_w(px(448.))
                    .child(empty_state(
                        t("view.charts.error.mutual_graph_failed_to_load", cx),
                        Some(&description),
                        EmptyVariant::Bare,
                        cx,
                    ))
                    .into_any_element(),
            ));
        }
        if base_count == 0 {
            // Before the first load the page has nothing to say.
            if self.status == SnapshotStatus::Idle {
                return None;
            }
            return Some(centred(
                div()
                    .max_w(px(448.))
                    .child(
                        Empty::new(t("empty_state.mutual_friends_title", cx))
                            .icon("waypoints")
                            .description(t("empty_state.mutual_friends_description", cx))
                            .child(
                                Button::new(
                                    "mf-load-connections",
                                    t("empty_state.load_mutual_friends", cx),
                                )
                                .variant(ButtonVariant::Link)
                                .on_click(cx.listener(|this, _, _, cx| this.fetch_graph(cx))),
                            ),
                    )
                    .into_any_element(),
            ));
        }
        if self.filtered.nodes.is_empty() {
            let mut empty = Empty::new(t(
                "view.charts.empty.no_graph_nodes_match_the_current_search",
                cx,
            ))
            .description(t(
                "view.charts.label.try_a_broader_search_term_or_clear_the_node_filter",
                cx,
            ));
            if self.filters.is_active() {
                empty = empty.child(
                    Button::new(
                        "mf-clear-filters",
                        t("view.charts.mutual_friend.actions.clear_filters", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, window, cx| this.clear_filters(window, cx))),
                );
            }
            return Some(centred(
                div().max_w(px(448.)).child(empty).into_any_element(),
            ));
        }
        None
    }

    // ------------------------------------------------------ Settings sheet

    /// `MutualFriendsSettingsSheet`.
    pub(super) fn settings_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.settings_open {
            return None;
        }
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let stat = |label: SharedString, value: usize| {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(4.))
                .rounded(px(6.))
                .px(px(10.))
                .py(px(8.))
                .bg(p.alpha("muted", 40.))
                .child(
                    div()
                        .text_size(px(16.))
                        .line_height(px(16.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(value.to_string()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(muted)
                        .child(label),
                )
        };
        let section_label = |text: SharedString| {
            div()
                .text_size(px(12.))
                .line_height(px(16.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(muted)
                .child(text)
        };

        let mut layout_controls = div().flex().flex_col().gap(px(16.));
        for key in LayoutKey::ALL {
            let (label_key, help_key) = key.text_keys();
            let (min, max) = key.limits();
            let scale = match key {
                LayoutKey::Curvature => 100.,
                LayoutKey::Separation => 10.,
                _ => 1.,
            };
            let value = self
                .drafts
                .get(&Slot::Layout(key))
                .copied()
                .unwrap_or_else(|| self.layout.get(key));
            layout_controls = layout_controls.child(self.slider_row(
                Slot::Layout(key),
                t(label_key, cx),
                Some(t(help_key, cx).to_string()),
                (min, max, key.step(), scale),
                value,
                key.format(value),
                cx,
            ));
        }

        let options = self.exclude_options(cx);
        let excluded: HashSet<&str> = self.excluded.iter().map(String::as_str).collect();
        // Chips of the chosen friends, those not in the snapshot too.
        let mut chips = div()
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .max_h(px(96.))
            .id("mf-exclude-chips")
            .smooth_scroll_y(window, cx);
        for (i, id) in self.excluded.iter().enumerate() {
            let label = options
                .iter()
                .find(|o| &o.value == id)
                .map_or_else(|| id.clone(), |o| o.label.clone());
            let remove_id = id.clone();
            chips = chips.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .max_w(px(192.))
                    .h(px(24.))
                    .pl(px(8.))
                    .pr(px(2.))
                    .rounded(px(6.))
                    .bg(p.get("muted"))
                    .text_size(px(12.))
                    .child(div().min_w_0().truncate().child(truncate_label(&label, 40)))
                    .child(
                        Button::new(("mf-chip-remove", i), "")
                            .icon("x")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::IconXs)
                            .title(format!("{} {label}", t("common.actions.remove", cx)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_excluded(&remove_id, cx)
                            })),
                    ),
            );
        }
        let matched: Vec<_> = options
            .iter()
            .filter(|o| option_matches(&o.search, &self.exclude_query))
            .collect();
        let limit = 100;
        let hidden = matched.len().saturating_sub(limit);
        let mut list = div()
            .id("mf-exclude-list")
            .h(px(256.))
            .smooth_scroll_y(window, cx)
            .rounded(px(6.))
            .border_1()
            .border_color(p.get("border"))
            .bg(p.alpha("muted", 30.))
            .p(px(4.))
            .flex()
            .flex_col()
            .gap(px(2.));
        if matched.is_empty() {
            list = list.child(
                div()
                    .p(px(12.))
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(t("view.charts.empty.no_friends_match_this_search", cx)),
            );
        }
        for (i, option) in matched.iter().take(limit).enumerate() {
            let checked = excluded.contains(option.value.as_str());
            let value = option.value.clone();
            let checkbox = div()
                .size(px(16.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .border_1()
                .border_color(if checked {
                    p.get("primary")
                } else {
                    p.get("input")
                })
                .when(checked, |el| {
                    el.bg(p.get("primary"))
                        .child(icon("check", 14., p.get("primary-foreground")))
                });
            list = list.child(
                div()
                    .id(("mf-exclude-row", i))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.get("muted")))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_excluded(&value, cx)))
                    .child(checkbox)
                    .child(UserStatusAvatar::sized(option.icon_url.clone(), 28.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(option.label.clone()),
                    ),
            );
        }
        if hidden > 0 {
            list = list.child(
                div()
                    .px(px(12.))
                    .pb(px(8.))
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(t_with(
                        "common.picker.more_not_shown",
                        &[("count", hidden.to_string())],
                        cx,
                    )),
            );
        }

        let body = div()
            .id("mf-settings-body")
            .flex_1()
            .min_h_0()
            .smooth_scroll_y(window, cx)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .p(px(16.))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(stat(
                                t("view.charts.mutual_friend.settings.stat_nodes", cx),
                                self.filtered.nodes.len(),
                            ))
                            .child(stat(
                                t("view.charts.mutual_friend.settings.stat_links", cx),
                                self.filtered.links.len(),
                            ))
                            .child(stat(
                                t("view.charts.mutual_friend.settings.stat_hidden", cx),
                                self.excluded.len(),
                            )),
                    )
                    .child(separator(cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(16.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.))
                                    .child(section_label(t(
                                        "view.charts.mutual_friend.settings.layout_section",
                                        cx,
                                    )))
                                    .child(
                                        Button::new(
                                            "mf-reset-layout",
                                            t(
                                                "view.charts.mutual_friend.settings.reset_defaults",
                                                cx,
                                            ),
                                        )
                                        .icon("rotate-ccw")
                                        .variant(ButtonVariant::Ghost)
                                        .size(ButtonSize::Xs)
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.reset_layout_settings(cx)
                                            }),
                                        ),
                                    ),
                            )
                            .child(layout_controls),
                    )
                    .child(separator(cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(section_label(t(
                                "view.charts.mutual_friend.settings.exclude_friends",
                                cx,
                            )))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .text_color(muted)
                                    .child(t(
                                        "view.charts.mutual_friend.settings.exclude_friends_help",
                                        cx,
                                    )),
                            )
                            .child(chips)
                            .child(TextInput::new(&self.exclude_search))
                            .child(list),
                    ),
            );

        let panel = div()
            .id("mf-settings")
            .track_focus(&self.settings_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.close_settings(cx);
                }
            }))
            .occlude()
            .absolute()
            .top(px(8.))
            .right(px(8.))
            .bottom(px(8.))
            .w(px(360.))
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("popover"))
            .text_color(p.get("popover-foreground"))
            .shadow_lg()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(16.))
                    .py(px(14.))
                    .border_b_1()
                    .border_color(p.alpha("border", 60.))
                    .child(
                        div()
                            .text_size(px(16.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("view.charts.mutual_friend.settings.title", cx)),
                    )
                    .child(
                        Button::new("mf-settings-close", "")
                            .icon("x")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::IconSm)
                            .title(t("common.actions.close", cx))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_settings(cx);
                            })),
                    ),
            )
            .child(body);
        // The web's sheet closes on a press outside it. The backdrop takes
        // that press, so it does not also reach what is underneath.
        let backdrop = div()
            .id("mf-settings-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_any_mouse_down(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.close_settings(cx);
            }));
        Some(
            div()
                .absolute()
                .inset_0()
                .child(backdrop)
                .child(panel)
                .into_any_element(),
        )
    }

    fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_open = false;
        cx.notify();
    }
}

/// An ISO timestamp in ms since the epoch (`Date.parse`).
fn parse_time_ms(value: &str) -> Option<f64> {
    vrcx_0_native_kit::dates::parse_date(value).map(|ts| ts.as_millisecond() as f64)
}

/// A slider's first value, unscaled and snapped to `step`.
pub(super) fn snap(values: &[f32], scale: f64, step: f64) -> f64 {
    let raw = f64::from(values.first().copied().unwrap_or(0.)) / scale;
    (raw / step).round() * step
}
