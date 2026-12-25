//! Floating UI: tooltip, popover, hover card, dropdown and context menus,
//! select, dialog and alert dialog. Behaviour (positioning, dismissal, focus,
//! Escape) comes from `gpui-base`, the Base UI of GPUI, like the web app's
//! components come from Base UI; the look follows `src/ui/shadcn`.
//!
//! Not drawn: backdrop blur (`backdrop-blur-*`) and the open/close
//! animations.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use crate::scale::px;
use gpui::{
    anchored, canvas, deferred, div, point, prelude::*, Anchor, AnyElement, App, Bounds, BoxShadow,
    DispatchPhase, ElementId, Entity, FocusHandle, FontWeight, Hsla, KeyDownEvent, MouseButton,
    PathBuilder, Pixels, Point, SharedString, Task, Window,
};
use gpui_base::Popover as BasePopover;

pub use gpui_base::DialogHandle;

/// Takes `gpui_base`'s Enter binding off the dialogs and sheets: it closed
/// them (a typed prompt was lost, a focused button never ran). Enter goes to
/// the focused control, as in the web app; Escape still cancels.
pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([gpui::KeyBinding::new(
        "enter",
        gpui::NoAction,
        Some("Dialog"),
    )]);
}

use crate::components::{icon, text_sm, text_xs, tracked, Expandable, TRACKING_WIDEST_XS};
use crate::scoped::{Place, Scoped};
use crate::theme::{radius_lg, radius_md, radius_xl, text, theme, Palette};

type Action = Rc<dyn Fn(&mut Window, &mut App)>;
type BuildFn = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;
type ChangeFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;

fn black(a: f32) -> Hsla {
    Hsla {
        h: 0.,
        s: 0.,
        l: 0.,
        a,
    }
}

/// `ring-1 ring-foreground/10` (a ring takes no layout space, so it is a
/// spread shadow here, not a border) plus `shadow-md`.
pub fn ring_shadow_md(p: &Palette, shadow: bool) -> Vec<BoxShadow> {
    let mut shadows = Vec::new();
    if shadow {
        shadows.push(BoxShadow {
            color: black(0.1),
            offset: point(px(0.), px(4.)),
            blur_radius: crate::theme::css_blur(6.),
            spread_radius: px(-1.),
            inset: false,
        });
        shadows.push(BoxShadow {
            color: black(0.1),
            offset: point(px(0.), px(2.)),
            blur_radius: crate::theme::css_blur(4.),
            spread_radius: px(-2.),
            inset: false,
        });
    }
    shadows.push(BoxShadow {
        color: p.alpha("foreground", 10.),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(1.),
        inset: false,
    });
    shadows
}

// ---------------------------------------------------------------- Tooltip

/// Which side of its trigger a tooltip sits on (`side`); it flips to the
/// other side when there is no room.
pub use gpui_base::Placement as Side;

/// Base UI's `Tooltip.Arrow` padding from the popup's corners.
const ARROW_PADDING: f32 = 5.;
/// How long the pointer must rest on an [`intent`](Tooltip::intent)
/// tooltip's trigger before it first opens (`MountOnIntent`).
const INTENT_REST: Duration = Duration::from_millis(60);
/// How long a tooltip stays open after the pointer leaves its trigger, to
/// cross the 4px gap into the popup (Base UI's `safePolygon`).
const LEAVE_GRACE: Duration = Duration::from_millis(60);
/// Above dialogs and popovers.
const TOOLTIP_PRIORITY: usize = 200;

struct TooltipState {
    focus: FocusHandle,
    trigger_bounds: Place,
    /// The trigger's hovering as last reported ([`Scoped::on_hover`]).
    over: Rc<Cell<bool>>,
    trigger_hovered: bool,
    popup_hovered: bool,
    /// Closed by a press or Escape until the pointer leaves the trigger.
    dismissed: bool,
    /// An intent tooltip mounts once the pointer rests (or focus arrives).
    activated: bool,
    /// Pressed since the pointer entered: no intent until it leaves.
    pressed: bool,
    rest: Option<Task<()>>,
    grace: Option<Task<()>>,
}

impl TooltipState {
    fn new(cx: &App) -> Self {
        Self {
            focus: cx.focus_handle(),
            trigger_bounds: Place::default(),
            over: Rc::default(),
            trigger_hovered: false,
            popup_hovered: false,
            dismissed: false,
            activated: false,
            pressed: false,
            rest: None,
            grace: None,
        }
    }
}

type TooltipContentFn = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

enum TooltipContent {
    Text(SharedString),
    Element(TooltipContentFn),
}

/// `tooltip.tsx`: `bg-foreground text-background inline-flex w-fit
/// max-w-xs items-center gap-1.5 rounded-md px-3 py-1.5 text-xs`, 4px from
/// the trigger on `side` (top by default, flipping when there is no room,
/// 40px clear of the title bar), with Base UI's arrow: a 10px square turned
/// 45° with 2px corners, centred on the trigger.
///
/// Behaviour follows Base UI with the app's provider (no delay): it opens
/// when the pointer enters the trigger or keyboard focus lands in it, stays
/// open while the pointer is over the trigger or the popup, and closes on a
/// press of the trigger or Escape until the pointer leaves.
/// [`intent`](Self::intent) is `IntentTooltip` / `HintTooltip`: the first
/// opening waits for the pointer to rest 60ms ([`hint_tooltip`]).
#[derive(IntoElement)]
pub struct Tooltip {
    id: ElementId,
    trigger: AnyElement,
    content: TooltipContent,
    side: Side,
    align: Align,
    open: Option<bool>,
    intent: bool,
    width: Option<f32>,
    max_width: Option<f32>,
    padding: (f32, f32),
    whitespace: Whitespace,
}

/// How a tooltip's text treats spaces and line breaks (`white-space`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Whitespace {
    Normal,
    PreLine,
    PreWrap,
}

impl Tooltip {
    pub fn new(
        id: impl Into<ElementId>,
        trigger: impl IntoElement,
        text: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            trigger: trigger.into_any_element(),
            content: TooltipContent::Text(text.into()),
            side: Side::Top,
            align: Align::Center,
            open: None,
            intent: false,
            width: None,
            max_width: Some(320.),
            padding: (12., 6.),
            whitespace: Whitespace::Normal,
        }
    }
    /// Content other than plain text (`TooltipContent`'s children), laid
    /// out in the surface's `items-center gap-1.5` row; set its text with
    /// [`tooltip_text`].
    pub fn content<E: IntoElement>(
        mut self,
        f: impl Fn(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.content =
            TooltipContent::Element(Rc::new(move |window, cx| f(window, cx).into_any_element()));
        self
    }
    /// `side`.
    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }
    /// `align` along the side (centred by default).
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }
    /// Hold it open (or closed), whatever the pointer does.
    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }
    /// `IntentTooltip`: open the first time only once the pointer rests.
    pub fn intent(mut self) -> Self {
        self.intent = true;
        self
    }
    /// A fixed width (`w-72`, `w-80`).
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// `max-w-*` in place of `max-w-xs`; `None` for no limit.
    pub fn max_width(mut self, width: Option<f32>) -> Self {
        self.max_width = width;
        self
    }
    /// Padding in place of `px-3 py-1.5` (`p-3`).
    pub fn padding(mut self, x: f32, y: f32) -> Self {
        self.padding = (x, y);
        self
    }
    /// `whitespace-pre-line`: line breaks in the text are kept, runs of
    /// spaces still fold (by default line breaks fold into spaces too).
    pub fn pre_line(mut self) -> Self {
        self.whitespace = Whitespace::PreLine;
        self
    }
    /// `whitespace-pre-wrap`: the text's spaces and line breaks are kept.
    pub fn pre_wrap(mut self) -> Self {
        self.whitespace = Whitespace::PreWrap;
        self
    }
}

/// A tooltip around a menu or popover trigger (`<Tooltip><TooltipTrigger
/// render={<DropdownMenuTrigger render={<Button/>}/>}/>`): it passes the
/// open state through to the trigger and stays closed while the menu is
/// open. Use it where a [`DropdownMenu`] or [`Popover`] takes a trigger.
#[derive(IntoElement)]
pub struct Tipped<T: Expandable> {
    id: ElementId,
    trigger: T,
    text: SharedString,
    side: Side,
    expanded: bool,
    intent: bool,
}

impl<T: Expandable> Tipped<T> {
    pub fn new(id: impl Into<ElementId>, trigger: T, text: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            trigger,
            text: text.into(),
            side: Side::Top,
            expanded: false,
            intent: false,
        }
    }
    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }
    /// `HintTooltip`: opens once the pointer rests (see [`hint_tooltip`]).
    pub fn intent(mut self) -> Self {
        self.intent = true;
        self
    }
}

impl<T: Expandable> Expandable for Tipped<T> {
    fn expanded(mut self, expanded: bool) -> Self {
        self.trigger = self.trigger.expanded(expanded);
        self.expanded = expanded;
        self
    }
}

impl<T: Expandable> RenderOnce for Tipped<T> {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mut tip = Tooltip::new(self.id, self.trigger, self.text).side(self.side);
        if self.intent {
            tip = tip.intent();
        }
        if self.expanded {
            tip.open(false)
        } else {
            tip
        }
    }
}

/// Text inside a tooltip's [`content`](Tooltip::content): 13px text sits
/// 1px higher in Chrome's line box, and it may wrap.
pub fn tooltip_text(text: impl Into<SharedString>) -> gpui::Div {
    div()
        .min_w(px(0.))
        .relative()
        .top(px(-1.))
        .child(text.into())
}

/// `HintTooltip`: a text hint on a trigger, opening once the pointer rests.
pub fn hint_tooltip(
    id: impl Into<ElementId>,
    trigger: impl IntoElement,
    label: impl Into<SharedString>,
) -> Tooltip {
    Tooltip::new(id, trigger, label).intent()
}

/// Base UI's arrow: a `size` square with `radius` corners turned 45° about
/// `center`.
fn tooltip_arrow(center: Point<Pixels>, size: f32, radius: f32) -> Option<gpui::Path> {
    let h = size / 2.;
    let r = radius.min(h);
    // The square's outline, corners rounded, before turning.
    let corners = [(h, -h), (h, h), (-h, h), (-h, -h)];
    let turn = |(x, y): (f32, f32)| {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        point(center.x + px((x - y) * s), center.y + px((x + y) * s))
    };
    let mut path = PathBuilder::fill();
    for (i, &(cx, cy)) in corners.iter().enumerate() {
        let (px0, py0) = corners[(i + 3) % 4];
        let (nx, ny) = corners[(i + 1) % 4];
        let toward = |(ax, ay): (f32, f32), (bx, by): (f32, f32)| {
            let len = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt();
            (ax + (bx - ax) / len * r, ay + (by - ay) / len * r)
        };
        let start = toward((cx, cy), (px0, py0));
        let end = toward((cx, cy), (nx, ny));
        if i == 0 {
            path.move_to(turn(start));
        } else {
            path.line_to(turn(start));
        }
        path.curve_to(turn(end), turn((cx, cy)));
    }
    path.close();
    path.build().ok()
}

