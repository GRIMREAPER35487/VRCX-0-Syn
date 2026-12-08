//! `CommunityThemesSection.tsx` and the pieces of `ThemesPageParts.tsx`:
//! the current theme bar, the catalog grid and its cards.

use gpui::{
    div, prelude::*, AnyElement, App, Context, FontWeight, SharedString, WeakEntity, Window,
};
use vrcx_0_native_kit::components::{icon, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuItem, Tipped};
use vrcx_0_native_kit::page::{toolbar_icon_button, toolbar_tabs, SegmentOption, ToolbarSearch};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use super::detail::{self, ThemeDetail};
use super::logic::{
    build_entries, group_digits, resolve_theme_author_url, visible_entries, ThemeEntry,
    ThemeFilter, COMMUNITY_THEMES_REPOSITORY_URL,
};
use super::view::{mode_switch, panel};
use super::ThemesPage;

/// `ThemePreview`: the 16:9 preview in a bordered box, `bg-muted`.
pub(super) fn theme_preview(entry: &ThemeEntry, width: Option<f32>, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let url = entry
        .manifest
        .as_ref()
        .map(|m| m.preview_url.clone())
        .unwrap_or_default();
    let frame = div()
        .flex_none()
        .overflow_hidden()
        .rounded(radius_md())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("muted"));
    let frame = match width {
        Some(w) => frame.w(px(w)).h(px(w * 9. / 16.)),
        None => frame.w_full().aspect_ratio(16. / 9.),
    };
    frame
        .child(
            RemoteImage::new(url)
                .size_hint(width.unwrap_or(320.))
                .rounded(6.),
        )
        .into_any_element()
}

/// `AuthorLink`: the author's name, opening their page.
pub(super) fn author_link(
    id: impl Into<gpui::ElementId>,
    entry: &ThemeEntry,
    cx: &App,
) -> Option<AnyElement> {
    let manifest = entry.manifest.as_ref()?;
    let url = resolve_theme_author_url(manifest.author.url.as_deref(), &manifest.author.github);
    let p = theme(cx).palette();
    Some(
        div()
            .id(id)
            .min_w_0()
            .truncate()
            .text_size(px(text::XS))
            .text_color(p.get("content-secondary"))
            .cursor_pointer()
            .hover({
                let fg = p.get("foreground");
                move |s| s.text_color(fg)
            })
            .on_click(move |_, _, cx| cx.open_url(&url))
            .child(manifest.author.name.clone())
            .into_any_element(),
    )
}

/// `ThemeStatusBadge`.
fn status_badge(entry: &ThemeEntry, cx: &App) -> Option<AnyElement> {
    let (label, variant) = if entry.latest_version.is_some() {
        (
            "view.community_themes.status.update_available",
            BadgeVariant::Default,
        )
    } else if entry.active {
        (
            "view.community_themes.status.active",
            BadgeVariant::Secondary,
        )
    } else if entry.installed {
        (
            "view.community_themes.status.installed",
            BadgeVariant::Secondary,
        )
    } else {
        return None;
    };
    Some(Badge::new(t(label, cx)).variant(variant).into_any_element())
}

/// `ThemeActionsMenu`: for an installed theme, disable (when active) and
/// delete.
pub(super) fn actions_menu(
    id: String,
    page: &WeakEntity<ThemesPage>,
    entry: &ThemeEntry,
    cx: &App,
) -> Option<AnyElement> {
    if !entry.installed {
        return None;
    }
    let mut menu = DropdownMenu::new(
        SharedString::from(id),
        Button::new("themes-actions-trigger", "")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconSm)
            .icon("ellipsis"),
    )
    .align(Align::End)
    .width(176.);
    if entry.active {
        let page = page.clone();
        menu = menu.entry(
            MenuItem::new(t("view.community_themes.action.disable_theme", cx))
                .icon("brush")
                .on_select(move |window, cx| {
                    let _ = page.update(cx, |p, cx| p.disable_theme(window, cx));
                }),
        );
    }
    let (page, theme_id) = (page.clone(), entry.id.clone());
    menu = menu.entry(
        MenuItem::new(t("view.community_themes.action.delete_theme", cx))
            .icon("trash-2")
            .destructive()
            .on_select(move |window, cx| {
                let theme_id = theme_id.clone();
                let _ = page.update(cx, |p, cx| p.delete_theme(theme_id, window, cx));
            }),
    );
    Some(menu.into_any_element())
}

impl ThemesPage {
    /// The entries `CommunityThemesSection` lists.
    pub(super) fn entries(&self) -> Vec<ThemeEntry> {
        let (installed, updates): (&[_], &[_]) = self
            .projection
            .as_ref()
            .map_or((&[], &[]), |p| (&p.installed_themes, &p.updates));
        build_entries(
            &self.catalog,
            installed,
            updates,
            &self.stats,
            self.enabled(),
            self.installed_theme(),
        )
    }

