//! `GroupGalleryImageField`: the image id input (Clear and Refresh
//! addons) over a grid of the account's gallery files, one click picks
//! one. The group event and post editors share it.

use gpui::{
    div, prelude::*, AnyElement, App, Context, ElementId, Entity, ObjectFit, ScrollHandle,
    SharedString, Window,
};
use gpui_component::input::InputState;
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use serde_json::Value;
use vrcx_0_application::remote::{MediaFileListParams, MediaFileTag};
use vrcx_0_native_kit::components::{icon, spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::forms::{field, label};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::AnimatedImage;
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{radius_md, theme};

use super::photos_tab::raw_image;
use super::{response_json, s};
use crate::entity::json::first_text;
use crate::entity::user::image_url;
use crate::revisions::{Seen, Topic};
use crate::session::Session;

/// One gallery file: id and image.
struct Choice {
    id: String,
    image: String,
}

pub(super) struct GalleryField {
    session: Entity<Session>,
    key: &'static str,
    input: Entity<InputState>,
    options: Vec<Choice>,
    loading: bool,
    error: String,
    request: u64,
    /// Images were uploaded or deleted.
    gallery_seen: Seen,
    pub disabled: bool,
}

impl GalleryField {
    pub fn new(
        key: &'static str,
        session: Entity<Session>,
        image_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = input_state(
            &t("dialog.group.label.gallery_image_id", cx),
            image_id,
            window,
            cx,
        );
        cx.observe(&input, |_, _, cx| cx.notify()).detach();
        let mut this = Self {
            session,
            key,
            input,
            options: Vec::new(),
            loading: false,
            error: String::new(),
            request: 0,
            gallery_seen: Seen::new(Topic::Gallery),
            disabled: false,
        };
        this.load(cx);
        this
    }

    pub fn image_id(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    fn set(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |s, cx| s.set_value(value.to_string(), window, cx));
        cx.notify();
    }

    /// `loadGalleryRows`: the gallery files, newest first.
    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.request += 1;
        let request = self.request;
        self.loading = true;
        self.error.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(|h| async move {
                    let response = h
                        .vrchat_remote()
                        .media_files(MediaFileListParams {
                            n: Some(100),
                            tag: Some(MediaFileTag::Gallery),
                            ..Default::default()
                        })
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "Failed to load gallery images.")
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |d, cx| {
                if d.request != request {
                    return;
                }
                d.loading = false;
                match result {
                    Ok(Value::Array(files)) => {
                        let endpoint = d.session.read(cx).endpoint.clone();
                        d.options = files
                            .iter()
                            .rev()
                            .filter_map(|row| {
                                let id = first_text([
                                    s(Some(row), "id"),
                                    s(Some(row), "fileId"),
                                    s(Some(row), "file_id"),
                                ]);
                                if id.is_empty() {
                                    return None;
                                }
                                let raw = raw_image(row);
                                let image = if raw.is_empty() {
                                    String::new()
                                } else {
                                    image_url(&raw, 256, &endpoint)
                                };
                                Some(Choice { id, image })
                            })
                            .collect();
                    }
                    Ok(_) => d.options.clear(),
                    // A reload that fails keeps the images listed.
                    Err(message) => {
                        if d.options.is_empty() {
                            d.error = message;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// A `max-h-*` `overflow-auto` box that scrolls smoothly and shows the kit's
/// scrollbar (a `ScrollArea` needs a fixed height, a max height does not
/// give it one).
pub(super) fn smooth_box(
    id: SharedString,
    max_height: f32,
    content: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Div {
    let handle = window
        .use_keyed_state((ElementId::from(id.clone()), "scroll"), cx, |_, _| {
            ScrollHandle::new()
        })
        .read(cx)
        .clone();
    let thumb = theme(cx).palette().get("border");
    div()
        .relative()
        .max_h(px(max_height))
        .child(
            div()
                .id((ElementId::from(id.clone()), "viewport"))
                .max_h(px(max_height))
                .overflow_y_scroll()
                .track_scroll(&handle)
                .child(content),
        )
        .child(smooth_wheel(
            (ElementId::from(id.clone()), "smooth"),
            ScrollTarget::Handle(handle.clone()),
            window,
            cx,
        ))
        .child(
            div().absolute().inset_0().child(
                Scrollbar::new(&handle)
                    .axis(ScrollbarAxis::Vertical)
                    .id((ElementId::from(id), "bar"))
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
                    }),
            ),
        )
}

impl Render for GalleryField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.gallery_seen.changed() {
            self.load(cx);
        }
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let current = self.image_id(cx);
        let disabled = self.disabled;
        let addons = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .child({
                let this = this.clone();
                Button::new(
                    SharedString::from(format!("{}-clear", self.key)),
                    t("common.actions.clear", cx),
                )
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Xs)
                .disabled(disabled || current.is_empty())
                .on_click(move |_, window, cx| this.update(cx, |d, cx| d.set("", window, cx)))
            })
            .child({
                let this = this.clone();
                Button::new(
                    SharedString::from(format!("{}-refresh", self.key)),
                    t("common.actions.refresh", cx),
                )
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Xs)
                .disabled(disabled || self.loading)
                .on_click(move |_, _, cx| this.update(cx, |d, cx| d.load(cx)))
            });
        let body: AnyElement = if self.options.is_empty() {
            let note = if self.loading {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(spinner_sized(
                        SharedString::from(format!("{}-loading", self.key)),
                        16.,
                        p.get("foreground"),
                    ))
                    .child(t("dialog.group.loading.loading", cx))
                    .into_any_element()
            } else if !self.error.is_empty() {
                div()
                    .text_color(p.get("destructive/90"))
                    .child(self.error.clone())
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(t("dialog.group.empty.no_gallery_images", cx)),
                    )
                    .child(t("dialog.group.action.refresh_to_load_gallery_images", cx))
                    .into_any_element()
            };
            div()
                .flex()
                .min_h(px(96.))
                .p(px(12.))
                .items_center()
                .justify_center()
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .text_size(px(14.))
                .text_color(p.get("muted-foreground"))
                .child(note)
                .into_any_element()
        } else {
            // `grid max-h-56 grid-cols-4 gap-2 overflow-auto rounded-md border
            // p-2 sm:grid-cols-6`.
            let columns = if css(window.viewport_size().width) >= 640. {
                6
            } else {
                4
            };
            let tiles = self.options.iter().enumerate().map(|(i, option)| {
                let selected = option.id == current;
                let pick = this.clone();
                let id = option.id.clone();
                let tile = div()
                    .id(SharedString::from(format!("{}-tile-{i}", self.key)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .min_w_0()
                    .aspect_ratio(1.)
                    .overflow_hidden()
                    .rounded(radius_md())
                    .border(px(if selected { 2. } else { 1. }))
                    .border_color(p.get(if selected { "primary" } else { "input" }))
                    .bg(p.get("background"))
                    .when(!disabled, |el| {
                        el.cursor_pointer()
                            .hover(|s| s.bg(p.get("accent")))
                            .on_click(move |_, window, cx| {
                                let id = id.clone();
                                pick.update(cx, |d, cx| d.set(&id, window, cx))
                            })
                    })
                    .when(disabled, |el| el.opacity(0.5));
                if option.image.is_empty() {
                    tile.child(icon("image", 16., p.get("muted-foreground")))
                } else {
                    tile.child(
                        AnimatedImage::new(
                            SharedString::from(format!("{}-img-{i}", self.key)),
                            option.image.clone(),
                        )
                        .fit(ObjectFit::Cover)
                        .size_hint(96.),
                    )
                }
            });
            let grid = div()
                .grid()
                .grid_cols(columns)
                .gap(px(8.))
                .p(px(8.))
                .children(tiles);
            smooth_box(
                SharedString::from(format!("{}-grid", self.key)),
                224.,
                grid,
                window,
                cx,
            )
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .into_any_element()
        };
        field()
            .child(label(t("table.import.image", cx), cx))
            .child(
                TextInput::new(&self.input)
                    .disabled(disabled)
                    .suffix(addons),
            )
            .child(body)
    }
}
