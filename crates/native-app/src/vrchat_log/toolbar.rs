//! `VrchatLogToolbar` (the file picker, the loaded count, Follow, refresh,
//! the search with its case and regex toggles, the level chips and the
//! category filter) and `ToolPageHeader`.

use gpui::{div, prelude::*, AnyElement, Context, FontWeight, Hsla, SharedString};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::{MenuItem, Select, Tooltip};
use vrcx_0_native_kit::page::{
    page_back_button, page_header, page_title, page_toolbar, page_toolbar_row, toolbar_actions,
    toolbar_filter_menu, toolbar_refresh_button, toolbar_views, ToolbarSearch,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, text_features, theme};

use super::helpers::{category_options, file_label, level_colors, LOG_LEVELS};
use super::VrchatLogPage;
use crate::entity::actions;

/// `Select`'s trigger width: `min-w-64 max-w-120 flex-1`.
const FILE_SELECT_WIDTH: f32 = 400.;
/// `ToolbarSearch`'s `min-w-64 flex-1`.
const SEARCH_WIDTH: f32 = 320.;

impl VrchatLogPage {
    /// `ToolPageHeader toolKey="vrchat-log"`: the back button to the tools
    /// and the page title.
    pub(super) fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let back = page_back_button(
            "vrchat-log-back",
            t("nav_tooltip.tools", cx),
            |_, window, cx| actions::navigate("tools".to_string(), window, cx),
            cx,
        );
        page_toolbar()
            .child(
                page_toolbar_row().items_center().child(back).child(
                    page_header()
                        .min_w_0()
                        .p(px(0.))
                        .child(page_title(t("view.tools.system_tools.vrchat_log", cx), cx)),
                ),
            )
            .into_any_element()
    }

    /// The file picker (`Select` over the log files) and the count.
    fn file_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.entity().downgrade();
        let latest = t("view.tools.vrchat_log.latest", cx);
        let (options, selected): (Vec<SharedString>, usize) = if self.files.is_empty() {
            (vec![t("view.tools.vrchat_log.file_placeholder", cx)], 0)
        } else {
            (
                self.files
                    .iter()
                    .map(|f| SharedString::from(file_label(f, &latest)))
                    .collect(),
                self.files
                    .iter()
                    .position(|f| f.file_name == self.selected_file)
                    .unwrap_or(usize::MAX),
            )
        };
        Select::new("vrchat-log-file", options, selected, FILE_SELECT_WIDTH)
            .on_change(move |index, _, cx| {
                let _ = page.update(cx, |p, cx| p.select_file(index, cx));
            })
            .into_any_element()
    }

    /// `loaded_count` / `matched_count`.
    fn count_label(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.total_entries == 0 {
            return None;
        }
        let key = if self.search_query.trim().is_empty() {
            "view.tools.vrchat_log.loaded_count"
        } else {
            "view.tools.vrchat_log.matched_count"
        };
        let label = t_with(
            key,
            &[
                ("loaded", self.entries.len().to_string()),
                ("total", self.total_entries.to_string()),
            ],
            cx,
        );
        Some(
            div()
                .flex_none()
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .font_features(text_features(&["tnum"]))
                .text_color(theme(cx).palette().get("muted-foreground"))
                .child(label)
                .into_any_element(),
        )
    }

    /// The Debug / Warning / Error chips with their counts.
    fn level_chips(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let dark = theme(cx).is_dark();
        let muted = p.get("muted-foreground");
        let hover = p.get("state-hover-surface");
        let mut row = div().flex().flex_none().items_center().gap(px(4.));
        for level in LOG_LEVELS {
            let active = self.levels.iter().any(|l| l == level);
            let count = self
                .level_counts
                .iter()
                .find(|c| c.level == level)
                .map_or(0, |c| c.count);
            let (bg, fg): (Hsla, Hsla) = if active {
                let (bg, fg) = level_colors(level, dark);
                (gpui::rgb(bg).into(), gpui::rgb(fg).into())
            } else {
                (gpui::transparent_black(), muted)
            };
            let page = cx.entity().downgrade();
            row = row.child(
                div()
                    .id(SharedString::from(format!("vrchat-log-level-{level}")))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(28.))
                    .px(px(10.))
                    .rounded(radius_md())
                    .bg(bg)
                    .text_color(fg)
                    .text_size(px(12.8))
                    .font_weight(FontWeight::MEDIUM)
                    .font_features(text_features(&["tnum"]))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(move |_, _, cx| {
                        let _ = page.update(cx, |p, cx| p.toggle_level(level, !active, cx));
                    })
                    .child(level)
                    .child(
                        div()
                            .text_size(px(11.))
                            .opacity(0.7)
                            .child(count.to_string()),
                    ),
            );
        }
        row.into_any_element()
    }

    /// The category filter menu.
    fn category_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.entity().downgrade();
        let mut menu =
            toolbar_filter_menu("vrchat-log-categories", self.selected_categories.len(), cx)
                .width(288.);
        {
            let page = page.clone();
            menu = menu.entry(
                MenuItem::new(t("view.tools.vrchat_log.clear_categories", cx))
                    .disabled(self.selected_categories.is_empty())
                    .keep_open()
                    .on_select(move |_, cx| {
                        let _ = page.update(cx, |p, cx| p.clear_categories(cx));
                    }),
            );
        }
        let options = category_options(&self.known_categories, &self.selected_categories);
        if !options.is_empty() {
            menu = menu.separator();
        }
        for option in options {
            let checked = self.selected_categories.contains(&option);
            let page = page.clone();
            let name = option.clone();
            menu = menu.entry(
                MenuItem::new(option)
                    .checked(checked)
                    .keep_open()
                    .on_select(move |_, cx| {
                        let name = name.clone();
                        let _ =
                            page.update(cx, |p, cx| p.toggle_category_filter(&name, !checked, cx));
                    }),
            );
        }
        menu.into_any_element()
    }

    /// `VrchatLogToolbar`.
    pub(super) fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.entity().downgrade();

        // Row one: the file, the count, Follow and refresh.
        let follow = {
            let page = page.clone();
            Button::new(
                "vrchat-log-follow",
                t("view.tools.vrchat_log.follow_latest", cx),
            )
            .variant(if self.follow_latest {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Ghost
            })
            .size(ButtonSize::Sm)
            .icon("chevrons-down")
            .disabled(self.selected_file.is_empty())
            .on_click(move |_, _, cx| {
                let _ = page.update(cx, |p, cx| p.toggle_follow(cx));
            })
        };
        let refresh = {
            let page = page.clone();
            toolbar_refresh_button(
                "vrchat-log-refresh",
                self.is_files_loading || self.is_entries_loading,
                false,
                move |_, cx| {
                    let _ = page.update(cx, |p, cx| p.refresh(cx));
                },
                cx,
            )
        };
        let first = page_toolbar_row()
            .child(
                toolbar_views()
                    .min_w_0()
                    .child(self.file_picker(cx))
                    .children(self.count_label(cx)),
            )
            .child(toolbar_actions().child(follow).child(refresh));

        // Row two: the search, the level chips and the category filter.
        let toggle =
            |id: &'static str,
             glyph: &'static str,
             label_key: &'static str,
             on: bool,
             cx: &mut Context<Self>,
             handler: fn(&mut VrchatLogPage, &mut Context<VrchatLogPage>)| {
                let page = cx.entity().downgrade();
                Tooltip::new(
                    SharedString::from(format!("{id}-tip")),
                    Button::new(id, "")
                        .variant(if on {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Ghost
                        })
                        .size(ButtonSize::IconXs)
                        .icon(glyph)
                        .on_click(move |_, _, cx| {
                            let _ = page.update(cx, handler);
                        }),
                    t(label_key, cx),
                )
            };
        let case = toggle(
            "vrchat-log-case",
            "case-sensitive",
            "view.tools.vrchat_log.match_case",
            self.case_sensitive,
            cx,
            VrchatLogPage::toggle_case,
        );
        let regex = toggle(
            "vrchat-log-regex",
            "regex",
            "view.tools.vrchat_log.use_regex",
            self.regex,
            cx,
            VrchatLogPage::toggle_regex,
        );
        let search = {
            let page = page.clone();
            ToolbarSearch::new("vrchat-log-search", &self.search)
                .width(SEARCH_WIDTH)
                .on_clear(move |_, cx| {
                    let _ = page.update(cx, |p, cx| p.search_changed(String::new(), cx));
                })
                .trailing(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(case)
                        .child(regex),
                )
        };
        let second = page_toolbar_row().child(search).child(
            toolbar_actions()
                .child(self.level_chips(cx))
                .child(self.category_menu(cx)),
        );

        page_toolbar().child(first).child(second).into_any_element()
    }
}
