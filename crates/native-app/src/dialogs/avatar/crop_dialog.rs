//! `ImageCropDialog.tsx` (with `ImageCropToolbar`, `imageCropDialogSession`
//! and `useImageCropViewportInteractions`): crop, rotate, flip and zoom a
//! picked image before it uploads.
//!
//! The web draws the picture with react-easy-crop; here the stage is
//! sampled on the CPU ([`super::crop_image`]) and shown as an image, with
//! the crop frame, its handles and the rotation handle drawn over it.
//! Drag the picture to pan, the wheel zooms about the pointer, the frame's
//! edges and corners resize it and the handle above it turns the picture.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    canvas, div, img, prelude::*, AnyElement, App, AppContext, Bounds, Context, Entity,
    FocusHandle, FontWeight, Image, ImageFormat, ImageSource, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, RenderImage, ScrollEvent, SharedString,
    Size as GpuiSize, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_native_kit::components::{icon, spinner, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::forms::Slider;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, css_size, px};
use vrcx_0_native_kit::theme::{radius_lg, radius_md, radius_xl, text, theme};

use super::crop_image::{self, Bitmap, Placement};
use super::crop_math::{
    compute_crop_rect, constrain_crop_size_to_zoom, constrain_crop_to_image,
    continuous_rotation_delta_degrees, initial_crop_size, normalize_rotation,
    normalize_signed_rotation, resize_crop_size, resize_crop_size_from_corner, rotation_cover_zoom,
    Area, Axis, Point, Size, CROP_ROTATION_GUTTER,
};
use crate::dialogs::host;
use crate::dialogs::settings_integration_ui::{footer, header};
use crate::entity::actions::toast;

const ID: &str = "image-crop-dialog";

const ZOOM_MIN: f64 = 0.3;
const ZOOM_MAX: f64 = 5.;
const ZOOM_DEFAULT: f64 = 1.;
const ZOOM_FACTOR: f64 = 1.2;
const MIN_CROP_SHORT_EDGE: f64 = 56.;
/// The stage's background, `bg-neutral-950`.
const STAGE_BACKGROUND: [u8; 3] = [10, 10, 10];

/// Called with the PNG (or the untouched file when nothing was changed)
/// and a `done` to call once the caller's upload has finished, which
/// closes the dialog.
pub type Done = Box<dyn FnOnce(&mut App)>;
pub type OnConfirm = Rc<dyn Fn(Vec<u8>, UploadOptions, Done, &mut App)>;

/// `ImageCropDialogConfirmOptions`: what the dialog's extra fields held
/// (`None` for a field the request did not ask for).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UploadOptions {
    pub note: Option<String>,
    pub crop_white_border: Option<bool>,
}

/// `ImageCropDialogNoteField`.
pub struct NoteField {
    pub label: SharedString,
    pub placeholder: SharedString,
    pub max_length: usize,
}

/// `ImageCropDialogCropWhiteBorderField`.
pub struct BorderField {
    pub label: SharedString,
    pub default_checked: bool,
}

/// `sm:max-w-3xl`.
fn width(viewport: GpuiSize<Pixels>) -> f32 {
    768f32.min(f32::from(viewport.width) - 32.)
}

/// A toolbar button's action.
type ToolAction = Rc<dyn Fn(&mut CropDialog, &mut Context<CropDialog>)>;

/// What opens the dialog: `ImageCropDialogProps`.
#[allow(clippy::type_complexity)]
pub struct CropRequest {
    pub title: SharedString,
    /// The picked file's bytes.
    pub bytes: Vec<u8>,
    pub aspect: f64,
    pub note_field: Option<NoteField>,
    pub crop_white_border_field: Option<BorderField>,
    pub on_confirm: OnConfirm,
    /// Called when the dialog closes, however it closes
    /// (`onOpenChange(false)`).
    pub on_close: Option<Rc<dyn Fn(&mut App)>>,
}

pub fn open(request: CropRequest, window: &mut Window, cx: &mut App) {
    let CropRequest {
        title,
        bytes,
        aspect,
        note_field,
        crop_white_border_field,
        on_confirm,
        on_close,
    } = request;
    // `title || t('message.image.label.crop_image')`.
    let title = if title.is_empty() {
        t("message.image.label.crop_image", cx)
    } else {
        title
    };
    let note = note_field.map(|field| {
        let input = input_state(&field.placeholder, "", window, cx);
        (field, input)
    });
    let dialog = cx.new(|cx| {
        CropDialog::new(
            title,
            bytes,
            aspect,
            note,
            crop_white_border_field,
            on_confirm,
            cx,
        )
    });
    let footer_dialog = dialog.clone();
    let close_dialog = dialog.clone();
    let mut spec =
        host::DialogSpec::popover(width).footer(move |_, cx| footer_bar(&footer_dialog, cx));
    spec.on_close = Some(Box::new(move |window, cx| {
        close_dialog.update(cx, |d, _| {
            if let Some(image) = d.stage_image.take() {
                let _ = window.drop_image(image);
            }
        });
        if let Some(on_close) = &on_close {
            on_close(cx);
        }
    }));
    host::open(ID, dialog, spec, window, cx);
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Pending,
    Ready,
    Failed,
}

