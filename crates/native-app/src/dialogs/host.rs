//! The app's dialog stack (`DialogHost`): every open app dialog, drawn in
//! the order it opened (the newest on top), each on its own deferred layer
//! with a `bg-black/40` backdrop below the 2rem title bar. A press on a
//! dialog's backdrop closes that dialog; Escape closes the top one. The
//! layers sit at priority 1: over the page, under the app's alert and
//! prompt dialogs (`entity::modal`, the kit `Dialog` at 10 and up), so a
//! `confirm` opened from a dialog always shows above it.
//!
//! The shell renders [`host`] once per frame, before `modal_host`.

use std::rc::Rc;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{
    anchored, deferred, div, point, prelude::*, AnyElement, AnyView, App, BoxShadow, FocusHandle,
    Global, KeyDownEvent, MouseButton, Pixels, Size, WeakFocusHandle, Window,
};
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, radius_xl, theme};

/// The window's title bar, which the backdrop leaves uncovered.
const TITLE_BAR: f32 = 32.;

type Footer = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;
type OnClose = Box<dyn FnOnce(&mut Window, &mut App)>;

/// The dialog's surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// The entity dialogs' panel: `bg-surface-panel`, a `foreground/10`
    /// border and a fixed height. The view fills it.
    Panel,
    /// `dialog.tsx`: `bg-popover ring-1 ring-foreground/10 shadow-md`, the
    /// view in a scrolling body under the close button, then the footer.
    Popover,
}

/// How an app dialog is drawn: its size (from the viewport, in pixels),
/// surface, footer and what runs when it closes.
pub struct DialogSpec {
    pub width: fn(Size<Pixels>) -> f32,
    /// A fixed height; `None` sizes to the content, up to the viewport.
    pub height: Option<fn(Size<Pixels>) -> f32>,
    pub surface: Surface,
    /// The `ghost` `icon-sm` close button in the corner.
    pub close_button: bool,
    /// `DialogFooter`, built every frame on the dialog's muted band.
    pub footer: Option<Footer>,
    /// Runs once when the dialog closes, however it closes.
    pub on_close: Option<OnClose>,
}

impl DialogSpec {
    /// A [`Surface::Panel`] dialog of a fixed size.
    pub fn panel(width: fn(Size<Pixels>) -> f32, height: fn(Size<Pixels>) -> f32) -> Self {
        Self {
            width,
            height: Some(height),
            surface: Surface::Panel,
            close_button: false,
            footer: None,
            on_close: None,
        }
    }

    /// A [`Surface::Popover`] dialog with a close button, as tall as its
    /// content.
    pub fn popover(width: fn(Size<Pixels>) -> f32) -> Self {
        Self {
            width,
            height: None,
            surface: Surface::Popover,
            close_button: true,
            footer: None,
            on_close: None,
        }
    }

    pub fn footer(mut self, build: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) -> Self {
        self.footer = Some(Rc::new(build));
        self
    }
}

struct Entry {
    id: &'static str,
    view: AnyView,
    width: fn(Size<Pixels>) -> f32,
    height: Option<fn(Size<Pixels>) -> f32>,
    surface: Surface,
    close_button: bool,
    footer: Option<Footer>,
    on_close: Option<OnClose>,
    /// See [`set_busy`].
    busy: bool,
    focus: FocusHandle,
    /// What had focus before the dialog opened, focused again when it
    /// closes from the top.
    restore: Option<WeakFocusHandle>,
}

/// The open app dialogs, oldest first.
#[derive(Default)]
struct AppDialogs {
    stack: Vec<Entry>,
}

impl Global for AppDialogs {}

