//! Panels: collapsible sections, sheet, resizable split panes, toasts, the
//! command list and the combobox. Behaviour follows the web app's Base UI /
//! cmdk / react-resizable-panels components; the look follows `src/ui/shadcn`.
//!
//! Not drawn: backdrop blur, swipe-to-dismiss on toasts, cmdk's fuzzy
//! ranking (the command list matches substrings, in list order), and the
//! letter spacing of command shortcuts (`tracking-widest`).

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    anchored, canvas, deferred, div, point, prelude::*, px, AnyElement, App, Axis, BoxShadow,
    Context, CursorStyle, Div, ElementId, Entity, Focusable, FontWeight, Hsla, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Radians, SharedString,
    StyleRefinement, Subscription, Task, Transformation, Window,
};
use gpui_base::{DialogHandle, MotionReveal};
use gpui_component::input::{InputEvent, InputState};

use crate::components::{
    icon, tab_stop, text_sm, text_xs, Activate, Button, ButtonSize, ButtonVariant, Ring,
};
use crate::data_table::cubic_bezier;
use crate::input::TextInput;
use crate::theme::{radius_lg, radius_md, radius_sm, text, text_features, theme, Palette};

type Curve = (f32, f32, f32, f32);
type Handler = Rc<dyn Fn(&mut Window, &mut App)>;
type ToggleFn = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type PickFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Tailwind `ease-out`.
const EASE_OUT: Curve = (0., 0., 0.2, 1.);
/// Tailwind's default transition curve (`transition-transform` and co).
const EASE_DEFAULT: Curve = (0.4, 0., 0.2, 1.);
/// CSS `ease`.
const EASE: Curve = (0.25, 0.1, 0.25, 1.);
/// The toasts' `cubic-bezier(.22,1,.36,1)`.
const EASE_TOAST: Curve = (0.22, 1., 0.36, 1.);
/// GPUI sets 13px text 1px lower in its line than Chrome does.
const XS_NUDGE: f32 = -1.;

fn black(a: f32) -> Hsla {
    Hsla {
        h: 0.,
        s: 0.,
        l: 0.,
        a,
    }
}

fn white(a: f32) -> Hsla {
    Hsla {
        h: 0.,
        s: 0.,
        l: 1.,
        a,
    }
}

fn shadow(color: Hsla, x: f32, y: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(x), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

/// `shadow-lg/5`, then the `before:` hairline: `0 1px black/4%` (dark:
/// `0 -1px white/6%`).
fn shadow_lg_5(dark: bool) -> Vec<BoxShadow> {
    vec![
        shadow(black(0.05), 0., 10., 15., -3.),
        shadow(black(0.05), 0., 4., 6., -4.),
        if dark {
            shadow(white(0.06), 0., -1., 0., 0.)
        } else {
            shadow(black(0.04), 0., 1., 0., 0.)
        },
    ]
}

/// `shadow-md`.
fn shadow_md() -> Vec<BoxShadow> {
    vec![
        shadow(black(0.1), 0., 4., 6., -1.),
        shadow(black(0.1), 0., 2., 4., -2.),
    ]
}

/// A value easing to its latest target, like a CSS transition: a new
/// target starts from wherever the value is now.
#[derive(Clone, Copy, Debug)]
struct Tween {
    from: f32,
    to: f32,
    since: Option<Instant>,
    duration: Duration,
    curve: Curve,
}

impl Tween {
    fn new(value: f32, duration: Duration, curve: Curve) -> Self {
        Self {
            from: value,
            to: value,
            since: None,
            duration,
            curve,
        }
    }
    /// The value now, and whether it is still moving.
    fn at(&self) -> (f32, bool) {
        let Some(since) = self.since else {
            return (self.to, false);
        };
        let t = since.elapsed().as_secs_f32() / self.duration.as_secs_f32();
        if t >= 1. {
            (self.to, false)
        } else {
            (
                self.from + (self.to - self.from) * cubic_bezier(self.curve, t),
                true,
            )
        }
    }
    fn set(&mut self, to: f32) {
        if to != self.to {
            self.from = self.at().0;
            self.to = to;
            self.since = Some(Instant::now());
        }
    }
}

// ---------------------------------------------------------------- Collapsible

const COLLAPSE: Duration = Duration::from_millis(150);

struct RevealState {
    open: bool,
    height: Tween,
    chevron: Tween,
}

/// How far `id`'s panel is open (`transition-[height] duration-150
/// ease-out`) and its chevron turned (`transition-transform`), from 0 to 1.
fn reveal(id: &ElementId, open: bool, window: &mut Window, cx: &mut App) -> (f32, f32) {
    let state = window.use_keyed_state((id.clone(), "reveal"), cx, move |_, _| {
        let v = if open { 1. } else { 0. };
        RevealState {
            open,
            height: Tween::new(v, COLLAPSE, EASE_OUT),
            chevron: Tween::new(v, COLLAPSE, EASE_DEFAULT),
        }
    });
    let ((h, h_moving), (c, c_moving)) = state.update(cx, |s, _| {
        if s.open != open {
            s.open = open;
            let v = if open { 1. } else { 0. };
            s.height.set(v);
            s.chevron.set(v);
        }
        (s.height.at(), s.chevron.at())
    });
    if h_moving || c_moving {
        window.request_animation_frame();
    }
    (h, c)
}

/// `collapsible.tsx` with the app's panel class
/// (`h-(--collapsible-panel-height) overflow-hidden transition-[height]
/// duration-150 ease-out`): a trigger, then content that slides open.
#[derive(IntoElement)]
pub struct Collapsible {
    id: ElementId,
    open: bool,
    trigger: Option<AnyElement>,
    content: Option<AnyElement>,
    base: Div,
}

impl Collapsible {
    pub fn new(id: impl Into<ElementId>, open: bool) -> Self {
        Self {
            id: id.into(),
            open,
            trigger: None,
            content: None,
            base: div(),
        }
    }
    pub fn trigger(mut self, trigger: impl IntoElement) -> Self {
        self.trigger = Some(trigger.into_any_element());
        self
    }
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }
}