#[derive(Clone, Copy, PartialEq)]
enum Handle {
    Rotate,
    Corner(Point),
    Edge(Axis, f64, Side),
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

#[derive(Clone, Copy)]
enum Drag {
    Pan {
        mouse: Point,
        pan: Point,
    },
    Rotate {
        center: Point,
        previous: f64,
        rotation: f64,
    },
    Resize {
        mouse: Point,
        start: Size,
        handle: Handle,
    },
}

struct Preview {
    bitmap: Bitmap,
    /// Preview pixels per original pixel.
    scale: f64,
    original: (u32, u32),
}

/// `useImageCropDialogSession`'s state, and the dialog's view.
struct CropDialog {
    title: SharedString,
    aspect: f64,
    bytes: Arc<Vec<u8>>,
    status: Status,
    preview: Option<Arc<Preview>>,
    pan: Point,
    zoom: f64,
    rotation: f64,
    flip_h: bool,
    flip_v: bool,
    fit_whole: bool,
    crop_size: Option<Size>,
    /// The stage's size in logical pixels, as last drawn.
    stage: Size,
    /// Bumped when something but the slider moves the zoom, so the slider
    /// starts again at the new value.
    slider_generation: u32,
    stage_image: Option<Arc<RenderImage>>,
    rendered: Option<(u32, u32, Placement)>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    drag: Option<Drag>,
    confirming: bool,
    rotation_input: Option<Entity<InputState>>,
    rotation_subscription: Option<Subscription>,
    focus: FocusHandle,
    /// The note field and its input (`noteField`, `note`).
    note: Option<(NoteField, Entity<InputState>)>,
    /// The border field and its box (`cropWhiteBorderField`,
    /// `cropWhiteBorder`).
    border: Option<(BorderField, bool)>,
    on_confirm: OnConfirm,
}

/// The derived zoom limits and constraint (`ImageCropDialog`'s `coverZoom`
/// through `effectiveZoom`).
struct Limits {
    constrain: bool,
    min_zoom: f64,
    max_zoom: f64,
    zoom: f64,
}

impl CropDialog {
    fn new(
        title: SharedString,
        bytes: Vec<u8>,
        aspect: f64,
        note: Option<(NoteField, Entity<InputState>)>,
        border: Option<BorderField>,
        on_confirm: OnConfirm,
        cx: &mut Context<Self>,
    ) -> Self {
        let bytes = Arc::new(bytes);
        let renderer = cx.svg_renderer();
        let source = bytes.clone();
        let decode = cx.background_spawn(async move {
            let original = crop_image::decode(&source, renderer)?;
            let size = (original.width, original.height);
            let (bitmap, scale) = crop_image::preview(&original);
            Ok::<_, String>(Preview {
                bitmap,
                scale,
                original: size,
            })
        });
        cx.spawn(async move |this, cx| {
            let result = decode.await;
            let _ = this.update(cx, |d, cx| {
                match result {
                    Ok(preview) => {
                        d.preview = Some(Arc::new(preview));
                        d.status = Status::Ready;
                    }
                    Err(_) => d.status = Status::Failed,
                }
                cx.notify();
            });
        })
        .detach();
        Self {
            title,
            aspect: if aspect > 0. { aspect } else { 1. },
            bytes,
            status: Status::Pending,
            preview: None,
            pan: Point::default(),
            zoom: ZOOM_DEFAULT,
            rotation: 0.,
            flip_h: false,
            flip_v: false,
            fit_whole: false,
            crop_size: None,
            stage: Size::default(),
            slider_generation: 0,
            stage_image: None,
            rendered: None,
            bounds: Rc::new(Cell::new(Bounds::default())),
            drag: None,
            confirming: false,
            rotation_input: None,
            rotation_subscription: None,
            focus: cx.focus_handle(),
            note,
            border: border.map(|field| {
                let checked = field.default_checked;
                (field, checked)
            }),
            on_confirm,
        }
    }

    // -------------------------------------------------------- Geometry

    /// The cropper's container: the stage below the rotation gutter.
    fn region(&self) -> Size {
        Size {
            width: self.stage.width,
            height: (self.stage.height - CROP_ROTATION_GUTTER).max(0.),
        }
    }

    /// The frame's (and the picture's unpanned) centre on the stage.
    fn center(&self) -> Point {
        Point {
            x: self.stage.width / 2.,
            y: CROP_ROTATION_GUTTER + self.region().height / 2.,
        }
    }

    /// Stage pixels per preview pixel at zoom 1 (`objectFit="contain"`).
    fn base_scale(&self) -> f64 {
        let Some(preview) = &self.preview else {
            return 1.;
        };
        let region = self.region();
        (region.width / preview.bitmap.width as f64)
            .min(region.height / preview.bitmap.height as f64)
    }

    /// The picture's displayed size at zoom 1 (`mediaSize`).
    fn media_size(&self) -> Option<Size> {
        let preview = self.preview.as_ref()?;
        let scale = self.base_scale();
        Some(Size {
            width: preview.bitmap.width as f64 * scale,
            height: preview.bitmap.height as f64 * scale,
        })
    }

