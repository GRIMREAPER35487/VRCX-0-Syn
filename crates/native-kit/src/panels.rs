//! Panels: collapsible sections, sheet, resizable split panes, toasts, the
//! command list and the combobox. Behaviour follows the web app's Base UI /
//! cmdk / react-resizable-panels components; the look follows `src/ui/shadcn`.
//!
//! Not drawn: backdrop blur.

use crate::smooth_scroll::SmoothScroll;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::scale::px;
use gpui::{
    anchored, canvas, deferred, div, point, prelude::*, AnyElement, App, Axis, Bounds, BoxShadow,
    Context, CursorStyle, Div, ElementId, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Radians,
    ScrollHandle, SharedString, StyleRefinement, Subscription, Task, Transformation, Window,
};
use gpui_base::{DialogHandle, MotionReveal};
use gpui_component::input::{IndentInline, InputEvent, InputState, OutdentInline};

use crate::components::{
    focus_for, icon, spinner_sized, tab_stop, tab_stop_with, text_sm, text_xs, tracked, Activate,
    Button, ButtonSize, ButtonVariant, Ring, TRACKING_WIDEST_XS,
};
use crate::data_table::cubic_bezier;
use crate::input::TextInput;
use crate::overlay::focus_first_on_open;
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
        blur_radius: crate::theme::css_blur(blur),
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
    /// Moves to `to` at once.
    fn jump(&mut self, to: f32) {
        self.from = to;
        self.to = to;
        self.since = None;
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
        let v = f32::from(open);
        RevealState {
            open,
            height: Tween::new(v, COLLAPSE, EASE_OUT),
            chevron: Tween::new(v, COLLAPSE, EASE_DEFAULT),
        }
    });
    let ((h, h_moving), (c, c_moving)) = state.update(cx, |s, _| {
        if s.open != open {
            s.open = open;
            let v = f32::from(open);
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

/// A count in an outline badge: `Badge variant="outline"` with
/// `text-muted-foreground font-normal tabular-nums` (section headers,
/// instance headers).
pub fn count_badge(n: usize, p: &Palette) -> gpui::Div {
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
    focus: Option<FocusHandle>,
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
            focus: None,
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
    /// The header's focus handle, when the caller keeps it (a virtual
    /// list row: [`crate::virtual_list::VirtualListState::row_focus`]).
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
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
        let badge = self.count.map(|n| count_badge(n, &p));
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
        let trigger = match self.focus {
            Some(focus) => tab_stop_with(
                trigger,
                focus,
                Ring::standard(&p),
                radius_md(),
                toggle,
                window,
            ),
            None => tab_stop(
                trigger,
                &key,
                Ring::standard(&p),
                radius_md(),
                toggle,
                window,
                cx,
            ),
        };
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
    /// Replaces the default title/description `SheetHeader`.
    header: Option<AnyElement>,
    /// Laid straight into the popup (`p-0`, no `SheetPanel`).
    content: Option<AnyElement>,
    footer: Vec<AnyElement>,
    side: SheetSide,
    close_button: bool,
    inset: bool,
    max_width: Option<f32>,
}

impl Sheet {
    pub fn new(handle: &DialogHandle, title: impl Into<SharedString>) -> Self {
        Self {
            handle: handle.clone(),
            title: title.into(),
            description: None,
            body: None,
            header: None,
            content: None,
            footer: Vec::new(),
            side: SheetSide::Right,
            close_button: true,
            inset: false,
            max_width: None,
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
    /// A custom `SheetHeader` in place of the title and description (its own
    /// padding and borders; the title passed to `new` is then unused).
    pub fn header(mut self, header: impl IntoElement) -> Self {
        self.header = Some(header.into_any_element());
        self
    }
    /// `SheetContent className="p-0"` with children placed directly in the
    /// popup: no `SheetPanel` padding or scroll, the popup clips its content
    /// to its rounded corners.
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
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
    /// `variant="inset"`: from `sm` (640px) up the viewport has `p-4` and
    /// the popup floats inside it with `rounded-2xl border`, the footer
    /// rounded to match. Under `sm` it is the default full-height sheet.
    pub fn inset(mut self) -> Self {
        self.inset = true;
        self
    }
    /// The popup's `max-w-*` in px (default `max-w-md`, 448).
    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = Some(width);
        self
    }
}

/// The title bar the app's overlays leave uncovered.
const TITLE_BAR: f32 = 32.;
/// The inset variant's `sm:p-4` and `rounded-2xl` (`--radius * 1.8`).
const INSET_GAP: f32 = 16.;
const INSET_RADIUS: f32 = 18.;

impl RenderOnce for Sheet {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state("kit-sheet-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        focus_first_on_open("kit-sheet", &self.handle, &focus, window, cx);
        let t = theme(cx);
        let dark = t.is_dark();
        let p = t.palette().clone();
        let viewport = window.viewport_size();
        let css_width = crate::scale::css(viewport.width);
        let width = (css_width - 48.).min(self.max_width.unwrap_or(448.));
        // `variant="inset"` applies from `sm` up (`sm:p-4`, `sm:rounded-2xl`).
        let inset = self.inset && css_width >= 640.;
        let has_body = self.body.is_some();
        let clip = self.content.is_some();
        let header = match self.header {
            Some(custom) => custom,
            None => div()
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
                })
                .into_any_element(),
        };
        let body = self.body.map(|body| {
            div()
                .id("sheet-panel")
                .min_h(px(0.))
                .smooth_scroll_y(window, cx)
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
                // `sm:**:data-[slot=sheet-footer]:rounded-b-[calc(2xl - 1px)]`.
                .when(inset, |el| el.rounded_b(px(INSET_RADIUS - 1.)))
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
            .top(px(if inset {
                TITLE_BAR + INSET_GAP
            } else {
                TITLE_BAR
            }))
            .map(|el| {
                if inset {
                    el.bottom(px(INSET_GAP))
                        .border_1()
                        .rounded(px(INSET_RADIUS))
                } else {
                    el.bottom_0()
                }
            })
            .map(|el| match (self.side, inset) {
                (SheetSide::Right, true) => el.right(px(INSET_GAP)),
                (SheetSide::Left, true) => el.left(px(INSET_GAP)),
                (SheetSide::Right, false) => el.right_0().border_l_1(),
                (SheetSide::Left, false) => el.left_0().border_r_1(),
            })
            .w(px(width))
            .flex()
            .flex_col()
            .when(clip, |el| el.overflow_hidden())
            .bg(p.get("popover"))
            .text_color(p.get("popover-foreground"))
            .text_size(px(text::BASE))
            .line_height(px(text::BASE_LINE))
            .border_color(p.get("border"))
            .shadow(shadow_lg_5(dark))
            .child(header)
            .children(body)
            .children(self.content)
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
        // More panels than the minimum has room for (11 rows of 10%): half
        // an even share instead, so the handles still move.
        let n = start.len() as f32;
        let min = if self.min * n >= 1. {
            0.5 / n
        } else {
            self.min
        };
        // A pair already under the minimum (rounding, a saved layout) stays
        // put on that side; the range always holds 0.
        let d = delta.clamp((min - a).min(0.), (b - min).max(0.));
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
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let vertical = self.axis == Axis::Vertical;
        let handle_count = self
            .items
            .iter()
            .filter(|i| matches!(i, ResizableItem::Handle(_)))
            .count();
        // Every handle is a Tab stop; F6 and Shift+F6 cycle among them.
        let focuses: Rc<Vec<FocusHandle>> = Rc::new(
            (0..handle_count)
                .map(|i| {
                    let key = ElementId::NamedChild(
                        Arc::new(self.id.clone()),
                        format!("handle-{i}").into(),
                    );
                    focus_for(&key, window, cx)
                })
                .collect(),
        );
        // Fills its parent (a panel, when nested) unless given a size.
        let sized = self.base.style().size.width.is_some();
        let (sizes, length, dragging) = {
            let s = self.state.read(cx);
            (s.sizes.clone(), s.length.clone(), s.drag.is_some())
        };
        let handles = handle_count as f32;
        let cursor = if vertical {
            CursorStyle::ResizeRow
        } else {
            CursorStyle::ResizeColumn
        };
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
                    let hit_focus = focuses[ix].clone();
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
                        .cursor(cursor)
                        .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
                            hit_focus.focus(window, cx);
                            let pos = if vertical { e.position.y } else { e.position.x };
                            state.update(cx, |s, cx| {
                                s.drag = Some((ix, crate::scale::css(pos), s.sizes.clone()));
                                cx.notify();
                            });
                            cx.stop_propagation();
                        });
                    let focus = focuses[ix].clone();
                    let ring =
                        (focus.is_focused(window) && window.last_input_was_keyboard()).then(|| {
                            div()
                                .absolute()
                                .top(px(-1.))
                                .bottom(px(-1.))
                                .left(px(-1.))
                                .right(px(-1.))
                                .border_1()
                                .border_color(p.get("ring"))
                        });
                    let keys = {
                        let (state, focuses) = (self.state.clone(), focuses.clone());
                        move |e: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                            let key = e.keystroke.key.as_str();
                            let shift = e.keystroke.modifiers.shift;
                            // react-resizable-panels: 5% a press, Home and End to the limits.
                            let delta = match (key, vertical) {
                                ("left", false) | ("up", true) => -0.05,
                                ("right", false) | ("down", true) => 0.05,
                                ("home", _) => -1.,
                                ("end", _) => 1.,
                                ("f6", _) => {
                                    let n = focuses.len();
                                    let to = if shift {
                                        (ix + n - 1) % n
                                    } else {
                                        (ix + 1) % n
                                    };
                                    focuses[to].focus(window, cx);
                                    cx.stop_propagation();
                                    return;
                                }
                                _ => return,
                            };
                            state.update(cx, |s, cx| {
                                let start = s.sizes.clone();
                                s.resize(ix, &start, delta);
                                cx.notify();
                            });
                            cx.stop_propagation();
                        }
                    };
                    children.push(
                        div()
                            .id(("resize-handle", ix))
                            .track_focus(&focus)
                            .on_key_down(keys)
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
                            .children(ring)
                            .into_any_element(),
                    );
                }
            }
        }
        // Measures the group, and follows the pointer during a drag.
        let measure = {
            let state = self.state.clone();
            canvas(
                move |bounds, _, _| {
                    length.set(crate::scale::css(if vertical {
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
                        let pos = crate::scale::css(if vertical {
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

/// Where a toast stack sits (`toastService`'s `position`; the app mounts
/// one `ToastProvider` per variant in `AppToaster.tsx`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ToastPosition {
    /// `top-center`: the default, 2rem + 32px below the window top so it
    /// clears the title bar (`TITLE_BAR_VIEWPORT_OFFSET`). Toasts stack
    /// downward and leave upward.
    #[default]
    TopCenter,
    /// `bottom-right`: `--toast-inset` from the corner.
    BottomRight,
    /// `bottom-center`.
    BottomCenter,
}

impl ToastPosition {
    /// Every position, in the order `AppToaster.tsx` mounts them.
    pub const ALL: [ToastPosition; 3] = [
        ToastPosition::TopCenter,
        ToastPosition::BottomRight,
        ToastPosition::BottomCenter,
    ];

    /// `position.startsWith('top')`: the stack grows downward from the top
    /// edge instead of upward from the bottom edge.
    pub fn is_top(self) -> bool {
        self == ToastPosition::TopCenter
    }

    fn is_center(self) -> bool {
        self != ToastPosition::BottomRight
    }

    /// The viewport's distance from the window's top (top stacks) or bottom
    /// edge: `top-[calc(2rem+32px)]` or `bottom-(--toast-inset)`.
    pub fn edge_inset(self) -> f32 {
        if self.is_top() {
            TOAST_INSET + TITLE_BAR_HEIGHT
        } else {
            TOAST_INSET
        }
    }

    /// `getSwipeDirection`: the swipe directions that dismiss, as
    /// (horizontal, vertical) with +1 for right/down and -1 for left/up.
    fn swipe_signs(self) -> (Option<f32>, Option<f32>) {
        let vertical = if self.is_top() { -1. } else { 1. };
        let horizontal = (!self.is_center()).then_some(1.);
        (horizontal, Some(vertical))
    }

    /// The dismiss directions, in `getSwipeDirection`'s order.
    fn swipe_dirs(self) -> Vec<SwipeDir> {
        let mut dirs = Vec::new();
        if !self.is_center() {
            dirs.push(SwipeDir::Right);
        }
        dirs.push(if self.is_top() {
            SwipeDir::Up
        } else {
            SwipeDir::Down
        });
        dirs
    }

    /// The left edge of the viewport and its width, for a window
    /// `viewport_width` CSS px wide.
    pub fn horizontal(self, viewport_width: f32) -> (f32, f32) {
        let width = (viewport_width - 2. * TOAST_INSET).min(TOAST_WIDTH);
        let left = if self.is_center() {
            (viewport_width - width) / 2.
        } else {
            viewport_width - TOAST_INSET - width
        };
        (left, width)
    }
}

/// The 2rem title bar that `top-center` toasts sit below.
const TITLE_BAR_HEIGHT: f32 = 32.;

/// One toast's place in its stack.
#[derive(Clone, Copy, Debug, PartialEq)]
struct StackSlot {
    /// Distance from the viewport edge (toward the stack's growth direction).
    edge: f32,
    scale: f32,
    height: f32,
}

/// Places a stack's live toasts, newest first (`heights` are their own
/// heights, `front` is the newest's). Collapsed, each older toast sits 12px
/// further out and 10% smaller at the front toast's height; expanded they
/// spread with 12px gaps.
fn stack_slots(heights: &[f32], expanded: bool) -> Vec<StackSlot> {
    let front = heights.first().copied().unwrap_or(68.);
    let mut offset = 0.;
    heights
        .iter()
        .enumerate()
        .map(|(index, &own)| {
            let k = index as f32;
            let slot = if expanded {
                StackSlot {
                    edge: offset + k * TOAST_GAP,
                    scale: 1.,
                    height: own,
                }
            } else {
                let s = (1. - k * 0.1).max(0.);
                StackSlot {
                    edge: k * TOAST_GAP + (1. - s) * front,
                    scale: s,
                    height: front,
                }
            };
            offset += own;
            slot
        })
        .collect()
}

struct ToastItem {
    id: u64,
    position: ToastPosition,
    /// The caller's stable id (sonner's `id`): showing again with the same
    /// key updates this toast in place.
    key: Option<SharedString>,
    kind: ToastKind,
    title: SharedString,
    description: Option<SharedString>,
    /// A `Progress` bar under the description, 0 to 100.
    progress: Option<f32>,
    /// A `Spinner` under the description.
    spinner: bool,
    /// Time left before it closes; `None` stays until dismissed.
    left: Option<Duration>,
    closing: Option<Instant>,
    /// Its own height, from the last layout.
    height: Rc<Cell<f32>>,
    /// Distance from the stack's edge (the bottom, or the top for
    /// `TopCenter`).
    bottom: Tween,
    scale: Tween,
    h: Tween,
    opacity: Tween,
    content: Tween,
    action: Option<(SharedString, ToastAction)>,
    keep_open_on_action: bool,
    close_button: bool,
    /// The swipe offset (right and down positive).
    dx: Tween,
    dy: Tween,
    swipe: Option<Swipe>,
    /// Closed by a swipe to the right: it leaves sideways.
    swiped_right: bool,
}

type ToastAction = Rc<dyn Fn(&mut Window, &mut App)>;

/// What [`Toaster::show`] adds: `toastManager.add`'s options.
pub struct ToastOptions {
    position: ToastPosition,
    key: Option<SharedString>,
    kind: ToastKind,
    title: SharedString,
    description: Option<SharedString>,
    progress: Option<f32>,
    spinner: bool,
    timeout: Option<Duration>,
    action: Option<(SharedString, ToastAction)>,
    keep_open_on_action: bool,
    close_button: bool,
}

impl ToastOptions {
    /// A toast with the app's timeout (none for `Loading`).
    pub fn new(kind: ToastKind, title: impl Into<SharedString>) -> Self {
        Self {
            position: ToastPosition::default(),
            key: None,
            kind,
            title: title.into(),
            description: None,
            progress: None,
            spinner: false,
            timeout: (kind != ToastKind::Loading).then_some(TOAST_TIMEOUT),
            action: None,
            keep_open_on_action: false,
            close_button: false,
        }
    }
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }
    /// `toastService.add({ position })`: which stack the toast joins
    /// (default `top-center`). Updating a live toast keeps its stack.
    pub fn position(mut self, position: ToastPosition) -> Self {
        self.position = position;
        self
    }
    /// `toast.add({ id })`: a stable id. Showing a toast with the key of a
    /// live one updates that toast in place instead of stacking another.
    pub fn key(mut self, key: impl Into<SharedString>) -> Self {
        self.key = Some(key.into());
        self
    }
    /// `<Progress value={percent} />` in the description (0 to 100).
    pub fn progress(mut self, percent: f32) -> Self {
        self.progress = Some(percent.clamp(0., 100.));
        self
    }
    /// `<Spinner />` in the description.
    pub fn spinner(mut self) -> Self {
        self.spinner = true;
        self
    }
    /// Closes after `timeout`; `None` stays until dismissed.
    pub fn timeout(mut self, timeout: Option<Duration>) -> Self {
        self.timeout = timeout;
        self
    }
    /// `actionProps`: an `xs` button; the toast closes after `f` runs, unless
    /// [`keep_open_on_action`](Self::keep_open_on_action).
    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        f: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.action = Some((label.into(), Rc::new(f)));
        self
    }
    /// The web's `event.preventDefault()` in the action: the toast stays, for
    /// an action that only asks first (cancelling keeps the offer). Close it
    /// by its key once the work is done.
    pub fn keep_open_on_action(mut self) -> Self {
        self.keep_open_on_action = true;
        self
    }
    /// `data.closeButton`: a ghost `icon-xs` X.
    pub fn close_button(mut self) -> Self {
        self.close_button = true;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SwipeDir {
    Right,
    Down,
    Up,
}

impl SwipeDir {
    /// How far a drag of (`dx`, `dy`) has moved toward this direction.
    fn displacement(self, dx: f32, dy: f32) -> f32 {
        match self {
            SwipeDir::Right => dx,
            SwipeDir::Down => dy,
            SwipeDir::Up => -dy,
        }
    }
}

/// Base UI's damping of a drag away from the dismiss directions
/// (`sqrt` of the distance); `allowed` is the dismiss sign on this axis.
fn damp_swipe(d: f32, allowed: Option<f32>) -> f32 {
    match allowed {
        Some(sign) if d * sign >= 0. => d,
        _ => d.signum() * d.abs().sqrt(),
    }
}

/// A pointer drag on a toast (Base UI's swipe-to-dismiss: the position's
/// `getSwipeDirection` directions dismiss, the others are damped).
struct Swipe {
    start: (f32, f32),
    last: (f32, f32),
    baseline: (f32, f32),
    first: bool,
    real: bool,
    lock: Option<Axis>,
    intended: Option<SwipeDir>,
    max: f32,
    cancelled: bool,
}

const SWIPE_THRESHOLD: f32 = 40.;
const REVERSE_CANCEL_THRESHOLD: f32 = 10.;

/// The toasts of all three stacks (`appToastManagers`): add with
/// [`Toaster::add`], draw with [`Toasts`]. Each [`ToastPosition`] is its
/// own stack; its timers pause while that stack is hovered.
pub struct Toaster {
    items: Vec<ToastItem>,
    next: u64,
    /// Hovered toasts (or their gap fillers, `u64::MAX - id`) per stack.
    hovered: HashSet<(ToastPosition, u64)>,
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
        let mut options = ToastOptions::new(kind, title).timeout(timeout);
        options.description = description.map(|d| SharedString::from(d.to_string()));
        self.show(options, cx)
    }

    /// Adds a toast. Returns its id.
    /// With a [`ToastOptions::key`] that a live toast in the same position
    /// already has, that toast is updated in place (title, description,
    /// progress, action) and keeps its place in the stack. Each position is
    /// its own manager (`appToastManagers[position].add`), so the same key in
    /// another position is a separate toast.
    pub fn show(&mut self, options: ToastOptions, cx: &mut Context<Self>) -> u64 {
        let existing = options.key.as_deref().and_then(|key| {
            self.items
                .iter()
                .find(|t| {
                    t.closing.is_none()
                        && t.position == options.position
                        && t.key.as_deref() == Some(key)
                })
                .map(|t| t.id)
        });
        if let Some(id) = existing {
            self.update(id, options, cx);
            return id;
        }
        let id = self.next;
        self.next += 1;
        let start = -(68. + TOAST_INSET);
        self.items.push(ToastItem {
            id,
            position: options.position,
            key: options.key,
            kind: options.kind,
            title: options.title,
            description: options.description,
            progress: options.progress,
            spinner: options.spinner,
            action: options.action,
            keep_open_on_action: options.keep_open_on_action,
            close_button: options.close_button,
            dx: Tween::new(0., TOAST_MOVE, EASE_TOAST),
            dy: Tween::new(0., TOAST_MOVE, EASE_TOAST),
            swipe: None,
            swiped_right: false,
            left: options.timeout,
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

    /// The live toast shown with `key`.
    pub fn find(&self, key: &str) -> Option<u64> {
        self.items
            .iter()
            .find(|t| t.closing.is_none() && t.key.as_deref() == Some(key))
            .map(|t| t.id)
    }

    /// Replaces what toast `id` shows (`toast.update`), without moving or
    /// re-animating it. Its timer restarts. Returns whether it was live.
    pub fn update(&mut self, id: u64, options: ToastOptions, cx: &mut Context<Self>) -> bool {
        let Some(t) = self
            .items
            .iter_mut()
            .find(|t| t.id == id && t.closing.is_none())
        else {
            return false;
        };
        t.kind = options.kind;
        t.title = options.title;
        t.description = options.description;
        t.progress = options.progress;
        t.spinner = options.spinner;
        t.action = options.action;
        t.keep_open_on_action = options.keep_open_on_action;
        t.close_button = options.close_button;
        t.left = options.timeout;
        if t.key.is_none() {
            t.key = options.key;
        }
        self.start_ticking(cx);
        cx.notify();
        true
    }

    /// `toast.close(key)`: closes it in every position's manager.
    pub fn dismiss_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self
            .items
            .iter()
            .filter(|t| t.closing.is_none() && t.key.as_deref() == Some(key))
            .map(|t| t.id)
            .collect();
        for id in ids {
            self.dismiss(id, cx);
        }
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

    fn swipe_start(&mut self, id: u64, x: f32, y: f32) {
        if let Some(t) = self
            .items
            .iter_mut()
            .find(|t| t.id == id && t.closing.is_none())
        {
            t.swipe = Some(Swipe {
                start: (x, y),
                last: (x, y),
                baseline: (x, y),
                first: true,
                real: false,
                lock: None,
                intended: None,
                max: 0.,
                cancelled: false,
            });
            t.dx.jump(t.dx.at().0);
            t.dy.jump(t.dy.at().0);
            // A press opens the stack, as hovering does.
            self.hovered.insert((t.position, id));
        }
    }

    fn swiping(&self) -> bool {
        self.items.iter().any(|t| t.swipe.is_some())
    }

    fn swipe_move(&mut self, x: f32, y: f32) {
        for t in &mut self.items {
            let Some(s) = t.swipe.as_mut() else {
                continue;
            };
            let dirs = t.position.swipe_dirs();
            let (signs_x, signs_y) = t.position.swipe_signs();
            if s.first {
                s.start = (x, y);
                s.first = false;
            }
            let (mx, my) = (x - s.last.0, y - s.last.1);
            s.last = (x, y);
            if (my < 0. && y > s.baseline.1) || (my > 0. && y < s.baseline.1) {
                s.baseline.1 = y;
            }
            if (mx < 0. && x > s.baseline.0) || (mx > 0. && x < s.baseline.0) {
                s.baseline.0 = x;
            }
            let (dx, dy) = (x - s.start.0, y - s.start.1);
            let (cx, cy) = (x - s.baseline.0, y - s.baseline.1);
            if !s.real && (dx * dx + dy * dy).sqrt() >= 1. {
                s.real = true;
                s.lock = Some(if dx.abs() > dy.abs() {
                    Axis::Horizontal
                } else {
                    Axis::Vertical
                });
            }
            match s.intended {
                None => {
                    // The dismiss direction on the locked axis that the
                    // drag has moved toward.
                    let toward = |horizontal: bool| {
                        dirs.iter().copied().find(|d| {
                            (*d == SwipeDir::Right) == horizontal && d.displacement(dx, dy) > 0.
                        })
                    };
                    let candidate = match s.lock {
                        Some(Axis::Vertical) => toward(false),
                        Some(Axis::Horizontal) => toward(true),
                        None => toward(dx.abs() >= dy.abs()),
                    };
                    if let Some(dir) = candidate {
                        s.intended = Some(dir);
                        s.max = dir.displacement(dx, dy);
                    }
                }
                Some(dir) => {
                    let now = dir.displacement(cx, cy);
                    if now > SWIPE_THRESHOLD {
                        s.cancelled = false;
                    } else if s.max - now >= REVERSE_CANCEL_THRESHOLD {
                        s.cancelled = true;
                    }
                }
            }
            // Directions that do not dismiss are damped.
            t.dx.jump(if s.lock == Some(Axis::Vertical) {
                0.
            } else {
                damp_swipe(dx, signs_x)
            });
            t.dy.jump(if s.lock == Some(Axis::Horizontal) {
                0.
            } else {
                damp_swipe(dy, signs_y)
            });
        }
    }

    fn swipe_end(&mut self) {
        let now = Instant::now();
        for t in &mut self.items {
            let Some(s) = t.swipe.take() else {
                continue;
            };
            let (dx, dy) = (t.dx.at().0, t.dy.at().0);
            let dir = t
                .position
                .swipe_dirs()
                .into_iter()
                .find(|d| !s.cancelled && d.displacement(dx, dy) > SWIPE_THRESHOLD);
            match dir {
                Some(dir) => {
                    t.closing = Some(now);
                    if dir == SwipeDir::Right {
                        t.swiped_right = true;
                        t.dx.set(dx + TOAST_WIDTH + TOAST_INSET);
                    }
                }
                None => {
                    t.dx.set(0.);
                    t.dy.set(0.);
                }
            }
        }
    }

    /// Whether the `position` stack is spread out (hovered or pressed).
    fn expanded(&self, position: ToastPosition) -> bool {
        self.hovered.iter().any(|(p, _)| *p == position)
    }

    /// Counts down the timers (paused while hovered) and drops toasts whose
    /// exit has finished. Returns whether anything is left to wait for.
    fn tick(&mut self) -> bool {
        let now = Instant::now();
        let elapsed = now - self.last_tick;
        self.last_tick = now;
        let paused: Vec<ToastPosition> = ToastPosition::ALL
            .into_iter()
            .filter(|&p| self.expanded(p))
            .collect();
        for t in &mut self.items {
            if t.closing.is_some() {
                continue;
            }
            if let (Some(left), false) = (t.left, paused.contains(&t.position)) {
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
        // The content's height plus the 1px borders.
        let height = |t: &ToastItem| match t.height.get() {
            h if h > 0. => h + 2.,
            _ => 68.,
        };
        let mut moving = false;
        for position in ToastPosition::ALL {
            let expanded = self.expanded(position);
            let order: Vec<usize> = (0..self.items.len())
                .rev()
                .filter(|&i| self.items[i].closing.is_none() && self.items[i].position == position)
                .collect();
            let heights: Vec<f32> = order.iter().map(|&i| height(&self.items[i])).collect();
            for (index, (&i, slot)) in order
                .iter()
                .zip(stack_slots(&heights, expanded))
                .enumerate()
            {
                let t = &mut self.items[i];
                t.bottom.set(slot.edge);
                t.scale.set(slot.scale);
                t.h.set(slot.height);
                t.opacity.set(if index >= TOAST_LIMIT { 0. } else { 1. });
                t.content.set(if index == 0 || expanded { 1. } else { 0. });
            }
        }
        for t in &mut self.items {
            if t.closing.is_some() {
                t.opacity.set(0.);
                let own = height(t);
                // A swipe right leaves sideways (set in `swipe_end`).
                if !t.swiped_right {
                    t.bottom.set(-(own + TOAST_INSET));
                }
            }
            for tw in [
                &t.bottom, &t.scale, &t.h, &t.opacity, &t.content, &t.dx, &t.dy,
            ] {
                moving |= tw.at().1;
            }
        }
        moving
    }
}

/// `AppToaster.tsx`'s three `toast.tsx` viewports (`w-[calc(100%-4rem)]
/// max-w-90`): `top-center` (2rem + 32px below the top), `bottom-right` and
/// `bottom-center` (2rem from the edge), each an independent stack. Toasts
/// stack behind the newest (each 12px further out and 10% smaller, drawn
/// at the front one's height, its text hidden), spread out with 12px gaps
/// while hovered. A toast slides in from its edge and fades out; bottom
/// stacks grow upward, the top stack downward.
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
        let viewport_width = crate::scale::css(viewport.width);
        let s = self.toaster.read(cx);
        let popover = p.get("popover");
        let mut stacks = Vec::new();
        for position in ToastPosition::ALL {
            let (left, width) = position.horizontal(viewport_width);
            let top = position.is_top();
            let origin = point(
                px(left),
                if top {
                    px(position.edge_inset())
                } else {
                    viewport.height - px(position.edge_inset())
                },
            );
            let expanded = s.expanded(position);
            let live: Vec<u64> = s
                .items
                .iter()
                .rev()
                .filter(|t| t.closing.is_none() && t.position == position)
                .map(|t| t.id)
                .collect();
            let mut cards = Vec::new();
            // Oldest first, so the newest is drawn on top.
            for item in s.items.iter().filter(|t| t.position == position) {
                let index = live.iter().position(|&id| id == item.id).unwrap_or(0);
                let (bottom, _) = item.bottom.at();
                let (scale, _) = item.scale.at();
                let (h, _) = item.h.at();
                let (opacity, _) = item.opacity.at();
                let (content_opacity, _) = item.content.at();
                let (dx, _) = item.dx.at();
                let (dy, _) = item.dy.at();
                // `color-mix(popover, black N%)` behind the front toast.
                let mut bg = popover;
                if !expanded && item.closing.is_none() {
                    bg.l *= 1. - (if dark { 0.06 } else { 0.01 }) * index as f32;
                }
                let w = width * scale;
                let id = item.id;
                let hover = |toaster: &Entity<Toaster>, key: u64| {
                    let toaster = toaster.clone();
                    move |hovered: &bool, _: &mut Window, cx: &mut App| {
                        toaster.update(cx, |s, cx| {
                            if *hovered {
                                s.hovered.insert((position, key));
                            } else {
                                s.hovered.remove(&(position, key));
                            }
                            cx.notify();
                        })
                    }
                };
                let measured = item.height.clone();
                let measure = canvas(
                    move |bounds, window, _| {
                        let h = crate::scale::css(bounds.size.height);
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
                let content = text_sm(div())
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
                                    .flex_1()
                                    .min_w(px(0.))
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(item.title.clone()),
                                    )
                                    .children(item.description.clone().map(|d| {
                                        div().text_color(p.get("muted-foreground")).child(d)
                                    }))
                                    .children(item.progress.map(|value| {
                                        // `<Progress />`: `h-1` track, `w-full`.
                                        div()
                                            .w_full()
                                            .h(px(4.))
                                            .mt(px(4.))
                                            .rounded_full()
                                            .overflow_hidden()
                                            .bg(p.get("muted"))
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(gpui::relative(value / 100.))
                                                    .bg(p.get("primary")),
                                            )
                                    }))
                                    .children(item.spinner.then(|| {
                                        div().mt(px(4.)).child(spinner_sized(
                                            ("toast-spinner", id),
                                            16.,
                                            p.get("muted-foreground"),
                                        ))
                                    })),
                            ),
                    )
                    .children(item.action.clone().map(|(label, f)| {
                        let toaster = self.toaster.clone();
                        let keep = item.keep_open_on_action;
                        swipe_ignored(
                            Button::new(("toast-action", id), label)
                                .size(ButtonSize::Xs)
                                .on_click(move |_, window, cx| {
                                    f(window, cx);
                                    if !keep {
                                        toaster.update(cx, |s, cx| s.dismiss(id, cx));
                                    }
                                }),
                        )
                    }))
                    .children(item.close_button.then(|| {
                        let toaster = self.toaster.clone();
                        swipe_ignored(
                            Button::new(("toast-close", id), "")
                                .icon("x")
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::IconXsMd)
                                // `<XIcon className="size-4" />`
                                .icon_size(16.)
                                .on_click(move |_, _, cx| {
                                    toaster.update(cx, |s, cx| s.dismiss(id, cx));
                                }),
                        )
                    }))
                    .child(measure);
                let press = self.toaster.clone();
                let escape = self.toaster.clone();
                cards.push(
                    div()
                        .id(("toast", id))
                        .absolute()
                        .left(px((width - w) / 2. + dx))
                        .map(|el| {
                            // Bottom stacks grow upward, the top stack downward;
                            // a swipe moves the card with the pointer.
                            if top {
                                el.top(px(bottom + dy))
                            } else {
                                el.bottom(px(bottom - dy))
                            }
                        })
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
                        .on_hover(hover(&self.toaster, id))
                        .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, _, cx| {
                            let (x, y) = (
                                crate::scale::css(e.position.x),
                                crate::scale::css(e.position.y),
                            );
                            press.update(cx, |s, cx| {
                                s.swipe_start(id, x, y);
                                cx.notify();
                            });
                            // Only the toast on top: the stack overlaps.
                            cx.stop_propagation();
                        })
                        // Escape closes the toast that holds the focus.
                        .on_key_down(move |e: &KeyDownEvent, _, cx| {
                            if e.keystroke.key == "escape" {
                                escape.update(cx, |s, cx| s.dismiss(id, cx));
                                cx.stop_propagation();
                            }
                        })
                        .child(content)
                        .into_any_element(),
                );
                // `after:`: fills the gap above, so the stack stays open while
                // the pointer crosses it.
                cards.push(
                    div()
                        .id(("toast-gap", id))
                        .absolute()
                        .left(px(dx))
                        .w(px(width))
                        .map(|el| {
                            if top {
                                el.top(px(bottom + dy + h * scale))
                            } else {
                                el.bottom(px(bottom - dy + h * scale))
                            }
                        })
                        .h(px(TOAST_GAP + 1.))
                        .on_hover(hover(&self.toaster, u64::MAX - id))
                        .into_any_element(),
                );
            }
            if !cards.is_empty() {
                stacks.push(
                    deferred(
                        anchored()
                            .position(origin)
                            .child(div().relative().w(px(width)).h(px(0.)).children(cards)),
                    )
                    .with_priority(2)
                    .into_any_element(),
                );
            }
        }
        // Follows the pointer during a swipe, anywhere in the window.
        let swiping = s.swiping();
        // A toast that left under the pointer stays "hovered" until the
        // pointer moves (Base UI's hover belongs to the whole viewport).
        let stale = s.hovered.iter().any(|&(position, h)| {
            !s.items
                .iter()
                .any(|t| t.position == position && (t.id == h || u64::MAX - t.id == h))
        });
        let track = {
            let toaster = self.toaster.clone();
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    if stale {
                        let e = toaster.clone();
                        window.on_mouse_event(move |_: &MouseMoveEvent, _, _, cx| {
                            e.update(cx, |s, cx| {
                                let live: HashSet<(ToastPosition, u64)> = s
                                    .items
                                    .iter()
                                    .flat_map(|t| {
                                        [(t.position, t.id), (t.position, u64::MAX - t.id)]
                                    })
                                    .collect();
                                s.hovered.retain(|h| live.contains(h));
                                cx.notify();
                            });
                        });
                    }
                    if !swiping {
                        return;
                    }
                    let e = toaster.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, _, _, cx| {
                        let (x, y) = (
                            crate::scale::css(ev.position.x),
                            crate::scale::css(ev.position.y),
                        );
                        e.update(cx, |s, cx| {
                            s.swipe_move(x, y);
                            cx.notify();
                        });
                    });
                    let e = toaster;
                    window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                        e.update(cx, |s, cx| {
                            s.swipe_end();
                            s.start_ticking(cx);
                            cx.notify();
                        });
                    });
                },
            )
            .absolute()
            .size_0()
        };
        // Zero-size, so it takes no room where it is placed.
        div().absolute().size_0().children(stacks).child(track)
    }
}