impl Styled for Collapsible {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl RenderOnce for Collapsible {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (progress, _) = reveal(&self.id, self.open, window, cx);
        let panel = ElementId::NamedChild(Arc::new(self.id.clone()), "panel".into());
        self.base.flex().flex_col().children(self.trigger).children(
            self.content
                .map(|content| MotionReveal::new(panel, progress, content)),
        )
    }
}

/// `ListSectionHeader`: a full-width `ghost sm` button (title, an outline
/// count badge, a chevron turned −90° while closed) that opens and closes
/// the content under it.
#[derive(IntoElement)]
pub struct CollapsibleSection {
    id: ElementId,
    title: SharedString,
    count: Option<usize>,
    open: bool,
    content: Option<AnyElement>,
    on_toggle: Option<ToggleFn>,
}

impl CollapsibleSection {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>, open: bool) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            count: None,
            open,
            content: None,
            on_toggle: None,
        }
    }
    pub fn count(mut self, count: usize) -> Self {
        self.count = Some(count);
        self
    }
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }
    /// Called with the state it should change to.
    pub fn on_toggle(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for CollapsibleSection {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let (_, turned) = reveal(&self.id, self.open, window, cx);
        let fg = p.get("foreground");
        let key = ElementId::NamedChild(Arc::new(self.id.clone()), "trigger".into());
        let open = self.open;
        let toggle: Option<Activate> = self
            .on_toggle
            .clone()
            .map(|f| -> Activate { Rc::new(move |window, cx| f(!open, window, cx)) });
        let badge = self.count.map(|n| {
            text_xs(div())
                .flex_none()
                .flex()
                .items_center()
                .h(px(20.))
                .px(px(8.))
                .rounded_full()
                .border_1()
                .border_color(p.get("border"))
                .text_color(p.get("muted-foreground"))
                .font_weight(FontWeight::NORMAL)
                .font_features(text_features(&["tnum"]))
                .child(SharedString::from(n.to_string()))
        });
        let chevron = icon("chevron-down", 14., fg)
            .flex_none()
            .with_transformation(Transformation::rotate(Radians(
                -std::f32::consts::FRAC_PI_2 * (1. - turned),
            )));
        let hover = p.get("state-hover-surface");
        let mut trigger = div()
            .id(key.clone())
            .flex()
            .items_center()
            .w_full()
            .h(px(28.))
            .px(px(10.))
            .gap(px(4.))
            .rounded(radius_md())
            .border_1()
            .border_color(gpui::transparent_black())
            .text_size(px(12.8))
            .line_height(px(text::XS_LINE))
            .font_weight(FontWeight::MEDIUM)
            .text_color(fg)
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .text_ellipsis()
                    .relative()
                    .top(px(XS_NUDGE))
                    .child(self.title),
            )
            .children(badge)
            .child(chevron);
        if let Some(toggle) = toggle.clone() {
            trigger = trigger.on_click(move |_, window, cx| toggle(window, cx));
        }
        let trigger = tab_stop(
            trigger,
            &key,
            Ring::standard(&p),
            radius_md(),
            toggle,
            window,
            cx,
        );
        let mut c = Collapsible::new(self.id, self.open).trigger(trigger);
        if let Some(content) = self.content {
            c = c.content(content);
        }
        c
    }
}

// ---------------------------------------------------------------- Sheet

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SheetSide {
    #[default]
    Right,
    Left,
}

/// `sheet.tsx` (`SheetContent`): a full-height `bg-popover` panel on the
/// window's side, `w-[calc(100%-3rem)] max-w-md` with a border on its inner
/// edge and `shadow-lg/5`, over a `bg-black/32` backdrop that starts below
/// the title bar (`top: 2rem`). Header `p-6 gap-2` (title `text-xl
/// font-semibold leading-none`), panel `p-6 pt-1`, footer `bg-muted/72
/// border-t px-6 py-4`, and a `ghost icon` close button at `end-2 top-2`.
/// Closes on Escape and a press on the backdrop.
#[derive(IntoElement)]
pub struct Sheet {
    handle: DialogHandle,
    title: SharedString,
    description: Option<SharedString>,
    body: Option<AnyElement>,
    footer: Vec<AnyElement>,
    side: SheetSide,
    close_button: bool,
}

impl Sheet {
    pub fn new(handle: &DialogHandle, title: impl Into<SharedString>) -> Self {
        Self {
            handle: handle.clone(),
            title: title.into(),
            description: None,
            body: None,
            footer: Vec::new(),
            side: SheetSide::Right,
            close_button: true,
        }
    }
    pub fn description(mut self, text: impl Into<SharedString>) -> Self {
        self.description = Some(text.into());
        self
    }
    /// The scrolling panel (`SheetPanel`).
    pub fn body(mut self, body: impl IntoElement) -> Self {
        self.body = Some(body.into_any_element());
        self
    }
    /// Footer buttons, in reading order (they sit on the right).
    pub fn footer(mut self, button: impl IntoElement) -> Self {
        self.footer.push(button.into_any_element());
        self
    }
    pub fn side(mut self, side: SheetSide) -> Self {
        self.side = side;
        self
    }
    /// `showCloseButton={false}`.
    pub fn no_close_button(mut self) -> Self {
        self.close_button = false;
        self
    }
}

/// The title bar the app's overlays leave uncovered.
const TITLE_BAR: f32 = 32.;