    fn crop(&self) -> Size {
        self.crop_size.unwrap_or_else(|| {
            self.media_size()
                .map(|media| initial_crop_size(media, self.region(), self.aspect))
                .unwrap_or_default()
        })
    }

    fn limits(&self) -> Limits {
        let cover = self
            .media_size()
            .map(|media| rotation_cover_zoom(media, self.crop(), self.rotation))
            .unwrap_or(ZOOM_DEFAULT);
        let free_rotation = (self.rotation - (self.rotation / 90.).round() * 90.).abs() > 0.01;
        let constrain = !self.fit_whole || free_rotation;
        let base_min = if self.fit_whole {
            ZOOM_MIN
        } else {
            ZOOM_DEFAULT
        };
        let min_zoom = if constrain {
            base_min.max(cover)
        } else {
            base_min
        };
        let max_zoom = ZOOM_MAX.max(min_zoom * ZOOM_FACTOR);
        Limits {
            constrain,
            min_zoom,
            max_zoom,
            zoom: self.zoom.max(min_zoom).min(max_zoom),
        }
    }

    fn placement(&self) -> Placement {
        let limits = self.limits();
        let center = self.center();
        Placement {
            center: (center.x, center.y),
            pan: (self.pan.x, self.pan.y),
            rotation: self.rotation,
            flip_h: self.flip_h,
            flip_v: self.flip_v,
            scale: self.base_scale() * limits.zoom,
        }
    }

    /// `limitCropPosition`.
    fn limit_pan(&self, pan: Point) -> Point {
        let limits = self.limits();
        match self.media_size() {
            Some(media) if limits.constrain => {
                constrain_crop_to_image(pan, media, self.crop(), limits.zoom, self.rotation)
            }
            _ => pan,
        }
    }

    /// Settles the pan after anything that changes the limits (the
    /// cropper re-restricts its position on every prop change).
    fn settle(&mut self, cx: &mut Context<Self>) {
        self.pan = self.limit_pan(self.pan);
        cx.notify();
    }

    // --------------------------------------------------- Toolbar actions

    fn set_zoom(&mut self, zoom: f64, bump_slider: bool, cx: &mut Context<Self>) {
        let limits = self.limits();
        self.zoom = zoom.clamp(limits.min_zoom, limits.max_zoom);
        if bump_slider {
            self.slider_generation += 1;
        }
        self.settle(cx);
    }

    fn zoom_in(&mut self, cx: &mut Context<Self>) {
        let z = self.limits().zoom;
        self.set_zoom(z * ZOOM_FACTOR, true, cx);
    }

    fn zoom_out(&mut self, cx: &mut Context<Self>) {
        let z = self.limits().zoom;
        self.set_zoom(z / ZOOM_FACTOR, true, cx);
    }

    /// `setZoomFromSlider`: the slider's 0 to 100 on a log scale.
    fn zoom_from_slider(&mut self, percent: f64, cx: &mut Context<Self>) {
        let limits = self.limits();
        let (low, high) = (limits.min_zoom.ln(), limits.max_zoom.ln());
        self.set_zoom((low + percent / 100. * (high - low)).exp(), false, cx);
    }

    fn rotate_by(&mut self, delta: f64, cx: &mut Context<Self>) {
        self.rotation += delta;
        self.slider_generation += 1;
        self.settle(cx);
    }

    fn flip_horizontal(&mut self, cx: &mut Context<Self>) {
        self.flip_h = !self.flip_h;
        cx.notify();
    }

    fn flip_vertical(&mut self, cx: &mut Context<Self>) {
        self.flip_v = !self.flip_v;
        cx.notify();
    }

    /// `toggleFit`: leaving fit mode raises the zoom to at least 1.
    fn toggle_fit(&mut self, cx: &mut Context<Self>) {
        if self.fit_whole {
            self.zoom = self.zoom.max(ZOOM_DEFAULT);
        }
        self.fit_whole = !self.fit_whole;
        self.slider_generation += 1;
        self.settle(cx);
    }

    /// `resetTransforms`.
    fn reset(&mut self, cx: &mut Context<Self>) {
        self.pan = Point::default();
        self.zoom = ZOOM_DEFAULT;
        self.rotation = 0.;
        self.flip_h = false;
        self.flip_v = false;
        self.fit_whole = false;
        self.crop_size = None;
        self.rotation_input = None;
        self.rotation_subscription = None;
        self.slider_generation += 1;
        cx.notify();
    }

    // ------------------------------------------------ Rotation read-out

    fn rotation_display(&self) -> f64 {
        (normalize_signed_rotation(self.rotation) * 10.).round() / 10.
    }

