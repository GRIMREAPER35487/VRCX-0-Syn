//! The page body: `InventoryPage`'s category tabs, the sub-tab toolbar
//! (`MediaLibraryToolbar`) and `InventoryRows`.

use gpui::{canvas, div, prelude::*, AnyElement, Context, FontWeight, SharedString, Window};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Tabs, ToggleGroup};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::{Align, Popover};
use vrcx_0_native_kit::page::loading_state;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{text, theme};

use super::model::{
    min_width_for_columns, scope_key, Category, Source, TabDef, UploadTarget, CATEGORY_ORDER,
};
use super::tiles::{file_tile, item_tile, TileEnv};
use super::InventoryPage;
use crate::entity::text::date_prefs;
use crate::gallery::tiles::{GridSpec, CONTENT_MIN_HEIGHT, GRID_INSET};

/// `EmptyState`'s `min-h-72`.
const STATE_MIN_HEIGHT: f32 = 288.;

impl InventoryPage {
    /// `Tabs`, `TabsList` and the active category's content.
    pub(super) fn tabs_section(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = cx.weak_entity();
        let labels: Vec<SharedString> = CATEGORY_ORDER
            .iter()
            .map(|category| t(category.label_key(), cx))
            .collect();
        let tabs = Tabs::new("inventory-tabs", labels)
            .selected(self.category.index())
            .on_select(move |index, _, cx| {
                if let Some(category) = CATEGORY_ORDER.get(index) {
                    let category = *category;
                    let _ = page.update(cx, |page, cx| page.set_category(category, cx));
                }
            });
        let content = self.category_content(window, cx);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(8.))
            .child(div().flex().flex_wrap().child(tabs))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .flex_col()
                    .relative()
                    .child(content),
            )
            .into_any_element()
    }

    /// `MediaLibraryToolbar`: the sub-tabs on the left, the actions on the
    /// right.
    fn library_toolbar(leading: AnyElement, actions: Vec<AnyElement>) -> AnyElement {
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .py(px(8.))
            // Its own width, so the actions wrap under it when they do not fit.
            .child(div().flex().child(leading))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .children(actions),
            )
            .into_any_element()
    }

    /// The Upload options popover (`GalleryEmojiUploadSettings`, compact).
    fn upload_options(&self, cx: &mut Context<Self>) -> AnyElement {
        let form = self.emoji_form.clone();
        let heading = t("dialog.gallery_icons.upload_options", cx);
        Popover::new(
            "inventory-upload-options",
            Button::new("inventory-upload-options-trigger", heading.clone())
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("sliders-horizontal"),
        )
        .align(Align::End)
        // `w-80`.
        .width(320.)
        .content(move |_, _, cx| {
            let p = theme(cx).palette().clone();
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    div()
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.get("foreground"))
                        .child(heading),
                )
                .child(form)
        })
        .into_any_element()
    }

    /// The Upload and Paste image buttons of a custom tab.
    fn upload_buttons(
        &self,
        target: UploadTarget,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        vec![
            Button::new("inventory-upload", t("dialog.gallery_icons.upload", cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("upload")
                .disabled(disabled)
                .on_click(cx.listener(move |page, _, _, cx| page.begin_upload(target, cx)))
                .into_any_element(),
            Button::new(
                "inventory-paste-upload",
                t("dialog.gallery_icons.paste_upload", cx),
            )
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .icon("clipboard-paste")
            .disabled(disabled)
            .on_click(cx.listener(move |page, _, _, cx| page.paste_upload(target, cx)))
            .into_any_element(),
        ]
    }

    /// One category's `TabsContent`: the toolbar and the rows.
    fn category_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let category = self.category;
        let def = self.active_tab();
        let sub = self.active_sub_tab();

        // The sub-tabs.
        let page = cx.weak_entity();
        let labels: Vec<SharedString> = category
            .tabs()
            .iter()
            .map(|tab| t(tab.label_key, cx))
            .collect();
        let leading = ToggleGroup::new(("inventory-sub-tabs", category.index()), labels)
            .separators()
            .selected(Some(sub))
            .on_select(move |index, _, cx| {
                let _ = page.update(cx, |page, cx| page.set_sub_tab(index, cx));
            })
            .into_any_element();

        // The actions: the emoji upload options and the upload buttons.
        let mut actions: Vec<AnyElement> = Vec::new();
        if category == Category::Emojis && def.key == "custom" {
            actions.push(self.upload_options(cx));
        }
        if let Some(target) = def.upload_target {
            let disabled = !self.is_supporter(cx)
                || self.uploading.is_some()
                || self.clipboard_pasting
                || self.upload_pending;
            actions.extend(self.upload_buttons(target, disabled, cx));
        }
        let toolbar = Self::library_toolbar(leading, actions);

        let body = self.rows_view(category, def, window, cx);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(12.))
            .child(toolbar)
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    /// `InventoryRows`: the loading state, the empty state or the grid.
    fn rows_view(
        &mut self,
        category: Category,
        def: &'static TabDef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = scope_key(category, def);
        // A reload keeps the rows on screen.
        if self.loading.contains(&key) && !self.rows.contains_key(&key) {
            return div()
                .min_h(px(STATE_MIN_HEIGHT))
                .child(loading_state(
                    "inventory-loading",
                    "",
                    EmptyVariant::Page,
                    cx,
                ))
                .into_any_element();
        }
        let rows = self.rows.get(&key).cloned().unwrap_or_default();
        if rows.is_empty() {
            return div()
                .min_h(px(STATE_MIN_HEIGHT))
                .child(
                    Empty::new(t("dialog.inventory.empty_title", cx))
                        .variant(EmptyVariant::Page)
                        .icon(if def.source == Source::File {
                            "image"
                        } else {
                            "package"
                        })
                        .description(t("dialog.inventory.empty_description", cx)),
                )
                .into_any_element();
        }

        // The grid has the density's fixed column count: the tile width
        // that fits exactly that many.
        let density = self.density;
        let gap = density.inventory_gap();
        let columns = density.inventory_columns(css(window.viewport_size().width));
        let width = self.grid_width.get();
        let min_tile_width = if width > 0. {
            min_width_for_columns((width - GRID_INSET).max(0.), columns, gap)
        } else {
            100.
        };
        let spec = GridSpec {
            min_tile_width,
            gap,
            aspect_ratio: 1.,
            // The file tiles show only the picture.
            extra_height: if def.source == Source::File {
                0.
            } else {
                CONTENT_MIN_HEIGHT
            },
        };

        let env = TileEnv {
            page: cx.weak_entity(),
            category,
            mutating: self.mutating.clone(),
            user_id: self
                .target
                .as_ref()
                .map(|(user, _)| user.clone())
                .unwrap_or_default(),
            decoration_pending: self.decoration_pending,
            prefs: date_prefs(self.session.read(cx)),
        };
        let source = def.source;
        let render = move |row: &serde_json::Value,
                           width: f32,
                           height: f32,
                           _: &mut Window,
                           cx: &mut gpui::App| {
            if source == Source::File {
                file_tile(&env, row, width, height, cx)
            } else {
                item_tile(&env, row, width, height, cx)
            }
        };

        let grid = self.grids.entry(key.clone()).or_default().clone();
        let grid = grid.render("inventory-grid", rows, spec, &key, render, window, cx);

        let measured = self.grid_width.clone();
        let view = window.current_view();
        let measure = canvas(
            move |bounds, _, cx| {
                let width = css(bounds.size.width);
                if (measured.get() - width).abs() > 0.5 {
                    measured.set(width);
                    cx.notify(view);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        div()
            .relative()
            .size_full()
            .child(measure)
            .child(grid)
            .into_any_element()
    }
}