    fn update_count(&self) -> usize {
        self.projection.as_ref().map_or(0, |p| p.updates.len())
    }

    /// Opens the theme's detail dialog.
    pub(super) fn open_detail(
        &self,
        theme_id: String,
        window: &mut Window,
        cx: &mut App,
        page: WeakEntity<ThemesPage>,
    ) {
        let view = cx.new(|_| ThemeDetail::new(page, theme_id));
        detail::open(view, window, cx);
    }

    /// `CommunityThemesSection`.
    pub(super) fn community_section(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let page = cx.weak_entity();
        let entries = self.entries();
        let updates = self.update_count();
        let loading = self.loading;
        let filter = if self.filter == ThemeFilter::Updates && updates == 0 {
            ThemeFilter::All
        } else {
            self.filter
        };
        let installed_count = entries.iter().filter(|e| e.installed).count();
        let visible = visible_entries(&entries, filter, &self.query);
        let active = entries.iter().find(|e| e.active);

        // CurrentThemeBar.
        let current = active.map(|entry| {
            let open_id = entry.id.clone();
            let mode_control = (self.installed_theme().is_some_and(|t| t.mode_switch)
                && self.theme_mode_switchable())
            .then(|| {
                let page = page.clone();
                mode_switch(
                    "themes-community-mode",
                    &self.theme_mode,
                    move |mode, window, cx| {
                        let _ = page.update(cx, |p, cx| p.update_theme_mode(mode, window, cx));
                    },
                    cx,
                )
            });
            let author = author_link("themes-current-author", entry, cx);
            let tested = entry
                .manifest
                .as_ref()
                .filter(|m| !m.tested_with.is_empty())
                .map(|m| {
                    div()
                        .text_size(px(text::XS))
                        .text_color(p.get("content-tertiary"))
                        .child(t_with(
                            "view.community_themes.status.tested_with",
                            &[("version", m.tested_with.clone())],
                            cx,
                        ))
                });
            let preview = div()
                .id("themes-current-preview")
                .cursor_pointer()
                .child(theme_preview(entry, Some(112.), cx))
                .on_click({
                    let page = page.clone();
                    move |_, window, cx| {
                        let (page2, id) = (page.clone(), open_id.clone());
                        if let Some(entity) = page.upgrade() {
                            entity.update(cx, |p, cx| p.open_detail(id, window, cx, page2));
                        }
                    }
                });
            panel(40., cx)
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(12.))
                .p(px(10.))
                .child(preview)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(160.))
                        .gap(px(2.))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(text::SM))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.get("content-primary"))
                                .child(entry.name.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .min_w_0()
                                .items_center()
                                .gap(px(4.))
                                .text_size(px(text::XS))
                                .text_color(p.get("content-tertiary"))
                                .children(author.map(|a| {
                                    div().flex().gap(px(4.)).min_w_0().child(a).child("\u{b7}")
                                }))
                                .child(div().flex_none().child(entry.version_text())),
                        )
                        .children(tested),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(6.))
                        .ml_auto()
                        .children(entry.latest_version.is_some().then(|| {
                            let (page, id) = (page.clone(), entry.id.clone());
                            Button::new(
                                "themes-current-update",
                                t("view.community_themes.action.update", cx),
                            )
                            .size(ButtonSize::Sm)
                            .icon("download")
                            .disabled(loading)
                            .on_click(move |_, window, cx| {
                                let id = id.clone();
                                let _ = page.update(cx, |p, cx| p.update_theme(id, window, cx));
                            })
                        }))
                        .children(mode_control)
                        .children(actions_menu("themes-current-menu".into(), &page, entry, cx)),
                )
                .into_any_element()
        });

        // Toolbar: tabs, search, refresh, contribute.
        let mut tab_options = vec![
            SegmentOption::new(t("view.community_themes.tabs.all", cx)).count(entries.len()),
            SegmentOption::new(t("view.community_themes.tabs.installed", cx))
                .count(installed_count),
        ];
        let mut tab_filters = vec![ThemeFilter::All, ThemeFilter::Installed];
        if updates > 0 {
            tab_options.push(
                SegmentOption::new(t("view.community_themes.tabs.updates", cx)).count(updates),
            );
            tab_filters.push(ThemeFilter::Updates);
        }
        let selected = tab_filters.iter().position(|f| *f == filter).unwrap_or(0);
        let tabs = toolbar_tabs("themes-filter", &tab_options, selected, {
            let page = page.clone();
            let tab_filters = tab_filters.clone();
            move |i, _, cx| {
                let filter = tab_filters[i];
                let _ = page.update(cx, |p, cx| {
                    p.filter = filter;
                    cx.notify();
                });
            }
        });
        let refresh = toolbar_icon_button(
            "themes-refresh",
            "refresh-cw",
            t("view.community_themes.action.check_updates", cx),
            false,
            false,
            self.loading,
            {
                let page = page.clone();
                move |_, window, cx| {
                    let _ = page.update(cx, |p, cx| p.refresh_catalog(window, cx));
                }
            },
        );
        let contribute = Tipped::new(
            "themes-contribute-tip",
            Button::new(
                "themes-contribute",
                t("view.community_themes.action.contribute", cx),
            )
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .icon("external-link")
            .on_click(|_, _, cx| cx.open_url(COMMUNITY_THEMES_REPOSITORY_URL)),
            t("view.community_themes.action.contribute_tooltip", cx),
        );
        let toolbar = div()
            .flex()
            .flex_wrap()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .child(tabs)
            .child(ToolbarSearch::new("themes-search", &self.search).width(224.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .ml_auto()
                    .children((updates > 0).then(|| {
                        let page = page.clone();
                        Button::new(
                            "themes-update-all",
                            t("view.community_themes.action.update_all", cx),
                        )
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .disabled(loading)
                        .on_click(move |_, window, cx| {
                            let _ = page.update(cx, |p, cx| p.update_all_themes(window, cx));
                        })
                    }))
                    .child(refresh)
                    .child(contribute),
            );

        let error = self.error.clone().map(|e| {
            div()
                .text_size(px(text::SM))
                .text_color(p.get("destructive"))
                .child(e)
        });

        let body: AnyElement = if entries.is_empty() {
            Empty::new(t("empty_state.theme_catalog_title", cx))
                .icon("cloud-off")
                .description(t("empty_state.theme_catalog_description", cx))
                .variant(EmptyVariant::Panel)
                .rounded(radius_lg())
                .into_any_element()
        } else if visible.is_empty() {
            div()
                .py(px(32.))
                .flex()
                .justify_center()
                .text_size(px(text::SM))
                .text_color(p.get("content-tertiary"))
                .child(t("view.community_themes.browse.no_results", cx))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_wrap()
                .gap(px(12.))
                .children(
                    visible
                        .iter()
                        .enumerate()
                        .map(|(i, entry)| self.catalog_card(i, entry, &page, cx)),
                )
                .into_any_element()
        };
        let _ = window;

        div()
            .flex()
            .flex_col()
            .min_h_0()
            .gap(px(12.))
            .children(current)
            .child(toolbar)
            .children(error)
            .child(body)
            .into_any_element()
    }

    /// `ThemeCatalogCard`.
    fn catalog_card(
        &self,
        index: usize,
        entry: &ThemeEntry,
        page: &WeakEntity<ThemesPage>,
        cx: &App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let open_id = entry.id.clone();
        let author = entry.manifest.as_ref().map(|m| m.author.name.clone());
        let downloads = entry.downloads.map(group_digits);
        let page = page.clone();
        div()
            .id(("themes-card", index))
            .flex()
            .flex_col()
            .flex_basis(px(208.))
            .flex_grow(1.)
            .min_w(px(208.))
            .max_w(px(360.))
            .gap(px(8.))
            .p(px(6.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.alpha("border", 70.))
            .bg(p.alpha("card", 40.))
            .cursor_pointer()
            .hover({
                let border = p.get("border");
                move |s| s.border_color(border)
            })
            .on_click(move |_, window, cx| {
                let (page2, id) = (page.clone(), open_id.clone());
                if let Some(entity) = page.upgrade() {
                    entity.update(cx, |p, cx| p.open_detail(id, window, cx, page2));
                }
            })
            .child(
                div()
                    .relative()
                    .w_full()
                    .child(theme_preview(entry, None, cx))
                    .child(
                        div()
                            .absolute()
                            .top(px(6.))
                            .right(px(6.))
                            .children(status_badge(entry, cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .min_w_0()
                    .gap(px(2.))
                    .px(px(4.))
                    .pb(px(4.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(text::SM))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.get("content-primary"))
                            .child(entry.name.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .items_center()
                            .gap(px(4.))
                            .text_size(px(text::XS))
                            .text_color(p.get("content-tertiary"))
                            .children(author.clone().map(|name| div().truncate().child(name)))
                            .when(author.is_some() && downloads.is_some(), |el| {
                                el.child("\u{b7}")
                            })
                            .children(downloads.map(|count| {
                                div()
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .gap(px(2.))
                                    .child(icon("download", 12., p.get("content-tertiary")))
                                    .child(count)
                            })),
                    ),
            )
            .into_any_element()
    }
}