impl RenderOnce for Sheet {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state("kit-sheet-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let t = theme(cx);
        let dark = t.is_dark();
        let p = t.palette().clone();
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - 48.).min(448.);
        let has_body = self.body.is_some();
        let header = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(24.))
            .when(has_body, |el| el.pb(px(12.)))
            .child(
                div()
                    .text_size(px(20.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title),
            )
            .when_some(self.description, |el, text| {
                el.child(
                    text_sm(div())
                        .text_color(p.get("muted-foreground"))
                        .child(text),
                )
            });
        let body = self.body.map(|body| {
            div()
                .id("sheet-panel")
                .min_h(px(0.))
                .overflow_y_scroll()
                .px(px(24.))
                .pt(px(4.))
                .pb(px(24.))
                .child(body)
        });
        let footer = (!self.footer.is_empty()).then(|| {
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .px(px(24.))
                .py(px(16.))
                .border_t_1()
                .border_color(p.get("border"))
                .bg(p.alpha("muted", 72.))
                .children(self.footer)
        });
        let close = self.close_button.then(|| {
            let handle = self.handle.clone();
            let hover = if dark {
                p.alpha("muted", 50.)
            } else {
                p.get("muted")
            };
            div()
                .id("sheet-close")
                .absolute()
                .top(px(8.))
                .right(px(8.))
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius_lg())
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(icon("x", 16., p.get("foreground")))
                .on_click(move |_, window, cx| handle.close(window, cx))
        });
        let popup = div()
            .id("sheet-popup")
            .occlude()
            .absolute()
            .top(px(TITLE_BAR))
            .bottom_0()
            .map(|el| match self.side {
                SheetSide::Right => el.right_0().border_l_1(),
                SheetSide::Left => el.left_0().border_r_1(),
            })
            .w(px(width))
            .flex()
            .flex_col()
            .bg(p.get("popover"))
            .text_color(p.get("popover-foreground"))
            .text_size(px(text::BASE))
            .line_height(px(text::BASE_LINE))
            .border_color(p.get("border"))
            .shadow(shadow_lg_5(dark))
            .child(header)
            .children(body)
            .children(footer)
            .children(close);

        gpui_base::Dialog::new(cx)
            .handle(self.handle)
            .focus_handle(focus)
            .close_on_backdrop_press(true)
            .backdrop(
                div()
                    .absolute()
                    .top(px(TITLE_BAR))
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .bg(black(0.32)),
            )
            .popup(popup)
    }
}

// ---------------------------------------------------------------- Resizable

/// Panel sizes of a [`ResizablePanelGroup`], as shares of the space left
/// after the handles (react-resizable-panels' percentages).
pub struct ResizableState {
    sizes: Vec<f32>,
    min: f32,
    /// Length of the group along its axis, from the last layout.
    length: Rc<Cell<f32>>,
    /// A handle drag: handle index, pointer position and sizes when it began.
    drag: Option<(usize, f32, Vec<f32>)>,
}

impl ResizableState {
    /// `defaultSize` of each panel, in percent (or any proportion).
    pub fn new(sizes: impl Into<Vec<f32>>) -> Self {
        let sizes: Vec<f32> = sizes.into();
        let total: f32 = sizes.iter().sum();
        Self {
            sizes: sizes.iter().map(|s| s / total.max(f32::EPSILON)).collect(),
            min: 0.,
            length: Rc::new(Cell::new(0.)),
            drag: None,
        }
    }
    /// `minSize` of every panel, in percent.
    pub fn min_size(mut self, percent: f32) -> Self {
        self.min = percent / 100.;
        self
    }
    /// Sizes in percent.
    pub fn sizes(&self) -> Vec<f32> {
        self.sizes.iter().map(|s| s * 100.).collect()
    }
    /// Moves handle `handle` (between panels `handle` and `handle + 1`) by
    /// `delta`, a share of the group, from `start`.
    fn resize(&mut self, handle: usize, start: &[f32], delta: f32) {
        let (a, b) = (start[handle], start[handle + 1]);
        let d = delta.clamp(self.min - a, b - self.min);
        self.sizes = start.to_vec();
        self.sizes[handle] = a + d;
        self.sizes[handle + 1] = b - d;
    }
}

enum ResizableItem {
    Panel(AnyElement),
    Handle(bool),
}

/// `resizable.tsx`: panels split by 1px `bg-border` handles (`withHandle`
/// adds the `h-6 w-1 rounded-lg bg-border` grip). Drag a handle to resize.
#[derive(IntoElement)]
pub struct ResizablePanelGroup {
    id: ElementId,
    state: Entity<ResizableState>,
    axis: Axis,
    items: Vec<ResizableItem>,
    base: Div,
}

impl ResizablePanelGroup {
    pub fn new(id: impl Into<ElementId>, state: &Entity<ResizableState>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            axis: Axis::Horizontal,
            items: Vec::new(),
            base: div(),
        }
    }
    /// Panels stacked top to bottom (`orientation="vertical"`).
    pub fn vertical(mut self) -> Self {
        self.axis = Axis::Vertical;
        self
    }
    pub fn panel(mut self, panel: impl IntoElement) -> Self {
        self.items
            .push(ResizableItem::Panel(panel.into_any_element()));
        self
    }
    /// A handle; `grip` draws the `withHandle` grip.
    pub fn handle(mut self, grip: bool) -> Self {
        self.items.push(ResizableItem::Handle(grip));
        self
    }
}