/// Opens `view` as dialog `id` on top of the stack. An open dialog with
/// the same `id` is closed first (a newer `openUserDialog` replaces the
/// open one).
pub fn open(
    id: &'static str,
    view: impl Into<AnyView>,
    spec: DialogSpec,
    window: &mut Window,
    cx: &mut App,
) {
    let replaced = take(id, cx);
    let restore = match &replaced {
        Some(old) => old.restore.clone(),
        None => window.focused(cx).map(|f| f.downgrade()),
    };
    if let Some(on_close) = replaced.and_then(|mut old| old.on_close.take()) {
        on_close(window, cx);
    }
    let focus = cx.focus_handle();
    cx.default_global::<AppDialogs>().stack.push(Entry {
        id,
        view: view.into(),
        width: spec.width,
        height: spec.height,
        surface: spec.surface,
        close_button: spec.close_button,
        footer: spec.footer,
        on_close: spec.on_close,
        busy: false,
        focus: focus.clone(),
        restore,
    });
    vrcx_0_native_kit::overlay::dismiss_hover_cards();
    focus.focus(window, cx);
    window.refresh();
}

/// Brings an open dialog that another one covers to the top, its view and
/// state untouched, and focuses it. `false` when there was nothing to move:
/// it is not open, or already on top.
pub fn raise(id: &'static str, window: &mut Window, cx: &mut App) -> bool {
    let focused = window.focused(cx).map(|f| f.downgrade());
    let Some(i) = cx.try_global::<AppDialogs>().and_then(|d| {
        let i = d.stack.iter().position(|e| e.id == id)?;
        (i + 1 < d.stack.len()).then_some(i)
    }) else {
        return false;
    };
    let stack = &mut cx.global_mut::<AppDialogs>().stack;
    raise_at(stack, i, focused, |e| &mut e.restore);
    let focus = stack[stack.len() - 1].focus.clone();
    focus.focus(window, cx);
    window.refresh();
    true
}

/// Moves entry `i` (not the last) to the end and keeps the chain of focus
/// targets: the entry above it restores to what it restored to, and it
/// restores to what has focus now.
fn raise_at<E, F>(
    stack: &mut Vec<E>,
    i: usize,
    focused: Option<F>,
    restore: fn(&mut E) -> &mut Option<F>,
) {
    let mut entry = stack.remove(i);
    let below = std::mem::replace(restore(&mut entry), focused);
    *restore(&mut stack[i]) = below;
    stack.push(entry);
}

/// Closes dialog `id`, if it is open. Its `on_close` runs once the current
/// update ends: a dialog often closes itself from inside its own update, and
/// `on_close` updates it again.
pub fn close(id: &'static str, window: &mut Window, cx: &mut App) {
    let was_top = cx
        .try_global::<AppDialogs>()
        .and_then(|d| d.stack.last())
        .is_some_and(|e| e.id == id);
    let Some(mut entry) = take(id, cx) else {
        return;
    };
    if let Some(on_close) = entry.on_close.take() {
        window.defer(cx, move |window, cx| on_close(window, cx));
    }
    // A field that saves when it loses focus hears about it while the next
    // frame is drawn: the view has to live that long, or what was typed is
    // lost.
    let view = entry.view.clone();
    window.on_next_frame(move |window, _| window.on_next_frame(move |_, _| drop(view)));
    if was_top {
        if let Some(prev) = entry.restore.as_ref().and_then(|f| f.upgrade()) {
            prev.focus(window, cx);
        }
    }
    window.refresh();
}

/// Closes every app dialog, busy or not (signing out, and the harness
/// between cases).
pub fn close_all(window: &mut Window, cx: &mut App) {
    while let Some(id) = cx
        .try_global::<AppDialogs>()
        .and_then(|d| d.stack.last())
        .map(|e| e.id)
    {
        close(id, window, cx);
    }
}

/// Closes the top dialog (Escape), unless it is busy.
pub fn close_top(window: &mut Window, cx: &mut App) {
    if let Some(id) = cx
        .try_global::<AppDialogs>()
        .and_then(|d| d.stack.last())
        .map(|e| e.id)
    {
        close_unless_busy(id, window, cx);
    }
}