/// Where the arrow's centre goes for a popup at `popup` on `side` of
/// `trigger` (`tooltip.tsx`'s arrow classes).
fn arrow_center(side: Side, popup: Bounds<Pixels>, trigger: Bounds<Pixels>) -> Point<Pixels> {
    let pad = px(ARROW_PADDING + 5.);
    let clamp_x = |x: Pixels| x.max(popup.left() + pad).min(popup.right() - pad);
    match side {
        // `-bottom-2.5` and `translate-y-[calc(-50%-2px)]`.
        Side::Top => point(clamp_x(trigger.center().x), popup.bottom() - px(2.)),
        // `top-1` and the same translate.
        Side::Bottom => point(clamp_x(trigger.center().x), popup.top() + px(2.)),
        // `top-1/2! -right-1 -translate-y-1/2`.
        Side::Left => point(popup.right() - px(1.), popup.center().y),
        Side::Right => point(popup.left() + px(1.), popup.center().y),
    }
}

impl RenderOnce for Tooltip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state((self.id.clone(), "tooltip"), cx, |_, cx| {
            TooltipState::new(cx)
        });
        let intent = self.intent;
        let s = state.read(cx);
        // Keyboard focus inside the trigger opens it (Base UI's useFocus).
        let focus_visible =
            window.last_input_was_keyboard() && s.focus.contains_focused(window, cx);
        let hovered = s.trigger_hovered || s.popup_hovered || s.grace.is_some();
        let open = self
            .open
            .unwrap_or((hovered && !s.dismissed && (s.activated || !intent)) || focus_visible);
        let (place, over) = (s.trigger_bounds.clone(), s.over.clone());
        let trigger_bounds = place.get();

        let root = div()
            .track_focus(&s.focus)
            .child(self.trigger)
            .when(intent, |el| {
                let state = state.clone();
                el.on_mouse_move(move |_, _, cx| {
                    state.update(cx, |s, cx| {
                        // The rest timer restarts while the pointer moves.
                        if !s.activated && !s.pressed && s.trigger_hovered {
                            s.rest = Some(rest_timer(cx));
                        }
                    });
                })
            })
            .capture_any_mouse_down({
                let state = state.clone();
                move |_, _, cx| {
                    state.update(cx, |s, cx| {
                        s.pressed = true;
                        s.rest = None;
                        s.dismissed = true;
                        cx.notify();
                    });
                }
            });
        let trigger = {
            let state = state.clone();
            let id = self.id.clone();
            move |root| {
                let root = Scoped::new(id, root).measure(place, open);
                root.on_hover(over, move |hovered, _, cx| {
                    state.update(cx, |s, cx| {
                        s.trigger_hovered = hovered;
                        if hovered {
                            s.grace = None;
                            if intent && !s.activated && !s.pressed {
                                s.rest = Some(rest_timer(cx));
                            }
                        } else {
                            s.dismissed = false;
                            s.pressed = false;
                            s.rest = None;
                            s.grace = Some(cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(LEAVE_GRACE).await;
                                let _ = this.update(cx, |s, cx| {
                                    s.grace = None;
                                    cx.notify();
                                });
                            }));
                        }
                        cx.notify();
                    });
                })
            }
        };

        // Focus arriving activates an intent tooltip too.
        if intent && focus_visible && !state.read(cx).activated {
            state.update(cx, |s, _| s.activated = true);
        }

        let Some(trigger_bounds) = trigger_bounds.filter(|_| open) else {
            return trigger(root);
        };

        let p = theme(cx).palette().clone();
        let bg = p.get("foreground");
        let side = Rc::new(Cell::new(self.side));
        let popup_bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let arrow = canvas(|_, _, _| {}, {
            let (side, popup_bounds) = (side.clone(), popup_bounds.clone());
            move |_, _, window, _| {
                let Some(popup) = popup_bounds.get() else {
                    return;
                };
                let center = arrow_center(side.get(), popup, trigger_bounds);
                if let Some(path) = tooltip_arrow(center, 10., 2.) {
                    window.paint_path(path, bg);
                }
            }
        })
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let body: AnyElement = match &self.content {
            TooltipContent::Text(text) => {
                let fold = |line: &str| line.split_whitespace().collect::<Vec<_>>().join(" ");
                let text = match self.whitespace {
                    Whitespace::Normal => SharedString::from(fold(text)),
                    Whitespace::PreLine => SharedString::from(
                        text.split('\n').map(fold).collect::<Vec<_>>().join("\n"),
                    ),
                    Whitespace::PreWrap => text.clone(),
                };
                tooltip_text(text).into_any_element()
            }
            TooltipContent::Element(f) => f(window, cx),
        };
        let surface = text_xs(
            div()
                .id((self.id.clone(), "popup"))
                .relative()
                .flex()
                .items_center()
                .gap(px(6.))
                .when_some(self.width, |el, w| el.w(px(w)))
                .when_some(self.max_width, |el, w| el.max_w(px(w)))
                .px(px(self.padding.0))
                .py(px(self.padding.1))
                .rounded(radius_md())
                .bg(bg)
                .text_color(p.get("background"))
                .on_hover({
                    let state = state.clone();
                    move |hovered, _, cx| {
                        let hovered = *hovered;
                        state.update(cx, |s, cx| {
                            s.popup_hovered = hovered;
                            cx.notify();
                        });
                    }
                }),
        )
        .child(body)
        .child(arrow);

        // Escape closes it until the pointer leaves.
        let escape = canvas(|_, _, _| {}, {
            let state = state.clone();
            move |_, _, window, _| {
                let state = state;
                window.on_key_event(move |e: &KeyDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && e.keystroke.key == "escape" {
                        state.update(cx, |s, cx| {
                            s.dismissed = true;
                            s.grace = None;
                            cx.notify();
                        });
                    }
                });
            }
        });

        // `collisionPadding`: 40px under the title bar, 8px elsewhere.
        let viewport = window.viewport_size();
        let boundary = Bounds::from_corners(
            point(px(8.), px(40.)),
            point(viewport.width - px(8.), viewport.height - px(8.)),
        );
        let root = root.child(escape).child(
            deferred(
                gpui_base::Positioner::side(trigger_bounds)
                    .placement(self.side)
                    .align(self.align.base())
                    .offset(px(4.))
                    .margin(px(0.))
                    .boundary(boundary)
                    .on_position(move |resolved| {
                        if let Some(placement) = resolved.placement {
                            side.set(placement);
                        }
                        popup_bounds.set(Some(resolved.bounds));
                    })
                    .occlude()
                    .child(surface),
            )
            .with_priority(TOOLTIP_PRIORITY),
        );
        trigger(root)
    }
}

/// Activates an intent tooltip once the pointer has rested.
fn rest_timer(cx: &mut gpui::Context<TooltipState>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(INTENT_REST).await;
        let _ = this.update(cx, |s, cx| {
            if s.trigger_hovered && !s.pressed {
                s.activated = true;
                cx.notify();
            }
        });
    })
}

// ---------------------------------------------------------------- Popover and hover card

/// The popover card: `rounded-lg bg-popover shadow-md ring-1`, `width`
/// (`None`: `w-auto`) and `padding`.
fn surface(width: Option<f32>, padding: f32, gap: f32, cx: &App) -> gpui::Div {
    let p = theme(cx).palette();
    text_sm(
        div()
            .flex()
            .flex_col()
            .gap(px(gap))
            .when_some(width, |el, w| el.w(px(w)))
            .p(px(padding))
            .rounded(radius_lg())
            .bg(p.get("popover"))
            .text_color(p.get("popover-foreground"))
            .shadow(ring_shadow_md(p, true)),
    )
}

/// `PopoverHeader` with `PopoverTitle` and `PopoverDescription`.
pub fn popover_header(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    cx: &App,
) -> gpui::Div {
    let p = theme(cx).palette();
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().font_weight(FontWeight::MEDIUM).child(title.into()))
        .child(
            div()
                .text_color(p.get("muted-foreground"))
                .child(description.into()),
        )
}

/// Which side a popup opens on, and whether the other side suits it
/// better: Floating UI's `flip`. The popup's real size is only known once
/// it is placed, so the first frames open on the preferred side and, when
/// it does not fit there but fits (or has more room) on the other, the next
/// frame moves it. Kept only while the popup is open.
#[derive(Default)]
struct FlipState {
    /// `Some(top)`: the side the popup was last found to fit best on.
    top: Cell<Option<bool>>,
    /// Frames spent settling since the popup opened.
    frames: Cell<u8>,
}

fn flip_state(id: &ElementId, window: &mut Window, cx: &mut App) -> Rc<FlipState> {
    window
        .use_keyed_state((id.clone(), "flip"), cx, |_, _| {
            Rc::new(FlipState::default())
        })
        .read(cx)
        .clone()
}

/// Whether a popup of `height` goes above its trigger, given the room on
/// each side and the side it prefers.
fn choose_top(prefer_top: bool, room_above: f32, room_below: f32, height: f32) -> bool {
    let (preferred, other) = if prefer_top {
        (room_above, room_below)
    } else {
        (room_below, room_above)
    };
    if preferred >= height || preferred >= other {
        prefer_top
    } else {
        !prefer_top
    }
}

/// The corner of the popup that touches the trigger.
fn side_anchor(top: bool, align: Align) -> Anchor {
    match (top, align) {
        (false, Align::Start) => Anchor::TopLeft,
        (false, Align::Center) => Anchor::TopCenter,
        (false, Align::End) => Anchor::TopRight,
        (true, Align::Start) => Anchor::BottomLeft,
        (true, Align::Center) => Anchor::BottomCenter,
        (true, Align::End) => Anchor::BottomRight,
    }
}