impl Styled for ResizablePanelGroup {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl RenderOnce for ResizablePanelGroup {
    fn render(mut self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let vertical = self.axis == Axis::Vertical;
        // Fills its parent (a panel, when nested) unless given a size.
        let sized = self.base.style().size.width.is_some();
        let (sizes, length, dragging) = {
            let s = self.state.read(cx);
            (s.sizes.clone(), s.length.clone(), s.drag.is_some())
        };
        let handles = self
            .items
            .iter()
            .filter(|i| matches!(i, ResizableItem::Handle(_)))
            .count() as f32;
        let mut panel_ix = 0;
        let mut handle_ix = 0;
        let mut children = Vec::new();
        for item in self.items {
            match item {
                ResizableItem::Panel(el) => {
                    let grow = sizes.get(panel_ix).copied().unwrap_or(0.);
                    panel_ix += 1;
                    let mut panel = div()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .flex_basis(px(0.))
                        .min_w(px(0.))
                        .min_h(px(0.))
                        .child(el);
                    panel.style().flex_grow = Some(grow);
                    children.push(panel.into_any_element());
                }
                ResizableItem::Handle(grip) => {
                    let ix = handle_ix;
                    handle_ix += 1;
                    let state = self.state.clone();
                    let grip_el = grip.then(|| {
                        div()
                            .absolute()
                            .flex_none()
                            .rounded(radius_lg())
                            .bg(p.get("border"))
                            .map(|el| {
                                if vertical {
                                    el.h(px(4.)).w(px(24.))
                                } else {
                                    el.w(px(4.)).h(px(24.))
                                }
                            })
                    });
                    // The handle is 1px; the hit area spreads 5px either side.
                    let hit = div()
                        .id(("resize-hit", ix))
                        .absolute()
                        .map(|el| {
                            if vertical {
                                el.left_0().right_0().top(px(-5.)).h(px(11.))
                            } else {
                                el.top_0().bottom_0().left(px(-5.)).w(px(11.))
                            }
                        })
                        .cursor(if vertical {
                            CursorStyle::ResizeRow
                        } else {
                            CursorStyle::ResizeColumn
                        })
                        .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, _, cx| {
                            let pos = if vertical { e.position.y } else { e.position.x };
                            state.update(cx, |s, cx| {
                                s.drag = Some((ix, f32::from(pos), s.sizes.clone()));
                                cx.notify();
                            });
                            cx.stop_propagation();
                        });
                    children.push(
                        div()
                            .relative()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(p.get("border"))
                            .map(|el| {
                                if vertical {
                                    el.h(px(1.)).w_full()
                                } else {
                                    el.w(px(1.)).h_full()
                                }
                            })
                            .children(grip_el)
                            .child(hit)
                            .into_any_element(),
                    );
                }
            }
        }
        // Measures the group, and follows the pointer during a drag.
        let measure = {
            let length = length.clone();
            let state = self.state.clone();
            canvas(
                move |bounds, _, _| {
                    length.set(f32::from(if vertical {
                        bounds.size.height
                    } else {
                        bounds.size.width
                    }));
                },
                move |_, _, window, _| {
                    if !dragging {
                        return;
                    }
                    let e = state.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, _, _, cx| {
                        let Some((ix, start, sizes)) = e.read(cx).drag.clone() else {
                            return;
                        };
                        let pos = f32::from(if vertical {
                            ev.position.y
                        } else {
                            ev.position.x
                        });
                        let space = (e.read(cx).length.get() - handles).max(1.);
                        e.update(cx, |s, cx| {
                            s.resize(ix, &sizes, (pos - start) / space);
                            cx.notify();
                        });
                    });
                    let e = state.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                        e.update(cx, |s, cx| {
                            s.drag = None;
                            cx.notify();
                        });
                    });
                },
            )
            .absolute()
            .size_full()
        };
        let cursor = if vertical {
            CursorStyle::ResizeRow
        } else {
            CursorStyle::ResizeColumn
        };
        self.base
            .id(self.id)
            .relative()
            .flex()
            .when(vertical, |el| el.flex_col())
            .when(!sized, |el| el.size_full())
            .when(dragging, |el| el.cursor(cursor))
            .children(children)
            .child(measure)
    }
}

// ---------------------------------------------------------------- Toasts

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastKind {
    #[default]
    Plain,
    Success,
    Error,
    Info,
    Warning,
    Loading,
}

/// The app's toast timeout (`DEFAULT_TOAST_TIMEOUT_MS`).
pub const TOAST_TIMEOUT: Duration = Duration::from_millis(4000);
/// Toasts shown at once (Base UI's `limit`); older ones fade out.
const TOAST_LIMIT: usize = 3;
const TOAST_MOVE: Duration = Duration::from_millis(500);
const TOAST_WIDTH: f32 = 360.;
/// `--toast-inset` (`sm:` 2rem).
const TOAST_INSET: f32 = 32.;
/// `--toast-gap` and `--toast-peek`.
const TOAST_GAP: f32 = 12.;

struct ToastItem {
    id: u64,
    kind: ToastKind,
    title: SharedString,
    description: Option<SharedString>,
    /// Time left before it closes; `None` stays until dismissed.
    left: Option<Duration>,
    closing: Option<Instant>,
    /// Its own height, from the last layout.
    height: Rc<Cell<f32>>,
    bottom: Tween,
    scale: Tween,
    h: Tween,
    opacity: Tween,
    content: Tween,
}

/// The toasts of one corner (`toastManager`): add with [`Toaster::add`],
/// draw with [`Toasts`]. Timers pause while the stack is hovered.
pub struct Toaster {
    items: Vec<ToastItem>,
    next: u64,
    hovered: HashSet<u64>,
    last_tick: Instant,
    ticker: Option<Task<()>>,
}

impl Default for Toaster {
    fn default() -> Self {
        Self::new()
    }
}

