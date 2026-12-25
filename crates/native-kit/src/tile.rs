//! Tiles: `TileShell` (`components/tile/TileShell.tsx`), the bordered card
//! every grid of favorites, avatars, groups and media is made of;
//! `SelectableTile` (`SelectableTile.tsx`), a pickable image tile; and
//! `DialogErrorState`, a dialog's destructive alert.
//!
//! The web's tiles ease their colours (`--motion-fast`) and selectable
//! tiles press to 97% (`active:scale-[0.97]`). GPUI has no transitions or
//! transforms on boxes, so a [`TileMotion`] per tile eases both by hand:
//! the colours are blended each frame, and the press shrinks the tile
//! inside a wrapper that keeps its measured size (no layout shift, like a
//! transform).

use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::scale::px;
use gpui::{
    canvas, div, img, linear_color_stop, linear_gradient, prelude::*, AnyElement, App, Bounds,
    BoxShadow, Div, ElementId, FontWeight, Hsla, ImageSource, Interactivity, ObjectFit, Pixels,
    Rgba, SharedString, Stateful, StyleRefinement, Window,
};

use crate::components::{
    focus_for, icon, spinner_sized, tab_stop_with, text_sm, text_xs, Activate, Ring,
};
use crate::images::{image_state, ImageState};
use crate::overlay::Tooltip;
use crate::scoped::Scoped;
use crate::theme::{radius_lg, radius_xl, theme};

fn black(alpha: f32) -> Hsla {
    gpui::hsla(0., 0., 0., alpha)
}

/// `rounded-object`: `--object-radius`, the `xl` radius.
pub fn object_radius() -> gpui::Pixels {
    radius_xl()
}

/// A ring outside a box's border, drawn as a frame around it: `width` wide,
/// for a box with a 1px border and corners of `radius`.
fn outer_ring(color: Hsla, width: f32, radius: gpui::Pixels) -> Div {
    let reach = 1. + width;
    div()
        .absolute()
        .top(px(-reach + 1.))
        .left(px(-reach + 1.))
        .right(px(-reach + 1.))
        .bottom(px(-reach + 1.))
        .rounded(radius + px(width))
        .border(px(width))
        .border_color(color)
}

/// `--motion-fast`: the shell's colour transition.
const COLOR_EASE: Duration = Duration::from_millis(120);
/// `duration-150`: the press and the preview surface's tint.
const PRESS_EASE: Duration = Duration::from_millis(150);
/// `active:scale-[0.97]`.
const PRESS_SCALE: f32 = 0.97;

/// One eased level between 0 and 1 heading for `on`.
#[derive(Clone, Copy)]
struct Level {
    on: bool,
    since: Instant,
    from: f32,
}

impl Level {
    fn new() -> Self {
        Self {
            on: false,
            since: Instant::now(),
            from: 0.,
        }
    }
    /// The level now and whether it is still moving.
    fn at(&self, duration: Duration) -> (f32, bool) {
        let t = (self.since.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.);
        let target = if self.on { 1. } else { 0. };
        let eased = crate::data_table::cubic_bezier((0.23, 1., 0.32, 1.), t);
        (self.from + (target - self.from) * eased, t < 1.)
    }
    /// Heads for `on` from wherever the level is now.
    fn set(&mut self, on: bool, duration: Duration) {
        if self.on != on {
            self.from = self.at(duration).0;
            self.on = on;
            self.since = Instant::now();
        }
    }
}

/// A tile's hover and press, eased (`transition-[background-color,
/// border-color]`, `active:scale`), and its last measured bounds.
#[derive(Clone, Copy)]
pub struct TileMotion {
    hover: Level,
    press: Level,
    bounds: Bounds<Pixels>,
}

impl TileMotion {
    fn new() -> Self {
        Self {
            hover: Level::new(),
            press: Level::new(),
            bounds: Bounds::default(),
        }
    }
}

fn motion_state(id: &ElementId, window: &mut Window, cx: &mut App) -> gpui::Entity<TileMotion> {
    window.use_keyed_state((id.clone(), "motion"), cx, |_, _| TileMotion::new())
}