impl FlipState {
    /// The side to draw on this frame.
    fn top(&self, prefer: Side) -> bool {
        self.top.get().unwrap_or(prefer == Side::Top)
    }
    /// Called while the popup's content is built: asks for a few more frames
    /// so the side found by [`FlipState::on_position`] is applied.
    fn settle(&self, window: &mut Window) {
        if self.frames.get() < 3 {
            self.frames.set(self.frames.get() + 1);
            window.request_animation_frame();
        }
    }
    /// The `on_position` callback: records the side that fits.
    fn on_position(
        self: &Rc<Self>,
        prefer: Side,
        offset: f32,
        viewport_height: f32,
    ) -> impl Fn(gpui_base::ResolvedPosition, Bounds<Pixels>) + 'static {
        let this = self.clone();
        move |position, trigger| {
            let above = crate::scale::css(trigger.top()) - offset - 8.;
            let below = viewport_height - crate::scale::css(trigger.bottom()) - offset - 8.;
            let top = choose_top(
                prefer == Side::Top,
                above,
                below,
                crate::scale::css(position.bounds.size.height),
            );
            this.top.set(Some(top));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

impl Align {
    fn base(self) -> gpui_base::Align {
        match self {
            Align::Start => gpui_base::Align::Start,
            Align::Center => gpui_base::Align::Center,
            Align::End => gpui_base::Align::End,
        }
    }
}

type ContentFn = Box<dyn FnOnce(Action, &mut Window, &mut App) -> AnyElement>;
type TriggerFn = Box<dyn FnOnce(bool) -> AnyElement>;

fn trigger_fn<T: Expandable>(trigger: T) -> TriggerFn {
    Box::new(move |open| trigger.expanded(open).into_any_element())
}

/// Whether a popover, dropdown or select is open. Closed, which is how a
/// page full of them is drawn, it is only [`closed_popup`]; everything else
/// (focus, anchor, dismissal: [`BasePopover`]) exists while it is open.
#[derive(Default)]
struct PopupHost {
    open: bool,
    /// Open since it was first drawn (`default_open`), not by a press.
    from_start: bool,
}

fn popup_host(
    id: &ElementId,
    default_open: bool,
    window: &mut Window,
    cx: &mut App,
) -> Entity<PopupHost> {
    window.use_keyed_state((id.clone(), "host"), cx, |_, _| PopupHost {
        open: default_open,
        from_start: default_open,
    })
}

/// A closed popup's trigger: a press, or Enter or Space on it, opens it.
fn closed_popup(id: ElementId, host: Entity<PopupHost>, trigger: AnyElement) -> AnyElement {
    let press = move |cx: &mut App| {
        host.update(cx, |host, cx| {
            host.open = true;
            cx.notify();
        });
    };
    let confirm = press.clone();
    let root = div()
        .key_context("Popover")
        .on_action(move |_: &gpui_base::actions::Confirm, _, cx| confirm(cx))
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            cx.stop_propagation();
            press(cx);
        })
        .child(trigger);
    // The ids `BasePopover` puts around the trigger, so that the trigger's
    // own state (its tooltip's, its focus) carries over when it opens.
    Scoped::new(id, root)
        .within([
            std::any::type_name::<BasePopover>(),
            std::any::type_name::<gpui_base::Popup>(),
        ])
        .into_any_element()
}

fn open_popup(id: ElementId, host: &Entity<PopupHost>, cx: &App) -> BasePopover {
    let from_start = host.read(cx).from_start;
    let host = host.clone();
    BasePopover::new(id)
        .default_open(from_start)
        .open(true)
        .on_open_change(move |open, _, cx| {
            if !*open {
                host.update(cx, |host, cx| {
                    *host = PopupHost::default();
                    cx.notify();
                });
            }
        })
}

/// `popover.tsx`: opens below the trigger on click (4px, `w-72`), closes on
/// a press outside or Escape. The content builder gets a `close` action.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    trigger: TriggerFn,
    content: Option<ContentFn>,
    width: Option<f32>,
    padding: f32,
    align: Align,
    side: Side,
    default_open: bool,
}

impl Popover {
    pub fn new(id: impl Into<ElementId>, trigger: impl Expandable) -> Self {
        Self {
            id: id.into(),
            trigger: trigger_fn(trigger),
            content: None,
            width: Some(288.),
            padding: 10.,
            align: Align::Center,
            side: Side::Bottom,
            default_open: false,
        }
    }
    /// `side`: [`Side::Top`] opens above the trigger. Either side flips to
    /// the other when its content does not fit (`Side::Left` and
    /// `Side::Right` open below).
    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }
    pub fn content<E: IntoElement>(
        mut self,
        build: impl FnOnce(Action, &mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.content = Some(Box::new(move |close, w, cx| {
            build(close, w, cx).into_any_element()
        }));
        self
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// `w-auto`: as wide as the content.
    pub fn fit(mut self) -> Self {
        self.width = None;
        self
    }
    /// `p-0`.
    pub fn flush(mut self) -> Self {
        self.padding = 0.;
        self
    }
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let trigger = self.trigger;
        let host = popup_host(&self.id, self.default_open, window, cx);
        if !host.read(cx).open {
            return closed_popup(self.id, host, trigger(false));
        }
        let content = self.content;
        let width = self.width;
        let padding = self.padding;
        // Base UI's `initialFocus`: the first control inside takes focus
        // when the popover opens. Shown last frame or not tells an opening
        // apart from an open popover drawn again. Focus starts from a
        // guard at the top of the popup (Base UI has focus guards too):
        // the popup's own handle is not in the Tab order.
        let key = |name: &'static str| {
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), name.into())
        };
        let track = window
            .use_keyed_state(key("open-focus"), cx, |_, _| {
                Rc::new((Cell::new(false), Cell::new(false)))
            })
            .read(cx)
            .clone();
        let guard = window
            .use_keyed_state(key("focus-guard"), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        if !track.0.get() {
            track.1.set(false);
        }
        track.0.set(false);
        let flip = flip_state(&self.id, window, cx);
        let side = self.side;
        let viewport_height = crate::scale::css(window.viewport_size().height);
        open_popup(self.id, &host, cx)
            .anchor(side_anchor(flip.top(side), self.align))
            .offset(px(4.))
            .on_position(flip.on_position(side, 4., viewport_height))
            .trigger_with(move |open, _, _| trigger(open))
            .content(move |_, window, cx| {
                flip.settle(window);
                track.0.set(true);
                if !track.1.replace(true) {
                    let guard = guard.clone();
                    // Two frames on: the guard must be in the rendered
                    // frame's Tab order for `focus_next` to start from it.
                    window.on_next_frame(move |window, _| {
                        window.on_next_frame(move |window, cx| {
                            guard.focus(window, cx);
                            window.focus_next(cx);
                        });
                    });
                }
                let state = cx.entity();
                let close: Action = Rc::new(move |window, cx| {
                    state.update(cx, |s, cx| s.dismiss(window, cx));
                });
                let body = content.map(|build| build(close, window, cx));
                surface(width, padding, 10., cx)
                    .child(div().absolute().size_0().track_focus(&guard))
                    .children(body)
            })
            .into_any_element()
    }
}

/// `hover-card.tsx`: a card that opens after the pointer rests on the
/// trigger (`delay`, Base UI's 600ms) and stays while the pointer is on the
/// trigger or the card, closing `close_delay` (300ms) after it leaves both.
/// A press on the trigger closes it until the pointer leaves; scrolling
/// anywhere but the card closes it. `w-64 p-2.5`, `side` (bottom) and
/// `align` (center) of the trigger, `side_offset` (4px) away.
#[derive(IntoElement)]
pub struct HoverCard {
    id: ElementId,
    trigger: AnyElement,
    content: Option<BuildFn>,
    open: bool,
    side: Side,
    align: Align,
    side_offset: f32,
    open_delay: Duration,
    close_delay: Duration,
    width: f32,
    padding: f32,
}

impl HoverCard {
    pub fn new(id: impl Into<ElementId>, trigger: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            trigger: trigger.into_any_element(),
            content: None,
            open: false,
            side: Side::Bottom,
            align: Align::Center,
            side_offset: 4.,
            open_delay: Duration::from_millis(600),
            close_delay: Duration::from_millis(300),
            width: 256.,
            padding: 10.,
        }
    }
    pub fn content<E: IntoElement>(
        mut self,
        build: impl Fn(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.content = Some(Box::new(move |w, cx| build(w, cx).into_any_element()));
        self
    }
    /// Hold it open, for screenshots.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }
    /// `sideOffset`.
    pub fn side_offset(mut self, offset: f32) -> Self {
        self.side_offset = offset;
        self
    }
    /// `delay` and `closeDelay` on the trigger.
    pub fn delays(mut self, open: Duration, close: Duration) -> Self {
        self.open_delay = open;
        self.close_delay = close;
        self
    }
    /// `w-*` on the content.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    /// `p-*` on the content (`p-0`: 0).
    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self
    }
}

thread_local! {
    static HOVER_CARD_EPOCH: Cell<u64> = const { Cell::new(0) };
}

/// Closes every hover card, open or about to open: something opened over the
/// page while the pointer rested on a trigger. A card stays shut until the
/// pointer leaves its trigger.
pub fn dismiss_hover_cards() {
    HOVER_CARD_EPOCH.with(|epoch| epoch.set(epoch.get() + 1));
}

fn hover_card_epoch() -> u64 {
    HOVER_CARD_EPOCH.with(Cell::get)
}

#[derive(Default)]
struct HoverCardState {
    /// The epoch the pointer entered in ([`dismiss_hover_cards`]).
    epoch: u64,
    trigger_bounds: Place,
    /// The trigger's hovering as last reported ([`Scoped::on_hover`]).
    over: Rc<Cell<bool>>,
    trigger_hovered: bool,
    popup_hovered: bool,
    open: bool,
    /// Pressed since the pointer entered: stays shut until it leaves.
    suppressed: bool,
    timer: Option<Task<()>>,
}

impl HoverCardState {
    fn hover_changed(
        &mut self,
        open_delay: Duration,
        close_delay: Duration,
        cx: &mut gpui::Context<Self>,
    ) {
        let inside = self.trigger_hovered || self.popup_hovered;
        if inside && !self.open && !self.suppressed {
            if self.timer.is_none() {
                self.timer = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(open_delay).await;
                    let _ = this.update(cx, |s, cx| {
                        s.timer = None;
                        if (s.trigger_hovered || s.popup_hovered)
                            && !s.suppressed
                            && s.epoch == hover_card_epoch()
                        {
                            s.open = true;
                            cx.notify();
                        }
                    });
                }));
            }
        } else if inside && self.open {
            self.timer = None;
        } else if !inside {
            if self.open {
                self.timer = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(close_delay).await;
                    let _ = this.update(cx, |s, cx| {
                        s.timer = None;
                        if !s.trigger_hovered && !s.popup_hovered {
                            s.open = false;
                            cx.notify();
                        }
                    });
                }));
            } else {
                self.timer = None;
            }
        }
        cx.notify();
    }
}