impl Toaster {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            next: 0,
            hovered: HashSet::new(),
            last_tick: Instant::now(),
            ticker: None,
        }
    }

    /// Adds a toast with the app's timeout (none for `Loading`, as
    /// `toastService` does). Returns its id.
    pub fn add(
        &mut self,
        kind: ToastKind,
        title: impl Into<SharedString>,
        description: Option<&str>,
        cx: &mut Context<Self>,
    ) -> u64 {
        let timeout = (kind != ToastKind::Loading).then_some(TOAST_TIMEOUT);
        self.add_with_timeout(kind, title, description, timeout, cx)
    }

    /// Adds a toast that closes after `timeout` (`None`: stays).
    pub fn add_with_timeout(
        &mut self,
        kind: ToastKind,
        title: impl Into<SharedString>,
        description: Option<&str>,
        timeout: Option<Duration>,
        cx: &mut Context<Self>,
    ) -> u64 {
        let id = self.next;
        self.next += 1;
        let start = -(68. + TOAST_INSET);
        self.items.push(ToastItem {
            id,
            kind,
            title: title.into(),
            description: description.map(|d| SharedString::from(d.to_string())),
            left: timeout,
            closing: None,
            height: Rc::new(Cell::new(0.)),
            bottom: Tween::new(start, TOAST_MOVE, EASE_TOAST),
            scale: Tween::new(1., TOAST_MOVE, EASE_TOAST),
            h: Tween::new(68., Duration::from_millis(150), EASE),
            opacity: Tween::new(1., TOAST_MOVE, EASE),
            content: Tween::new(1., Duration::from_millis(250), EASE),
        });
        self.start_ticking(cx);
        cx.notify();
        id
    }

    pub fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.items.iter_mut().find(|t| t.id == id) {
            t.closing.get_or_insert_with(Instant::now);
        }
        self.start_ticking(cx);
        cx.notify();
    }

    pub fn len(&self) -> usize {
        self.items.iter().filter(|t| t.closing.is_none()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn expanded(&self) -> bool {
        !self.hovered.is_empty()
    }

    /// Counts down the timers (paused while hovered) and drops toasts whose
    /// exit has finished. Returns whether anything is left to wait for.
    fn tick(&mut self) -> bool {
        let now = Instant::now();
        let elapsed = now - self.last_tick;
        self.last_tick = now;
        let paused = self.expanded();
        for t in &mut self.items {
            if t.closing.is_some() {
                continue;
            }
            if let (Some(left), false) = (t.left, paused) {
                let left = left.saturating_sub(elapsed);
                t.left = Some(left);
                if left.is_zero() {
                    t.closing = Some(now);
                }
            }
        }
        self.items
            .retain(|t| t.closing.is_none_or(|c| c.elapsed() < TOAST_MOVE));
        self.items
            .iter()
            .any(|t| t.closing.is_some() || t.left.is_some())
    }

    fn start_ticking(&mut self, cx: &mut Context<Self>) {
        if self.ticker.is_some() {
            return;
        }
        self.last_tick = Instant::now();
        self.ticker = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let more = this.update(cx, |t, cx| {
                let more = t.tick();
                cx.notify();
                if !more {
                    t.ticker = None;
                }
                more
            });
            if !matches!(more, Ok(true)) {
                break;
            }
        }));
    }

    /// Moves every toast's tweens to where its stack places it now, and
    /// returns whether any is still moving.
    fn lay_out(&mut self) -> bool {
        let expanded = self.expanded();
        let order: Vec<usize> = (0..self.items.len())
            .rev()
            .filter(|&i| self.items[i].closing.is_none())
            .collect();
        // The content's height plus the 1px borders.
        let height = |t: &ToastItem| match t.height.get() {
            h if h > 0. => h + 2.,
            _ => 68.,
        };
        let front = order.first().map_or(68., |&i| height(&self.items[i]));
        let mut offset = 0.;
        let mut moving = false;
        for (index, &i) in order.iter().enumerate() {
            let t = &mut self.items[i];
            let own = height(t);
            let k = index as f32;
            let (bottom, scale, h) = if expanded {
                (offset + k * TOAST_GAP, 1., own)
            } else {
                let s = (1. - k * 0.1).max(0.);
                (k * TOAST_GAP + (1. - s) * front, s, front)
            };
            offset += own;
            t.bottom.set(bottom);
            t.scale.set(scale);
            t.h.set(h);
            t.opacity.set(if index >= TOAST_LIMIT { 0. } else { 1. });
            t.content.set(if index == 0 || expanded { 1. } else { 0. });
        }
        for t in &mut self.items {
            if t.closing.is_some() {
                t.opacity.set(0.);
                let own = height(t);
                t.bottom.set(-(own + TOAST_INSET));
            }
            for tw in [&t.bottom, &t.scale, &t.h, &t.opacity, &t.content] {
                moving |= tw.at().1;
            }
        }
        moving
    }
}

/// `toast.tsx`'s viewport (`bottom-right`, `w-[calc(100%-4rem)] max-w-90`,
/// 2rem from the corner): toasts stacked behind the newest (each 12px
/// higher and 10% smaller, drawn at the front one's height, its text
/// hidden), spread out with 12px gaps while hovered. A toast slides in from
/// below and fades out.
#[derive(IntoElement)]
pub struct Toasts {
    toaster: Entity<Toaster>,
}

impl Toasts {
    pub fn new(toaster: &Entity<Toaster>) -> Self {
        Self {
            toaster: toaster.clone(),
        }
    }
}

fn toast_icon(kind: ToastKind, p: &Palette) -> Option<(&'static str, Hsla)> {
    Some(match kind {
        ToastKind::Plain => return None,
        ToastKind::Success => ("circle-check", p.get("status-online")),
        ToastKind::Error => ("circle-alert", p.get("destructive")),
        ToastKind::Info => ("info", p.get("primary")),
        ToastKind::Warning => ("triangle-alert", p.get("status-askme")),
        ToastKind::Loading => ("loader-circle", p.alpha("foreground", 80.)),
    })
}

