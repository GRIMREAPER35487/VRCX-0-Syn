//! `ToolPageHeader`, `ScreenshotSearchControls`, `ScreenshotSearchBox` and
//! `ScreenshotSearchResultBar`: the title row with its status badges, the
//! search box (people and world chips, the text, the date range) and the
//! library actions, and the result controls under it.

use crate::dialogs::assistant::{Draft, DraftTopic, MentionTarget};
use gpui::{div, prelude::*, AnyElement, Context, Entity, SharedString, Window};
use vrcx_0_core::screenshots::{ScreenshotFacet, ScreenshotPeopleMatch};
use vrcx_0_native_kit::chips_combobox::{ChipItem, ChipsCombobox, ChipsComboboxState, QueryReason};
use vrcx_0_native_kit::components::{
    icon, kbd, spinner_sized, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
};
use vrcx_0_native_kit::date_range_filter::DateRangeFilter;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::Tooltip;
use vrcx_0_native_kit::page::{
    page_back_button, page_header, page_title, page_toolbar, page_toolbar_row, toolbar_segmented,
    toolbar_status, toolbar_views, SegmentOption,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::values::SearchScope;
use super::{ScreenshotMetadataPage, SearchLayout};
use crate::entity::actions;

const WORLD_PREFIX: &str = "wrld_";
/// How many unpicked people and worlds the list offers.
const PEOPLE_CANDIDATES: usize = 30;
const WORLD_CANDIDATES: usize = 20;

/// The search box's combobox, empty.
pub(super) fn search_state(
    window: &mut Window,
    cx: &mut Context<ScreenshotMetadataPage>,
) -> Entity<ChipsComboboxState> {
    let placeholder = t("dialog.screenshot_metadata.search_placeholder", cx).to_string();
    cx.new(|cx| {
        ChipsComboboxState::new(&placeholder, Vec::new(), Vec::new(), window, cx).no_filter()
    })
}

impl ScreenshotMetadataPage {
    /// The combobox's callbacks (`ScreenshotSearchBox`).
    pub(super) fn wire_combo(&mut self, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        self.combo.update(cx, |state, _| {
            let pg = page.clone();
            state.on_query(move |text, reason, _, cx| {
                let _ = pg.update(cx, |page, cx| {
                    match reason {
                        QueryReason::Typed => page.draft = text,
                        // The text clears after a pick.
                        QueryReason::Picked => page.draft.clear(),
                    }
                    cx.notify();
                });
            });
            let pg = page.clone();
            state.on_commit(move |_, cx| {
                let _ = pg.update(cx, |page, cx| {
                    let text = page.draft.clone();
                    page.update_scope(move |scope| scope.text = text, cx);
                });
            });
            let pg = page.clone();
            state.on_change(move |selected, _, cx| {
                let _ = pg.update(cx, |page, cx| {
                    let (worlds, people): (Vec<_>, Vec<_>) = selected
                        .iter()
                        .map(|v| v.to_string())
                        .partition(|v| v.starts_with(WORLD_PREFIX));
                    page.update_scope(
                        move |scope| {
                            scope.people = people;
                            scope.worlds = worlds;
                        },
                        cx,
                    );
                });
            });
        });
    }

    /// Keeps the combobox on the search scope, which an album or a route
    /// filter sets without a pick: the chips every time, the typed text when
    /// `combo_text_stale`.
    pub(super) fn sync_combo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stale_text = std::mem::take(&mut self.combo_text_stale);
        let chips_stale = !same_picks(self.combo.read(cx).selected(), &self.scope);
        if chips_stale || stale_text {
            let picks = scope_picks(&self.scope);
            let draft = self.draft.clone();
            self.combo.update(cx, |state, cx| {
                if chips_stale {
                    state.set_selected(picks, window, cx);
                }
                if stale_text {
                    state.set_text(&draft, window, cx);
                }
            });
        }
        // The items follow the typed text, the chips and the facet lists.
        let query = self.draft.trim().to_lowercase();
        let selected = self.combo.read(cx).selected();
        if matches!(&self.combo_synced, Some((q, s)) if *q == query && s.as_slice() == selected) {
            return;
        }
        let selected = selected.to_vec();
        let items: Vec<ChipItem> =
            candidates(&self.people_facets, &query, &selected, PEOPLE_CANDIDATES)
                .into_iter()
                .chain(candidates(
                    &self.world_facets,
                    &query,
                    &selected,
                    WORLD_CANDIDATES,
                ))
                .map(|f| {
                    let label = if f.name.is_empty() { &f.id } else { &f.name };
                    ChipItem::new(f.id.clone(), label.clone())
                })
                .collect();
        self.combo_synced = Some((query, selected));
        self.combo.update(cx, |state, _| state.set_items(items));
    }

    /// `onClearSearch`.
    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_request += 1;
        self.search_loading = false;
        self.reset_search_results(true);
        self.combo.update(cx, |state, cx| {
            state.set_selected(Vec::new(), window, cx);
            state.set_text("", window, cx);
        });
        cx.notify();
    }

    /// `askAssistant`: the assistant on the screenshots topic, aimed at the
    /// one person or world the search is scoped to.
    fn ask_assistant(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let people = &self.scope.people;
        let worlds = &self.scope.worlds;
        let only_person = people.len() == 1 && worlds.is_empty();
        let only_world = worlds.len() == 1 && people.is_empty();
        let target = if only_person {
            self.people_facets
                .iter()
                .find(|f| f.id == people[0])
                .map(|f| (f, "user"))
        } else if only_world {
            self.world_facets
                .iter()
                .find(|f| f.id == worlds[0])
                .map(|f| (f, "world"))
        } else {
            None
        }
        .map(|(facet, kind)| MentionTarget {
            kind,
            id: facet.id.clone(),
            name: if facet.name.is_empty() {
                facet.id.clone()
            } else {
                facet.name.clone()
            },
        });
        crate::dialogs::assistant::open_with_draft(
            &self.session,
            Draft {
                topic: DraftTopic::Screenshots,
                target,
            },
            window,
            cx,
        );
    }

    /// `ToolPageHeader toolKey="screenshot-metadata"`.
    pub(super) fn tool_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let back = page_back_button(
            "screenshot-metadata-back",
            t("nav_tooltip.tools", cx),
            |_, window, cx| actions::navigate("tools".to_string(), window, cx),
            cx,
        );
        let mut row = page_toolbar_row().items_center().child(back).child(
            page_header()
                .min_w_0()
                .p(px(0.))
                .child(page_title(t("view.tools.pictures.screenshot", cx), cx)),
        );
        let busy = if self.deleting_file || self.bulk_running {
            Some("view.tools.loading.deleting_screenshot")
        } else if self.deleting_metadata {
            Some("view.tools.loading.deleting_metadata")
        } else {
            None
        };
        if let Some(key) = busy {
            row = row.child(Badge::new(t(key, cx)).variant(BadgeVariant::Outline));
        }
        if self.uploading {
            row = row.child(
                Badge::new(t("view.tools.loading.uploading_screenshot", cx))
                    .variant(BadgeVariant::Outline),
            );
        }
        // `actions`: `ml-auto flex flex-wrap items-center gap-1`, only while
        // the screenshot cache is available.
        if Self::cache_status().0 {
            row = row.child(
                div()
                    .ml_auto()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.))
                    .children(self.search_controls(cx))
                    .child(self.backfill_button(cx))
                    .child(self.external_directories_button(cx)),
            );
        }
        page_toolbar().child(row).into_any_element()
    }

    /// `ScreenshotSearchResultBar`, shown with the search results.
    pub(super) fn result_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let page = cx.weak_entity();

        let mut views = toolbar_views().flex_wrap().child(toolbar_status(
            t_with(
                "dialog.screenshot_metadata.result_count",
                &[("count", self.search_rows.len().to_string())],
                cx,
            ),
            cx,
        ));
        if self.scope.people.len() > 1 {
            let options = [
                SegmentOption::new(t("dialog.screenshot_metadata.people_match_all", cx)),
                SegmentOption::new(t("dialog.screenshot_metadata.people_match_any", cx)),
            ];
            let selected = match self.scope.people_match {
                ScreenshotPeopleMatch::All => 0,
                ScreenshotPeopleMatch::Any => 1,
            };
            let pg = page.clone();
            views = views.child(toolbar_segmented(
                "screenshot-people-match",
                &options,
                Some(selected),
                false,
                move |index, _, cx| {
                    let _ = pg.update(cx, |page, cx| {
                        page.update_scope(
                            move |scope| {
                                scope.people_match = if index == 0 {
                                    ScreenshotPeopleMatch::All
                                } else {
                                    ScreenshotPeopleMatch::Any
                                }
                            },
                            cx,
                        )
                    });
                },
            ));
        }
        let options = [
            SegmentOption::new(t("dialog.screenshot_metadata.layout_grid", cx)).icon("layout-grid"),
            SegmentOption::new(t("dialog.screenshot_metadata.layout_list", cx)).icon("list"),
        ];
        let selected = match self.layout {
            SearchLayout::Grid => 0,
            SearchLayout::List => 1,
        };
        let pg = page.clone();
        views = views.child(toolbar_segmented(
            "screenshot-search-layout",
            &options,
            Some(selected),
            true,
            move |index, _, cx| {
                let _ = pg.update(cx, |page, cx| {
                    page.layout = if index == 0 {
                        SearchLayout::Grid
                    } else {
                        SearchLayout::List
                    };
                    page.results_grid.invalidate();
                    page.save_config(
                        vec![(
                            super::LAYOUT_KEY,
                            if index == 0 { "grid" } else { "list" }.to_string(),
                        )],
                        cx,
                    );
                    cx.notify();
                });
            },
        ));
        if self.without_people > 0 {
            views = views.child(Tooltip::new(
                "screenshot-without-people",
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(icon("info", 14., muted))
                    .child(t_with(
                        "dialog.screenshot_metadata.without_people",
                        &[("count", self.without_people.to_string())],
                        cx,
                    )),
                t("dialog.screenshot_metadata.without_people_hint", cx),
            ));
        }

        page_toolbar()
            .child(page_toolbar_row().child(views))
            .into_any_element()
    }

    /// `ScreenshotSearchControls`: the search box and the assistant button.
    fn search_controls(&self, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let page = cx.weak_entity();

        // `ScreenshotSearchBox`.
        let scoped = !self.scope.people.is_empty() || !self.scope.worlds.is_empty();
        let leading = if self.search_loading {
            spinner_sized("screenshot-search-spin", 16., muted).into_any_element()
        } else {
            icon("search", 16., muted).into_any_element()
        };
        let clear = (scoped || !self.draft.is_empty() || super::values::has_search(&self.scope))
            .then(|| {
                let pg = page.clone();
                div().opacity(0.5).hover(|s| s.opacity(1.)).child(
                    Button::new("screenshot-search-clear", "")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::IconXs)
                        .icon("x")
                        .title(t("common.actions.clear", cx))
                        .on_click(move |_, window, cx| {
                            let _ = pg.update(cx, |page, cx| page.clear_search(window, cx));
                        }),
                )
            });
        let today = chrono::Local::now().date_naive();
        let week_start = self.session.read(cx).week_start();
        let pg = page.clone();
        let dates = DateRangeFilter::new(
            "screenshot-dates",
            self.scope.date_from.clone(),
            self.scope.date_to.clone(),
            t("dialog.screenshot_metadata.date_range", cx),
            today,
        )
        .week_start(week_start)
        .on_change(move |from, to, _, cx| {
            let _ = pg.update(cx, |page, cx| {
                page.update_scope(
                    move |scope| {
                        scope.date_from = from;
                        scope.date_to = to;
                    },
                    cx,
                )
            });
        });
        let draft = self.draft.trim().to_string();
        let footer = (!draft.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .py(px(6.))
                .border_t_1()
                .border_color(p.get("border").opacity(0.6))
                .text_size(px(text::XS))
                .text_color(muted)
                .child(icon("search", 14., muted).flex_none())
                .child(div().flex_1().min_w(px(0.)).truncate().child(t_with(
                    "dialog.screenshot_metadata.search_text",
                    &[("query", draft.clone())],
                    cx,
                )))
                .child(kbd("\u{23ce}", cx))
        });
        let mut search = ChipsCombobox::new("screenshot-search", &self.combo)
            .width(256.)
            .chip_width(112.)
            .leading(leading)
            .addon(dates)
            .empty_text(t("dialog.screenshot_metadata.no_candidates", cx))
            .remove_label(t("common.actions.remove", cx));
        if let Some(clear) = clear {
            search = search.trailing(clear);
        }
        if let Some(footer) = footer {
            search = search.footer(footer);
        }

        let assistant = {
            let pg = page;
            Tooltip::new(
                "screenshot-assistant",
                Button::new("screenshot-assistant-button", "")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::IconXs)
                    .icon("sparkles")
                    .on_click(move |_, window, cx| {
                        let _ = pg.update(cx, |page, cx| page.ask_assistant(window, cx));
                    }),
                t("assistant.title", cx),
            )
        };
        [
            div().flex_none().child(search).into_any_element(),
            assistant.into_any_element(),
        ]
    }
}