/// How far tile `id`'s hover has eased in over `duration` (0 to 1),
/// asking for the next frame while it moves.
pub fn tile_hover_level(
    id: &ElementId,
    duration: Duration,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let (level, moving) = motion_state(id, window, cx).read(cx).hover.at(duration);
    if moving {
        window.request_animation_frame();
    }
    level
}

/// `a` to `b` at `t`, as CSS transitions blend colours (premultiplied sRGB).
pub fn blend(a: Hsla, b: Hsla, t: f32) -> Hsla {
    if t <= 0. {
        return a;
    }
    if t >= 1. {
        return b;
    }
    let (x, y): (Rgba, Rgba) = (a.into(), b.into());
    let alpha = x.a + (y.a - x.a) * t;
    let channel = |p: f32, q: f32| {
        if alpha <= 0. {
            0.
        } else {
            ((p * x.a) + ((q * y.a) - (p * x.a)) * t) / alpha
        }
    };
    Rgba {
        r: channel(x.r, y.r),
        g: channel(x.g, y.g),
        b: channel(x.b, y.b),
        a: alpha,
    }
    .into()
}

/// `TileShell`: `rounded-object border bg-object-surface`, the hover
/// border and surface, `overflow-hidden`; selected, the selected border and
/// surface with a 2px ring of the selected border's colour. Style and fill
/// it like a `div`; [`on_activate`](Self::on_activate) makes it a button
/// (a Tab stop with a 2px `currentColor` ring when focused from the
/// keyboard, Enter and Space pressing it).
///
/// The ring is drawn around the tile rather than as its box shadow, which
/// would show through the translucent selected surface; so the tile sits
/// in a `relative` wrapper as wide and tall as its parent allows
/// (`w-full h-full`), and the styles given here apply to the tile inside.
#[derive(IntoElement)]
pub struct TileShell {
    id: ElementId,
    selected: bool,
    inert: bool,
    press: bool,
    tile: Stateful<Div>,
    on_activate: Option<Activate>,
    /// Border and surface, at rest and hovered.
    colors: [Hsla; 4],
}

impl TileShell {
    pub fn new(id: impl Into<ElementId>, selected: bool, cx: &App) -> Self {
        let id: ElementId = id.into();
        let p = theme(cx).palette();
        let (border, surface, hover_border, hover_surface) = if selected {
            let b = p.get("object-selected-border");
            let s = p.get("object-selected-surface");
            (b, s, b, s)
        } else {
            (
                p.get("object-border"),
                p.get("object-surface"),
                p.get("object-border-hover"),
                // Translucent: `hover:bg-*` replaces the surface, so the
                // page shows through.
                p.get("object-surface-hover"),
            )
        };
        let tile = div()
            .id((id.clone(), "tile"))
            .relative()
            .min_w_0()
            .size_full()
            .overflow_hidden()
            .rounded(object_radius())
            .border_1()
            .border_color(border)
            .bg(surface);
        Self {
            id,
            selected,
            inert: false,
            press: false,
            tile,
            on_activate: None,
            colors: [border, surface, hover_border, hover_surface],
        }
    }
    /// `TILE_MOTION`'s `active:scale-[0.97]`: the tile shrinks while
    /// pressed (not when inert).
    pub fn press(mut self) -> Self {
        self.press = true;
        self
    }
    /// A button tile: clicks, Enter and Space run `f`.
    pub fn on_activate(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_activate = Some(Rc::new(f));
        self
    }
    /// `aria-disabled`: still focusable, but pressing does nothing and the
    /// pointer shows `not-allowed`.
    pub fn inert(mut self, inert: bool) -> Self {
        self.inert = inert;
        self
    }
}

impl Styled for TileShell {
    fn style(&mut self) -> &mut StyleRefinement {
        self.tile.style()
    }
}

impl ParentElement for TileShell {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.tile.extend(elements);
    }
}

impl InteractiveElement for TileShell {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.tile.interactivity()
    }
}