impl RenderOnce for Toasts {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let dark = t.is_dark();
        let p = t.palette().clone();
        let moving = self.toaster.update(cx, |s, _| s.lay_out());
        if moving {
            window.request_animation_frame();
        }
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - 2. * TOAST_INSET).min(TOAST_WIDTH);
        let origin = point(
            viewport.width - px(TOAST_INSET + width),
            viewport.height - px(TOAST_INSET),
        );
        let s = self.toaster.read(cx);
        let expanded = s.expanded();
        let live: Vec<u64> = s
            .items
            .iter()
            .rev()
            .filter(|t| t.closing.is_none())
            .map(|t| t.id)
            .collect();
        let popover = p.get("popover");
        let mut cards = Vec::new();
        // Oldest first, so the newest is drawn on top.
        for item in &s.items {
            let index = live.iter().position(|&id| id == item.id).unwrap_or(0);
            let (bottom, _) = item.bottom.at();
            let (scale, _) = item.scale.at();
            let (h, _) = item.h.at();
            let (opacity, _) = item.opacity.at();
            let (content_opacity, _) = item.content.at();
            // `color-mix(popover, black N%)` behind the front toast.
            let mut bg = popover;
            if !expanded && item.closing.is_none() {
                bg.l *= 1. - (if dark { 0.06 } else { 0.01 }) * index as f32;
            }
            let w = width * scale;
            let id = item.id;
            let hover = |toaster: &Entity<Toaster>| {
                let toaster = toaster.clone();
                move |hovered: &bool, _: &mut Window, cx: &mut App| {
                    toaster.update(cx, |s, cx| {
                        if *hovered {
                            s.hovered.insert(id);
                        } else {
                            s.hovered.remove(&id);
                        }
                        cx.notify();
                    })
                }
            };
            let measured = item.height.clone();
            let measure = canvas(
                move |bounds, window, _| {
                    let h = f32::from(bounds.size.height);
                    if (measured.get() - h).abs() > 0.1 {
                        measured.set(h);
                        window.refresh();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full();
            let icon_el = toast_icon(item.kind, &p).map(|(name, color)| {
                div()
                    .flex_none()
                    .w(px(16.))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .child(icon(name, 16., color))
            });
            let content =
                text_sm(div())
                    .relative()
                    .flex_none()
                    .w(px(width - 2.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .px(px(14.))
                    .py(px(12.))
                    .opacity(content_opacity)
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(8.))
                            .children(icon_el)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w(px(0.))
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(item.title.clone()),
                                    )
                                    .children(item.description.clone().map(|d| {
                                        div().text_color(p.get("muted-foreground")).child(d)
                                    })),
                            ),
                    )
                    .child(measure);
            cards.push(
                div()
                    .id(("toast", id))
                    .absolute()
                    .left(px((width - w) / 2.))
                    .bottom(px(bottom))
                    .w(px(w))
                    .h(px(h * scale))
                    .opacity(opacity)
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(radius_lg() * scale)
                    .border_1()
                    .border_color(p.get("border"))
                    .bg(bg)
                    .text_color(p.get("popover-foreground"))
                    .shadow(shadow_lg_5(dark))
                    .on_hover(hover(&self.toaster))
                    .child(content)
                    .into_any_element(),
            );
            // `after:`: fills the gap above, so the stack stays open while
            // the pointer crosses it.
            cards.push(
                div()
                    .id(("toast-gap", id))
                    .absolute()
                    .left_0()
                    .w(px(width))
                    .bottom(px(bottom + h * scale))
                    .h(px(TOAST_GAP + 1.))
                    .on_hover({
                        let toaster = self.toaster.clone();
                        let gap = u64::MAX - id;
                        move |hovered: &bool, _, cx| {
                            toaster.update(cx, |s, cx| {
                                if *hovered {
                                    s.hovered.insert(gap);
                                } else {
                                    s.hovered.remove(&gap);
                                }
                                cx.notify();
                            })
                        }
                    })
                    .into_any_element(),
            );
        }
        deferred(
            anchored()
                .position(origin)
                .child(div().relative().w(px(width)).h(px(0.)).children(cards)),
        )
        .with_priority(2)
    }
}

// ---------------------------------------------------------------- Command

/// One row of a [`CommandState`] list.
pub struct CommandItem {
    label: SharedString,
    shortcut: Option<SharedString>,
    on_select: Option<Handler>,
}

impl CommandItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            shortcut: None,
            on_select: None,
        }
    }
    pub fn shortcut(mut self, keys: impl Into<SharedString>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }
    pub fn on_select(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

/// A command list (`command.tsx`, cmdk): a search field over grouped rows.
/// Typing filters the rows (groups with nothing left are hidden), ↑/↓ move
/// the selection, Enter runs it.
pub struct CommandState {
    input: Entity<InputState>,
    groups: Vec<(SharedString, Vec<CommandItem>)>,
    query: String,
    selected: usize,
    _input: Subscription,
}

impl CommandState {
    pub fn new(
        placeholder: &str,
        groups: Vec<(SharedString, Vec<CommandItem>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = crate::input::input_state(placeholder, "", window, cx);
        let sub = cx.subscribe_in(&input, window, |this, input, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.query = input.read(cx).value().to_string();
                this.selected = 0;
                cx.notify();
            }
        });
        Self {
            input,
            groups,
            query: String::new(),
            selected: 0,
            _input: sub,
        }
    }

    /// Visible rows: (group, item) pairs, in order.
    fn rows(&self) -> Vec<(usize, usize)> {
        let q = self.query.trim().to_lowercase();
        let mut out = Vec::new();
        for (g, (_, items)) in self.groups.iter().enumerate() {
            for (i, item) in items.iter().enumerate() {
                if q.is_empty() || item.label.to_lowercase().contains(&q) {
                    out.push((g, i));
                }
            }
        }
        out
    }

    fn step(&mut self, down: bool) {
        let n = self.rows().len();
        if n == 0 {
            return;
        }
        // cmdk stops at the ends (no `loop`).
        self.selected = if down {
            (self.selected + 1).min(n - 1)
        } else {
            self.selected.saturating_sub(1)
        };
    }

    fn handler(&self, row: usize) -> Option<Handler> {
        let &(g, i) = self.rows().get(row)?;
        self.groups[g].1[i].on_select.clone()
    }
}

/// Draws a [`CommandState`]: `bg-popover rounded-xl p-1`, the field
/// (`InputGroup` `h-8 bg-input/30 border-input/30`, a search icon at 50%),
/// then the list (`max-h-72`): group headings `text-xs font-medium
/// text-muted-foreground px-2 py-1.5`, rows `px-2 py-1.5 text-sm
/// rounded-sm`, the selected one `bg-muted`, shortcuts `text-xs
/// text-muted-foreground ml-auto`.
#[derive(IntoElement)]
pub struct Command {
    state: Entity<CommandState>,
    empty: SharedString,
    bordered: bool,
    base: Div,
}

impl Command {
    pub fn new(state: &Entity<CommandState>) -> Self {
        Self {
            state: state.clone(),
            empty: "No results.".into(),
            bordered: false,
            base: div(),
        }
    }
    pub fn empty_text(mut self, text: impl Into<SharedString>) -> Self {
        self.empty = text.into();
        self
    }
    /// `border shadow-md`, as a command list standing on the page.
    pub fn bordered(mut self) -> Self {
        self.bordered = true;
        self
    }
}