    fn start_rotation_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = format_number(self.rotation_display());
        let input = input_state("", &value, window, cx);
        self.rotation_subscription = Some(cx.subscribe_in(
            &input,
            window,
            |this: &mut Self, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.commit_rotation_input(cx);
                }
            },
        ));
        input.update(cx, |state, cx| state.focus(window, cx));
        self.rotation_input = Some(input);
        cx.notify();
    }

    /// `commitRotationInput`.
    fn commit_rotation_input(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.rotation_input.take() else {
            return;
        };
        self.rotation_subscription = None;
        let value = input.read(cx).value().trim().to_string();
        if let Ok(degrees) = value.parse::<f64>() {
            if degrees.is_finite() {
                self.rotation = normalize_signed_rotation(degrees);
                self.slider_generation += 1;
                self.settle(cx);
                return;
            }
        }
        cx.notify();
    }

    // ------------------------------------------------------ Pointer

    fn local(&self, position: gpui::Point<Pixels>) -> Point {
        let origin = self.bounds.get().origin;
        Point {
            x: f64::from(css(position.x - origin.x)),
            y: f64::from(css(position.y - origin.y)),
        }
    }

    /// The handle under a stage point, the rotation handle first.
    fn hit(&self, at: Point) -> Option<Handle> {
        let (c, crop) = (self.center(), self.crop());
        let (left, right) = (c.x - crop.width / 2., c.x + crop.width / 2.);
        let (top, bottom) = (c.y - crop.height / 2., c.y + crop.height / 2.);
        if (at.x - c.x).abs() <= 22. && (at.y - (top - 22.)).abs() <= 22. {
            return Some(Handle::Rotate);
        }
        for (x, y, dx, dy) in [
            (left, top, -1., -1.),
            (right, top, 1., -1.),
            (right, bottom, 1., 1.),
            (left, bottom, -1., 1.),
        ] {
            if (at.x - x).abs() <= 14. && (at.y - y).abs() <= 14. {
                return Some(Handle::Corner(Point { x: dx, y: dy }));
            }
        }
        let edges = [
            (Axis::Horizontal, 1., Side::Right, right, c.y, 10., 24.),
            (Axis::Horizontal, -1., Side::Left, left, c.y, 10., 24.),
            (Axis::Vertical, 1., Side::Bottom, c.x, bottom, 24., 10.),
            (Axis::Vertical, -1., Side::Top, c.x, top, 24., 10.),
        ];
        edges
            .into_iter()
            .find(|(.., x, y, rx, ry)| (at.x - x).abs() <= *rx && (at.y - y).abs() <= *ry)
            .map(|(axis, direction, side, ..)| Handle::Edge(axis, direction, side))
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        if self.preview.is_none() || self.confirming {
            return;
        }
        let at = self.local(event.position);
        self.drag = Some(match self.hit(at) {
            Some(Handle::Rotate) => {
                let center = self.center();
                Drag::Rotate {
                    center,
                    previous: (at.y - center.y).atan2(at.x - center.x),
                    rotation: self.rotation,
                }
            }
            Some(handle) => Drag::Resize {
                mouse: at,
                start: self.crop(),
                handle,
            },
            None => Drag::Pan {
                mouse: at,
                pan: self.pan,
            },
        });
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.drag else {
            return;
        };
        if !event.dragging() {
            self.mouse_up(cx);
            return;
        }
        let at = self.local(event.position);
        match drag {
            Drag::Pan { mouse, pan } => {
                let next = Point {
                    x: pan.x + at.x - mouse.x,
                    y: pan.y + at.y - mouse.y,
                };
                self.pan = self.limit_pan(next);
            }
            Drag::Rotate {
                center,
                previous,
                rotation,
            } => {
                let angle = (at.y - center.y).atan2(at.x - center.x);
                let rotation = rotation + continuous_rotation_delta_degrees(previous, angle);
                self.drag = Some(Drag::Rotate {
                    center,
                    previous: angle,
                    rotation,
                });
                self.rotation = rotation;
                self.pan = self.limit_pan(self.pan);
            }
            Drag::Resize {
                mouse,
                start,
                handle,
            } => {
                let bounds = self.region();
                let delta = Point {
                    x: at.x - mouse.x,
                    y: at.y - mouse.y,
                };
                let resized = match handle {
                    Handle::Corner(direction) => resize_crop_size_from_corner(
                        start,
                        delta,
                        direction,
                        bounds,
                        self.aspect,
                        MIN_CROP_SHORT_EDGE,
                    ),
                    Handle::Edge(axis, direction, _) => resize_crop_size(
                        start,
                        axis,
                        (if axis == Axis::Horizontal {
                            delta.x
                        } else {
                            delta.y
                        }) * direction,
                        bounds,
                        self.aspect,
                        MIN_CROP_SHORT_EDGE,
                    ),
                    Handle::Rotate => start,
                };
                let limits = self.limits();
                self.crop_size = Some(match self.media_size() {
                    Some(media) if limits.constrain => {
                        constrain_crop_size_to_zoom(resized, media, limits.zoom, self.rotation)
                    }
                    _ => resized,
                });
                self.pan = self.limit_pan(self.pan);
            }
        }
        cx.notify();
    }

    fn mouse_up(&mut self, cx: &mut Context<Self>) {
        if let Some(Drag::Rotate { .. }) = self.drag {
            self.rotation = normalize_signed_rotation(self.rotation);
            self.slider_generation += 1;
        }
        if self.drag.take().is_some() {
            cx.notify();
        }
    }

    /// react-easy-crop's wheel zoom, about the pointer.
    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if self.preview.is_none() || self.confirming {
            return;
        }
        let delta = event.delta.pixel_delta(px(20.));
        let up = f64::from(css(delta.y));
        let limits = self.limits();
        let zoom = (limits.zoom + up / 200.).clamp(limits.min_zoom, limits.max_zoom);
        if (zoom - limits.zoom).abs() < f64::EPSILON {
            return;
        }
        let at = self.local(event.position);
        let c = self.center();
        let ratio = zoom / limits.zoom;
        let pan = Point {
            x: (at.x - c.x) - ratio * (at.x - c.x - self.pan.x),
            y: (at.y - c.y) - ratio * (at.y - c.y - self.pan.y),
        };
        self.zoom = zoom;
        self.pan = pan;
        self.slider_generation += 1;
        self.settle(cx);
    }

    /// `adjustRotationFromKeyboard`.
    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let step = if event.keystroke.modifiers.shift {
            15.
        } else {
            1.
        };
        let rotation = match event.keystroke.key.as_str() {
            "left" | "down" => normalize_signed_rotation(self.rotation - step),
            "right" | "up" => normalize_signed_rotation(self.rotation + step),
            "home" => 0.,
            _ => return,
        };
        cx.stop_propagation();
        self.rotation = rotation;
        self.slider_generation += 1;
        self.settle(cx);
    }

    // ------------------------------------------------------ Confirm

    /// `confirmCrop`.
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preview) = self.preview.clone() else {
            return;
        };
        if self.confirming {
            return;
        }
        self.confirming = true;
        host::set_busy(ID, true, cx);
        cx.notify();
        let placement = self.placement();
        let has_transform = normalize_rotation(self.rotation) != 0. || self.flip_h || self.flip_v;
        let crop = self.crop();
        let scale = placement.scale;
        // `isNoopCrop`: the frame covers the whole picture untouched.
        let noop = !has_transform && {
            let (pw, ph) = (preview.bitmap.width as f64, preview.bitmap.height as f64);
            let top_left = placement.to_source(
                (
                    placement.center.0 - crop.width / 2.,
                    placement.center.1 - crop.height / 2.,
                ),
                pw,
                ph,
            );
            let rect = compute_crop_rect(
                Area {
                    x: top_left.0,
                    y: top_left.1,
                    width: crop.width / scale,
                    height: crop.height / scale,
                },
                preview.scale,
            );
            super::crop_math::is_noop_crop(
                rect,
                preview.original.0 as i64,
                preview.original.1 as i64,
            )
        };
        if noop {
            let bytes = self.bytes.as_ref().clone();
            self.deliver(bytes, window, cx);
            return;
        }
        let renderer = cx.svg_renderer();
        let source = self.bytes.clone();
        let export = cx.background_spawn(async move {
            let original = crop_image::decode(&source, renderer)?;
            let original_placement = Placement {
                scale: placement.scale * preview.scale,
                rotation: normalize_rotation(placement.rotation),
                ..placement
            };
            crop_image::export_crop(&original, &original_placement, (crop.width, crop.height))
                .ok_or_else(|| "Export failed.".to_string())
        });
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = export.await;
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |d, cx| match result {
                    Ok(bytes) => d.deliver(bytes, window, cx),
                    Err(error) => {
                        toast(ToastKind::Error, error, cx);
                        d.confirming = false;
                        host::set_busy(ID, false, cx);
                        cx.notify();
                    }
                });
            });
        })
        .detach();
    }

    /// Hands the image to the caller; its `done` closes the dialog.
    fn deliver(&mut self, bytes: Vec<u8>, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        let done: Done = Box::new(move |cx| {
            let _ = handle.update(cx, |_, window, cx| host::close(ID, window, cx));
        });
        let options = UploadOptions {
            note: self.note.as_ref().map(|(field, input)| {
                input
                    .read(cx)
                    .value()
                    .chars()
                    .take(field.max_length)
                    .collect()
            }),
            crop_white_border: self.border.as_ref().map(|(_, checked)| *checked),
        };
        let on_confirm = self.on_confirm.clone();
        on_confirm(bytes, options, done, cx);
    }

    // ------------------------------------------------------ Stage

    /// Redraws the stage image when the picture, frame or size changed.
    fn refresh_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preview) = self.preview.clone() else {
            return;
        };
        let scale = (f64::from(window.scale_factor())
            * f64::from(vrcx_0_native_kit::scale::zoom()))
        .clamp(1., 2.);
        let (w, h) = (
            (self.stage.width * scale).round() as u32,
            (self.stage.height * scale).round() as u32,
        );
        if w == 0 || h == 0 {
            return;
        }
        let placement = self.placement();
        if self.rendered == Some((w, h, placement)) && self.stage_image.is_some() {
            return;
        }
        let pixels = crop_image::render(
            &preview.bitmap,
            &placement,
            w,
            h,
            (0., 0.),
            (1. / scale, 1. / scale),
            Some(STAGE_BACKGROUND),
        );
        let bmp = crop_image::encode_bmp(w, h, &pixels);
        let Ok(image) = Image::from_bytes(ImageFormat::Bmp, bmp).to_image_data(cx.svg_renderer())
        else {
            return;
        };
        if let Some(old) = self.stage_image.replace(image) {
            let _ = window.drop_image(old);
        }
        self.rendered = Some((w, h, placement));
    }
}

