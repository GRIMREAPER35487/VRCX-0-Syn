//! `ScreenshotSearchResultsView` and `ScreenshotMetadataResultsTable`: the
//! search results as a grid of thumbnails or as a sortable list.

use gpui::{div, list, prelude::*, AnyElement, App, Context, FontWeight, SharedString, Window};
use vrcx_0_native_kit::components::{icon, spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::format_screenshot_date_time;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::overlay::Tooltip;
use vrcx_0_native_kit::page::empty_state;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

use super::grid::{scrolling_list, GridKind};
use super::{ScreenshotMetadataPage, SearchLayout};
use crate::entity::text::date_prefs;

/// A table row: `h-10`.
const ROW_HEIGHT: f32 = 40.;
const HEADER_HEIGHT: f32 = 32.;

/// The columns: key, label key, share of the width (0 = fixed), sortable.
struct Column {
    sort_key: Option<&'static str>,
    label: &'static str,
    flex: f32,
    width: f32,
    right: bool,
}

const COLUMNS: [Column; 6] = [
    Column {
        sort_key: Some("dateTime"),
        label: "dialog.screenshot_metadata.col_date",
        flex: 1.4,
        width: 0.,
        right: false,
    },
    Column {
        sort_key: Some("world"),
        label: "dialog.screenshot_metadata.col_world",
        flex: 2.,
        width: 0.,
        right: false,
    },
    Column {
        sort_key: Some("match"),
        label: "dialog.screenshot_metadata.col_match",
        flex: 1.6,
        width: 0.,
        right: false,
    },
    Column {
        sort_key: Some("author"),
        label: "dialog.screenshot_metadata.col_author",
        flex: 1.4,
        width: 0.,
        right: false,
    },
    Column {
        sort_key: Some("playerCount"),
        label: "dialog.screenshot_metadata.col_players",
        flex: 0.,
        width: 88.,
        right: true,
    },
    Column {
        sort_key: None,
        label: "dialog.screenshot_metadata.col_resolution",
        flex: 0.,
        width: 112.,
        right: false,
    },
];

/// One table cell: flexible or fixed width, right-aligned when `column.right`.
fn cell(column: &Column, content: AnyElement) -> gpui::Div {
    let el = div().min_w_0().px(px(12.)).truncate();
    let el = if column.flex > 0. {
        let mut el = el.flex_basis(px(0.));
        el.style().flex_grow = Some(column.flex);
        el
    } else {
        el.w(px(column.width)).flex_none()
    };
    let el = if column.right {
        el.flex().justify_end()
    } else {
        el
    };
    el.child(content)
}

/// `EmptyState loading` (`ScreenshotMetadataParts.tsx`): `min-h-72`, a
/// spinner in the icon box, the title and the description.
pub(super) fn loading_empty(
    id: &'static str,
    title: SharedString,
    description: SharedString,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_1()
        .flex_col()
        .items_center()
        .justify_center()
        .min_w_0()
        .min_h(px(288.))
        .gap(px(16.))
        .p(px(24.))
        .text_center()
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .max_w(px(384.))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(32.))
                        .mb(px(8.))
                        .rounded(radius_lg())
                        .bg(p.get("muted"))
                        .child(spinner_sized(id, 16., p.get("foreground"))),
                )
                .child(
                    div()
                        .text_size(px(text::SM))
                        .line_height(px(text::SM_LINE))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(text::SM))
                        .line_height(px(text::SM_LINE))
                        .text_color(p.get("muted-foreground"))
                        .child(description),
                ),
        )
        .into_any_element()
}