/// Base UI starts no swipe from a press on a button.
fn swipe_ignored(button: Button) -> Div {
    div()
        .flex_none()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(button)
}

// ---------------------------------------------------------------- Command

/// cmdk's `command-score` (1.1.1): how well `search` matches `value`, from
/// 0 (no match) to 1. Characters must appear in order; a match at the
/// start of a word scores higher than one in the middle, and skipped
/// characters cost a little each.
pub fn command_score(value: &str, search: &str) -> f64 {
    fn is_gap(c: Option<char>) -> bool {
        matches!(
            c,
            Some('\\' | '/' | '_' | '+' | '.' | '#' | '"' | '@' | '[' | '(' | '{' | '&')
        )
    }
    fn is_space(c: Option<char>) -> bool {
        matches!(c, Some(c) if c.is_whitespace() || c == '-')
    }
    fn normalize(s: &str) -> Vec<char> {
        s.to_lowercase()
            .chars()
            .map(|c| {
                if c.is_whitespace() || c == '-' {
                    ' '
                } else {
                    c
                }
            })
            .collect()
    }
    struct Ctx<'a> {
        string: &'a [char],
        abbr: &'a [char],
        lower_s: &'a [char],
        lower_a: &'a [char],
        memo: HashMap<(usize, usize), f64>,
    }
    fn at(v: &[char], i: isize) -> Option<char> {
        (i >= 0).then(|| v.get(i as usize).copied()).flatten()
    }
    fn find(v: &[char], c: char, from: usize) -> Option<usize> {
        (from..v.len()).find(|&i| v[i] == c)
    }
    fn inner(cx: &mut Ctx, si: usize, ai: usize) -> f64 {
        if ai == cx.abbr.len() {
            return if si == cx.string.len() { 1. } else { 0.99 };
        }
        if let Some(&v) = cx.memo.get(&(si, ai)) {
            return v;
        }
        let ch = cx.lower_a[ai];
        let mut index = find(cx.lower_s, ch, si);
        let mut high = 0.;
        while let Some(c) = index {
            let mut score = inner(cx, c + 1, ai + 1);
            if score > high {
                let prev = at(cx.string, c as isize - 1);
                let skipped = || cx.string[si..c.saturating_sub(1).max(si)].iter().copied();
                if c == si {
                    score *= 1.;
                } else if is_gap(prev) {
                    score *= 0.8;
                    let breaks = skipped().filter(|&ch| is_gap(Some(ch))).count();
                    if breaks > 0 && si > 0 {
                        score *= 0.999_f64.powi(breaks as i32);
                    }
                } else if is_space(prev) {
                    score *= 0.9;
                    let breaks = skipped().filter(|&ch| is_space(Some(ch))).count();
                    if breaks > 0 && si > 0 {
                        score *= 0.999_f64.powi(breaks as i32);
                    }
                } else {
                    score *= 0.17;
                    if si > 0 {
                        score *= 0.999_f64.powi((c - si) as i32);
                    }
                }
                if cx.string[c] != cx.abbr[ai] {
                    score *= 0.9999;
                }
            }
            let next_a = at(cx.lower_a, ai as isize + 1);
            let prev_s = at(cx.lower_s, c as isize - 1);
            if ai + 2 <= cx.abbr.len()
                && ((score < 0.1 && prev_s == next_a)
                    || (next_a == Some(cx.lower_a[ai]) && prev_s != Some(cx.lower_a[ai])))
            {
                let transposed = inner(cx, c + 1, ai + 2);
                if transposed * 0.1 > score {
                    score = transposed * 0.1;
                }
            }
            if score > high {
                high = score;
            }
            index = find(cx.lower_s, ch, c + 1);
        }
        cx.memo.insert((si, ai), high);
        high
    }
    let string: Vec<char> = value.chars().collect();
    let abbr: Vec<char> = search.chars().collect();
    let (lower_s, lower_a) = (normalize(value), normalize(search));
    if lower_s.len() != string.len() || lower_a.len() != abbr.len() {
        // Lower-casing changed the length (rare letters): match plainly.
        return if value.to_lowercase().contains(&search.to_lowercase()) {
            0.5
        } else {
            0.
        };
    }
    inner(
        &mut Ctx {
            string: &string,
            abbr: &abbr,
            lower_s: &lower_s,
            lower_a: &lower_a,
            memo: HashMap::new(),
        },
        0,
        0,
    )
}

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

    /// What the list shows, as cmdk orders it: with a search, only rows
    /// scoring above 0 ([`command_score`] of the row's text, label then
    /// shortcut), best first within each group, and groups by their best
    /// row; without one, everything in its own order.
    fn layout(&self) -> Vec<(usize, Vec<usize>)> {
        let search = self.query.as_str();
        let mut groups: Vec<(usize, Vec<usize>, f64)> = Vec::new();
        for (g, (_, items)) in self.groups.iter().enumerate() {
            let mut scored: Vec<(usize, f64)> = items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    if search.is_empty() {
                        return (i, 1.);
                    }
                    let value = match &item.shortcut {
                        Some(keys) => format!("{}{}", item.label, keys),
                        None => item.label.to_string(),
                    };
                    (i, command_score(value.trim(), search))
                })
                .filter(|&(_, score)| score > 0.)
                .collect();
            if scored.is_empty() {
                continue;
            }
            if !search.is_empty() {
                // `Array.prototype.sort` is stable, as `sort_by` is.
                scored.sort_by(|a, b| b.1.total_cmp(&a.1));
            }
            let best = scored.iter().map(|s| s.1).fold(0., f64::max);
            groups.push((g, scored.into_iter().map(|s| s.0).collect(), best));
        }
        if !search.is_empty() {
            groups.sort_by(|a, b| b.2.total_cmp(&a.2));
        }
        groups.into_iter().map(|(g, items, _)| (g, items)).collect()
    }

    /// Visible rows: (group, item) pairs, in order.
    fn rows(&self) -> Vec<(usize, usize)> {
        self.layout()
            .into_iter()
            .flat_map(|(g, items)| items.into_iter().map(move |i| (g, i)))
            .collect()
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let state = self.state.read(cx);
        let layout = state.layout();
        let row_count: usize = layout.iter().map(|(_, items)| items.len()).sum();
        let selected = state.selected.min(row_count.saturating_sub(1));
        let input = state.input.clone();
        let search = icon("search", 16., p.alpha("muted-foreground", 50.));
        let field = div().p(px(4.)).pb_0().child(
            TextInput::new(&input)
                .fill(p.alpha("input", 30.), p.alpha("input", 30.))
                .prefix(search),
        );

        let mut list = Vec::new();
        let mut row = 0;
        let searching = !state.query.is_empty();
        for (shown_groups, (g, visible)) in layout.into_iter().enumerate() {
            let (heading, items) = &state.groups[g];
            // `CommandSeparator` is hidden while searching (no `alwaysRender`).
            if shown_groups > 0 && !searching {
                list.push(
                    div()
                        .mx(px(-4.))
                        .h(px(1.))
                        .bg(p.get("border"))
                        .into_any_element(),
                );
            }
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
                            text_xs(tracked(&keys, TRACKING_WIDEST_XS))
                                .ml_auto()
                                .text_color(if on {
                                    p.get("foreground")
                                } else {
                                    p.get("muted-foreground")
                                })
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
        let body = if row_count == 0 {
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
                .smooth_scroll_y(window, cx)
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
    /// Sample text drawn after each value, in the value's own font
    /// (`ComboboxItem`'s `Aa 中 あ 한` of the custom font dialog).
    preview: Option<SharedString>,
    /// The list's scroll; the smooth canvas is child 0, so row `i` is
    /// child `i + 1`.
    scroll: ScrollHandle,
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
                this.scroll.scroll_to_item(1);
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
            preview: None,
            scroll: ScrollHandle::new(),
            _input: sub,
        }
    }
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }
    /// Draws `sample` after every value, in that value taken as a font
    /// family name, muted and not shrinking (the label truncates).
    pub fn font_preview(&mut self, sample: impl Into<SharedString>) {
        self.preview = Some(sample.into());
    }
    /// Clears the choice and the field (`showClear`); does not call
    /// `on_change`.
    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = None;
        self.input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.set_open(false);
        cx.notify();
    }
    pub fn on_change(&mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) {
        self.on_change = Some(Rc::new(f));
    }
    pub fn set_open(&mut self, open: bool) {
        self.open = open;
        self.filter = None;
        self.highlighted = None;
    }

    /// Closes the list and puts the chosen value back in the field, over
    /// whatever was typed to filter.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_open(false);
        let label = self
            .selected
            .and_then(|i| self.items.get(i))
            .map(|s| s.to_string())
            .unwrap_or_default();
        self.input.update(cx, |s, cx| {
            if s.value().as_ref() != label {
                s.set_value(label, window, cx);
            }
        });
        cx.notify();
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
        if let Some(i) = self.highlighted {
            self.scroll.scroll_to_item(i + 1);
        }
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let list_scroll = self.state.read(cx).scroll.clone();
        let list_glide = crate::smooth_scroll::smooth_child(
            (self.id.clone(), "list-glide"),
            list_scroll.clone(),
            window,
            cx,
        );
        let field_bounds = window
            .use_keyed_state((self.id.clone(), "field-bounds"), cx, |_, _| {
                Rc::new(Cell::new(Bounds::<Pixels>::default()))
            })
            .read(cx)
            .clone();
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
                if s.open {
                    s.dismiss(window, cx);
                } else {
                    s.set_open(true);
                    cx.notify();
                }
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
                        .child(match &s.preview {
                            Some(sample) => div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .w_full()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(s.items[item].clone()),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .text_color(dp.get("muted-foreground"))
                                        .font_family(s.items[item].clone())
                                        .child(sample.clone()),
                                )
                                .into_any_element(),
                            None => s.items[item].clone().into_any_element(),
                        })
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
            let field_bounds = field_bounds.clone();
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
                            .track_scroll(&list_scroll)
                            .child(list_glide)
                            .p(px(if empty.is_some() { 0. } else { 4. }))
                            .rounded(radius_lg())
                            .bg(dp.get("popover"))
                            .text_color(dp.get("popover-foreground"))
                            .shadow(crate::overlay::ring_shadow_md(&dp, true))
                            .on_mouse_down_out(move |event, window, cx| {
                                // The field's own presses (the chevron
                                // toggles) are not outside ones.
                                if !field_bounds.get().contains(&event.position) {
                                    close.update(cx, |s, cx| s.dismiss(window, cx));
                                }
                            })
                            .children(rows)
                            .children(empty),
                    ),
                )
                .with_priority(1),
            )
        });
        let keys = self.state.clone();
        let (tab, back_tab) = (self.state.clone(), self.state.clone());
        div()
            .id(self.id)
            .relative()
            .w(px(self.width))
            // Tabbing away closes the list. Tab is a key binding, so no key
            // listener hears it; the input's action passes here first.
            .capture_action(move |_: &IndentInline, window, cx| {
                if tab.read(cx).open {
                    tab.update(cx, |s, cx| s.dismiss(window, cx));
                }
            })
            .capture_action(move |_: &OutdentInline, window, cx| {
                if back_tab.read(cx).open {
                    back_tab.update(cx, |s, cx| s.dismiss(window, cx));
                }
            })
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
                        keys.update(cx, |s, cx| s.dismiss(window, cx));
                    }
                    _ => return,
                }
                cx.stop_propagation();
            })
            .child(field)
            .child(
                canvas(
                    move |bounds, _, _| field_bounds.set(bounds),
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .children(popup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resize_stops_at_the_minimum_and_never_panics() {
        let mut s = ResizableState::new(vec![1., 1.]).min_size(10.);
        s.resize(0, &[0.5, 0.5], -1.);
        let sizes = s.sizes();
        assert!((sizes[0] - 10.).abs() < 0.01 && (sizes[1] - 90.).abs() < 0.01);
        // 11 rows of at least 10% do not fit.
        let mut s = ResizableState::new(vec![1.; 11]).min_size(10.);
        let start = s.sizes.clone();
        s.resize(0, &start, 0.02);
        assert!(s.sizes[0] > start[0] && s.sizes[1] < start[1]);
        // Both neighbours under the minimum.
        let mut s = ResizableState::new(vec![1., 1.]).min_size(10.);
        s.resize(0, &[0.09, 0.09], 0.5);
        assert_eq!(s.sizes, vec![0.09, 0.09]);
    }

    #[test]
    fn toast_position_defaults_to_top_center() {
        assert_eq!(ToastPosition::default(), ToastPosition::TopCenter);
        let options = ToastOptions::new(ToastKind::Info, "x");
        assert_eq!(options.position, ToastPosition::TopCenter);
        let options = options.position(ToastPosition::BottomRight);
        assert_eq!(options.position, ToastPosition::BottomRight);
    }

    #[test]
    fn toast_position_offsets_and_columns() {
        // `top-[calc(2rem+32px)]` vs `bottom-(--toast-inset)`.
        assert_eq!(ToastPosition::TopCenter.edge_inset(), 64.);
        assert_eq!(ToastPosition::BottomRight.edge_inset(), 32.);
        assert_eq!(ToastPosition::BottomCenter.edge_inset(), 32.);
        // Wide window: 360px max-w-90; right sits 2rem from the edge,
        // center is centered.
        assert_eq!(ToastPosition::BottomRight.horizontal(1000.), (608., 360.));
        assert_eq!(ToastPosition::BottomCenter.horizontal(1000.), (320., 360.));
        assert_eq!(ToastPosition::TopCenter.horizontal(1000.), (320., 360.));
        // Narrow window: `w-[calc(100%-4rem)]`.
        assert_eq!(ToastPosition::BottomRight.horizontal(300.), (32., 236.));
    }

    #[test]
    fn toast_swipe_directions_follow_position() {
        assert_eq!(ToastPosition::TopCenter.swipe_dirs(), vec![SwipeDir::Up]);
        assert_eq!(
            ToastPosition::BottomCenter.swipe_dirs(),
            vec![SwipeDir::Down]
        );
        assert_eq!(
            ToastPosition::BottomRight.swipe_dirs(),
            vec![SwipeDir::Right, SwipeDir::Down]
        );
        assert_eq!(SwipeDir::Up.displacement(3., -50.), 50.);
        // Dismiss directions pass through, the others are damped.
        assert_eq!(damp_swipe(-16., Some(-1.)), -16.);
        assert_eq!(damp_swipe(16., Some(-1.)), 4.);
        assert_eq!(damp_swipe(-16., None), -4.);
    }

    #[test]
    fn toast_stack_slots_order_newest_first() {
        assert!(stack_slots(&[], false).is_empty());
        // Collapsed: 12px further out and 10% smaller per step, at the
        // front toast's height.
        let slots = stack_slots(&[70., 90., 90.], false);
        assert_eq!(slots[0].edge, 0.);
        assert_eq!(slots[0].scale, 1.);
        assert!((slots[1].edge - (12. + 0.1 * 70.)).abs() < 1e-4);
        assert!((slots[1].scale - 0.9).abs() < 1e-6);
        assert!(slots.iter().all(|s| s.height == 70.));
        assert!(slots[2].edge > slots[1].edge);
        // Expanded: each toast sits past the ones in front, 12px apart.
        let slots = stack_slots(&[70., 90., 90.], true);
        assert_eq!(slots[0].edge, 0.);
        assert_eq!(slots[1].edge, 70. + 12.);
        assert_eq!(slots[2].edge, 70. + 90. + 24.);
        assert_eq!(slots[2].height, 90.);
    }

    #[test]
    fn command_score_matches_cmdk() {
        // Expected values from cmdk 1.1.1's `commandScore` in node.
        for (value, search, expected) in [
            ("Feed⌘F", "f", 0.989901),
            ("Game log⌘G", "gl", 0.8909109000000001),
            ("Game log⌘G", "g", 0.989901),
            ("Ayla", "ay", 0.989901),
            ("Ayla", "la", 0.17),
            ("Dax", "x", 0.17),
            ("Midnight Rooftop", "mr", 0.8908218089100001),
            ("Midnight Rooftop", "roof", 0.8909109000000001),
            ("The Great Pug", "tgp", 0.8016594540561981),
            ("The Great Pug", "pug", 0.89991),
            ("Just B Club", "jbc", 0.8016594540561981),
            ("Black Cat", "ca", 0.8909109000000001),
            ("friend-list", "fl", 0.891),
            ("a_b.c", "bc", 0.6400000000000001),
            ("Settings", "stetings", 0.09999000000000001),
            ("Feed⌘F", "zz", 0.0),
            ("Home", "hmoe", 0.09999000000000001),
            ("Game log⌘G", "⌘g", 0.16998300000000002),
        ] {
            let got = command_score(value, search);
            assert!(
                (got - expected).abs() < 1e-9,
                "{value:?} / {search:?}: {got} != {expected}"
            );
        }
    }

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