/// A number as JavaScript prints it for these values: no `.0`.
fn format_number(value: f64) -> String {
    if value.fract() == 0. {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

/// `formatAspect`.
fn format_aspect(aspect: f64) -> String {
    const PRESETS: [(f64, f64); 7] = [
        (1., 1.),
        (4., 3.),
        (3., 4.),
        (16., 9.),
        (3., 2.),
        (2., 3.),
        (2., 1.),
    ];
    for (w, h) in PRESETS {
        if (aspect - w / h).abs() < 0.02 {
            return format!("{w}:{h}");
        }
    }
    format!("{aspect:.2}")
}

fn footer_bar(dialog: &Entity<CropDialog>, cx: &App) -> AnyElement {
    let d = dialog.read(cx);
    let confirming = d.confirming;
    let ready = d.status == Status::Ready;
    let confirm = dialog.clone();
    footer(
        vec![
            Button::new("image-crop-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Outline)
                .disabled(confirming)
                .on_click(|_, window, cx| host::close(ID, window, cx))
                .into_any_element(),
            Button::new("image-crop-upload", t("message.image.action.upload", cx))
                .icon("upload")
                .loading(confirming)
                .disabled(confirming || !ready)
                .on_click(move |_, window, cx| {
                    confirm.update(cx, |d, cx| d.confirm(window, cx));
                })
                .into_any_element(),
        ],
        cx,
    )
}

impl Render for CropDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let viewport = css_size(window.viewport_size());
        // The dialog's width less its padding, and the wrapper's border and
        // `p-2`.
        let stage_width = (width(viewport) - 32. - 2. - 16.).max(100.);
        // `clamp(18rem, 50vh, 34rem)`.
        let stage_height = (f32::from(viewport.height) * 0.5).clamp(288., 544.);
        self.stage = Size {
            width: f64::from(stage_width),
            height: f64::from(stage_height),
        };
        if self.preview.is_some() {
            let limits = self.limits();
            self.zoom = limits.zoom;
            self.pan = self.limit_pan(self.pan);
            self.refresh_stage(window, cx);
        }
        let this = cx.entity();

        let body: AnyElement = match (&self.preview, self.status) {
            (Some(_), _) => self.stage_view(stage_width, stage_height, window, cx),
            (None, Status::Pending) => div()
                .flex()
                .items_center()
                .justify_center()
                .h(px(64.))
                .child(spinner("image-crop-loading", cx))
                .into_any_element(),
            (None, _) => div().h(px(64.)).into_any_element(),
        };
        let wrapper = div()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(radius_xl())
            .border_1()
            .border_color(p.get("border"))
            .p(px(8.))
            .bg(p.alpha("muted", 60.))
            .when(self.confirming, |el| el.opacity(0.6))
            .child(body);

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                self.title.clone(),
                t("message.image.description.crop_description", cx),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(wrapper)
                    .child(self.toolbar(&this, cx))
                    .children(self.upload_fields(&this, cx)),
            )
    }
}

