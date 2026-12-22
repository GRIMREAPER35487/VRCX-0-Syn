//! `ThemeDetailDialog` (`ThemesPageParts.tsx`): a theme's preview, author,
//! description and facts, with enabling it and a link to its repository.

use gpui::{
    div, prelude::*, relative, AnyElement, App, Context, Entity, FontWeight, WeakEntity, Window,
};
use vrcx_0_native_kit::components::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::page::{at_least, MD};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::community::{actions_menu, author_link};
use super::logic::{group_digits, theme_repository_page_url, ThemeEntry};
use super::ThemesPage;
use crate::dialogs::host::{self, DialogSpec};

const DIALOG_ID: &str = "theme-detail";
/// `sm:max-w-4xl`.
const DIALOG_WIDTH: f32 = 896.;

pub(super) struct ThemeDetail {
    page: WeakEntity<ThemesPage>,
    theme_id: String,
}

impl ThemeDetail {
    pub(super) fn new(page: WeakEntity<ThemesPage>, theme_id: String) -> Self {
        Self { page, theme_id }
    }
}

/// Opens the dialog on the app's dialog stack.
pub(super) fn open(view: Entity<ThemeDetail>, window: &mut Window, cx: &mut App) {
    host::open(
        DIALOG_ID,
        view,
        DialogSpec::popover(|viewport| DIALOG_WIDTH.min(f32::from(viewport.width) - 32.)),
        window,
        cx,
    );
}

/// `DetailRow`.
fn detail_row(
    label: impl Into<gpui::SharedString>,
    value: impl Into<gpui::SharedString>,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette();
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .py(px(6.))
        .border_b_1()
        .border_color(p.alpha("border", 60.))
        .text_size(px(text::XS))
        .child(
            div()
                .flex_none()
                .text_color(p.get("content-tertiary"))
                .child(label.into()),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(p.get("content-secondary"))
                .child(value.into()),
        )
        .into_any_element()
}

impl Render for ThemeDetail {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(page) = self.page.upgrade() else {
            return div().into_any_element();
        };
        let entry: Option<ThemeEntry> = page
            .read(cx)
            .entries()
            .into_iter()
            .find(|e| e.id == self.theme_id);
        let Some(entry) = entry else {
            // Deleted from here and not in the catalog: nothing left to show.
            window.defer(cx, |window, cx| host::close(DIALOG_ID, window, cx));
            return div().into_any_element();
        };
        let loading = page.read(cx).loading;
        let p = theme(cx).palette().clone();
        let two_columns = at_least(MD, window);
        let weak = self.page.clone();
        let preview_url = entry
            .manifest
            .as_ref()
            .map(|m| m.preview_url.clone())
            .unwrap_or_default();

        let preview = div()
            .w_full()
            .aspect_ratio(16. / 9.)
            .overflow_hidden()
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("muted"))
            .child(RemoteImage::new(preview_url).size_hint(560.).rounded(6.));

        let description = entry
            .manifest
            .as_ref()
            .filter(|m| !m.description.is_empty())
            .map(|m| {
                div()
                    .text_size(px(text::XS))
                    .line_height(px(20.))
                    .text_color(p.get("content-secondary"))
                    .child(m.description.clone())
            });
        let mut rows = vec![detail_row(
            t("view.community_themes.field.version", cx),
            entry.version_text(),
            cx,
        )];
        if let Some(manifest) = entry
            .manifest
            .as_ref()
            .filter(|m| !m.tested_with.is_empty())
        {
            rows.push(detail_row(
                t("view.community_themes.field.tested_with", cx),
                manifest.tested_with.clone(),
                cx,
            ));
        }
        if let Some(downloads) = entry.downloads {
            rows.push(detail_row(
                t("view.community_themes.field.downloads", cx),
                group_digits(downloads),
                cx,
            ));
        }
        rows.push(detail_row(
            t("view.community_themes.status.mode_switch", cx),
            t(
                if entry.mode_switch {
                    "view.community_themes.value.yes"
                } else {
                    "view.community_themes.value.no"
                },
                cx,
            ),
            cx,
        ));

        let primary: AnyElement = if entry.active && entry.latest_version.is_none() {
            Badge::new(t("view.community_themes.status.active", cx))
                .variant(BadgeVariant::Secondary)
                .into_any_element()
        } else {
            let (label, icon) = if entry.latest_version.is_some() {
                ("view.community_themes.action.update", "download")
            } else if entry.installed {
                ("view.community_themes.action.enable_theme", "brush")
            } else {
                ("view.community_themes.action.install", "download")
            };
            let (page, entry) = (weak.clone(), entry.clone());
            Button::new("theme-detail-primary", t(label, cx))
                .size(ButtonSize::Sm)
                .icon(icon)
                .disabled(loading)
                .on_click(move |_, window, cx| {
                    let entry = entry.clone();
                    let _ = page.update(cx, |p, cx| p.run_primary_action(&entry, window, cx));
                })
                .into_any_element()
        };
        let github = entry.manifest.is_some().then(|| {
            let url = theme_repository_page_url(&entry.id);
            Button::new(
                "theme-detail-github",
                t("view.community_themes.action.view_on_github", cx),
            )
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .icon("external-link")
            .on_click(move |_, _, cx| cx.open_url(&url))
        });

        let info = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .pr(px(32.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .line_height(px(text::BASE))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.get("content-primary"))
                            .child(entry.name.clone()),
                    )
                    .children(author_link("theme-detail-author", &entry, cx)),
            )
            .children(description)
            .child(div().flex().flex_col().children(rows))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .mt_auto()
                    .child(primary)
                    .children(github)
                    .child(div().ml_auto().children(actions_menu(
                        "theme-detail-menu".into(),
                        &weak,
                        &entry,
                        cx,
                    ))),
            );

        div()
            .flex()
            .min_w_0()
            .gap(px(16.))
            .when(two_columns, |el| el.flex_row())
            .when(!two_columns, |el| el.flex_col())
            .child(
                div()
                    .when(two_columns, |el| el.w(relative(0.6)).flex_none())
                    .when(!two_columns, |el| el.w_full())
                    .child(preview),
            )
            .child(div().flex_1().min_w_0().child(info))
            .into_any_element()
    }
}