impl ScreenshotMetadataPage {
    pub(super) fn results_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.search_loading {
            return loading_empty(
                "screenshot-search-loading",
                t("view.tools.loading.searching_screenshots", cx),
                t(
                    "view.tools.loading.resolving_file_list_and_metadata_summaries",
                    cx,
                ),
                cx,
            );
        }
        if self.search_rows.is_empty() {
            return empty_state(
                t("dialog.screenshot_metadata.no_results", cx),
                Some(&t("dialog.screenshot_metadata.no_results_description", cx)),
                EmptyVariant::Panel,
                cx,
            )
            .into_any_element();
        }
        if self.layout == SearchLayout::List {
            return self.results_table(window, cx);
        }
        let images = self.sorted_images.clone();
        let grid = self.image_grid(GridKind::Results, images, false, window, cx);
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(grid)
            .when(self.search_sel.has(), |d| {
                d.child(self.selection_bar(GridKind::Results, window, cx))
            })
            .into_any_element()
    }

    /// `ScreenshotMetadataResultsTable`.
    fn results_table(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let show_match = !self.scope.people.is_empty() || !self.scope.text.trim().is_empty();
        let columns: Vec<&Column> = COLUMNS
            .iter()
            .filter(|c| show_match || c.sort_key != Some("match"))
            .collect();

        let key = format!("{}:{}", self.sorted_rows.len(), show_match);
        if self.results_list_key != key {
            let old = self.results_list.item_count();
            // The splice would send a place inside it back to the start.
            let top = self.results_list.logical_scroll_top();
            self.results_list.splice(0..old, self.sorted_rows.len());
            self.results_list.scroll_to(top);
            self.results_list_key = key;
        }

        // The header: the sortable columns are buttons.
        let mut header = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(HEADER_HEIGHT))
            .border_b_1()
            .border_color(p.get("border"))
            .text_size(px(text::XS))
            .font_weight(FontWeight::MEDIUM)
            .text_color(muted);
        for column in &columns {
            let label = t(column.label, cx);
            let content = match column.sort_key {
                Some(sort_key) => {
                    let active = self.search_sort.key == sort_key;
                    let arrow = if active {
                        Some(if self.search_sort.asc {
                            "arrow-up"
                        } else {
                            "arrow-down"
                        })
                    } else {
                        None
                    };
                    let mut button =
                        Button::new(format!("screenshot-sort-{sort_key}"), label)
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Xs)
                            .on_click(cx.listener(move |page, _, _, cx| {
                                page.toggle_search_sort(sort_key, cx)
                            }));
                    if let Some(arrow) = arrow {
                        button = button.icon_end(arrow);
                    }
                    button.into_any_element()
                }
                None => div().child(label).into_any_element(),
            };
            header = header.child(cell(column, content));
        }
        header = header.child(div().w(px(40.)).flex_none());

        let rows = self.sorted_rows.clone();
        let selected = self.selected_path.clone();
        let show = show_match;
        let rows_list = list(
            self.results_list.clone(),
            cx.processor(move |this, ix: usize, _window, cx| {
                let Some(row) = rows.get(ix) else {
                    return div().into_any_element();
                };
                let p = theme(cx).palette().clone();
                let active = row.file_path == selected;
                let muted = p.get("muted-foreground");
                let path = row.file_path.clone();
                let weak = cx.weak_entity();
                let mut line = div()
                    .id(gpui::SharedString::from(format!("screenshot-row-{ix}")))
                    .flex()
                    .items_center()
                    .h(px(ROW_HEIGHT))
                    .border_b_1()
                    .border_color(p.get("border").opacity(0.5))
                    .text_size(px(text::SM))
                    .cursor_pointer()
                    .when(active, |d| d.bg(p.get("state-selected-surface")))
                    .when(!active, |d| d.hover(|s| s.bg(p.get("state-hover-surface"))));
                for column in COLUMNS
                    .iter()
                    .filter(|c| show || c.sort_key != Some("match"))
                {
                    let content = match (column.sort_key, column.label) {
                        // Formatted here, to follow the date settings.
                        (Some("dateTime"), _) => {
                            let prefs = date_prefs(this.session.read(cx));
                            let date = row.date_ms.map_or_else(
                                || "\u{2014}".to_string(),
                                |ms| format_screenshot_date_time(ms, None, &prefs),
                            );
                            div().child(date).into_any_element()
                        }
                        (Some("world"), _) => div().child(row.world.clone()).into_any_element(),
                        (Some("match"), _) => {
                            div().child(row.match_text.clone()).into_any_element()
                        }
                        (Some("author"), _) => div().child(row.author.clone()).into_any_element(),
                        (Some("playerCount"), _) => div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(icon("users", 12., muted))
                            .child(row.player_count.to_string())
                            .into_any_element(),
                        _ => div().child(row.resolution.clone()).into_any_element(),
                    };
                    line = line.child(cell(column, content));
                }
                let open = {
                    let (weak, path) = (weak.clone(), path.clone());
                    Tooltip::new(
                        gpui::SharedString::from(format!("screenshot-open-{ix}")),
                        Button::new(format!("screenshot-open-btn-{ix}"), "")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::IconSm)
                            .icon("arrow-right")
                            .on_click(move |_, _, cx| {
                                let path = path.clone();
                                let _ =
                                    weak.update(cx, |page, cx| page.open_search_result(&path, cx));
                            }),
                        t("common.actions.open", cx),
                    )
                };
                line.on_click(move |_, _, cx| {
                    let path = path.clone();
                    let _ = weak.update(cx, |page, cx| page.open_search_result(&path, cx));
                })
                .child(div().w(px(40.)).flex_none().child(open))
                .into_any_element()
            }),
        )
        .size_full();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(div().flex_1().min_h_0().child(scrolling_list(
                "screenshot-results-table",
                &self.results_list.clone(),
                rows_list,
                window,
                cx,
            )))
            .into_any_element()
    }
}