impl Styled for Command {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl RenderOnce for Command {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let state = self.state.read(cx);
        let rows = state.rows();
        let selected = state.selected.min(rows.len().saturating_sub(1));
        let input = state.input.clone();
        let search = icon("search", 16., p.alpha("muted-foreground", 50.));
        let field = div().p(px(4.)).pb_0().child(
            TextInput::new(&input)
                .fill(p.alpha("input", 30.), p.alpha("input", 30.))
                .prefix(search),
        );

        let mut list = Vec::new();
        let mut row = 0;
        let mut shown_groups = 0;
        for (g, (heading, items)) in state.groups.iter().enumerate() {
            let visible: Vec<usize> = rows
                .iter()
                .filter(|(rg, _)| *rg == g)
                .map(|&(_, i)| i)
                .collect();
            if visible.is_empty() {
                continue;
            }
            if shown_groups > 0 {
                list.push(
                    div()
                        .mx(px(-4.))
                        .h(px(1.))
                        .bg(p.get("border"))
                        .into_any_element(),
                );
            }
            shown_groups += 1;
            let mut group = div().flex().flex_col().p(px(4.)).child(
                text_xs(div())
                    .px(px(8.))
                    .py(px(6.))
                    .relative()
                    .top(px(XS_NUDGE))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.get("muted-foreground"))
                    .child(heading.clone()),
            );
            for i in visible {
                let item = &items[i];
                let r = row;
                row += 1;
                let on = r == selected;
                let hover_state = self.state.clone();
                let click_state = self.state.clone();
                group = group.child(
                    text_sm(div())
                        .id(("command-item", r))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(radius_sm())
                        .text_color(p.get("foreground"))
                        .when(on, |el| el.bg(p.get("muted")))
                        .child(item.label.clone())
                        .children(item.shortcut.clone().map(|keys| {
                            text_xs(div())
                                .ml_auto()
                                .text_color(if on {
                                    p.get("foreground")
                                } else {
                                    p.get("muted-foreground")
                                })
                                .child(keys)
                        }))
                        .on_hover(move |hovered, _, cx| {
                            if *hovered {
                                hover_state.update(cx, |s, cx| {
                                    s.selected = r;
                                    cx.notify();
                                });
                            }
                        })
                        .on_click(move |_, window, cx| {
                            if let Some(f) = click_state.read(cx).handler(r) {
                                f(window, cx);
                            }
                        }),
                );
            }
            list.push(group.into_any_element());
        }
        let body = if rows.is_empty() {
            text_sm(div())
                .py(px(24.))
                .flex()
                .justify_center()
                .child(self.empty)
                .into_any_element()
        } else {
            div()
                .id("command-list")
                .flex()
                .flex_col()
                .max_h(px(288.))
                .overflow_y_scroll()
                .children(list)
                .into_any_element()
        };
        let keys = self.state.clone();
        self.base
            .flex()
            .flex_col()
            .overflow_hidden()
            .p(px(4.))
            .rounded(px(14.))
            .bg(p.get("popover"))
            .text_color(p.get("popover-foreground"))
            .when(self.bordered, |el| {
                el.border_1()
                    .border_color(p.get("border"))
                    .shadow(shadow_md())
            })
            .capture_key_down(move |ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "down" | "up" => {
                        let down = ev.keystroke.key == "down";
                        keys.update(cx, |s, cx| {
                            s.step(down);
                            cx.notify();
                        });
                    }
                    "enter" => {
                        let row = keys.read(cx).selected;
                        if let Some(f) = keys.read(cx).handler(row) {
                            f(window, cx);
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            })
            .child(field)
            .child(body)
    }
}

// ---------------------------------------------------------------- Combobox

/// A combobox (`combobox.tsx`, Base UI): a text field that filters a list
/// of values below it. Typing opens the list and filters it (case-blind,
/// anywhere in the value); ↑/↓ move, Enter picks, Escape closes.
pub struct ComboboxState {
    items: Vec<SharedString>,
    selected: Option<usize>,
    open: bool,
    highlighted: Option<usize>,
    /// What was typed since the list opened; `None` shows every value.
    filter: Option<String>,
    input: Entity<InputState>,
    on_change: Option<PickFn>,
    _input: Subscription,
}

impl ComboboxState {
    pub fn new(
        placeholder: &str,
        items: Vec<SharedString>,
        selected: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let value = selected
            .and_then(|i| items.get(i))
            .map(|s| s.to_string())
            .unwrap_or_default();
        let input = crate::input::input_state(placeholder, &value, window, cx);
        let sub = cx.subscribe_in(&input, window, |this, input, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.filter = Some(input.read(cx).value().to_string());
                this.open = true;
                this.highlighted = (!this.matches().is_empty()).then_some(0);
                cx.notify();
            }
        });
        Self {
            items,
            selected,
            open: false,
            highlighted: None,
            filter: None,
            input,
            on_change: None,
            _input: sub,
        }
    }
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }
    pub fn on_change(&mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) {
        self.on_change = Some(Rc::new(f));
    }
    pub fn set_open(&mut self, open: bool) {
        self.open = open;
        self.filter = None;
        self.highlighted = None;
    }

    /// Indices of the values the list shows.
    fn matches(&self) -> Vec<usize> {
        let q = self.filter.as_deref().unwrap_or("").trim().to_lowercase();
        (0..self.items.len())
            .filter(|&i| q.is_empty() || self.items[i].to_lowercase().contains(&q))
            .collect()
    }

    fn pick(&mut self, item: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(item);
        let label = self.items[item].clone();
        self.input
            .update(cx, |s, cx| s.set_value(label.to_string(), window, cx));
        self.set_open(false);
        if let Some(f) = self.on_change.clone() {
            f(item, window, cx);
        }
        cx.notify();
    }

    fn step(&mut self, down: bool) {
        let n = self.matches().len();
        if n == 0 {
            return;
        }
        self.highlighted = Some(match (self.highlighted, down) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        });
    }
}