impl RenderOnce for HoverCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state((self.id.clone(), "hover-card"), cx, |_, _| {
            HoverCardState::default()
        });
        let (open_delay, close_delay) = (self.open_delay, self.close_delay);
        let s = state.read(cx);
        let open = self.open || (s.open && s.epoch == hover_card_epoch());
        let (place, over) = (s.trigger_bounds.clone(), s.over.clone());
        let trigger_bounds = place.get();
        // `min-w-0` and the parent's width: a truncating trigger ends in `…`
        // instead of sizing the card to its whole text.
        let root = div()
            .min_w_0()
            .max_w_full()
            .child(self.trigger)
            .capture_any_mouse_down({
                let state = state.clone();
                move |_, _, cx| {
                    state.update(cx, |s, cx| {
                        s.suppressed = true;
                        s.open = false;
                        s.timer = None;
                        cx.notify();
                    });
                }
            });
        let trigger = {
            let state = state.clone();
            let id = self.id.clone();
            move |root| {
                let root = Scoped::new(id, root).measure(place, open);
                root.on_hover(over, move |hovered, _, cx| {
                    state.update(cx, |s, cx| {
                        s.trigger_hovered = hovered;
                        if hovered && !s.open {
                            s.epoch = hover_card_epoch();
                        }
                        if !hovered {
                            s.suppressed = false;
                        }
                        s.hover_changed(open_delay, close_delay, cx);
                    });
                })
            }
        };
        let Some(trigger_bounds) = trigger_bounds.filter(|_| open) else {
            return trigger(root);
        };
        let body = self.content.as_ref().map(|c| c(window, cx));
        let popup_bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let surface = surface(Some(self.width), self.padding, 0., cx)
            .id((self.id.clone(), "popup"))
            .relative()
            .overflow_hidden()
            .on_hover({
                let state = state.clone();
                move |hovered, _, cx| {
                    let hovered = *hovered;
                    state.update(cx, |s, cx| {
                        s.popup_hovered = hovered;
                        s.hover_changed(open_delay, close_delay, cx);
                    });
                }
            })
            .children(body);
        // A scroll anywhere but the card closes it.
        let scroll_close = canvas(|_, _, _| {}, {
            let (state, popup_bounds) = (state.clone(), popup_bounds.clone());
            move |_, _, window, _| {
                let (state, popup_bounds) = (state.clone(), popup_bounds);
                window.on_mouse_event(move |e: &gpui::ScrollEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    if popup_bounds.get().is_some_and(|b| b.contains(&e.position)) {
                        return;
                    }
                    state.update(cx, |s, cx| {
                        if s.open {
                            s.open = false;
                            s.timer = None;
                            cx.notify();
                        }
                    });
                });
            }
        });
        let viewport = window.viewport_size();
        let boundary = Bounds::from_corners(
            point(px(8.), px(40.)),
            point(viewport.width - px(8.), viewport.height - px(8.)),
        );
        let root = root.child(scroll_close).child(
            deferred(
                gpui_base::Positioner::side(trigger_bounds)
                    .placement(self.side)
                    .align(self.align.base())
                    .offset(px(self.side_offset))
                    .margin(px(0.))
                    .boundary(boundary)
                    .on_position(move |resolved| popup_bounds.set(Some(resolved.bounds)))
                    .occlude()
                    .child(surface),
            )
            .with_priority(TOOLTIP_PRIORITY - 1),
        );
        trigger(root)
    }
}

// ---------------------------------------------------------------- Menus

/// One row of a dropdown or context menu.
pub enum MenuEntry {
    /// `DropdownMenuLabel`.
    Label(SharedString),
    Item(MenuItem),
    /// `DropdownMenuSeparator`.
    Separator,
    /// `DropdownMenuSub`: a row that opens a menu beside it.
    Sub(SubMenu),
}

/// `DropdownMenuItem` / `DropdownMenuCheckboxItem`.
pub struct MenuItem {
    label: SharedString,
    subtext: Option<SharedString>,
    shortcut: Option<SharedString>,
    checked: Option<bool>,
    destructive: bool,
    disabled: bool,
    inset: bool,
    keep_open: bool,
    icon: Option<SharedString>,
    trailing: Option<Trailing>,
    on_select: Option<Action>,
}

/// What an item shows at its right end besides a shortcut
/// (`EntityActionItem shortcut`): a muted `size-3.5` icon, or muted
/// `text-xs tabular-nums` text.
#[derive(Clone)]
enum Trailing {
    Icon(SharedString),
    Text(SharedString),
}

impl MenuItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            subtext: None,
            shortcut: None,
            checked: None,
            destructive: false,
            disabled: false,
            inset: false,
            keep_open: false,
            icon: None,
            trailing: None,
            on_select: None,
        }
    }
    /// A muted `size-3.5` icon at the row's right end.
    pub fn trailing_icon(mut self, name: impl Into<SharedString>) -> Self {
        self.trailing = Some(Trailing::Icon(name.into()));
        self
    }
    /// A muted `text-xs` line under the label (`NotificationActionMenuText`).
    pub fn subtext(mut self, text: impl Into<SharedString>) -> Self {
        self.subtext = Some(text.into());
        self
    }
    /// Muted `text-xs tabular-nums` text at the row's right end.
    pub fn trailing_text(mut self, text: impl Into<SharedString>) -> Self {
        self.trailing = Some(Trailing::Text(text.into()));
        self
    }
    /// A `size-4` icon before the label, in the item's colour.
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self {
        self.icon = Some(name.into());
        self
    }
    pub fn shortcut(mut self, keys: impl Into<SharedString>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }
    /// A checkbox item: room for the check on the right, drawn when `checked`.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }
    /// `DropdownMenuRadioItem` / `ContextMenuRadioItem`: drawn as a checkbox
    /// row (the indicator is the same `CheckIcon` at the right), chosen when
    /// `selected`.
    pub fn radio(self, selected: bool) -> Self {
        self.checked(selected)
    }
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn on_select(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
    /// `inset`: lined up with the text of checkbox rows (`pl-7`).
    pub fn inset(mut self) -> Self {
        self.inset = true;
        self
    }
    /// Choosing it leaves the menu open (`closeOnClick={false}`).
    pub fn keep_open(mut self) -> Self {
        self.keep_open = true;
        self
    }
}

impl From<MenuItem> for MenuEntry {
    fn from(item: MenuItem) -> Self {
        MenuEntry::Item(item)
    }
}