impl CropDialog {
    /// The note field and the crop-border checkbox (`noteEnabled`,
    /// `cropWhiteBorderEnabled`).
    fn upload_fields(&self, this: &Entity<Self>, cx: &App) -> Vec<AnyElement> {
        let mut fields = Vec::new();
        if let Some((field, input)) = &self.note {
            fields.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(vrcx_0_native_kit::forms::label(field.label.clone(), cx))
                    .child(TextInput::new(input))
                    .into_any_element(),
            );
        }
        if let Some((field, checked)) = &self.border {
            let toggle = this.clone();
            let on_change = Rc::new(move |value: bool, _: &mut Window, cx: &mut App| {
                toggle.update(cx, |d, cx| {
                    if let Some((_, checked)) = d.border.as_mut() {
                        *checked = value;
                    }
                    cx.notify();
                });
            });
            fields.push(
                div()
                    .h(px(36.))
                    .child(crate::dialogs::screenshot_share::check_row(
                        "image-crop-white-border",
                        *checked,
                        self.confirming,
                        field.label.clone(),
                        on_change,
                    ))
                    .into_any_element(),
            );
        }
        fields
    }

    fn stage_view(
        &mut self,
        stage_width: f32,
        stage_height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let (c, crop) = (self.center(), self.crop());
        let (fx, fy) = (
            (c.x - crop.width / 2.) as f32,
            (c.y - crop.height / 2.) as f32,
        );
        let (fw, fh) = (crop.width as f32, crop.height as f32);
        let white = |alpha: f32| gpui::white().opacity(alpha);
        let mask = gpui::black().opacity(0.5);
        let rect = |x: f32, y: f32, w: f32, h: f32| {
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w.max(0.)))
                .h(px(h.max(0.)))
        };

        let mut stage = div()
            .id("image-crop-stage")
            .relative()
            .w(px(stage_width))
            .h(px(stage_height))
            .overflow_hidden()
            .rounded(radius_lg())
            .bg(gpui::rgb(0x0a0a0a))
            .track_focus(&self.focus)
            .cursor(if self.drag.is_some() {
                gpui::CursorStyle::ClosedHand
            } else {
                gpui::CursorStyle::OpenHand
            })
            .on_mouse_down(MouseButton::Left, {
                let this = this.clone();
                move |event, window, cx| {
                    this.update(cx, |d, cx| d.mouse_down(event, window, cx));
                }
            })
            .on_mouse_move({
                let this = this.clone();
                move |event, _, cx| this.update(cx, |d, cx| d.mouse_move(event, cx))
            })
            .on_mouse_up(MouseButton::Left, {
                let this = this.clone();
                move |_: &MouseUpEvent, _, cx| this.update(cx, |d, cx| d.mouse_up(cx))
            })
            .on_mouse_up_out(MouseButton::Left, {
                let this = this.clone();
                move |_: &MouseUpEvent, _, cx| this.update(cx, |d, cx| d.mouse_up(cx))
            })
            .on_scroll({
                let this = this.clone();
                move |event, _, cx| this.update(cx, |d, cx| d.wheel(event, cx))
            })
            .on_key_down({
                let this = this.clone();
                move |event, _, cx| this.update(cx, |d, cx| d.key_down(event, cx))
            });

        // Tracks the stage's bounds for the pointer maths.
        let bounds = self.bounds.clone();
        stage = stage.child(
            canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                .absolute()
                .size_full(),
        );
        if let Some(image) = self.stage_image.clone() {
            stage = stage.child(
                img(ImageSource::Render(image))
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            );
        }
        let sw = stage_width;
        let sh = stage_height;
        stage = stage
            .child(rect(0., 0., sw, fy).bg(mask))
            .child(rect(0., fy + fh, sw, sh - fy - fh).bg(mask))
            .child(rect(0., fy, fx, fh).bg(mask))
            .child(rect(fx + fw, fy, sw - fx - fw, fh).bg(mask))
            .child(
                rect(fx, fy, fw, fh)
                    .border_1()
                    .border_color(white(0.5))
                    .child(
                        rect(fw / 3., 0., 0., fh)
                            .border_l_1()
                            .border_color(white(0.5)),
                    )
                    .child(
                        rect(fw * 2. / 3., 0., 0., fh)
                            .border_l_1()
                            .border_color(white(0.5)),
                    )
                    .child(
                        rect(0., fh / 3., fw, 0.)
                            .border_t_1()
                            .border_color(white(0.5)),
                    )
                    .child(
                        rect(0., fh * 2. / 3., fw, 0.)
                            .border_t_1()
                            .border_color(white(0.5)),
                    ),
            );

        // The handles: corners (`size-3`), edge grips and the rotation knob.
        let ring = gpui::black().opacity(0.65);
        for (x, y) in [(fx, fy), (fx + fw, fy), (fx + fw, fy + fh), (fx, fy + fh)] {
            stage = stage.child(
                rect(x - 6., y - 6., 12., 12.)
                    .rounded_full()
                    .bg(gpui::white())
                    .border_1()
                    .border_color(ring),
            );
        }
        for (x, y, w, h) in [
            (fx + fw - 2., fy + fh / 2. - 14., 4., 28.),
            (fx - 2., fy + fh / 2. - 14., 4., 28.),
            (fx + fw / 2. - 14., fy + fh - 2., 28., 4.),
            (fx + fw / 2. - 14., fy - 2., 28., 4.),
        ] {
            stage = stage.child(
                rect(x, y, w, h)
                    .rounded_full()
                    .bg(gpui::white())
                    .border_1()
                    .border_color(ring),
            );
        }
        let knob = rect(c.x as f32 - 14., fy - 22. - 14., 28., 28.)
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(gpui::black().opacity(0.55))
            .border_1()
            .border_color(white(0.15))
            .child(icon("rotate-cw", 16., gpui::white().opacity(0.8)));
        stage = stage.child(hint_tooltip(
            "image-crop-rotation-handle",
            knob,
            t("dialog.image_crop.rotation_angle", cx),
        ));

        // The chips: the aspect and the rotation read-out.
        let chip = |el: gpui::Div| {
            el.absolute()
                .top(px(8.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.alpha("background", 70.))
                .px(px(8.))
                .py(px(2.))
                .text_size(px(11.))
                .line_height(px(11.))
                .font_weight(FontWeight::NORMAL)
                .text_color(p.get("muted-foreground"))
        };
        stage = stage.child(chip(div().left(px(8.))).child(format_aspect(self.aspect)));
        let rotation_label = t("dialog.image_crop.rotation_angle", cx);
        let read_out: AnyElement = match &self.rotation_input {
            Some(input) => div()
                .flex()
                .items_center()
                .child(div().w(px(56.)).child(TextInput::new(input)))
                .child("\u{b0}")
                .into_any_element(),
            None => {
                let this = this.clone();
                hint_tooltip(
                    "image-crop-rotation-value",
                    div()
                        .id("image-crop-rotation-value")
                        .cursor_text()
                        .hover(|s| s.text_color(gpui::white()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            this.update(cx, |d, cx| d.start_rotation_input(window, cx))
                        })
                        .child(format!("{}\u{b0}", format_number(self.rotation_display()))),
                    rotation_label,
                )
                .into_any_element()
            }
        };
        let flips = if self.flip_h || self.flip_v {
            format!(
                "{}{}",
                if self.flip_h { "H" } else { "" },
                if self.flip_v { "V" } else { "" }
            )
        } else {
            String::new()
        };
        stage = stage.child(
            chip(div().right(px(8.)))
                .child(read_out)
                .when(!flips.is_empty(), |el| {
                    el.child(div().opacity(0.3).child("\u{b7}")).child(flips)
                }),
        );
        let _ = window;
        stage.into_any_element()
    }

    /// `ImageCropToolbar`.
    fn toolbar(&self, this: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let disabled = self.preview.is_none() || self.confirming;
        let limits = self.limits();
        let tool = |id: &'static str,
                    glyph: &'static str,
                    label: SharedString,
                    active: bool,
                    action: ToolAction| {
            let this = this.clone();
            hint_tooltip(
                format!("{id}-tip"),
                Button::new(id, "")
                    .variant(if active {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Ghost
                    })
                    .size(ButtonSize::IconSm)
                    .icon(glyph)
                    .disabled(disabled)
                    .on_click(move |_, _, cx| {
                        let action = action.clone();
                        this.update(cx, |d, cx| action(d, cx));
                    }),
                label,
            )
        };
        let group = || {
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .rounded(radius_lg())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.alpha("background", 50.))
                .p(px(4.))
        };

        let (low, high) = (limits.min_zoom.ln(), limits.max_zoom.ln());
        let slider_value = if high > low {
            ((limits.zoom.ln() - low) / (high - low) * 100.) as f32
        } else {
            0.
        };
        let slider_this = this.clone();
        let slider = div().w(px(144.)).child(
            Slider::new(
                format!("image-crop-zoom-{}", self.slider_generation),
                vec![slider_value],
            )
            .disabled(disabled)
            .on_change(move |values, _, cx| {
                if let Some(percent) = values.first() {
                    let percent = f64::from(*percent);
                    slider_this.update(cx, |d, cx| d.zoom_from_slider(percent, cx));
                }
            }),
        );
        let fit_label = t(
            if self.fit_whole {
                "dialog.image_crop.mode_fit"
            } else {
                "dialog.image_crop.mode_free"
            },
            cx,
        );

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .rounded(radius_xl())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.alpha("muted", 40.))
            .p(px(6.))
            .child(
                group()
                    .child(tool(
                        "image-crop-rotate-left",
                        "rotate-ccw",
                        t("dialog.image_crop.rotate_left", cx),
                        false,
                        Rc::new(|d, cx| d.rotate_by(-90., cx)),
                    ))
                    .child(tool(
                        "image-crop-rotate-right",
                        "rotate-cw",
                        t("dialog.image_crop.rotate_right", cx),
                        false,
                        Rc::new(|d, cx| d.rotate_by(90., cx)),
                    ))
                    .child(div().mx(px(2.)).w(px(1.)).h(px(20.)).bg(p.get("border")))
                    .child(tool(
                        "image-crop-flip-h",
                        "flip-horizontal-2",
                        t("dialog.image_crop.flip_h", cx),
                        self.flip_h,
                        Rc::new(|d, cx| d.flip_horizontal(cx)),
                    ))
                    .child(tool(
                        "image-crop-flip-v",
                        "flip-vertical-2",
                        t("dialog.image_crop.flip_v", cx),
                        self.flip_v,
                        Rc::new(|d, cx| d.flip_vertical(cx)),
                    )),
            )
            .child(
                group()
                    .gap(px(4.))
                    .pl(px(6.))
                    .child(tool(
                        "image-crop-zoom-out",
                        "zoom-out",
                        t("dialog.image_crop.zoom_out", cx),
                        false,
                        Rc::new(|d, cx| d.zoom_out(cx)),
                    ))
                    .child(slider)
                    .child(
                        div()
                            .w(px(40.))
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .flex()
                            .justify_end()
                            .child(format!("{}%", (limits.zoom * 100.).round() as i64)),
                    )
                    .child(tool(
                        "image-crop-zoom-in",
                        "zoom-in",
                        t("dialog.image_crop.zoom_in", cx),
                        false,
                        Rc::new(|d, cx| d.zoom_in(cx)),
                    )),
            )
            .child(
                group()
                    .child(tool(
                        "image-crop-fit",
                        if self.fit_whole {
                            "minimize-2"
                        } else {
                            "maximize-2"
                        },
                        fit_label,
                        self.fit_whole,
                        Rc::new(|d, cx| d.toggle_fit(cx)),
                    ))
                    .child(tool(
                        "image-crop-reset",
                        "refresh-ccw",
                        t("dialog.image_crop.reset", cx),
                        false,
                        Rc::new(|d, cx| d.reset(cx)),
                    )),
            )
            .into_any_element()
    }
}