/// The facets the list offers: every picked one (its chip needs the label)
/// and the first `limit` others whose name contains `query` (lowercase).
fn candidates<'a>(
    facets: &'a [ScreenshotFacet],
    query: &str,
    selected: &[SharedString],
    limit: usize,
) -> Vec<&'a ScreenshotFacet> {
    let picked = |f: &ScreenshotFacet| selected.iter().any(|id| id.as_ref() == f.id.as_str());
    let others = facets
        .iter()
        .filter(|f| !picked(f) && (query.is_empty() || f.name.to_lowercase().contains(query)))
        .take(limit);
    facets.iter().filter(|f| picked(f)).chain(others).collect()
}

/// The chips the search scope asks for (`selectedKeys`): people, then worlds.
fn scope_picks(scope: &SearchScope) -> Vec<SharedString> {
    scope
        .people
        .iter()
        .chain(&scope.worlds)
        .map(|id| SharedString::from(id.clone()))
        .collect()
}

/// Whether the chips already show the scope; the order they were picked in
/// does not matter.
fn same_picks(selected: &[SharedString], scope: &SearchScope) -> bool {
    selected.len() == scope.people.len() + scope.worlds.len()
        && scope
            .people
            .iter()
            .chain(&scope.worlds)
            .all(|id| selected.iter().any(|value| value.as_ref() == id.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_filter_by_name_and_keep_the_picks() {
        let facet = |id: &str, name: &str| ScreenshotFacet {
            id: id.into(),
            name: name.into(),
            count: 1,
            last_captured_at_ms: 0,
            cover_path: String::new(),
        };
        let facets = [
            facet("usr_a", "Akari"),
            facet("usr_b", "Ben"),
            facet("usr_c", "Kara"),
            facet("usr_d", "Karl"),
        ];
        let ids =
            |found: Vec<&ScreenshotFacet>| found.iter().map(|f| f.id.clone()).collect::<Vec<_>>();
        let picked: [SharedString; 1] = ["usr_b".into()];
        assert_eq!(
            ids(candidates(&facets, "kar", &picked, 2)),
            ["usr_b", "usr_a", "usr_c"]
        );
        assert_eq!(ids(candidates(&facets, "zz", &[], 2)), Vec::<String>::new());
    }

    #[test]
    fn chips_follow_the_scope_without_reordering_picks() {
        let scope = SearchScope {
            people: vec!["usr_a".into()],
            worlds: vec!["wrld_b".into()],
            ..Default::default()
        };
        assert!(same_picks(&["wrld_b".into(), "usr_a".into()], &scope));
        assert!(!same_picks(&["usr_a".into()], &scope));
        assert!(!same_picks(&["usr_a".into(), "usr_c".into()], &scope));
        let picks: [SharedString; 2] = ["usr_a".into(), "wrld_b".into()];
        assert_eq!(scope_picks(&scope), picks);
        assert!(same_picks(&[], &SearchScope::default()));
    }
}