/// `DropdownMenuRadioGroup` with its `DropdownMenuRadioItem`s (and the
/// context menu's): one row per label, the `selected` one checked, choosing
/// a row calls `on_change` with its index. Pass the result to `.entries(..)`.
pub fn radio_group(
    labels: impl IntoIterator<Item = impl Into<SharedString>>,
    selected: Option<usize>,
    on_change: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Vec<MenuEntry> {
    let on_change = Rc::new(on_change);
    labels
        .into_iter()
        .enumerate()
        .map(|(i, label)| {
            let on_change = on_change.clone();
            MenuItem::new(label)
                .radio(selected == Some(i))
                .on_select(move |window, cx| on_change(i, window, cx))
                .into()
        })
        .collect()
}

/// `DropdownMenuSub` (`EntityActionSub`): a row with a chevron that opens
/// its own menu to the right (`side="right" align="start" alignOffset={-3}`,
/// `min-w-[96px] shadow-lg`). It opens on hover, click, Enter, Space or the
/// right arrow; the left arrow closes it.
pub struct SubMenu {
    label: SharedString,
    icon: Option<SharedString>,
    disabled: bool,
    inset: bool,
    width: f32,
    entries: Rc<Vec<MenuEntry>>,
}

impl SubMenu {
    pub fn new(
        label: impl Into<SharedString>,
        entries: impl IntoIterator<Item = impl Into<MenuEntry>>,
    ) -> Self {
        Self {
            label: label.into(),
            icon: None,
            disabled: false,
            inset: false,
            width: 96.,
            entries: Rc::new(entries.into_iter().map(Into::into).collect()),
        }
    }
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self {
        self.icon = Some(name.into());
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn inset(mut self) -> Self {
        self.inset = true;
        self
    }
    /// `min-w-*` on the sub content (`EntityActionSub`: `min-w-56`).
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
}

impl From<SubMenu> for MenuEntry {
    fn from(sub: SubMenu) -> Self {
        MenuEntry::Sub(sub)
    }
}

/// An open submenu: which row, a fresh id per opening (so its highlight
/// starts over), its focus, and its registration as a popup nested in the
/// menu, which keeps a press inside it from closing the menu.
struct OpenSub {
    index: usize,
    generation: usize,
    keyboard: bool,
    focus: FocusHandle,
    _nested: gpui_base::DeferredPopover,
}

#[derive(Default)]
struct MenuState {
    highlighted: Option<usize>,
    sub: Option<OpenSub>,
    generation: usize,
}

fn selectable(entries: &[MenuEntry], index: usize) -> bool {
    match entries.get(index) {
        Some(MenuEntry::Item(item)) => !item.disabled,
        Some(MenuEntry::Sub(sub)) => !sub.disabled,
        _ => false,
    }
}

fn step(entries: &[MenuEntry], from: Option<usize>, down: bool) -> Option<usize> {
    let n = entries.len();
    if n == 0 {
        return None;
    }
    let mut i = match (from, down) {
        (None, true) => n - 1,
        (None, false) => 0,
        (Some(i), _) => i,
    };
    for _ in 0..n {
        i = if down { (i + 1) % n } else { (i + n - 1) % n };
        if selectable(entries, i) {
            return Some(i);
        }
    }
    from
}

/// Opens row `index`'s submenu; from the keyboard it also takes focus, with
/// its first row highlighted.
fn open_sub(
    state: &gpui::Entity<MenuState>,
    index: usize,
    keyboard: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let focus = state.update(cx, |s, cx| {
        if s.sub.as_ref().is_none_or(|open| open.index != index) {
            s.generation += 1;
            s.sub = Some(OpenSub {
                index,
                generation: s.generation,
                keyboard,
                focus: cx.focus_handle(),
                _nested: gpui_base::GlobalState::register_deferred_popover(cx),
            });
        }
        s.highlighted = Some(index);
        cx.notify();
        s.sub.as_ref().map(|open| open.focus.clone())
    });
    if keyboard {
        if let Some(focus) = focus {
            focus.focus(window, cx);
        }
    }
}

fn close_sub(state: &gpui::Entity<MenuState>, cx: &mut App) {
    state.update(cx, |s, cx| {
        if s.sub.take().is_some() {
            cx.notify();
        }
    });
}

fn sub_open(state: &gpui::Entity<MenuState>, cx: &App) -> bool {
    state.read(cx).sub.is_some()
}

/// The list inside every VRCX-0 menu (`dropdown-menu.tsx`, `context-menu.tsx`,
/// `select.tsx`): always on the dark palette, `bg-popover/70` (drawn opaque:
/// there is no backdrop blur), `rounded-lg p-1 shadow-md ring-1`, rows `px-1.5
/// py-1 text-sm rounded-md`, highlighted `bg-foreground/10`. Arrow keys move,
/// Enter/Space choose, Escape closes.
/// Sizing of a menu list: its padding, width, and the row highlighted when
/// it opens.
struct MenuLayout {
    padding: f32,
    /// A fixed width (`w-*`); `None` sizes the list to its rows (`w-max`),
    /// as an unsized popup does on the web.
    width: Option<Pixels>,
    /// `min-w-*`; `None` is the shadcn minimum (`min-w-32`, submenus 96px).
    min_width: Option<Pixels>,
    initial: Option<usize>,
    /// The title bar's menubar rows (`AppMenuBar`): `min-h-7 text-xs` items,
    /// `text-[11px] uppercase px-2 py-1.5` group labels, monospace shortcuts,
    /// and `alignOffset={-4}`.
    compact: bool,
    /// A submenu's list: `min-w-[96px] shadow-lg`, and `back` (the left
    /// arrow) closes it and returns focus to its parent.
    back: Option<Action>,
}

impl MenuLayout {
    fn new(padding: f32, width: Option<Pixels>) -> Self {
        Self {
            padding,
            width,
            min_width: None,
            initial: None,
            compact: false,
            back: None,
        }
    }
}

/// `shadow-lg` with the menu's ring, for submenus.
fn ring_shadow_lg(p: &Palette) -> Vec<BoxShadow> {
    let mut shadows = vec![
        BoxShadow {
            color: black(0.1),
            offset: point(px(0.), px(10.)),
            blur_radius: crate::theme::css_blur(15.),
            spread_radius: px(-3.),
            inset: false,
        },
        BoxShadow {
            color: black(0.1),
            offset: point(px(0.), px(4.)),
            blur_radius: crate::theme::css_blur(6.),
            spread_radius: px(-4.),
            inset: false,
        },
    ];
    shadows.extend(ring_shadow_md(p, false));
    shadows
}

/// Runs row `i`: an item's action (then closes the menu unless it keeps it
/// open), or opens a submenu.
fn choose(
    entries: &[MenuEntry],
    i: usize,
    state: &gpui::Entity<MenuState>,
    close: &Action,
    keyboard: bool,
    window: &mut Window,
    cx: &mut App,
) {
    match entries.get(i) {
        Some(MenuEntry::Sub(_)) => open_sub(state, i, keyboard, window, cx),
        Some(MenuEntry::Item(item)) => {
            if let Some(on_select) = &item.on_select {
                on_select(window, cx);
            }
            if !item.keep_open {
                close(window, cx);
            }
        }
        _ => close(window, cx),
    }
}

fn menu_surface(
    id: ElementId,
    layout: MenuLayout,
    entries: Rc<Vec<MenuEntry>>,
    focus: FocusHandle,
    close: Action,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Stateful<gpui::Div> {
    let MenuLayout {
        padding,
        width,
        min_width,
        initial,
        compact,
        back,
    } = layout;
    let is_sub = back.is_some();
    // A list taller than the window scrolls; the smooth canvas is child 0,
    // so entry `i` is child `i + 1`.
    let max_height = menu_max_height(window);
    let (scroll, glide) =
        crate::smooth_scroll::smooth_parts((id.clone(), "menu-scroll"), window, cx);
    let first_scroll = scroll.clone();
    let state = window.use_keyed_state((id.clone(), "menu"), cx, move |_, _| {
        if let Some(i) = initial {
            first_scroll.scroll_to_item(i + 1);
        }
        MenuState {
            highlighted: initial,
            ..Default::default()
        }
    });
    let highlighted = state.read(cx).highlighted;
    let open = state
        .read(cx)
        .sub
        .as_ref()
        .map(|o| (o.index, o.generation, o.keyboard, o.focus.clone()));
    let p = theme(cx).dark_palette().clone();

    let mut rows: Vec<AnyElement> = Vec::with_capacity(entries.len());
    for (i, entry) in entries.iter().enumerate() {
        let row = match entry {
            MenuEntry::Label(label) if compact => div()
                .px(px(8.))
                .py(px(6.))
                .text_size(px(11.))
                .line_height(px(16.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("muted-foreground"))
                .child(SharedString::from(label.to_uppercase()))
                .into_any_element(),
            MenuEntry::Label(label) => text_xs(div().px(px(6.)).py(px(4.)))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("muted-foreground"))
                .child(label.clone())
                .into_any_element(),
            MenuEntry::Separator => div()
                .flex_none()
                .mx(px(-4.))
                .my(px(4.))
                .h(px(1.))
                .bg(p.alpha("foreground", 5.))
                .into_any_element(),
            MenuEntry::Sub(sub) => {
                let fg = p.get("popover-foreground");
                let opened = open.as_ref().filter(|o| o.0 == i);
                let row = if compact {
                    text_xs(div()).min_h(px(28.))
                } else {
                    text_sm(div())
                };
                let mut row = row
                    .id(("item", i))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(if sub.inset { 28. } else { 6. }))
                    .pr(px(6.))
                    .py(px(4.))
                    .rounded(radius_md())
                    .text_color(fg)
                    .when(
                        (highlighted == Some(i) || opened.is_some()) && !sub.disabled,
                        |el| el.bg(p.alpha("foreground", 10.)),
                    )
                    .when(sub.disabled, |el| el.opacity(0.5))
                    .when_some(sub.icon.clone(), |el, name| el.child(icon(&name, 16., fg)))
                    .child(div().flex_grow(1.).min_w_0().child(sub.label.clone()))
                    .child(icon("chevron-right", 16., fg));
                if !sub.disabled {
                    let hover_state = state.clone();
                    let click_state = state.clone();
                    row = row
                        .on_hover(move |hovered, window, cx| {
                            if *hovered {
                                open_sub(&hover_state, i, false, window, cx);
                            }
                        })
                        .on_click(move |_, window, cx| {
                            open_sub(&click_state, i, false, window, cx)
                        });
                }
                if let Some((_, generation, keyboard, sub_focus)) = opened.cloned() {
                    let back_state = state.clone();
                    let parent_focus = focus.clone();
                    let back: Action = Rc::new(move |window, cx| {
                        close_sub(&back_state, cx);
                        parent_focus.focus(window, cx);
                    });
                    let out_state = state.clone();
                    let first = step(&sub.entries, None, false);
                    let list = menu_surface(
                        ElementId::NamedChild(
                            std::sync::Arc::new(id.clone()),
                            format!("sub-{i}-{generation}").into(),
                        ),
                        MenuLayout {
                            padding: 4.,
                            width: None,
                            min_width: Some(px(sub.width)),
                            initial: if keyboard { first } else { None },
                            compact,
                            back: Some(back),
                        },
                        sub.entries.clone(),
                        sub_focus,
                        close.clone(),
                        window,
                        cx,
                    )
                    .occlude()
                    .on_mouse_down_out(move |_, _, cx| close_sub(&out_state, cx));
                    // Its top 3px above the row's, its left edge on the
                    // list's right edge (the row sits `padding` inside it).
                    row = row.child(
                        div()
                            .absolute()
                            .top(px(-3.))
                            .right(px(-padding))
                            .size_0()
                            .child(
                                deferred(anchored().snap_to_window_with_margin(px(8.)).child(list))
                                    .with_priority(2),
                            ),
                    );
                }
                row.into_any_element()
            }
            MenuEntry::Item(item) => {
                let fg = if item.destructive {
                    p.get("destructive")
                } else {
                    p.get("popover-foreground")
                };
                let hover_state = state.clone();
                let click_state = state.clone();
                let entries = entries.clone();
                let close = close.clone();
                let row = div();
                let row = if compact {
                    text_xs(row).min_h(px(28.))
                } else {
                    text_sm(row)
                };
                (row.id(("item", i))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(if item.inset { 28. } else { 6. }))
                    .pr(px(if item.checked.is_some() { 32. } else { 6. }))
                    .py(px(4.))
                    .rounded(radius_md())
                    .text_color(fg)
                    .when(highlighted == Some(i) && !item.disabled, |el| {
                        el.bg(p.alpha("foreground", 10.))
                    })
                    .when(item.disabled, |el| el.opacity(0.5)))
                .when_some(item.icon.clone(), |el, name| el.child(icon(&name, 16., fg)))
                .child({
                    let side_text =
                        item.shortcut.is_some() || matches!(item.trailing, Some(Trailing::Text(_)));
                    div()
                        .flex_grow(1.)
                        .min_w_0()
                        .child(
                            // Text beside the label must widen the menu, not
                            // squeeze the label to a letter a line.
                            div()
                                .when(side_text, |el| el.truncate())
                                .child(item.label.clone()),
                        )
                        .when_some(item.subtext.clone(), |el, text| {
                            el.child(
                                text_xs(div())
                                    .text_color(p.get("muted-foreground"))
                                    .child(text),
                            )
                        })
                })
                .when_some(item.shortcut.clone(), |el, keys| {
                    el.child(if compact {
                        text_xs(div())
                            .ml_auto()
                            .font_family(crate::extras::MONO)
                            .text_color(p.get("muted-foreground"))
                            .child(keys)
                    } else {
                        text_xs(tracked(&keys, TRACKING_WIDEST_XS))
                            .ml_auto()
                            .text_color(p.get("muted-foreground"))
                    })
                })
                .when_some(item.trailing.clone(), |el, trailing| {
                    let muted = p.get("muted-foreground");
                    el.child(match trailing {
                        Trailing::Icon(name) => {
                            div().ml_auto().flex_none().child(icon(&name, 14., muted))
                        }
                        Trailing::Text(text) => text_xs(div())
                            .ml_auto()
                            .flex_none()
                            .font_features(crate::theme::text_features(&["tnum"]))
                            .text_color(muted)
                            .child(text),
                    })
                })
                .when(item.checked == Some(true), |el| {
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
                .when(!item.disabled, |el| {
                    el.on_hover(move |hovered, _, cx| {
                        if *hovered {
                            hover_state.update(cx, |s, cx| {
                                s.highlighted = Some(i);
                                // Pointing at another row closes a submenu.
                                s.sub = None;
                                cx.notify();
                            });
                        }
                    })
                    .on_click(move |_, window, cx| {
                        choose(&entries, i, &click_state, &close, false, window, cx)
                    })
                })
                .into_any_element()
            }
        };
        rows.push(row);
    }

    let key_state = state.clone();
    let leave_state = state;
    div()
        .id(id)
        .track_focus(&focus)
        .flex()
        .flex_col()
        .when_some(width, |el, w| el.w(w))
        .min_w(min_width.unwrap_or(px(if is_sub { 96. } else { 128. })))
        .when(compact && !is_sub, |el| el.relative().left(px(-4.)))
        .p(px(padding))
        .rounded(radius_lg())
        .bg(p.get("popover"))
        .text_color(p.get("popover-foreground"))
        .shadow(if is_sub {
            ring_shadow_lg(&p)
        } else {
            ring_shadow_md(&p, true)
        })
        .on_hover(move |hovered, _, cx| {
            if !*hovered {
                leave_state.update(cx, |s, cx| {
                    s.highlighted = None;
                    cx.notify();
                });
            }
        })
        .max_h(max_height)
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .on_key_down({
            let entries = entries;
            let scroll = scroll.clone();
            move |event: &KeyDownEvent, window, cx| {
                let current = key_state.read(cx).highlighted;
                match event.keystroke.key.as_str() {
                    "down" | "up" => {
                        let next = step(&entries, current, event.keystroke.key == "down");
                        if let Some(i) = next {
                            scroll.scroll_to_item(i + 1);
                        }
                        key_state.update(cx, |s, cx| {
                            s.highlighted = next;
                            cx.notify();
                        });
                    }
                    "enter" | "space" => {
                        if let Some(i) = current.filter(|&i| selectable(&entries, i)) {
                            choose(&entries, i, &key_state, &close, true, window, cx);
                        }
                    }
                    "right" => {
                        if let Some(i) = current.filter(|&i| {
                            selectable(&entries, i)
                                && matches!(entries.get(i), Some(MenuEntry::Sub(_)))
                        }) {
                            open_sub(&key_state, i, true, window, cx);
                        }
                    }
                    "left" => {
                        if let Some(back) = &back {
                            back(window, cx);
                        }
                    }
                    "escape" => close(window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }
        })
        .child(glide)
        .children(rows)
}

/// The tallest a menu gets: the window, 8px clear of each edge.
fn menu_max_height(window: &Window) -> Pixels {
    window.viewport_size().height - px(16.)
}

fn menu_focus(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone()
}

/// `dropdown-menu.tsx`: a menu below the trigger (`align=start`, 4px).
#[derive(IntoElement)]
pub struct DropdownMenu {
    id: ElementId,
    trigger: TriggerFn,
    entries: Vec<MenuEntry>,
    build: Option<BuildEntries>,
    width: Option<f32>,
    min_width: Option<f32>,
    default_open: bool,
    menubar: bool,
    align: Align,
    side: Side,
    max_height: Option<f32>,
}

impl DropdownMenu {
    pub fn new(id: impl Into<ElementId>, trigger: impl Expandable) -> Self {
        Self {
            id: id.into(),
            trigger: trigger_fn(trigger),
            entries: Vec::new(),
            build: None,
            width: Some(128.),
            min_width: None,
            default_open: false,
            menubar: false,
            align: Align::Start,
            side: Side::Bottom,
            max_height: None,
        }
    }
    /// The rows are built only while the menu is open, as in
    /// [`ContextMenu::deferred`]: for a menu on every card of a page.
    pub fn deferred(
        id: impl Into<ElementId>,
        trigger: impl Expandable,
        build: impl Fn(&mut Window, &mut App) -> Vec<MenuEntry> + 'static,
    ) -> Self {
        let mut menu = Self::new(id, trigger);
        menu.build = Some(Rc::new(build));
        menu
    }
    /// `side`: [`Side::Top`] opens the menu above the trigger. Either side
    /// flips to the other when the menu does not fit there (`Side::Left` and
    /// `Side::Right` open below).
    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }
    /// `DropdownMenuRadioGroup`: see [`radio_group`].
    pub fn radio_group(
        self,
        labels: impl IntoIterator<Item = impl Into<SharedString>>,
        selected: Option<usize>,
        on_change: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.entries(radio_group(labels, selected, on_change))
    }
    pub fn entry(mut self, entry: impl Into<MenuEntry>) -> Self {
        self.entries.push(entry.into());
        self
    }
    pub fn entries(mut self, entries: impl IntoIterator<Item = impl Into<MenuEntry>>) -> Self {
        self.entries.extend(entries.into_iter().map(Into::into));
        self
    }
    pub fn label(self, label: impl Into<SharedString>) -> Self {
        self.entry(MenuEntry::Label(label.into()))
    }
    pub fn separator(self) -> Self {
        self.entry(MenuEntry::Separator)
    }
    /// `align` on the content: which edge of the trigger the menu lines up with.
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }
    /// `max-h-* overflow-y-auto` on the content.
    pub fn max_height(mut self, height: f32) -> Self {
        self.max_height = Some(height);
        self
    }
    /// `w-*` on the content; the default is the shadcn minimum, `min-w-32`.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// `w-max` / `w-auto`: the list as wide as its widest row.
    pub fn fit(mut self) -> Self {
        self.width = None;
        self
    }
    /// `min-w-*` on the content (with [`DropdownMenu::fit`]).
    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = Some(width);
        self
    }
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }
    /// `menubar.tsx` as the title bar uses it (`AppMenuBar`): 8px below a
    /// [`MenubarTrigger`] and 4px left of it, compact rows `min-w-48`.
    pub fn menubar(mut self) -> Self {
        self.menubar = true;
        self.width = self.width.map(|w| w.max(200.));
        self
    }
}

impl RenderOnce for DropdownMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let trigger = self.trigger;
        let host = popup_host(&self.id, self.default_open, window, cx);
        if !host.read(cx).open {
            return closed_popup(self.id, host, trigger(false));
        }
        let focus = menu_focus(&self.id, window, cx);
        let entries = match &self.build {
            Some(build) => build(window, cx),
            None => self.entries,
        };
        let entries = Rc::new(entries);
        let width = self.width.map(px);
        let min_width = self.min_width.map(px);
        let id = self.id.clone();
        let compact = self.menubar;
        let max_height = self.max_height;
        let flip = flip_state(&self.id, window, cx);
        let side = self.side;
        let offset = if compact { 8. } else { 4. };
        let viewport_height = crate::scale::css(window.viewport_size().height);
        open_popup(self.id, &host, cx)
            .anchor(side_anchor(flip.top(side), self.align))
            .offset(px(offset))
            .on_position(flip.on_position(side, offset, viewport_height))
            .track_focus(&focus)
            .trigger_with(move |open, _, _| trigger(open))
            .content(move |_, window, cx| {
                flip.settle(window);
                let state = cx.entity();
                let close: Action = Rc::new(move |window, cx| {
                    state.update(cx, |s, cx| s.dismiss(window, cx));
                });
                menu_surface(
                    id,
                    MenuLayout {
                        compact,
                        min_width,
                        ..MenuLayout::new(4., width)
                    },
                    entries,
                    focus,
                    close,
                    window,
                    cx,
                )
                .when_some(max_height, |el, h| {
                    el.max_h(px(h).min(menu_max_height(window)))
                })
            })
            .into_any_element()
    }
}

