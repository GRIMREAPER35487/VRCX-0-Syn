//! `FullscreenImageViewer` (`src/components/media/FullscreenImageViewer.tsx`
//! with `useFullscreenImageTransform`, `useProgressiveImageSource` and
//! `fullscreenImageDownload`): the image over the whole window below the
//! title bar, a toolbar (copy, download, zoom, rotate, reset, close),
//! wheel zoom about the pointer, drag to pan, double click to zoom to the
//! real size, and optional previous / next buttons.
//!
//! [`open`] is the `image_preview` hook (`openImagePreview`): a URL or a
//! local file path. [`open_with`] adds the placeholder, the source path and
//! the gallery navigation the screenshot page passes, and returns the
//! viewer so its owner can swap the image ([`ImageViewer::set_content`]).
//!
//! It opens on the app's dialog stack ([`super::host`]); the host draws it
//! as a panel, so the view cancels the panel's padding and border to fill
//! the window (a bare host surface would make that exact).

mod math;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    canvas, div, img, point, prelude::*, px, AnyElement, App, Bounds, ClickEvent, ClipboardItem,
    Context, CursorStyle, Entity, FocusHandle, Image, ImageFormat, ImageSource, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels, Point,
    RenderImage, ScrollEvent, SharedString, Window,
};
use vrcx_0_native_kit::components::{icon, spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::{image_state, ImageState};
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::panels::{ToastKind, ToastOptions};
use vrcx_0_native_kit::theme::{radius_lg, theme};

use self::math::{
    actual_size_scale, contain_fit, contain_size, derive_file_name, to_full_size_url, Transform,
    DOUBLE_CLICK_ZOOM, MAX_SCALE, WHEEL_ZOOM_STEP, ZOOM_STEP,
};
use super::host::{self, DialogSpec};
use crate::entity::actions::{toast, EntityActions};
use crate::entity::AppSession;

/// The dialog's id on the dialog stack.
const ID: &str = "fullscreen-image-viewer";
/// The progress toast shown while copying or saving.
const BUSY_TOAST: &str = "fullscreen-image-viewer-busy";
/// The window title bar the viewer sits below.
const TITLE_BAR: f32 = 32.;

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;
/// The owner's own key shortcuts, run while the viewer is open (the
/// screenshot page's window `keydown` listener keeps firing under the
/// fullscreen viewer). Returns whether it took the key.
pub type KeyHandler = Rc<dyn Fn(&KeyDownEvent, &mut Window, &mut App) -> bool>;
type ToolAction = fn(&mut ImageViewer, &mut Context<ImageViewer>);

/// What the viewer shows (the viewer's props).
#[derive(Clone, Default)]
pub struct Content {
    /// `url`: an `http(s)` or `data:` URL, or a local file path.
    pub url: String,
    /// `placeholderUrl`: shown while the full-size image loads.
    pub placeholder: String,
    /// `fileName`: the name offered when saving.
    pub file_name: String,
    /// `sourcePath`: the local file, read instead of fetched.
    pub source_path: String,
}

/// `FullscreenImageNavigation`.
#[derive(Clone)]
pub struct Navigation {
    pub can_prev: bool,
    pub can_next: bool,
    pub on_prev: Handler,
    pub on_next: Handler,
    /// The screenshot page's Space shortcut toggles the viewer: Space
    /// closes it.
    pub close_on_space: bool,
    /// The owner's other shortcuts (`f`, `i`, `Delete`, `Ctrl+C`).
    pub on_key: Option<KeyHandler>,
}

/// The `image_preview` hook: opens the viewer on `(url, title)`.
pub fn open((url, _title): (String, String), window: &mut Window, cx: &mut App) {
    let local = is_local(&url);
    let content = Content {
        source_path: if local { url.clone() } else { String::new() },
        url,
        ..Content::default()
    };
    open_with(content, None, window, cx);
}

/// Opens the viewer on `content`, with previous / next buttons when
/// `navigation` is given; the viewer comes back to update it.
pub fn open_with(
    content: Content,
    navigation: Option<Navigation>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ImageViewer> {
    let viewer = cx.new(|cx| ImageViewer::new(content, navigation, cx));
    host::open(
        ID,
        viewer.clone(),
        DialogSpec::panel(
            |viewport| f32::from(viewport.width),
            |viewport| f32::from(viewport.height) - TITLE_BAR,
        ),
        window,
        cx,
    );
    // The host focuses its own handle; the viewer's keys need its own.
    viewer.read(cx).focus.clone().focus(window, cx);
    viewer
}

/// Opens the viewer on `items[index]` with previous / next buttons over the
/// list (each item carries its own `file_name` and `source_path`). The
/// arrows and the buttons step through it; the transform resets per image.
#[allow(dead_code)]
pub fn open_list(
    items: Vec<Content>,
    index: usize,
    window: &mut Window,
    cx: &mut App,
) -> Option<Entity<ImageViewer>> {
    let index = index.min(items.len().checked_sub(1)?);
    let content = items[index].clone();
    let viewer = open_with(content, None, window, cx);
    viewer.update(cx, |viewer, cx| {
        viewer.list = Some((Rc::new(items), index));
        cx.notify();
    });
    Some(viewer)
}

/// Closes the viewer.
pub fn close(window: &mut Window, cx: &mut App) {
    host::close(ID, window, cx);
}

/// Whether the viewer is open.
pub fn is_open(cx: &App) -> bool {
    host::is_open(ID, cx)
}

/// Whether `url` is a file path rather than a URL.
fn is_local(url: &str) -> bool {
    !(url.is_empty()
        || url.starts_with("http://")
        || url.starts_with("https://")
        || url.starts_with("data:"))
}

struct Drag {
    from: Point<Pixels>,
    tx: f32,
    ty: f32,
}

pub struct ImageViewer {
    content: Content,
    /// `toFullSizeImageUrl(url)`.
    full_url: SharedString,
    placeholder: SharedString,
    navigation: Option<Navigation>,
    transform: Transform,
    drag: Option<Drag>,
    copying: bool,
    downloading: bool,
    /// The viewer area, as last painted (for the pointer maths).
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The shown image's natural size, as last drawn (for double click).
    natural: Cell<(f32, f32)>,
    /// The rotated bitmap: the source it rotates, the turns, the result.
    rotated: Option<(Arc<RenderImage>, u8, Arc<RenderImage>)>,
    /// [`open_list`]: the images and the shown index.
    list: Option<(Rc<Vec<Content>>, usize)>,
    focus: FocusHandle,
}

impl ImageViewer {
    fn new(content: Content, navigation: Option<Navigation>, cx: &mut Context<Self>) -> Self {
        let mut viewer = Self {
            content: Content::default(),
            full_url: SharedString::default(),
            placeholder: SharedString::default(),
            navigation,
            transform: Transform::default(),
            drag: None,
            copying: false,
            downloading: false,
            bounds: Rc::new(Cell::new(None)),
            natural: Cell::new((0., 0.)),
            rotated: None,
            list: None,
            focus: cx.focus_handle(),
        };
        viewer.apply_content(content);
        viewer
    }

    fn apply_content(&mut self, content: Content) {
        self.full_url = to_full_size_url(&content.url).into();
        // `placeholderUrl || (url !== fullSizeUrl ? url : '')`.
        let placeholder = if !content.placeholder.is_empty() {
            content.placeholder.clone()
        } else if content.url.as_str() != &*self.full_url {
            content.url.clone()
        } else {
            String::new()
        };
        self.placeholder = placeholder.into();
        self.content = content;
        self.transform = Transform::default();
        self.drag = None;
        self.rotated = None;
    }

    /// Shows another image (the navigation's next screenshot): the
    /// transform resets as it does when `url` changes.
    pub fn set_content(
        &mut self,
        content: Content,
        navigation: Option<Navigation>,
        cx: &mut Context<Self>,
    ) {
        if content.url != self.content.url {
            self.apply_content(content);
        } else {
            self.content = content;
        }
        self.navigation = navigation;
        cx.notify();
    }

    /// Whether the list has an image before (`prev`) or after the shown one.
    fn list_can_step(&self, prev: bool) -> bool {
        match &self.list {
            Some((items, index)) => {
                if prev {
                    *index > 0
                } else {
                    index + 1 < items.len()
                }
            }
            None => false,
        }
    }

    /// Shows the previous / next image of the list.
    fn list_step(&mut self, prev: bool, cx: &mut Context<Self>) {
        if !self.list_can_step(prev) {
            return;
        }
        let Some((items, index)) = self.list.as_mut() else {
            return;
        };
        *index = if prev { *index - 1 } else { *index + 1 };
        let content = items[*index].clone();
        self.apply_content(content);
        cx.notify();
    }

    fn has_source(&self) -> bool {
        !self.content.url.is_empty() || !self.content.source_path.is_empty()
    }

    // ------------------------------------------------------------ Viewer area

    /// The viewer area's padding (`p-4 sm:p-10`).
    fn padding(window: &Window) -> f32 {
        if f32::from(window.viewport_size().width) >= 640. {
            40.
        } else {
            16.
        }
    }

    /// The viewer area: as last painted, else where layout puts it.
    fn area(&self, window: &Window) -> Bounds<Pixels> {
        if let Some(bounds) = self.bounds.get() {
            return bounds;
        }
        let viewport = window.viewport_size();
        let pad = Self::padding(window);
        Bounds {
            origin: point(px(pad), px(TITLE_BAR + pad)),
            size: gpui::size(
                px((f32::from(viewport.width) - 2. * pad).max(0.)),
                px((f32::from(viewport.height) - TITLE_BAR - 2. * pad).max(0.)),
            ),
        }
    }

    fn zoom_in(&mut self, cx: &mut Context<Self>) {
        self.transform.zoom_by(ZOOM_STEP);
        cx.notify();
    }

    fn zoom_out(&mut self, cx: &mut Context<Self>) {
        self.transform.zoom_by(1. / ZOOM_STEP);
        cx.notify();
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        self.transform = Transform::default();
        cx.notify();
    }

    fn rotate_clockwise(&mut self, cx: &mut Context<Self>) {
        self.transform.rotate_clockwise();
        cx.notify();
    }

    fn rotate_counter_clockwise(&mut self, cx: &mut Context<Self>) {
        self.transform.rotate_counter_clockwise();
        cx.notify();
    }

    /// `zoomAtPointer`.
    fn zoom_at(&mut self, position: Point<Pixels>, factor: f32, window: &Window) {
        let area = self.area(window);
        self.transform.zoom_at(
            f32::from(position.x - area.origin.x),
            f32::from(position.y - area.origin.y),
            f32::from(area.size.width),
            f32::from(area.size.height),
            factor,
        );
    }

    /// `handleWheel`.
    fn wheel(&mut self, event: &ScrollEvent, window: &Window, cx: &mut Context<Self>) {
        let delta = f32::from(event.delta.pixel_delta(px(20.)).y);
        if delta == 0. {
            return;
        }
        let factor = if delta > 0. {
            WHEEL_ZOOM_STEP
        } else {
            1. / WHEEL_ZOOM_STEP
        };
        self.zoom_at(event.position, factor, window);
        cx.stop_propagation();
        cx.notify();
    }

    /// `handlePointerDown` and `handleDoubleClick`.
    fn image_down(&mut self, event: &MouseDownEvent, window: &Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if event.click_count >= 2 {
            self.drag = None;
            if self.transform.scale != 1. {
                self.transform.scale = 1.;
                self.transform.tx = 0.;
                self.transform.ty = 0.;
            } else {
                let area = self.area(window);
                let natural = self.natural.get();
                let fit = contain_size(
                    natural,
                    (f32::from(area.size.width), f32::from(area.size.height)),
                );
                let actual = actual_size_scale(natural, fit);
                let factor = if actual > 1. {
                    actual.min(MAX_SCALE)
                } else {
                    DOUBLE_CLICK_ZOOM
                };
                self.zoom_at(event.position, factor, window);
            }
            cx.notify();
            return;
        }
        self.drag = Some(Drag {
            from: event.position,
            tx: self.transform.tx,
            ty: self.transform.ty,
        });
        cx.notify();
    }

    /// `handlePointerMove`.
    fn drag_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = &self.drag else {
            return;
        };
        self.transform.tx = drag.tx + f32::from(event.position.x - drag.from.x);
        self.transform.ty = drag.ty + f32::from(event.position.y - drag.from.y);
        cx.notify();
    }

    /// `handlePointerUp`.
    fn drag_end(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            cx.notify();
        }
    }

    /// The keyboard shortcuts of the window `keydown` listener.
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let typed = event.keystroke.key_char.as_deref().unwrap_or("");
        let mods = event.keystroke.modifiers;
        if key.eq_ignore_ascii_case("r") {
            cx.stop_propagation();
            self.rotate_clockwise(cx);
            return;
        }
        if let Some(handler) = self.navigation.as_ref().and_then(|n| n.on_key.clone()) {
            if handler(event, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        if mods.control || mods.platform {
            return;
        }
        let is = |chars: &[&str]| chars.contains(&key) || chars.contains(&typed);
        if is(&["+", "="]) {
            cx.stop_propagation();
            self.zoom_in(cx);
        } else if is(&["-", "_"]) {
            cx.stop_propagation();
            self.zoom_out(cx);
        } else if key == "0" {
            cx.stop_propagation();
            self.reset(cx);
        } else if key == "space" && self.navigation.as_ref().is_some_and(|n| n.close_on_space) {
            cx.stop_propagation();
            close(window, cx);
        } else if !mods.shift {
            if self.list.is_some() {
                if key == "left" && self.list_can_step(true) {
                    cx.stop_propagation();
                    self.list_step(true, cx);
                } else if key == "right" && self.list_can_step(false) {
                    cx.stop_propagation();
                    self.list_step(false, cx);
                }
                return;
            }
            let Some(nav) = self.navigation.clone() else {
                return;
            };
            if key == "left" && nav.can_prev {
                cx.stop_propagation();
                (nav.on_prev)(window, cx);
            } else if key == "right" && nav.can_next {
                cx.stop_propagation();
                (nav.on_next)(window, cx);
            }
        }
    }

    // ------------------------------------------------------------ Actions

    /// `copyImage`.
    fn copy_image(&mut self, cx: &mut Context<Self>) {
        if !self.has_source() || self.copying {
            return;
        }
        self.copying = true;
        show_busy(t("message.image.downloading", cx), cx);
        cx.notify();
        let source = Source::of(&self.content, &self.full_url);
        let backend = cx
            .try_global::<AppSession>()
            .and_then(|s| s.0.read(cx).backend.clone());
        cx.spawn(async move |this, cx| {
            let result: Result<(), String> = match source {
                Source::Path(path) => {
                    cx.background_executor()
                        .spawn(async move {
                            vrcx_0_host_desktop::clipboard::copy_image_to_clipboard(&path)
                                .map_err(|e| e.to_string())
                        })
                        .await
                }
                Source::Url(url) => {
                    match load_bytes(backend, url, cx.background_executor()).await {
                        Ok(bytes) => cx.update(|cx| match sniff_format(&bytes) {
                            Some(format) => {
                                cx.write_to_clipboard(ClipboardItem::new_image(
                                    &Image::from_bytes(format, bytes),
                                ));
                                Ok(())
                            }
                            None => Err("Unexpected image type".to_string()),
                        }),
                        Err(error) => Err(error),
                    }
                }
            };
            cx.update(|cx| {
                end_busy(cx);
                match result {
                    Ok(()) => toast(
                        ToastKind::Success,
                        t("message.image.copied_to_clipboard", cx),
                        cx,
                    ),
                    Err(_) => toast(ToastKind::Error, t("message.image.copy_failed", cx), cx),
                }
            });
            let _ = this.update(cx, |viewer, cx| {
                viewer.copying = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// `downloadImage`: reads the bytes, asks where to save, writes them.
    fn download_image(&mut self, cx: &mut Context<Self>) {
        if !self.has_source() || self.downloading {
            return;
        }
        self.downloading = true;
        show_busy(t("message.image.downloading", cx), cx);
        cx.notify();
        let source = Source::of(&self.content, &self.full_url);
        let file_name = derive_file_name(
            &self.content.file_name,
            &self.full_url,
            &self.content.source_path,
        );
        let backend = cx
            .try_global::<AppSession>()
            .and_then(|s| s.0.read(cx).backend.clone());
        cx.spawn(async move |this, cx| {
            // `Ok(None)`: the save dialog was cancelled.
            let result: Result<Option<()>, String> = async {
                let bytes = match source {
                    Source::Path(path) => {
                        cx.background_executor()
                            .spawn(async move { std::fs::read(&path).map_err(|e| e.to_string()) })
                            .await?
                    }
                    Source::Url(url) => load_bytes(backend, url, cx.background_executor()).await?,
                };
                let dir = save_directory();
                let picked = cx.update(|cx| cx.prompt_for_new_path(&dir, Some(&file_name)));
                let Some(target) = picked.await.ok().and_then(Result::ok).flatten() else {
                    return Ok(None);
                };
                cx.background_executor()
                    .spawn(async move { std::fs::write(&target, bytes).map_err(|e| e.to_string()) })
                    .await?;
                Ok(Some(()))
            }
            .await;
            cx.update(|cx| {
                end_busy(cx);
                match result {
                    Ok(Some(())) => {
                        toast(ToastKind::Success, t("message.image.downloaded", cx), cx)
                    }
                    Ok(None) => {}
                    Err(_) => toast(ToastKind::Error, t("message.image.download_failed", cx), cx),
                }
            });
            let _ = this.update(cx, |viewer, cx| {
                viewer.downloading = false;
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Drawing

    /// The rotated bitmap of `base` for `turns` quarter turns (made once).
    fn rotated_image(&mut self, base: &Arc<RenderImage>, turns: u8) -> Arc<RenderImage> {
        if turns == 0 {
            return base.clone();
        }
        if let Some((from, done, image)) = &self.rotated {
            if Arc::ptr_eq(from, base) && *done == turns {
                return image.clone();
            }
        }
        let image = rotate(base, turns)
            .map(Arc::new)
            .unwrap_or_else(|| base.clone());
        self.rotated = Some((base.clone(), turns, image.clone()));
        image
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let can_use = self.has_source();
        let tool = |id: &'static str,
                    name: &'static str,
                    label_key: &'static str,
                    disabled: bool,
                    loading: bool,
                    act: ToolAction,
                    cx: &mut Context<Self>| {
            let this = this.clone();
            let label = t(label_key, cx);
            let button = Button::new(id, "")
                .icon(name)
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Icon)
                .loading(loading)
                .disabled(disabled)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    this.update(cx, act);
                });
            hint_tooltip(SharedString::from(format!("{id}-tip")), button, label).into_any_element()
        };
        let separator = || {
            div()
                .mx(px(4.))
                .h(px(20.))
                .w(px(1.))
                .flex_none()
                .bg(p.get("border"))
                .into_any_element()
        };
        let close_button = {
            let label = t("message.image.close", cx);
            let button = Button::new("fullscreen-viewer-close", "")
                .icon("x")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Icon)
                .on_click(|_, window, cx| {
                    cx.stop_propagation();
                    close(window, cx);
                });
            hint_tooltip("fullscreen-viewer-close-tip", button, label).into_any_element()
        };
        div()
            .id("fullscreen-viewer-toolbar")
            .occlude()
            .absolute()
            .top(px(12.))
            .right(px(12.))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.alpha("background", 80.))
            .shadow_sm()
            .px(px(8.))
            .py(px(4.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(tool(
                "fullscreen-viewer-copy",
                "copy",
                "message.image.copy",
                self.copying || !can_use,
                self.copying,
                Self::copy_image,
                cx,
            ))
            .child(tool(
                "fullscreen-viewer-download",
                "download",
                "message.image.download",
                self.downloading || !can_use,
                self.downloading,
                Self::download_image,
                cx,
            ))
            .child(separator())
            .child(tool(
                "fullscreen-viewer-zoom-out",
                "zoom-out",
                "message.image.zoom_out",
                false,
                false,
                Self::zoom_out,
                cx,
            ))
            .child(tool(
                "fullscreen-viewer-zoom-in",
                "zoom-in",
                "message.image.zoom_in",
                false,
                false,
                Self::zoom_in,
                cx,
            ))
            .child(tool(
                "fullscreen-viewer-rotate-cw",
                "rotate-cw",
                "message.image.rotate_clockwise",
                false,
                false,
                Self::rotate_clockwise,
                cx,
            ))
            .child(tool(
                "fullscreen-viewer-rotate-ccw",
                "rotate-ccw",
                "message.image.rotate_counterclockwise",
                false,
                false,
                Self::rotate_counter_clockwise,
                cx,
            ))
            .child(tool(
                "fullscreen-viewer-reset",
                "refresh-ccw",
                "message.image.reset",
                false,
                false,
                Self::reset,
                cx,
            ))
            .child(separator())
            .child(close_button)
            .into_any_element()
    }

    /// `FullscreenImageNavButton`: hidden (`disabled:opacity-0`) when the
    /// edge is reached.
    fn nav_button(
        &self,
        prev: bool,
        area_height: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let is_list = self.list.is_some();
        let nav = self.navigation.clone();
        let enabled = if is_list {
            self.list_can_step(prev)
        } else {
            let nav = nav.as_ref()?;
            if prev {
                nav.can_prev
            } else {
                nav.can_next
            }
        };
        if !enabled {
            return None;
        }
        let p = theme(cx).palette().clone();
        let handler: Option<Handler> = nav.map(|nav| if prev { nav.on_prev } else { nav.on_next });
        let list_click = cx.listener(move |this, _: &ClickEvent, _, cx| {
            cx.stop_propagation();
            this.list_step(prev, cx);
        });
        let (name, id) = if prev {
            ("chevron-left", "fullscreen-viewer-prev")
        } else {
            ("chevron-right", "fullscreen-viewer-next")
        };
        let label_key = if prev {
            "message.image.previous"
        } else {
            "message.image.next"
        };
        let hover = p.alpha("secondary", 80.);
        let button = div()
            .id(id)
            .occlude()
            .absolute()
            .top(px(area_height / 2. - 18.))
            .map(|el| {
                if prev {
                    el.left(px(12.))
                } else {
                    el.right(px(12.))
                }
            })
            .size(px(36.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .bg(p.alpha("background", 70.))
            .shadow_sm()
            .hover(move |s| s.bg(hover))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(is_list, |el| el.on_click(list_click))
            .when_some(handler.filter(|_| !is_list), |el, handler| {
                el.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    handler(window, cx);
                })
            })
            .child(icon(name, 16., p.get("secondary-foreground")));
        let label = t(label_key, cx);
        Some(
            hint_tooltip(SharedString::from(format!("{id}-tip")), button, label).into_any_element(),
        )
    }
}

impl Render for ImageViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let pad = Self::padding(window);
        let viewport = window.viewport_size();
        let area_w = (f32::from(viewport.width) - 2. * pad).max(0.);
        let area_h = (f32::from(viewport.height) - TITLE_BAR - 2. * pad).max(0.);
        let muted = p.get("muted-foreground");

        // `useProgressiveImageSource`: the full-size image, or the
        // placeholder until it arrives.
        let mut shown: Option<(Arc<RenderImage>, f32, bool)> = None;
        let mut loading = false;
        let mut failed = false;
        if !self.full_url.is_empty() {
            let full_url = self.full_url.clone();
            match image_state(&full_url, window, cx) {
                ImageState::Ready(image, opacity) => shown = Some((image, opacity, false)),
                ImageState::Loading => loading = true,
                ImageState::Failed => failed = true,
            }
            if shown.is_none() && !failed && !self.placeholder.is_empty() {
                let placeholder = self.placeholder.clone();
                if let ImageState::Ready(image, opacity) = image_state(&placeholder, window, cx) {
                    shown = Some((image, opacity, true));
                }
            }
        }
        let show_loading = loading && shown.is_none();

        let mut area = div()
            .id("fullscreen-viewer-area")
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .on_scroll({
                let this = this.clone();
                move |event, window, cx| {
                    this.update(cx, |viewer, cx| viewer.wheel(event, window, cx));
                }
            })
            .on_mouse_move({
                let this = this.clone();
                move |event, _, cx| this.update(cx, |viewer, cx| viewer.drag_move(event, cx))
            })
            .on_mouse_up(MouseButton::Left, {
                let this = this.clone();
                move |_: &MouseUpEvent, _, cx| this.update(cx, |viewer, cx| viewer.drag_end(cx))
            })
            .on_mouse_up_out(MouseButton::Left, {
                let this = this.clone();
                move |_: &MouseUpEvent, _, cx| this.update(cx, |viewer, cx| viewer.drag_end(cx))
            });
        let bounds = self.bounds.clone();
        area = area.child(
            canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {})
                .absolute()
                .size_full(),
        );

        if let Some((base, opacity, interim)) = shown.filter(|_| !failed) {
            let size = base.size(0);
            let natural = (size.width.0.max(0) as f32, size.height.0.max(0) as f32);
            self.natural.set(natural);
            let turns = self.transform.quarter_turns();
            let image = self.rotated_image(&base, turns);
            // The laid-out box, then the rotated, scaled box it draws as.
            let layout = if interim {
                contain_fit(natural, (area_w, area_h))
            } else {
                contain_size(natural, (area_w, area_h))
            };
            let (bw, bh) = if turns % 2 == 1 {
                (layout.1, layout.0)
            } else {
                layout
            };
            let (dw, dh) = (bw * self.transform.scale, bh * self.transform.scale);
            let left = area_w / 2. + self.transform.tx - dw / 2.;
            let top = area_h / 2. + self.transform.ty - dh / 2.;
            let down = {
                let this = this.clone();
                move |event: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                    this.update(cx, |viewer, cx| viewer.image_down(event, window, cx));
                }
            };
            area = area.child(
                img(ImageSource::Render(image))
                    .id("fullscreen-viewer-image")
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(dw))
                    .h(px(dh))
                    .object_fit(ObjectFit::Fill)
                    .opacity(opacity)
                    .cursor(if self.drag.is_some() {
                        CursorStyle::ClosedHand
                    } else {
                        CursorStyle::OpenHand
                    })
                    .on_mouse_down(MouseButton::Left, down)
                    .on_click(|_, _, cx| cx.stop_propagation()),
            );
        }
        if show_loading {
            area = area.child(
                div()
                    .id("fullscreen-viewer-loading")
                    .occlude()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .text_size(px(14.))
                    .text_color(muted)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(spinner_sized("fullscreen-viewer-spinner", 24., muted))
                    .child(t("message.image.loading", cx)),
            );
        }
        if failed {
            area = area.child(
                div()
                    .id("fullscreen-viewer-failed")
                    .occlude()
                    .text_size(px(14.))
                    .text_color(muted)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(t("message.image.load_failed", cx)),
            );
        }
        area = area
            .child(self.toolbar(cx))
            .children(self.nav_button(true, area_h, cx))
            .children(self.nav_button(false, area_h, cx));

        // The host's panel pads its child by 16 and borders it by 1: the
        // negative margin fills the window past both.
        div()
            .id("fullscreen-image-viewer-root")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .m(px(-17.))
            .p(px(pad))
            .bg(p.get("background"))
            .on_key_down({
                let this = this.clone();
                move |event, window, cx| {
                    this.update(cx, |viewer, cx| viewer.key_down(event, window, cx));
                }
            })
            .on_click(|_, window, cx| close(window, cx))
            .child(area)
    }
}

/// Where the bytes come from.
enum Source {
    Path(String),
    Url(String),
}

impl Source {
    /// `sourcePath` wins over the URL.
    fn of(content: &Content, full_url: &str) -> Self {
        if content.source_path.is_empty() {
            Self::Url(full_url.to_string())
        } else {
            Self::Path(content.source_path.clone())
        }
    }
}

/// `fetchImageBlob`: a `data:` URL decoded, an `http(s)` one fetched by the
/// host (`appExternalApiImageDataUrlGet`), a local path read.
async fn load_bytes(
    backend: Option<crate::backend::Backend>,
    url: String,
    executor: &gpui::BackgroundExecutor,
) -> Result<Vec<u8>, String> {
    if url.is_empty() {
        return Err("Missing image URL".into());
    }
    let data_url = if url.starts_with("data:") {
        url
    } else if url.starts_with("http://") || url.starts_with("https://") {
        let backend = backend.ok_or_else(|| "Not signed in".to_string())?;
        let response = backend
            .call_async(move |h| async move {
                h.external_api()
                    .image_data_url(url)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|| Err(String::new()))?;
        response.data
    } else {
        return executor
            .spawn(async move { std::fs::read(&url).map_err(|e| e.to_string()) })
            .await;
    };
    if !data_url.starts_with("data:image/") {
        return Err("Image response is not a data URL".into());
    }
    decode_data_url(&data_url)
}

/// The bytes of a `data:image/...;base64,...` URL.
fn decode_data_url(data_url: &str) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    let (_, payload) = data_url
        .split_once(',')
        .ok_or_else(|| "Malformed data URL".to_string())?;
    base64::engine::general_purpose::STANDARD
        .decode(payload.trim())
        .map_err(|e| e.to_string())
}

/// The clipboard format named by the file's first bytes.
fn sniff_format(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some(ImageFormat::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ImageFormat::Jpeg)
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(ImageFormat::Webp)
    } else if bytes.starts_with(b"GIF8") {
        Some(ImageFormat::Gif)
    } else if bytes.starts_with(b"BM") {
        Some(ImageFormat::Bmp)
    } else {
        None
    }
}

/// `appSaveImageFile`'s starting folder.
fn save_directory() -> std::path::PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let pictures = home.join("Pictures");
    if pictures.is_dir() {
        pictures
    } else {
        home
    }
}

/// `image` turned clockwise by `turns` quarter turns (the first frame).
fn rotate(image: &RenderImage, turns: u8) -> Option<RenderImage> {
    let size = image.size(0);
    let (w, h) = (size.width.0.max(0) as u32, size.height.0.max(0) as u32);
    let buffer = image::RgbaImage::from_raw(w, h, image.as_bytes(0)?.to_vec())?;
    let turned = match turns % 4 {
        1 => image::imageops::rotate90(&buffer),
        2 => image::imageops::rotate180(&buffer),
        3 => image::imageops::rotate270(&buffer),
        _ => buffer,
    };
    Some(RenderImage::new(vec![image::Frame::new(turned)]))
}

fn show_busy(title: SharedString, cx: &mut App) {
    if let Some(toaster) = cx
        .try_global::<EntityActions>()
        .and_then(|a| a.toaster.clone())
    {
        toaster.update(cx, |toaster, cx| {
            toaster.show(
                ToastOptions::new(ToastKind::Info, title)
                    .key(BUSY_TOAST)
                    .timeout(None),
                cx,
            );
        });
    }
}

fn end_busy(cx: &mut App) {
    if let Some(toaster) = cx
        .try_global::<EntityActions>()
        .and_then(|a| a.toaster.clone())
    {
        toaster.update(cx, |toaster, cx| toaster.dismiss_key(BUSY_TOAST, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_paths_from_urls() {
        assert!(is_local("C:\\Pictures\\a.png"));
        assert!(is_local("/home/a.png"));
        assert!(!is_local("https://example.com/a.png"));
        assert!(!is_local("data:image/png;base64,AAAA"));
        assert!(!is_local(""));
    }

    #[test]
    fn decodes_a_data_url() {
        assert_eq!(
            decode_data_url("data:image/png;base64,iVBORw==").unwrap(),
            vec![0x89, 0x50, 0x4E, 0x47]
        );
        assert!(decode_data_url("data:image/png").is_err());
    }

    #[test]
    fn sniffs_the_clipboard_format() {
        assert_eq!(
            sniff_format(&[0x89, b'P', b'N', b'G', 0]),
            Some(ImageFormat::Png)
        );
        assert_eq!(sniff_format(b"GIF89a"), Some(ImageFormat::Gif));
        assert_eq!(sniff_format(b"nope"), None);
    }
}