impl StatefulInteractiveElement for TileShell {}

impl RenderOnce for TileShell {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let shell = self;
        let p = theme(cx).palette().clone();
        let radius = object_radius();
        let motion = motion_state(&shell.id, window, cx);
        let now = *motion.read(cx);
        let (hover, hover_moving) = now.hover.at(COLOR_EASE);
        let (press, press_moving) = now.press.at(PRESS_EASE);
        if hover_moving || press_moving {
            window.request_animation_frame();
        }
        let [border, surface, hover_border, hover_surface] = shell.colors;
        let mut tile = shell.tile;
        if hover > 0. {
            tile = tile
                .border_color(blend(border, hover_border, hover))
                .bg(blend(surface, hover_surface, hover));
        }
        tile = tile.on_hover({
            let motion = motion.clone();
            move |hovered, _, cx| {
                motion.update(cx, |m, cx| {
                    m.hover.set(*hovered, COLOR_EASE);
                    cx.notify();
                })
            }
        });
        let pressable = shell.press && !shell.inert && shell.on_activate.is_some();
        if pressable {
            let down = motion.clone();
            let up = motion.clone();
            let up_out = motion.clone();
            let release = |m: &gpui::Entity<TileMotion>, cx: &mut App| {
                m.update(cx, |m, cx| {
                    if m.press.on {
                        m.press.set(false, PRESS_EASE);
                        cx.notify();
                    }
                })
            };
            tile = tile
                .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                    down.update(cx, |m, cx| {
                        m.press.set(true, PRESS_EASE);
                        cx.notify();
                    })
                })
                .on_mouse_up(gpui::MouseButton::Left, move |_, _, cx| release(&up, cx))
                .on_mouse_up_out(gpui::MouseButton::Left, move |_, _, cx| {
                    release(&up_out, cx)
                });
        }
        let mut focused = false;
        if let Some(on_activate) = shell.on_activate {
            let key: ElementId = (shell.id.clone(), "focus").into();
            let inert = shell.inert;
            let activate: Option<Activate> = (!inert).then(|| on_activate.clone());
            tile = if inert {
                tile.cursor_not_allowed()
            } else {
                tile.cursor_pointer()
                    .on_click(move |_, w, cx| on_activate(w, cx))
            };
            // `focus-visible:ring-2` in `currentColor`; drawn by the
            // wrapper below, so the tab stop draws none of its own.
            let focus = focus_for(&key, window, cx);
            focused = focus.is_focused(window) && window.last_input_was_keyboard();
            tile = tab_stop_with(
                tile,
                focus,
                Ring::Inset(gpui::transparent_black()),
                radius,
                activate,
                window,
            );
        }
        let ring = if shell.selected {
            Some(p.get("object-selected-border"))
        } else if focused {
            Some(p.get("foreground"))
        } else {
            None
        };
        // The press: the tile and its ring shrink about the centre inside
        // a wrapper kept at the measured size, as a transform would.
        let inset = (1. - PRESS_SCALE) / 2. * press;
        let size = now.bounds.size;
        let squeezed = inset > 0. && size.width > px(0.);
        // Only a press needs the size.
        let measure = (pressable || press > 0.).then(|| {
            canvas(
                move |bounds, _, cx| {
                    if motion.read(cx).bounds != bounds {
                        motion.update(cx, |m, _| m.bounds = bounds);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full()
        });
        let body = div()
            .relative()
            .min_w_0()
            .size_full()
            .when(squeezed, |el| {
                let (dx, dy) = (size.width * inset, size.height * inset);
                el.mx(dx)
                    .my(dy)
                    .w(size.width - dx * 2.)
                    .h(size.height - dy * 2.)
            })
            .child(tile)
            .children(ring.map(|color| outer_ring(color, 2., radius)));
        let root = div()
            .relative()
            .min_w_0()
            .size_full()
            .when(squeezed, |el| el.w(size.width).h(size.height))
            .children(measure)
            .child(body);
        Scoped::new(shell.id, root)
    }
}

/// `TILE_SURFACE`: the preview area, `bg-muted/40`, easing to `/55` while
/// the tile is hovered (`hover` is that ease, 0 to 1), centring its content.
fn tile_surface(hover: f32, p: &crate::Palette) -> Div {
    // GPUI's `overflow_hidden` clips to the tile's box, not its rounded
    // corners, so the surface rounds itself inside the 1px border.
    div()
        .flex()
        .size_full()
        .rounded(object_radius() - px(1.))
        .items_center()
        .justify_center()
        .overflow_hidden()
        .bg(blend(p.alpha("muted", 40.), p.alpha("muted", 55.), hover))
        .text_color(p.get("muted-foreground"))
}

/// `TileLockOverlay`: a white lock on a dark disc in the middle of a tile.
pub fn tile_lock_overlay() -> Div {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .flex()
                .size(px(36.))
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(black(0.65))
                .shadow(vec![shadow_sm()])
                .child(icon("lock", 16., gpui::white())),
        )
}