/// `MenubarTrigger` in the title bar: `h-full` (32px) `px-3` (`px-2` for the later
/// menus, [`MenubarTrigger::narrow`]) `text-xs font-medium`, muted until
/// hovered or open, and `bg-muted` while its menu is open.
#[derive(IntoElement)]
pub struct MenubarTrigger {
    id: ElementId,
    label: SharedString,
    narrow: bool,
    expanded: bool,
}

impl MenubarTrigger {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            narrow: false,
            expanded: false,
        }
    }
    pub fn narrow(mut self) -> Self {
        self.narrow = true;
        self
    }
}

impl Expandable for MenubarTrigger {
    fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
}

impl RenderOnce for MenubarTrigger {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette();
        let fg = p.get("foreground");
        text_xs(div())
            .id(self.id)
            .flex()
            .items_center()
            // `h-full` of the 32px title bar (`h-8`).
            .h(px(32.))
            .px(px(if self.narrow { 8. } else { 12. }))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .text_color(if self.expanded {
                fg
            } else {
                p.get("muted-foreground")
            })
            .when(self.expanded, |el| el.bg(p.get("muted")))
            .hover(move |s| s.text_color(fg))
            // 13px text sits 1px low in GPUI.
            .child(div().relative().top(px(-1.)).child(self.label))
    }
}

/// `Menubar` (`flex gap-0.5`, the title bar's own: no border, `h-full`).
pub fn menubar(menus: impl IntoIterator<Item = AnyElement>) -> gpui::Div {
    div()
        .flex()
        .h_full()
        .items_center()
        .gap(px(2.))
        .children(menus)
}

/// `context-menu.tsx`: the same menu, opened by a right click at the pointer.
#[derive(IntoElement)]
pub struct ContextMenu {
    id: ElementId,
    child: AnyElement,
    entries: Vec<MenuEntry>,
    build: Option<BuildEntries>,
    /// See [`ContextMenu::entries_on_open`].
    on_open: Option<OnOpen>,
    /// See [`ContextMenu::keep_entries`].
    keep: bool,
    /// `None`: as wide as the widest row, at least `min-w-36`.
    width: Option<f32>,
    min_width: f32,
    fill: bool,
}

/// Builds a menu's rows when it opens ([`ContextMenu::deferred`]).
pub type BuildEntries = Rc<dyn Fn(&mut Window, &mut App) -> Vec<MenuEntry>>;
type OnOpen = Box<dyn Fn(&App) -> Vec<MenuEntry>>;

/// Where a context menu was opened, and the entries it keeps.
type Opened = (Point<Pixels>, Option<Rc<Vec<MenuEntry>>>);

#[derive(Default)]
struct ContextMenuState {
    opened: Option<Opened>,
    /// The list's, made when it first opens.
    focus: Option<FocusHandle>,
}

impl ContextMenu {
    pub fn new(id: impl Into<ElementId>, child: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            child: child.into_any_element(),
            entries: Vec::new(),
            build: None,
            on_open: None,
            keep: false,
            width: None,
            min_width: 144.,
            fill: false,
        }
    }
    /// While it is open, the menu keeps the entries it was opened with: for a
    /// trigger whose id can come to stand for something else (a table row
    /// known by its position).
    pub fn keep_entries(mut self) -> Self {
        self.keep = true;
        self
    }
    /// The trigger area fills its parent (a tile in a grid cell), as the
    /// web's `render={child}` puts the menu on the child itself.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }
    /// `DeferredContextMenu`: the rows are built only once the menu opens
    /// (`MountOnIntent trigger="contextmenu"`), so a long list of rows
    /// costs nothing until someone right-clicks one.
    pub fn deferred(
        id: impl Into<ElementId>,
        child: impl IntoElement,
        build: impl Fn(&mut Window, &mut App) -> Vec<MenuEntry> + 'static,
    ) -> Self {
        let mut menu = Self::new(id, child);
        menu.build = Some(Rc::new(build));
        menu
    }
    /// The entries are built once, on the press that opens the menu, which
    /// keeps them ([`Self::keep_entries`]); with none it does not open.
    pub(crate) fn entries_on_open(
        mut self,
        build: impl Fn(&App) -> Vec<MenuEntry> + 'static,
    ) -> Self {
        self.on_open = Some(Box::new(build));
        self
    }
    pub fn entry(mut self, entry: impl Into<MenuEntry>) -> Self {
        self.entries.push(entry.into());
        self
    }
    pub fn entries(mut self, entries: impl IntoIterator<Item = impl Into<MenuEntry>>) -> Self {
        self.entries.extend(entries.into_iter().map(Into::into));
        self
    }
    pub fn label(self, label: impl Into<SharedString>) -> Self {
        self.entry(MenuEntry::Label(label.into()))
    }
    pub fn separator(self) -> Self {
        self.entry(MenuEntry::Separator)
    }
    /// `ContextMenuRadioGroup`: see [`radio_group`].
    pub fn radio_group(
        self,
        labels: impl IntoIterator<Item = impl Into<SharedString>>,
        selected: Option<usize>,
        on_change: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.entries(radio_group(labels, selected, on_change))
    }
    /// A fixed `w-*`.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// `min-w-*` on the content (the default is `min-w-36`).
    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = width;
        self
    }
}