/// Marks dialog `id` busy (or not). While busy, Escape, a backdrop press
/// and the close button do nothing; [`close`] still closes it.
pub fn set_busy(id: &'static str, busy: bool, cx: &mut App) {
    if cx.try_global::<AppDialogs>().is_none() {
        return;
    }
    if let Some(e) = cx
        .global_mut::<AppDialogs>()
        .stack
        .iter_mut()
        .find(|e| e.id == id)
    {
        e.busy = busy;
    }
}

fn is_busy(id: &'static str, cx: &App) -> bool {
    cx.try_global::<AppDialogs>()
        .is_some_and(|d| d.stack.iter().any(|e| e.id == id && e.busy))
}

/// The user's close gestures (Escape, backdrop, X): ignored while busy.
fn close_unless_busy(id: &'static str, window: &mut Window, cx: &mut App) {
    if !is_busy(id, cx) {
        close(id, window, cx);
    }
}

/// Whether dialog `id` is open.
pub fn is_open(id: &'static str, cx: &App) -> bool {
    cx.try_global::<AppDialogs>()
        .is_some_and(|d| d.stack.iter().any(|e| e.id == id))
}

fn take(id: &'static str, cx: &mut App) -> Option<Entry> {
    cx.try_global::<AppDialogs>()?;
    let stack = &mut cx.global_mut::<AppDialogs>().stack;
    let i = stack.iter().position(|e| e.id == id)?;
    Some(stack.remove(i))
}

/// Every open dialog, oldest first, for the shell to render once per
/// frame (`.children(crate::dialogs::host::host(window, cx))`, before
/// `modal_host`).
pub fn host(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    struct Layer {
        id: &'static str,
        view: AnyView,
        width: fn(Size<Pixels>) -> f32,
        height: Option<fn(Size<Pixels>) -> f32>,
        surface: Surface,
        close_button: bool,
        footer: Option<Footer>,
        focus: FocusHandle,
    }
    let layers: Vec<Layer> = cx
        .try_global::<AppDialogs>()?
        .stack
        .iter()
        .map(|e| Layer {
            id: e.id,
            view: e.view.clone(),
            width: e.width,
            height: e.height,
            surface: e.surface,
            close_button: e.close_button,
            footer: e.footer.clone(),
            focus: e.focus.clone(),
        })
        .collect();
    if layers.is_empty() {
        return None;
    }
    // Width and height functions work in CSS pixels (page zoom).
    let screen = window.viewport_size();
    let viewport = vrcx_0_native_kit::scale::css_size(screen);
    let mut children = Vec::with_capacity(layers.len());
    for layer in layers {
        let footer = layer.footer.map(|build| build(window, cx));
        let surface = surface(
            layer.id,
            layer.view,
            layer.surface,
            (layer.width)(viewport),
            layer.height.map(|h| h(viewport)),
            layer.close_button,
            footer,
            viewport,
            window,
            cx,
        );
        let id = layer.id;
        let backdrop = div()
            .id("app-dialog-backdrop")
            .occlude()
            .absolute()
            .top(px(TITLE_BAR))
            .left_0()
            .right_0()
            .bottom_0()
            .bg(gpui::black().opacity(0.4))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                close_unless_busy(id, window, cx)
            });
        children.push(
            deferred(
                anchored().position(point(px(0.), px(0.))).child(
                    div()
                        .id(id)
                        .track_focus(&layer.focus)
                        .on_key_down(|ev: &KeyDownEvent, window, cx| {
                            if ev.keystroke.key == "escape" {
                                cx.stop_propagation();
                                close_top(window, cx);
                            }
                        })
                        .w(screen.width)
                        .h(screen.height)
                        .flex()
                        .items_center()
                        .justify_center()
                        .pt(px(TITLE_BAR))
                        .child(backdrop)
                        .child(surface),
                ),
            )
            // Equal priorities paint in tree order, so a later dialog
            // draws over an earlier one, and the popovers inside a dialog
            // (nested deferreds, drawn after) still draw over it.
            .with_priority(1)
            .into_any_element(),
        );
    }
    Some(div().children(children).into_any_element())
}