fn shadow_sm() -> BoxShadow {
    BoxShadow {
        color: black(0.1),
        offset: gpui::point(px(0.), px(1.)),
        blur_radius: crate::theme::css_blur(3.),
        spread_radius: px(0.),
        inset: false,
    }
}

/// `TILE_LABEL`: the name over the bottom of a tile, white on a gradient
/// up from `black/85` through `black/45` to clear.
pub fn tile_label(label: impl Into<SharedString>) -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .child(
            // `via-black/45`: two gradients meeting halfway up.
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .child(div().flex_1().bg(linear_gradient(
                    0.,
                    linear_color_stop(black(0.45), 0.),
                    linear_color_stop(black(0.), 1.),
                )))
                .child(
                    div()
                        .flex_1()
                        .rounded_b(object_radius() - px(1.))
                        .bg(linear_gradient(
                            0.,
                            linear_color_stop(black(0.85), 0.),
                            linear_color_stop(black(0.45), 1.),
                        )),
                ),
        )
        .child(
            text_xs(div())
                .relative()
                .truncate()
                .px(px(8.))
                .pt(px(24.))
                .pb(px(6.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(gpui::white())
                .child(label.into()),
        )
}

/// `TILE_BADGE`: amber `text-[10px]` text on a dark chip at the top left.
pub fn tile_badge(text: impl Into<SharedString>) -> Div {
    div()
        .absolute()
        .top(px(6.))
        .left(px(6.))
        .flex()
        .items_center()
        .gap(px(4.))
        .px(px(6.))
        .py(px(2.))
        .rounded(px(6.))
        .bg(black(0.7))
        .text_size(px(10.))
        .line_height(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        // Tailwind's `amber-300`.
        .text_color(gpui::rgb(0xffd230))
        .child(text.into())
}

/// `TILE_CHECK` at `TILE_CHECK_ANCHOR`: a `size-5` primary disc with a
/// check, ringed in the page colour, at the top right.
pub fn tile_check(cx: &App) -> Div {
    let p = theme(cx).palette();
    div()
        .absolute()
        .top(px(6.))
        .right(px(6.))
        .flex()
        .size(px(20.))
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(p.get("primary"))
        .shadow(vec![
            BoxShadow {
                color: p.get("background"),
                offset: gpui::point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(2.),
                inset: false,
            },
            shadow_sm(),
        ])
        .child(icon("check", 12., p.get("primary-foreground")))
}

/// `TILE_BUSY_OVERLAY`: a spinner over the tile on `bg-background/55`.
pub fn tile_busy_overlay(id: impl Into<ElementId>, cx: &App) -> Div {
    let p = theme(cx).palette();
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(object_radius() - px(1.))
        .bg(p.alpha("background", 55.))
        .child(spinner_sized(id, 20., p.get("foreground")))
}

/// What a [`SelectableTile`] previews.
pub enum TilePreview {
    /// `icon`: a `size-6` icon.
    Icon(SharedString),
    /// `imageUrl`: the image, contained (`max-h-full max-w-full
    /// object-contain`) unless [`SelectableTile::cover`], the image icon
    /// until it loads or if it fails.
    Image(SharedString),
    /// Neither: the image icon (`fallbackIcon`), or nothing.
    Empty { fallback_icon: bool },
}

/// `SelectableTile`: a pickable preview (an avatar's image, a theme, a
/// sticker) as a ghost button tile, square unless given an aspect ratio.
/// The current one is selected with a check badge; a locked one is dimmed
/// (and greyed: the image fully, as GPUI has no partial grayscale), with a
/// lock when `show_lock_icon`; a busy one shows a spinner; an inert one
/// ignores presses. Its tooltip is `label — hint`, or `label` when the
/// label is not shown.
#[derive(IntoElement)]
pub struct SelectableTile {
    id: ElementId,
    label: SharedString,
    show_label: bool,
    hint: Option<SharedString>,
    badge: Option<SharedString>,
    preview: TilePreview,
    cover: bool,
    aspect: f32,
    current: bool,
    locked: bool,
    show_lock_icon: bool,
    busy: bool,
    inert: bool,
    surface: Option<Box<dyn FnOnce(Div) -> Div>>,
    on_click: Option<Activate>,
}

impl SelectableTile {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        preview: TilePreview,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            show_label: false,
            hint: None,
            badge: None,
            preview,
            cover: false,
            aspect: 1.,
            current: false,
            locked: false,
            show_lock_icon: false,
            busy: false,
            inert: false,
            surface: None,
            on_click: None,
        }
    }
    pub fn show_label(mut self, show: bool) -> Self {
        self.show_label = show;
        self
    }
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into()).filter(|h: &SharedString| !h.is_empty());
        self
    }
    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into()).filter(|b: &SharedString| !b.is_empty());
        self
    }
    /// `imageClassName="size-full object-cover"`.
    pub fn cover(mut self) -> Self {
        self.cover = true;
        self
    }
    /// `aspectClassName`: width over height (`aspect-square` is 1).
    pub fn aspect(mut self, ratio: f32) -> Self {
        self.aspect = ratio;
        self
    }
    /// `isCurrent`.
    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }
    pub fn locked(mut self, locked: bool, show_lock_icon: bool) -> Self {
        self.locked = locked;
        self.show_lock_icon = show_lock_icon;
        self
    }
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }
    pub fn inert(mut self, inert: bool) -> Self {
        self.inert = inert;
        self
    }
    /// `surfaceClassName` / `previewStyle`: restyle the preview area.
    pub fn surface(mut self, f: impl FnOnce(Div) -> Div + 'static) -> Self {
        self.surface = Some(Box::new(f));
        self
    }
    pub fn on_click(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }

    /// The tooltip text, or none.
    pub fn tooltip_text(&self) -> Option<SharedString> {
        match &self.hint {
            Some(hint) => Some(format!("{} \u{2014} {hint}", self.label).into()),
            None if self.show_label => None,
            None => Some(self.label.clone()),
        }
    }
}