impl RenderOnce for ContextMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state((self.id.clone(), "at"), cx, |_, _| {
            ContextMenuState::default()
        });
        let opened = state.read(cx).opened.clone();
        let focus = state.read(cx).focus.clone();
        let entries = Rc::new(self.entries);
        let kept = self.keep.then(|| entries.clone());
        let on_open = self.on_open;
        let open = state.clone();
        // `min-w-0`: in a flex row the trigger may shrink below its
        // content, so a truncating child (a location line) still ends in `…`.
        let mut root = div()
            .min_w_0()
            .when(self.fill, |el| el.size_full())
            .child(self.child)
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                let kept = match &on_open {
                    Some(build) => {
                        let entries = build(cx);
                        if entries.is_empty() {
                            return;
                        }
                        Some(Rc::new(entries))
                    }
                    None => kept.clone(),
                };
                let focus = open.update(cx, |s, cx| {
                    s.opened = Some((event.position, kept));
                    cx.notify();
                    s.focus.get_or_insert_with(|| cx.focus_handle()).clone()
                });
                focus.focus(window, cx);
                cx.stop_propagation();
            });
        if let (Some((position, kept)), Some(focus)) = (opened, focus) {
            let close: Action = Rc::new(move |_, cx| {
                state.update(cx, |s, cx| {
                    s.opened = None;
                    cx.notify();
                });
            });
            let outside = close.clone();
            let list_id: ElementId = (self.id.clone(), "list").into();
            // The list's own state (`menu_surface` keys it the same way), to
            // tell whether a submenu is open: a press inside one lies outside
            // the list but must not close the menu.
            let list_state =
                window.use_keyed_state((list_id.clone(), "menu"), cx, |_, _| MenuState::default());
            let menu = menu_surface(
                list_id,
                MenuLayout {
                    min_width: Some(px(self.min_width)),
                    ..MenuLayout::new(4., self.width.map(px))
                },
                match &self.build {
                    Some(build) => Rc::new(build(window, cx)),
                    None => kept.unwrap_or(entries),
                },
                focus,
                close,
                window,
                cx,
            )
            .occlude()
            .on_mouse_down_out(move |_, window, cx| {
                if !sub_open(&list_state, cx) {
                    outside(window, cx);
                    return;
                }
                // The submenu sees this press after the list: one outside
                // it closes it, and then the menu too.
                let list_state = list_state.clone();
                let outside = outside.clone();
                window.defer(cx, move |window, cx| {
                    if !sub_open(&list_state, cx) {
                        outside(window, cx);
                    }
                });
            });
            root = root.child(
                deferred(
                    anchored()
                        .position(position)
                        .snap_to_window_with_margin(px(8.))
                        .child(menu),
                )
                .with_priority(1),
            );
        }
        Scoped::new(self.id, root)
    }
}

// ---------------------------------------------------------------- Select

/// `select.tsx`: the trigger, and its list laid over it so the chosen row
/// sits on the trigger (`alignItemWithTrigger`), as wide as the trigger
/// (`min-w-36`), on the menu look.
#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    options: Vec<SharedString>,
    selected: usize,
    width: f32,
    small: bool,
    fg: Option<Hsla>,
    default_open: bool,
    placeholder: Option<SharedString>,
    disabled_options: Vec<usize>,
    disabled: bool,
    on_change: Option<ChangeFn>,
    leading_icon: Option<SharedString>,
}

impl Select {
    pub fn new(
        id: impl Into<ElementId>,
        options: impl IntoIterator<Item = impl Into<SharedString>>,
        selected: usize,
        width: f32,
    ) -> Self {
        Self {
            id: id.into(),
            options: options.into_iter().map(Into::into).collect(),
            selected,
            width,
            small: false,
            fg: None,
            default_open: false,
            placeholder: None,
            disabled_options: Vec::new(),
            disabled: false,
            on_change: None,
            leading_icon: None,
        }
    }
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
    /// An icon at the start of the trigger, before the value.
    pub fn leading_icon(mut self, name: impl Into<SharedString>) -> Self {
        self.leading_icon = Some(name.into());
        self
    }
    /// `<Select disabled>`: the trigger at half opacity with the
    /// not-allowed cursor (`disabled:opacity-50 disabled:cursor-not-allowed`);
    /// it does not open, has no hover fill and is not a Tab stop.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// `SelectValue placeholder`: shown muted when `selected` is past the
    /// options (no value chosen).
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = Some(text.into());
        self
    }
    /// `SelectItem disabled`: these options (by index) are dimmed and cannot
    /// be chosen.
    pub fn disabled_options(mut self, indices: impl IntoIterator<Item = usize>) -> Self {
        self.disabled_options = indices.into_iter().collect();
        self
    }
    /// The trigger's text colour (default `foreground`).
    pub fn text_color(mut self, color: Hsla) -> Self {
        self.fg = Some(color);
        self
    }
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }
    pub fn on_change(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

const SELECT_ROW: f32 = 28.;

/// How far above the trigger's bottom the list starts, so the chosen row is
/// centred on the trigger. In a list scrolled to show a far row, that row
/// sits at the bottom of the `visible` height.
fn select_lift(trigger_h: f32, selected: Option<usize>, visible: f32) -> f32 {
    let row_top = selected.unwrap_or(0) as f32 * SELECT_ROW;
    trigger_h - (trigger_h - SELECT_ROW) / 2. + row_top.min((visible - SELECT_ROW).max(0.))
}

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let chosen = self.options.get(self.selected).cloned();
        let value = chosen.clone().or_else(|| self.placeholder.clone());
        let mut trigger = crate::components::SelectTrigger::new(
            (self.id.clone(), "trigger"),
            value.unwrap_or_default(),
            self.width,
        );
        if self.small {
            trigger = trigger.small();
        }
        if let Some(name) = self.leading_icon.clone() {
            trigger = trigger.leading_icon(name);
        }
        if chosen.is_none() && self.placeholder.is_some() {
            trigger = trigger.text_color(theme(cx).palette().get("muted-foreground"));
        } else if let Some(fg) = self.fg {
            trigger = trigger.text_color(fg);
        }
        if self.disabled {
            return trigger.disabled(true).into_any_element();
        }
        let host = popup_host(&self.id, self.default_open, window, cx);
        if !host.read(cx).open {
            return closed_popup(self.id, host, trigger.into_any_element());
        }
        let focus = menu_focus(&self.id, window, cx);
        let trigger_h = if self.small { 28. } else { 32. };
        let entries: Vec<MenuEntry> = self
            .options
            .iter()
            .enumerate()
            .map(|(i, option)| {
                let on_change = self.on_change.clone();
                MenuItem::new(option.clone())
                    .checked(i == self.selected)
                    .disabled(self.disabled_options.contains(&i))
                    .on_select(move |window, cx| {
                        if let Some(f) = &on_change {
                            f(i, window, cx);
                        }
                    })
                    .into()
            })
            .collect();
        let entries = Rc::new(entries);
        let selected = self.selected;
        let has_value = selected < self.options.len();
        let width = px(self.width.max(144.));
        let id = self.id.clone();
        // Lift the list so the chosen row is centred on the trigger (the
        // first row, with nothing chosen).
        let visible = crate::scale::css(menu_max_height(window));
        let lift = select_lift(trigger_h, has_value.then_some(selected), visible);
        open_popup(self.id, &host, cx)
            .anchor(Anchor::TopLeft)
            .offset(px(-lift))
            .track_focus(&focus)
            .trigger_with(move |_, _, _| trigger.into_any_element())
            .content(move |_, window, cx| {
                let state = cx.entity();
                let close: Action = Rc::new(move |window, cx| {
                    state.update(cx, |s, cx| s.dismiss(window, cx));
                });
                // The row's text lines up with the trigger's: trigger border
                // and `pl-2.5` against the row's `pl-1.5`.
                menu_surface(
                    id,
                    MenuLayout {
                        initial: has_value.then_some(selected),
                        ..MenuLayout::new(0., Some(width))
                    },
                    entries,
                    focus,
                    close,
                    window,
                    cx,
                )
                .ml(px(5.))
            })
            .into_any_element()
    }
}

// ---------------------------------------------------------------- Dialog

/// The `ghost` `icon-sm` close button in the dialog's corner.
/// Base UI's `initialFocus`: when the dialog `key` opens, focus moves to
/// its first Tab stop (its ring shows only after keyboard input).
pub(crate) fn focus_first_on_open(
    key: &'static str,
    handle: &DialogHandle,
    focus: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    let was_open = window.use_keyed_state(
        ElementId::NamedChild(std::sync::Arc::new(key.into()), "was-open".into()),
        cx,
        |_, _| false,
    );
    let open = handle.is_open();
    if *was_open.read(cx) == open {
        return;
    }
    was_open.update(cx, |w, _| *w = open);
    if open {
        let focus = focus.clone();
        window.on_next_frame(move |window, cx| {
            focus.focus(window, cx);
            window.focus_next(cx);
        });
    }
}

fn close_button(handle: DialogHandle, cx: &App) -> impl IntoElement {
    let t = theme(cx);
    let p = t.palette();
    let hover = if t.is_dark() {
        p.alpha("muted", 50.)
    } else {
        p.get("muted")
    };
    div()
        .id("dialog-close")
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
        .on_click(move |_, window, cx| handle.close(window, cx))
}

/// `dialog.tsx` / `alert-dialog.tsx` content: `bg-popover rounded-xl p-4
/// gap-4 text-sm ring-1 sm:max-w-sm`, 1rem below the window's centre, on a
/// `bg-black/40` backdrop (the app's overlay). Closes on Escape and a press
/// on the backdrop.
#[derive(IntoElement)]
pub struct Dialog {
    handle: DialogHandle,
    title: SharedString,
    description: Option<SharedString>,
    body: Option<AnyElement>,
    footer: Vec<AnyElement>,
    alert: bool,
}