#[allow(clippy::too_many_arguments)]
fn surface(
    id: &'static str,
    view: AnyView,
    kind: Surface,
    width: f32,
    height: Option<f32>,
    close_button: bool,
    footer: Option<AnyElement>,
    viewport: Size<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let t = theme(cx);
    let p = t.palette().clone();
    let base = div()
        .id(gpui::ElementId::Name(format!("{id}-popup").into()))
        .occlude()
        .relative()
        .flex()
        .flex_col()
        .w(px(width.max(0.)))
        .p(px(16.))
        .gap(px(16.))
        .rounded(radius_xl());
    match kind {
        Surface::Panel => {
            let h = px(height.unwrap_or(f32::from(viewport.height) * 0.9));
            base.max_h(h)
                .h(h)
                .overflow_hidden()
                .bg(p.get("surface-panel"))
                .text_color(p.get("popover-foreground"))
                .text_size(px(14.))
                .border_1()
                .border_color(p.get("foreground/10"))
                .child(view)
                .children(footer)
                .into_any_element()
        }
        Surface::Popover => {
            // The viewport below the title bar, less a 1rem margin each side.
            let max_h = (f32::from(viewport.height) - TITLE_BAR - 32.).max(0.);
            let hover = if t.is_dark() {
                p.alpha("muted", 50.)
            } else {
                p.get("muted")
            };
            let body = div()
                // Per layer: stacked dialogs keep their own scroll.
                .id(gpui::ElementId::Name(format!("{id}-body").into()))
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .smooth_scroll_y(window, cx)
                .child(view);
            base.max_h(px(max_h))
                .when_some(height, |el, h| el.h(px(h)))
                .bg(p.get("popover"))
                .text_color(p.get("popover-foreground"))
                .shadow(ring(&p))
                .child(body)
                .children(footer)
                .when(close_button, |el| {
                    el.child(
                        div()
                            .id("app-dialog-close")
                            .absolute()
                            .top(px(8.))
                            .right(px(8.))
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(radius_md())
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .child(icon("x", 16., p.get("foreground")))
                            .on_click(move |_, window, cx| close_unless_busy(id, window, cx)),
                    )
                })
                .into_any_element()
        }
    }
}

/// `ring-1 ring-foreground/10 shadow-md`, the kit dialog's edge.
fn ring(p: &vrcx_0_native_kit::theme::Palette) -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: gpui::black().opacity(0.1),
            offset: point(px(0.), px(4.)),
            blur_radius: px(6.),
            spread_radius: px(-1.),
            inset: false,
        },
        BoxShadow {
            color: p.alpha("foreground", 10.),
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(1.),
            inset: false,
        },
    ]
}

/// The entity dialogs' (avatar, group, user, world) width.
/// `w-[calc(100vw-2rem)] sm:w-[min(96vw,72rem)]`.
pub fn entity_dialog_width(viewport: Size<Pixels>) -> f32 {
    let vw = f32::from(viewport.width);
    if vw >= 640. {
        (vw * 0.96).min(1152.)
    } else {
        vw - 32.
    }
}

/// The entity dialogs' height.
/// `max-h-[90vh]`, as a fixed height.
pub fn entity_dialog_height(viewport: Size<Pixels>) -> f32 {
    (f32::from(viewport.height) * 0.9).max(200.)
}

#[cfg(test)]
mod tests {
    use super::raise_at;

    #[test]
    fn raising_keeps_the_focus_restore_chain() {
        // (dialog, what it restores focus to)
        let mut stack = vec![
            ('a', Some("page")),
            ('b', Some("in a")),
            ('c', Some("in b")),
        ];
        raise_at(&mut stack, 0, Some("in c"), |e| &mut e.1);
        assert_eq!(
            stack,
            [
                ('b', Some("page")),
                ('c', Some("in b")),
                ('a', Some("in c"))
            ]
        );
    }
}