impl RenderOnce for SelectableTile {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tile = self;
        let p = theme(cx).palette().clone();
        let tooltip = tile.tooltip_text();
        let muted = p.get("muted-foreground");
        let image_icon = || icon("image", 24., muted).into_any_element();
        let preview = match tile.preview {
            TilePreview::Icon(name) => Some(icon(&name, 24., muted).into_any_element()),
            TilePreview::Image(src) => Some(match image_state(&src, window, cx) {
                ImageState::Ready(image, opacity) => {
                    let cover = tile.cover;
                    let layer = move |gray: bool| {
                        let fit = if cover {
                            ObjectFit::Cover
                        } else {
                            ObjectFit::Contain
                        };
                        img(ImageSource::Render(image.clone()))
                            .size_full()
                            .object_fit(fit)
                            .rounded(object_radius() - px(1.))
                            .grayscale(gray)
                    };
                    // `grayscale-[0.6]`: the grey copy at 60% over the
                    // colour one is the same blend CSS makes.
                    div()
                        .relative()
                        .size_full()
                        .opacity(opacity)
                        .child(layer(false))
                        .when(tile.locked, |el| {
                            el.child(div().absolute().inset_0().opacity(0.6).child(layer(true)))
                        })
                        .into_any_element()
                }
                ImageState::Loading => div().into_any_element(),
                ImageState::Failed => image_icon(),
            }),
            TilePreview::Empty { fallback_icon } => fallback_icon.then(image_icon),
        };
        let hover = tile_hover_level(&tile.id, PRESS_EASE, window, cx);
        let mut surface = tile_surface(hover, &p).children(preview);
        if let Some(f) = tile.surface {
            surface = f(surface);
        }
        let mut shell = TileShell::new(tile.id.clone(), tile.current, cx)
            .press()
            .w_full()
            .h_auto()
            .aspect_ratio(tile.aspect)
            .when(tile.locked, |el| el.opacity(0.7))
            .inert(tile.inert)
            .child(surface)
            .when(tile.locked && tile.show_lock_icon, |el| {
                el.child(tile_lock_overlay())
            })
            .when(tile.show_label, |el| {
                el.child(tile_label(tile.label.clone()))
            })
            .when_some(tile.badge, |el, badge| el.child(tile_badge(badge)))
            .when(tile.current, |el| el.child(tile_check(cx)))
            .when(tile.busy, |el| {
                el.child(tile_busy_overlay((tile.id.clone(), "busy"), cx))
            });
        // A ghost button: transparent until hovered (its `hover:bg-muted`
        // is replaced by the tile's own surfaces).
        if let Some(on_click) = tile.on_click {
            shell = shell.on_activate(move |w, cx| on_click(w, cx));
        }
        let shell = text_sm(div()).w_full().child(shell);
        match tooltip {
            Some(text) => Tooltip::new((tile.id, "tip"), shell, text).into_any_element(),
            None => shell.into_any_element(),
        }
    }
}