impl Dialog {
    pub fn new(handle: &DialogHandle, title: impl Into<SharedString>) -> Self {
        Self {
            handle: handle.clone(),
            title: title.into(),
            description: None,
            body: None,
            footer: Vec::new(),
            alert: false,
        }
    }
    /// An alert dialog: no close button, and only the footer closes it.
    pub fn alert(handle: &DialogHandle, title: impl Into<SharedString>) -> Self {
        Self {
            alert: true,
            ..Self::new(handle, title)
        }
    }
    pub fn description(mut self, text: impl Into<SharedString>) -> Self {
        self.description = Some(text.into());
        self
    }
    pub fn body(mut self, body: impl IntoElement) -> Self {
        self.body = Some(body.into_any_element());
        self
    }
    /// Footer buttons, in reading order (they sit on the right).
    pub fn footer(mut self, button: impl IntoElement) -> Self {
        self.footer.push(button.into_any_element());
        self
    }
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state("kit-dialog-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        focus_first_on_open("kit-dialog", &self.handle, &focus, window, cx);
        let p = theme(cx).palette().clone();
        let radius = radius_xl();
        let header = div()
            .flex()
            .flex_col()
            .gap(px(if self.alert { 6. } else { 8. }))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .line_height(px(if self.alert {
                        text::BASE_LINE
                    } else {
                        text::BASE
                    }))
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.title),
            )
            .when_some(self.description, |el, text| {
                // A text that could outgrow the window scrolls, so that the
                // buttons under it stay on screen.
                let long = text.len() > 600 || text.lines().count() > 10;
                let text = div().text_color(p.get("muted-foreground")).child(text);
                if long {
                    let max = (crate::scale::css(window.viewport_size().height) - 320.).max(96.);
                    el.child(
                        crate::layout::ScrollArea::new("kit-dialog-description")
                            .max_h(px(max))
                            .child(text.pr(px(12.))),
                    )
                } else {
                    el.child(text)
                }
            });
        let footer = (!self.footer.is_empty()).then(|| {
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .mx(px(-16.))
                .mb(px(-16.))
                .p(px(16.))
                .border_t_1()
                .border_color(p.get("border"))
                .bg(p.alpha("muted", 50.))
                .rounded_b(radius)
                .children(self.footer)
        });
        let surface = text_sm(
            div()
                .id("dialog-popup")
                .occlude()
                .relative()
                .flex()
                .flex_col()
                .gap(px(16.))
                .w(px(384.))
                .p(px(16.))
                .rounded(radius)
                .bg(p.get("popover"))
                .text_color(p.get("popover-foreground"))
                .shadow(ring_shadow_md(&p, false)),
        )
        .child(header)
        .children(self.body)
        .children(footer)
        .when(!self.alert, |el| {
            el.child(close_button(self.handle.clone(), cx))
        });

        gpui_base::Dialog::new(cx)
            .handle(self.handle)
            .focus_handle(focus)
            .close_on_backdrop_press(!self.alert)
            // `.vrcx-0-app-overlay`: below the 2rem title bar.
            .backdrop(
                div()
                    .absolute()
                    .top(px(32.))
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .bg(black(0.4)),
            )
            .popup(surface)
            .pt(px(32.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_select_lifts_by_where_its_chosen_row_shows() {
        assert_eq!(select_lift(32., None, 600.), 30.);
        assert_eq!(select_lift(32., Some(3), 600.), 30. + 84.);
        // Past the window: the row is at the bottom of the scrolled list.
        assert_eq!(select_lift(32., Some(59), 600.), 30. + 572.);
    }

    #[test]
    fn menus_flip_to_the_side_with_room() {
        // Fits on the preferred side: stays.
        assert!(!choose_top(false, 500., 300., 200.));
        assert!(choose_top(true, 300., 500., 200.));
        // Does not fit below, fits above: flips.
        assert!(choose_top(false, 400., 100., 200.));
        // Does not fit above, fits below: flips.
        assert!(!choose_top(true, 100., 400., 200.));
        // Fits nowhere: the side with more room.
        assert!(choose_top(false, 150., 100., 200.));
        assert!(!choose_top(true, 100., 150., 200.));
        assert_eq!(side_anchor(true, Align::Start), Anchor::BottomLeft);
        assert_eq!(side_anchor(false, Align::End), Anchor::TopRight);
    }

    #[test]
    fn radio_groups_check_the_selected_row() {
        let entries = radio_group(["a", "b", "c"], Some(1), |_, _, _| {});
        let checked: Vec<_> = entries
            .iter()
            .map(|e| matches!(e, MenuEntry::Item(i) if i.checked == Some(true)))
            .collect();
        assert_eq!(checked, [false, true, false]);
    }

    fn menu() -> Vec<MenuEntry> {
        vec![
            MenuEntry::Label("Friend".into()),
            MenuItem::new("View profile").into(),
            MenuItem::new("Join").disabled(true).into(),
            MenuEntry::Separator,
            MenuItem::new("Unfriend").into(),
        ]
    }

    #[test]
    fn arrow_keys_skip_labels_separators_and_disabled_rows() {
        let entries = menu();
        assert_eq!(step(&entries, None, true), Some(1));
        assert_eq!(step(&entries, Some(1), true), Some(4));
        assert_eq!(step(&entries, Some(4), true), Some(1), "wraps to the top");
        assert_eq!(step(&entries, None, false), Some(4));
        assert_eq!(
            step(&entries, Some(1), false),
            Some(4),
            "wraps to the bottom"
        );
    }

    #[test]
    fn a_menu_with_nothing_to_choose_keeps_no_highlight() {
        let entries = vec![MenuEntry::Label("Empty".into()), MenuEntry::Separator];
        assert_eq!(step(&entries, None, true), None);
        assert_eq!(step(&[], None, true), None);
    }
}

#[cfg(test)]
mod interaction_tests {
    use std::cell::RefCell;

    use gpui::{
        Context, EntityId, Modifiers, MouseDownEvent, Render, TestAppContext, VisualTestContext,
    };

    use super::*;
    use crate::components::Button;
    use crate::theme::Mode;

    type Log = Rc<RefCell<Vec<String>>>;

    /// Rows known by their position, each with a menu that names its row,
    /// and a disabled button inside a clickable card.
    struct Page {
        rows: Vec<&'static str>,
        log: Log,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let rows = self.rows.iter().enumerate().map(|(index, name)| {
                let log = self.log.clone();
                let name = *name;
                ContextMenu::new(
                    ("menu", index),
                    div()
                        .debug_selector(|| format!("row-{index}"))
                        .w(gpui::px(300.))
                        .h(gpui::px(30.)),
                )
                .width(200.)
                .entry(MenuItem::new("Pick").on_select(move |_, _| {
                    log.borrow_mut().push(name.into());
                }))
                .keep_entries()
            });
            let log = self.log.clone();
            div().size_full().children(rows).child(
                div()
                    .id("card")
                    .on_click(move |_, _, _| log.borrow_mut().push("card".into()))
                    .child(
                        div().debug_selector(|| "disabled".into()).child(
                            Button::new("disabled", "Disabled")
                                .disabled(true)
                                .on_click(|_, _, _| {}),
                        ),
                    ),
            )
        }
    }

    /// A menu trigger with state of its own, noting it and whether it is
    /// drawn open.
    #[derive(IntoElement)]
    struct Probe {
        seen: Rc<RefCell<Vec<(bool, EntityId)>>>,
        expanded: bool,
    }

    impl Expandable for Probe {
        fn expanded(mut self, expanded: bool) -> Self {
            self.expanded = expanded;
            self
        }
    }

    impl RenderOnce for Probe {
        fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
            let state = window.use_keyed_state("probe", cx, |_, _| ());
            self.seen
                .borrow_mut()
                .push((self.expanded, state.entity_id()));
            div().size(gpui::px(40.))
        }
    }

    struct Dropdown {
        seen: Rc<RefCell<Vec<(bool, EntityId)>>>,
        built: Rc<Cell<usize>>,
        log: Log,
    }

    impl Render for Dropdown {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let (built, log) = (self.built.clone(), self.log.clone());
            let trigger = Probe {
                seen: self.seen.clone(),
                expanded: false,
            };
            div().size_full().child(
                DropdownMenu::deferred("dropdown", trigger, move |_, _| {
                    built.set(built.get() + 1);
                    let log = log.clone();
                    vec![MenuItem::new("Pick")
                        .on_select(move |_, _| log.borrow_mut().push("pick".into()))
                        .into()]
                })
                .width(200.),
            )
        }
    }

    fn frame(cx: &mut VisualTestContext) {
        for _ in 0..2 {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        }
    }

    fn page(cx: &mut TestAppContext) -> (Entity<Page>, Log, &mut VisualTestContext) {
        cx.update(|cx| crate::init(Mode::Dark, cx));
        let log = Log::default();
        let rows = log.clone();
        let (page, cx) = cx.add_window_view(move |_, _| Page {
            rows: vec!["first", "second"],
            log: rows,
        });
        frame(cx);
        (page, log, cx)
    }

    #[gpui::test]
    fn an_open_menu_stays_with_the_row_it_was_opened_on(cx: &mut TestAppContext) {
        let (page, log, cx) = page(cx);
        let at = cx.debug_bounds("row-0").expect("row drawn").center();
        cx.simulate_event(MouseDownEvent {
            position: at,
            button: MouseButton::Right,
            click_count: 1,
            ..Default::default()
        });
        frame(cx);
        page.update(cx, |page, cx| {
            page.rows.insert(0, "new");
            cx.notify();
        });
        frame(cx);
        cx.simulate_click(at + point(px(20.), px(18.)), Modifiers::default());
        frame(cx);
        assert_eq!(*log.borrow(), ["first"]);
    }

    #[gpui::test]
    fn a_dropdown_builds_its_rows_when_open_and_keeps_its_trigger(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(Mode::Dark, cx));
        let (page, cx) = cx.add_window_view(|_, _| Dropdown {
            seen: Rc::default(),
            built: Rc::default(),
            log: Log::default(),
        });
        frame(cx);
        let (seen, built, log) = page.read_with(cx, |page, _| {
            (page.seen.clone(), page.built.clone(), page.log.clone())
        });
        assert_eq!(built.get(), 0);
        let trigger = point(gpui::px(20.), gpui::px(20.));
        cx.simulate_click(trigger, Modifiers::default());
        frame(cx);
        assert!(built.get() > 0);
        assert!(seen.borrow().last().is_some_and(|(open, _)| *open));

        // Pressing the trigger again closes it.
        cx.simulate_click(trigger, Modifiers::default());
        frame(cx);
        assert!(seen.borrow().last().is_some_and(|(open, _)| !*open));
        assert!(log.borrow().is_empty());

        // The first row, under the trigger.
        cx.simulate_click(trigger, Modifiers::default());
        frame(cx);
        cx.simulate_click(point(gpui::px(40.), gpui::px(62.)), Modifiers::default());
        frame(cx);
        assert_eq!(*log.borrow(), ["pick"]);
        assert!(seen.borrow().last().is_some_and(|(open, _)| !*open));

        let seen = seen.borrow();
        assert!(
            seen.iter().all(|(_, state)| *state == seen[0].1),
            "the trigger's state survives opening and closing"
        );
    }

    #[gpui::test]
    fn a_disabled_button_does_not_click_what_is_behind_it(cx: &mut TestAppContext) {
        let (_, log, cx) = page(cx);
        let at = cx.debug_bounds("disabled").expect("button drawn");
        cx.simulate_click(at.origin + point(px(12.), px(12.)), Modifiers::default());
        frame(cx);
        assert!(log.borrow().is_empty(), "{:?}", log.borrow());
    }
}