/// Draws a [`ComboboxState`]: the field with a chevron button
/// (`InputGroupButton icon-xs ghost`), and while open the list 6px below it
/// on the dark menu surface (`bg-popover rounded-lg shadow-md ring-1 p-1`,
/// rows `py-1 pr-8 pl-1.5 text-sm rounded-md`, a check on the chosen one).
#[derive(IntoElement)]
pub struct Combobox {
    id: ElementId,
    state: Entity<ComboboxState>,
    width: f32,
    empty: SharedString,
}

impl Combobox {
    pub fn new(id: impl Into<ElementId>, state: &Entity<ComboboxState>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            width: 240.,
            empty: "No results.".into(),
        }
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    pub fn empty_text(mut self, text: impl Into<SharedString>) -> Self {
        self.empty = text.into();
        self
    }
}

impl RenderOnce for Combobox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let p = t.palette().clone();
        let dp = t.dark_palette().clone();
        let s = self.state.read(cx);
        let (open, input) = (s.open, s.input.clone());
        let toggle = self.state.clone();
        let chevron = Button::new(
            ElementId::NamedChild(Arc::new(self.id.clone()), "trigger".into()),
            "",
        )
        .icon("chevron-down")
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::IconXs)
        .text_color(p.get("muted-foreground"))
        .on_click(move |_, window, cx| {
            toggle.update(cx, |s, cx| {
                let open = !s.open;
                s.set_open(open);
                cx.notify();
            });
            let focus = toggle.read(cx).input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        });
        let field = TextInput::new(&input).width(self.width).suffix(chevron);

        let popup = open.then(|| {
            let matches = s.matches();
            let rows: Vec<AnyElement> = matches
                .iter()
                .enumerate()
                .map(|(pos, &item)| {
                    let hover = self.state.clone();
                    let click = self.state.clone();
                    let fg = dp.get("popover-foreground");
                    text_sm(div())
                        .id(("combobox-item", item))
                        .relative()
                        .flex()
                        .items_center()
                        .w_full()
                        .pl(px(6.))
                        .pr(px(32.))
                        .py(px(4.))
                        .rounded(radius_md())
                        .text_color(fg)
                        .when(s.highlighted == Some(pos), |el| {
                            el.bg(dp.alpha("foreground", 10.))
                        })
                        .child(s.items[item].clone())
                        .when(s.selected == Some(item), |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .right(px(8.))
                                    .top_0()
                                    .bottom_0()
                                    .flex()
                                    .items_center()
                                    .child(icon("check", 16., fg)),
                            )
                        })
                        .on_hover(move |hovered, _, cx| {
                            if *hovered {
                                hover.update(cx, |s, cx| {
                                    s.highlighted = Some(pos);
                                    cx.notify();
                                });
                            }
                        })
                        .on_click(move |_, window, cx| {
                            click.update(cx, |s, cx| s.pick(item, window, cx));
                        })
                        .into_any_element()
                })
                .collect();
            let empty = rows.is_empty().then(|| {
                text_sm(div())
                    .py(px(8.))
                    .flex()
                    .justify_center()
                    .text_color(dp.get("muted-foreground"))
                    .child(self.empty.clone())
            });
            let close = self.state.clone();
            div().absolute().top_full().left_0().child(
                deferred(
                    anchored().child(
                        div()
                            .id("combobox-popup")
                            .occlude()
                            .mt(px(6.))
                            .ml(px(1.))
                            .w(px(self.width - 1.2))
                            .flex()
                            .flex_col()
                            .max_h(px(252.))
                            .overflow_y_scroll()
                            .p(px(if empty.is_some() { 0. } else { 4. }))
                            .rounded(radius_lg())
                            .bg(dp.get("popover"))
                            .text_color(dp.get("popover-foreground"))
                            .shadow(crate::overlay::ring_shadow_md(&dp, true))
                            .on_mouse_down_out(move |_, _, cx| {
                                close.update(cx, |s, cx| {
                                    s.set_open(false);
                                    cx.notify();
                                })
                            })
                            .children(rows)
                            .children(empty),
                    ),
                )
                .with_priority(1),
            )
        });
        let keys = self.state.clone();
        div()
            .id(self.id)
            .relative()
            .w(px(self.width))
            .capture_key_down(move |ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "down" | "up" => {
                        let down = ev.keystroke.key == "down";
                        keys.update(cx, |s, cx| {
                            if !s.open {
                                s.set_open(true);
                            }
                            s.step(down);
                            cx.notify();
                        });
                    }
                    "enter" => {
                        let (open, item) = {
                            let s = keys.read(cx);
                            (
                                s.open,
                                s.highlighted.and_then(|h| s.matches().get(h).copied()),
                            )
                        };
                        if !open {
                            return;
                        }
                        if let Some(item) = item {
                            keys.update(cx, |s, cx| s.pick(item, window, cx));
                        }
                    }
                    "escape" if keys.read(cx).open => {
                        keys.update(cx, |s, cx| {
                            s.set_open(false);
                            cx.notify();
                        });
                    }
                    _ => return,
                }
                cx.stop_propagation();
            })
            .child(field)
            .children(popup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_resize_within_their_minimum() {
        let mut s = ResizableState::new([40., 60.]).min_size(10.);
        let start = s.sizes.clone();
        s.resize(0, &start, 0.1);
        assert!((s.sizes()[0] - 50.).abs() < 1e-4);
        s.resize(0, &start, -0.9);
        assert!((s.sizes()[0] - 10.).abs() < 1e-4);
        assert!((s.sizes().iter().sum::<f32>() - 100.).abs() < 1e-3);
    }

    #[test]
    fn a_tween_eases_to_its_target_and_restarts_from_where_it_is() {
        let mut t = Tween::new(0., Duration::from_millis(150), EASE_OUT);
        assert_eq!(t.at(), (0., false));
        t.set(1.);
        let (v, moving) = t.at();
        assert!(moving && v < 0.2);
    }
}