/// `DialogErrorState`: a dialog's error as a destructive alert, its text in
/// `destructive/90`.
pub fn dialog_error_state(text: impl Into<SharedString>, cx: &App) -> Div {
    let p = theme(cx).palette();
    text_sm(div())
        .w_full()
        .px(px(10.))
        .py(px(8.))
        .rounded(radius_lg())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("card"))
        .text_color(p.get("destructive/90"))
        .child(text.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_meets_both_ends_and_respects_alpha() {
        let a = gpui::hsla(0., 0., 0., 1.);
        let b = gpui::hsla(0., 0., 1., 0.5);
        assert_eq!(blend(a, b, 0.), a);
        assert_eq!(blend(a, b, 1.), b);
        let mid: Rgba = blend(a, b, 0.5).into();
        assert!((mid.a - 0.75).abs() < 1e-4);
        // Premultiplied: the half-transparent white weighs less.
        assert!((mid.r - 0.25 / 0.75).abs() < 1e-3);
    }

    #[test]
    fn level_eases_from_where_it_was() {
        let mut level = Level::new();
        assert_eq!(level.at(COLOR_EASE).0, 0.);
        level.set(true, COLOR_EASE);
        level.since -= COLOR_EASE * 2;
        assert_eq!(level.at(COLOR_EASE), (1., false));
        level.set(false, COLOR_EASE);
        assert!(level.at(COLOR_EASE).0 > 0.99);
    }

    #[test]
    fn tooltip_names_the_tile_unless_its_label_shows() {
        let tile = SelectableTile::new(
            "t",
            "Red",
            TilePreview::Empty {
                fallback_icon: true,
            },
        );
        assert_eq!(tile.tooltip_text().as_deref(), Some("Red"));
        let shown = SelectableTile::new(
            "t",
            "Red",
            TilePreview::Empty {
                fallback_icon: true,
            },
        )
        .show_label(true);
        assert_eq!(shown.tooltip_text(), None);
        let hinted = shown.hint("Locked");
        assert_eq!(
            hinted.tooltip_text().as_deref(),
            Some("Red \u{2014} Locked")
        );
    }
}
