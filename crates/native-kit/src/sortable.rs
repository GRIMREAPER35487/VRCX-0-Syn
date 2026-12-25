//! Drag-and-drop reordering, as the app uses `@dnd-kit` (group roles, the
//! custom nav and side panel tab editors, favorites groups and items, feed
//! columns, my groups, chatbox pages, the tools page): a `DndContext` with a
//! `SortableContext` ([`SortableArea`]), its items ([`SortableItem`], with an
//! optional [`DragHandle`]), plain draggables ([`Draggable`]) and drop targets
//! ([`Droppable`]).
//!
//! What it does, after `@dnd-kit/core` and `@dnd-kit/sortable`:
//!
//! - a pointer press starts a drag once it has moved [`SortableState::distance`]
//!   (the app's `activationConstraint`, 4 or 6px); the click that ends a drag
//!   is swallowed, so a dragged row is not also opened;
//! - Space or Enter on a focused handle picks the item up; the arrow keys move
//!   it to the next item that way (`sortableKeyboardCoordinates`), Space, Enter
//!   or Tab drop it and Escape puts it back (Escape cancels a pointer drag
//!   too, as does resizing the window);
//! - the item under the drag is the droppable whose centre is closest to the
//!   dragged item's (`closestCenter`);
//! - the other items make room by `verticalListSortingStrategy`,
//!   `horizontalListSortingStrategy` or `rectSortingStrategy` ([`Strategy`]),
//!   sliding 200ms `ease`; the dragged item follows the pointer, limited to an
//!   axis or its area when asked (`restrictToHorizontalAxis`,
//!   `restrictToVerticalAxis`, `restrictToParentElement`);
//! - with [`SortableState::overlay`] (`DragOverlay`) the item stays in the list
//!   as a placeholder that moves to where it will land, and a copy follows the
//!   pointer, then glides to the item's new place on drop (250ms `ease`, the
//!   item hidden meanwhile);
//! - on drop every item slides from where it was drawn to its new place;
//! - the scroll area around the list scrolls when the pointer nears its edges
//!   (20% of its size, up to 10px every 5ms): the handle given with
//!   [`SortableState::scroll`], else whatever cuts the list off, as if the
//!   wheel turned under the pointer.
//!
//! Not done: the screen reader announcements (`DndContext`'s live region):
//! GPUI has no live regions. The items are moved, not scaled
//! (`rectSortingStrategy`'s scale is 1 between same-sized tiles, as the
//! app's are).
//!
//! ```ignore
//! let state = cx.new(|_| SortableState::new(Strategy::VerticalList).distance(4.)
//!     .on_drag_end(|end, _, cx| { /* reorder with `end.moved(&ids)` */ }));
//! SortableArea::new(&state, ids.clone()).flex().flex_col().children(
//!     ids.iter().map(|id| SortableItem::new(&state, id.clone(), row(id))))
//! ```

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::scale::px;
use gpui::{
    canvas, deferred, div, point, prelude::*, AnyElement, App, Bounds, CursorStyle, DispatchPhase,
    Div, Element, ElementId, Entity, GlobalElementId, InspectorElementId, KeyDownEvent, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point,
    ScrollDelta, ScrollEvent, ScrollHandle, SharedString, Size, StyleRefinement, Window,
};

use crate::data_table::cubic_bezier;
use crate::theme::theme;

/// `useSortable`'s `transition`: `transform 200ms ease`.
const TRANSITION: Duration = Duration::from_millis(200);
/// `defaultDropAnimation`: 250ms `ease`.
const DROP: Duration = Duration::from_millis(250);
/// The overlay's paint priority (above popovers, below menus).
const OVERLAY_PRIORITY: usize = 100;
/// The dragged item's paint priority, above the items it passes.
const LIFT_PRIORITY: usize = 1;

/// How the other items make room (`SortableContext`'s `strategy`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strategy {
    /// `verticalListSortingStrategy`.
    VerticalList,
    /// `horizontalListSortingStrategy`.
    HorizontalList,
    /// `rectSortingStrategy`: a grid.
    Rect,
}

/// `restrictToHorizontalAxis` / `restrictToVerticalAxis`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// `onDragEnd`'s `active` and `over`; `over` is `None` when the drag was
/// cancelled or ended over nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DragEnd {
    pub active: SharedString,
    pub over: Option<SharedString>,
    pub canceled: bool,
}

impl DragEnd {
    /// `arrayMove`'s indices for a drop of one of `ids` on another of them:
    /// `Some((from, to))` when the order changes.
    pub fn moved(&self, ids: &[SharedString]) -> Option<(usize, usize)> {
        let over = self.over.as_ref()?;
        let from = ids.iter().position(|id| *id == self.active)?;
        let to = ids.iter().position(|id| id == over)?;
        (from != to).then_some((from, to))
    }
}

/// `arrayMove`: `items[from]` taken out and put back at `to`.
pub fn array_move<T>(items: &mut Vec<T>, from: usize, to: usize) {
    if from < items.len() && to < items.len() && from != to {
        let item = items.remove(from);
        items.insert(to, item);
    }
}

type EndFn = Rc<dyn Fn(&DragEnd, &mut Window, &mut App)>;
type OverlayFn = Rc<dyn Fn(&SharedString, &mut Window, &mut App) -> AnyElement>;

fn ease(t: f32) -> f32 {
    cubic_bezier((0.25, 0.1, 0.25, 1.), t)
}

fn lerp(a: Point<Pixels>, b: Point<Pixels>, t: f32) -> Point<Pixels> {
    point(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

fn zero() -> Point<Pixels> {
    point(px(0.), px(0.))
}

/// An item's offset sliding from one value to another.
#[derive(Clone, Copy, Debug)]
struct Anim {
    from: Point<Pixels>,
    to: Point<Pixels>,
    since: Instant,
    duration: Duration,
}

impl Anim {
    fn fixed(at: Point<Pixels>) -> Self {
        Self {
            from: at,
            to: at,
            since: Instant::now(),
            duration: Duration::ZERO,
        }
    }
    /// The offset at `now`, and whether it is still moving.
    fn at(&self, now: Instant) -> (Point<Pixels>, bool) {
        if self.duration.is_zero() {
            return (self.to, false);
        }
        let t =
            now.saturating_duration_since(self.since).as_secs_f32() / self.duration.as_secs_f32();
        if t >= 1. {
            (self.to, false)
        } else {
            (lerp(self.from, self.to, ease(t)), true)
        }
    }
}

#[derive(Clone, Debug)]
struct Pending {
    id: SharedString,
    at: Point<Pixels>,
}

#[derive(Clone, Debug)]
struct Drag {
    active: SharedString,
    keyboard: bool,
    /// Pointer minus the item's origin when it was picked up.
    grab: Point<Pixels>,
    pointer: Point<Pixels>,
    /// The keyboard drag's rect origin.
    target: Point<Pixels>,
    size: Size<Pixels>,
    over: Option<SharedString>,
    /// The sortable items and their rects when the drag began.
    items: Vec<SharedString>,
    rects: Vec<Bounds<Pixels>>,
    viewport: Size<Pixels>,
    scrolled_at: Instant,
}

impl Drag {
    /// Where the dragged item's rect starts: the keyboard target, or the
    /// pointer minus the grab.
    fn origin(&self) -> Point<Pixels> {
        if self.keyboard {
            self.target
        } else {
            self.pointer - self.grab
        }
    }
}

/// The overlay gliding to the item's new place after a drop.
#[derive(Clone, Debug)]
struct Landing {
    id: SharedString,
    from: Point<Pixels>,
    size: Size<Pixels>,
    since: Instant,
}

/// A drag area's items, measurements and the drag in progress. Keep it in
/// an entity next to the list it orders.
pub struct SortableState {
    strategy: Strategy,
    distance: f32,
    axis: Option<Axis>,
    within_parent: bool,
    keyboard: bool,
    overlay: bool,
    scroll: Option<ScrollHandle>,
    items: Vec<SharedString>,
    disabled: HashSet<SharedString>,
    /// Layout rects (without offsets) of every item and drop target, and
    /// the frame they were measured in.
    rects: HashMap<SharedString, (Bounds<Pixels>, u64)>,
    /// Drop targets other than the items, in the order they were drawn.
    targets: Vec<SharedString>,
    area: Option<Bounds<Pixels>>,
    frame: u64,
    pending: Option<Pending>,
    drag: Option<Drag>,
    anims: HashMap<SharedString, Anim>,
    /// Where each item was drawn when the drag ended, for the next frame.
    settle: Option<(u64, HashMap<SharedString, Point<Pixels>>)>,
    landing: Option<Landing>,
    on_end: Option<EndFn>,
    last_viewport: Size<Pixels>,
    /// The drag's keys, taken before any binding (dnd-kit listens on the
    /// document; Tab drops without moving focus).
    keys: Option<gpui::Subscription>,
}

impl SortableState {
    pub fn new(strategy: Strategy) -> Self {
        Self {
            strategy,
            distance: 6.,
            axis: None,
            within_parent: false,
            keyboard: true,
            overlay: false,
            scroll: None,
            items: Vec::new(),
            disabled: HashSet::new(),
            rects: HashMap::new(),
            targets: Vec::new(),
            area: None,
            frame: 0,
            pending: None,
            drag: None,
            anims: HashMap::new(),
            settle: None,
            landing: None,
            on_end: None,
            last_viewport: Size::default(),
            keys: None,
        }
    }
    /// The pointer's `activationConstraint.distance` (6px by default).
    pub fn distance(mut self, distance: f32) -> Self {
        self.distance = distance;
        self
    }
    /// `restrictToHorizontalAxis` / `restrictToVerticalAxis`.
    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = Some(axis);
        self
    }
    /// Without a `KeyboardSensor` (the feed columns): Space and Enter on a
    /// handle do nothing; it stays a Tab stop.
    pub fn keyboard(mut self, on: bool) -> Self {
        self.keyboard = on;
        self
    }
    /// `restrictToParentElement`: the dragged item stays inside the area
    /// (make the [`SortableArea`] the items' parent).
    pub fn within_parent(mut self) -> Self {
        self.within_parent = true;
        self
    }
    /// `DragOverlay`: a copy (from [`SortableArea::overlay`]) follows the
    /// pointer while the item waits in the list.
    pub fn overlay(mut self) -> Self {
        self.overlay = true;
        self
    }
    /// The scroll area the list is in, scrolled when a drag nears its edges.
    pub fn scroll(mut self, handle: &ScrollHandle) -> Self {
        self.scroll = Some(handle.clone());
        self
    }
    /// `onDragEnd`.
    pub fn on_drag_end(mut self, f: impl Fn(&DragEnd, &mut Window, &mut App) + 'static) -> Self {
        self.on_end = Some(Rc::new(f));
        self
    }

    /// `isDragging` for `id`: picked up by the pointer or the keyboard.
    pub fn is_dragging(&self, id: &str) -> bool {
        self.drag.as_ref().is_some_and(|d| d.active == id)
    }
    /// The item being dragged.
    pub fn active(&self) -> Option<&SharedString> {
        self.drag.as_ref().map(|d| &d.active)
    }
    /// The item or target under the drag (`over`).
    pub fn over(&self) -> Option<&SharedString> {
        self.drag.as_ref().and_then(|d| d.over.as_ref())
    }
    /// `useDroppable`'s `isOver` for `id`.
    pub fn is_over(&self, id: &str) -> bool {
        self.over().is_some_and(|o| o == id)
    }

    fn rect(&self, id: &str) -> Option<Bounds<Pixels>> {
        self.rects.get(id).map(|(b, _)| *b)
    }

    /// The droppables measured lately, items first.
    fn droppables(&self) -> Vec<(SharedString, Bounds<Pixels>)> {
        let recent = |id: &SharedString| {
            self.rects
                .get(id)
                .filter(|(_, f)| *f + 1 >= self.frame)
                .map(|(b, _)| (id.clone(), *b))
        };
        self.items
            .iter()
            .filter(|id| !self.disabled.contains(*id))
            .filter_map(recent)
            .chain(self.targets.iter().filter_map(recent))
            .collect()
    }

    /// The dragged item's offset from its place now, after the modifiers.
    fn drag_offset(&self, drag: &Drag, layout: Bounds<Pixels>) -> Point<Pixels> {
        let mut offset = drag.origin() - layout.origin;
        match self.axis {
            Some(Axis::Horizontal) => offset.y = px(0.),
            Some(Axis::Vertical) => offset.x = px(0.),
            None => {}
        }
        if let (true, Some(area)) = (self.within_parent, self.area) {
            let moved = layout.origin + offset;
            let x = moved
                .x
                .max(area.left())
                .min((area.right() - layout.size.width).max(area.left()));
            let y = moved
                .y
                .max(area.top())
                .min((area.bottom() - layout.size.height).max(area.top()));
            offset = point(x, y) - layout.origin;
        }
        offset
    }

    /// The dragged item's rect as collisions see it.
    fn collision_rect(&self, drag: &Drag) -> Option<Bounds<Pixels>> {
        let layout = self.rect(&drag.active)?;
        Some(Bounds::new(
            layout.origin + self.drag_offset(drag, layout),
            layout.size,
        ))
    }

    fn update_over(&mut self) {
        let Some(drag) = self.drag.clone() else {
            return;
        };
        let Some(rect) = self.collision_rect(&drag) else {
            return;
        };
        let over = closest_center(rect, &self.droppables());
        if let Some(d) = self.drag.as_mut() {
            d.over = over;
        }
    }

    /// Where `id` should be drawn now relative to its place, and whether it
    /// gets there at once (the item under the pointer) or slides.
    fn target_offset(&self, id: &SharedString, layout: Bounds<Pixels>) -> (Point<Pixels>, bool) {
        let Some(drag) = &self.drag else {
            return (zero(), false);
        };
        let sortable = |id: &SharedString| drag.items.iter().position(|i| i == id);
        if *id == drag.active && !self.overlay {
            return (self.drag_offset(drag, layout), !drag.keyboard);
        }
        let (Some(active), Some(index)) = (sortable(&drag.active), sortable(id)) else {
            // A plain draggable follows the drag too.
            return (zero(), false);
        };
        let over = drag.over.as_ref().and_then(sortable);
        match over {
            Some(over) => (
                strategy_offset(self.strategy, &drag.rects, active, over, index),
                false,
            ),
            None => (zero(), false),
        }
    }

    /// Records `id`'s place this frame and returns where to draw it.
    fn place(
        &mut self,
        id: &SharedString,
        layout: Bounds<Pixels>,
        draggable_only: bool,
    ) -> (Point<Pixels>, bool) {
        self.rects.insert(id.clone(), (layout, self.frame));
        let now = Instant::now();
        let (target, instant) = if draggable_only {
            match &self.drag {
                Some(d) if d.active == *id && !self.overlay => (self.drag_offset(d, layout), true),
                _ => (zero(), true),
            }
        } else {
            self.target_offset(id, layout)
        };
        if let Some(drawn) = self
            .settle
            .as_mut()
            .and_then(|(_, map)| map.remove(id))
            .filter(|_| !draggable_only)
        {
            self.anims.insert(
                id.clone(),
                Anim {
                    from: drawn - layout.origin,
                    to: target,
                    since: now,
                    duration: TRANSITION,
                },
            );
        } else if instant {
            self.anims.insert(id.clone(), Anim::fixed(target));
        } else {
            let from = match self.anims.get(id) {
                Some(a) if a.to == target => None,
                Some(a) => Some(a.at(now).0),
                None if target != zero() => Some(zero()),
                None => None,
            };
            if let Some(from) = from {
                self.anims.insert(
                    id.clone(),
                    Anim {
                        from,
                        to: target,
                        since: now,
                        duration: TRANSITION,
                    },
                );
            }
        }
        self.anims.get(id).map_or((zero(), false), |a| a.at(now))
    }

    fn start(
        &mut self,
        id: SharedString,
        pointer: Point<Pixels>,
        keyboard: bool,
        viewport: Size<Pixels>,
    ) -> bool {
        let Some(rect) = self.rect(&id) else {
            return false;
        };
        let items: Vec<SharedString> = self.items.clone();
        let rects = items
            .iter()
            .map(|i| self.rect(i).unwrap_or_default())
            .collect();
        self.pending = None;
        self.landing = None;
        self.drag = Some(Drag {
            active: id.clone(),
            keyboard,
            grab: pointer - rect.origin,
            pointer,
            target: rect.origin,
            size: rect.size,
            over: Some(id),
            items,
            rects,
            viewport,
            scrolled_at: Instant::now(),
        });
        self.update_over();
        true
    }

    /// Ends the drag: records where everything was drawn for the slide into
    /// place, and returns the event to report.
    fn finish(&mut self, canceled: bool) -> Option<DragEnd> {
        let drag = self.drag.take()?;
        self.keys = None;
        let now = Instant::now();
        let drawn = self
            .rects
            .iter()
            .filter(|(id, (_, f))| *f + 1 >= self.frame && self.items.contains(id))
            .map(|(id, (b, _))| {
                let offset = self.anims.get(id).map_or(zero(), |a| a.at(now).0);
                (id.clone(), b.origin + offset)
            })
            .collect();
        self.settle = Some((self.frame, drawn));
        if self.overlay {
            self.landing = Some(Landing {
                id: drag.active.clone(),
                from: drag.origin(),
                size: drag.size,
                since: now,
            });
        }
        Some(DragEnd {
            active: drag.active,
            over: if canceled { None } else { drag.over },
            canceled,
        })
    }

    /// `sortableKeyboardCoordinates`: the next droppable in the arrow's
    /// direction, closest by its corners; its rect becomes the drag's.
    fn keyboard_move(&mut self, key: &str) {
        let Some(drag) = self.drag.clone() else {
            return;
        };
        let Some(current) = self.collision_rect(&drag) else {
            return;
        };
        let candidates: Vec<(SharedString, Bounds<Pixels>)> = self
            .droppables()
            .into_iter()
            .filter(|(_, r)| match key {
                "down" => current.top() < r.top(),
                "up" => current.top() > r.top(),
                "left" => current.left() > r.left(),
                "right" => current.left() < r.left(),
                _ => false,
            })
            .collect();
        let mut ranked: Vec<(f32, &SharedString, Bounds<Pixels>)> = candidates
            .iter()
            .map(|(id, r)| (corner_distance(current, *r), id, *r))
            .collect();
        ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut pick = ranked.first();
        if pick.is_some_and(|p| Some(p.1) == drag.over.as_ref()) && ranked.len() > 1 {
            pick = ranked.get(1);
        }
        let Some(&(_, id, rect)) = pick else {
            return;
        };
        let index = |i: &SharedString| self.items.iter().position(|x| x == i);
        let after = matches!((index(&drag.active), index(id)), (Some(a), Some(b)) if b > a);
        let shift = if after {
            point(
                current.size.width - rect.size.width,
                current.size.height - rect.size.height,
            )
        } else {
            zero()
        };
        if let Some(d) = self.drag.as_mut() {
            d.target = rect.origin + shift;
        }
        self.update_over();
        self.reveal();
    }

    /// Keeps a keyboard drag in view of the scroll area.
    fn reveal(&mut self) {
        let (Some(handle), Some(drag)) = (self.scroll.clone(), self.drag.clone()) else {
            return;
        };
        let Some(rect) = self.collision_rect(&drag) else {
            return;
        };
        let view = handle.bounds();
        let mut offset = handle.offset();
        let max = handle.max_offset();
        if rect.bottom() > view.bottom() {
            offset.y -= rect.bottom() - view.bottom();
        } else if rect.top() < view.top() {
            offset.y += view.top() - rect.top();
        }
        if rect.right() > view.right() {
            offset.x -= rect.right() - view.right();
        } else if rect.left() < view.left() {
            offset.x += view.left() - rect.left();
        }
        offset.y = offset.y.max(-max.y).min(px(0.));
        offset.x = offset.x.max(-max.x).min(px(0.));
        handle.set_offset(offset);
    }

    /// dnd-kit's auto-scroller for a pointer drag: inside 20% of the scroll
    /// area's edge, `10 * closeness` px every 5ms. Returns whether it moved.
    fn auto_scroll(&mut self) -> bool {
        let Some(handle) = self.scroll.clone() else {
            return false;
        };
        let Some((dx, dy)) = self.scroll_step(handle.bounds()) else {
            return false;
        };
        let max = handle.max_offset();
        let before = handle.offset();
        let mut offset = before;
        offset.y = (offset.y - px(dy)).max(-max.y).min(px(0.));
        offset.x = (offset.x - px(dx)).max(-max.x).min(px(0.));
        handle.set_offset(offset);
        offset != before
    }

    /// The same without a handle: a wheel turn under the pointer, for the
    /// scroll container that shows only `visible` of the list's `area`.
    fn auto_wheel(&mut self, area: Bounds<Pixels>, visible: Bounds<Pixels>) -> Option<ScrollEvent> {
        let (dx, dy) = self.scroll_step(visible)?;
        let (dx, dy) = toward_hidden(area, visible, dx, dy);
        let position = self.drag.as_ref()?.pointer;
        (dx != 0. || dy != 0.).then(|| ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(-dx), px(-dy))),
            ..Default::default()
        })
    }

    /// How far to scroll `view` this frame, for where the pointer drag is.
    fn scroll_step(&mut self, view: Bounds<Pixels>) -> Option<(f32, f32)> {
        let drag = self.drag.as_mut()?;
        let now = Instant::now();
        let steps = now
            .saturating_duration_since(drag.scrolled_at)
            .as_secs_f32()
            / 0.005;
        drag.scrolled_at = now;
        if drag.keyboard {
            return None;
        }
        let (dx, dy) = edge_speed(view, drag.pointer);
        (dx != 0. || dy != 0.).then(|| (dx * steps.min(4.), dy * steps.min(4.)))
    }
}

/// How fast a pointer at `p` scrolls `view` (positive: right and down).
fn edge_speed(view: Bounds<Pixels>, p: Point<Pixels>) -> (f32, f32) {
    if !view.contains(&p) {
        return (0., 0.);
    }
    let speed = |near: Pixels, size: Pixels| -> f32 {
        let threshold = f32::from(size) * 0.2;
        let d = f32::from(near);
        if threshold <= 0. || !(0. ..threshold).contains(&d) {
            0.
        } else {
            10. * ((threshold - d) / threshold).abs()
        }
    };
    let dy =
        speed(view.bottom() - p.y, view.size.height) - speed(p.y - view.top(), view.size.height);
    let dx = speed(view.right() - p.x, view.size.width) - speed(p.x - view.left(), view.size.width);
    (dx, dy)
}

/// Keeps only the directions in which part of `area` is cut off by
/// `visible`: there is nothing to scroll to otherwise.
fn toward_hidden(area: Bounds<Pixels>, visible: Bounds<Pixels>, dx: f32, dy: f32) -> (f32, f32) {
    let slack = px(0.5);
    let keep = |d: f32, before: bool, after: bool| {
        if (d < 0. && before) || (d > 0. && after) {
            d
        } else {
            0.
        }
    };
    (
        keep(
            dx,
            area.left() < visible.left() - slack,
            area.right() > visible.right() + slack,
        ),
        keep(
            dy,
            area.top() < visible.top() - slack,
            area.bottom() > visible.bottom() + slack,
        ),
    )
}

/// `closestCenter`: the droppable whose centre is nearest `rect`'s.
fn closest_center(
    rect: Bounds<Pixels>,
    droppables: &[(SharedString, Bounds<Pixels>)],
) -> Option<SharedString> {
    let c = rect.center();
    droppables
        .iter()
        .map(|(id, r)| {
            let d = r.center() - c;
            (f32::from(d.x).hypot(f32::from(d.y)), id)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id.clone())
}

/// `closestCorners`' measure: the mean distance between matching corners.
fn corner_distance(a: Bounds<Pixels>, b: Bounds<Pixels>) -> f32 {
    let corners = |r: Bounds<Pixels>| {
        [
            r.origin,
            point(r.right(), r.top()),
            point(r.left(), r.bottom()),
            point(r.right(), r.bottom()),
        ]
    };
    corners(a)
        .iter()
        .zip(corners(b))
        .map(|(p, q)| {
            let d = *p - q;
            f32::from(d.x).hypot(f32::from(d.y))
        })
        .sum::<f32>()
        / 4.
}

/// The gap between item `index` and its neighbour, as dnd-kit's list
/// strategies measure it.
fn item_gap(rects: &[Bounds<Pixels>], index: usize, active: usize, vertical: bool) -> Pixels {
    let start = |r: &Bounds<Pixels>| start_of(r, vertical);
    let end = |r: &Bounds<Pixels>| end_of(r, vertical);
    let Some(current) = rects.get(index) else {
        return px(0.);
    };
    let previous = index.checked_sub(1).and_then(|i| rects.get(i));
    let next = rects.get(index + 1);
    let before = |p: &Bounds<Pixels>| start(current) - end(p);
    let after = |n: &Bounds<Pixels>| start(n) - end(current);
    if active < index {
        previous.map(before).or(next.map(after)).unwrap_or(px(0.))
    } else {
        next.map(after).or(previous.map(before)).unwrap_or(px(0.))
    }
}

fn start_of(r: &Bounds<Pixels>, vertical: bool) -> Pixels {
    if vertical {
        r.top()
    } else {
        r.left()
    }
}

fn end_of(r: &Bounds<Pixels>, vertical: bool) -> Pixels {
    if vertical {
        r.bottom()
    } else {
        r.right()
    }
}

fn extent_of(r: &Bounds<Pixels>, vertical: bool) -> Pixels {
    if vertical {
        r.size.height
    } else {
        r.size.width
    }
}

/// The offset `strategy` gives item `index` while `active` is over `over`.
fn strategy_offset(
    strategy: Strategy,
    rects: &[Bounds<Pixels>],
    active: usize,
    over: usize,
    index: usize,
) -> Point<Pixels> {
    let (Some(active_rect), Some(over_rect)) = (rects.get(active), rects.get(over)) else {
        return zero();
    };
    match strategy {
        Strategy::Rect => {
            let mut moved: Vec<Bounds<Pixels>> = rects.to_vec();
            // `arrayMove(rects, overIndex, activeIndex)`.
            array_move(&mut moved, over, active);
            match (moved.get(index), rects.get(index)) {
                (Some(new), Some(old)) => new.origin - old.origin,
                _ => zero(),
            }
        }
        Strategy::VerticalList | Strategy::HorizontalList => {
            let vertical = strategy == Strategy::VerticalList;
            let along = |v: Pixels| {
                if vertical {
                    point(px(0.), v)
                } else {
                    point(v, px(0.))
                }
            };
            if index == active {
                let to = if active < over {
                    end_of(over_rect, vertical) - end_of(active_rect, vertical)
                } else {
                    start_of(over_rect, vertical) - start_of(active_rect, vertical)
                };
                return along(to);
            }
            let gap = item_gap(rects, index, active, vertical);
            let size = extent_of(active_rect, vertical);
            if index > active && index <= over {
                along(-size - gap)
            } else if index < active && index >= over {
                along(size + gap)
            } else {
                zero()
            }
        }
    }
}

// ---------------------------------------------------------------- Elements

/// Draws its child moved by the offset the state gives it this frame (its
/// layout stays put, like a CSS transform), and records its place.
struct Shifted {
    child: AnyElement,
    state: Entity<SortableState>,
    id: SharedString,
    draggable_only: bool,
    hidden: bool,
}

impl Element for Shifted {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let (id, draggable_only) = (self.id.clone(), self.draggable_only);
        let (offset, moving) = self
            .state
            .update(cx, |s, _| s.place(&id, bounds, draggable_only));
        if moving {
            window.request_animation_frame();
        }
        window.with_element_offset(offset, |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // `defaultDropAnimationSideEffects`: the item is hidden while the
        // overlay lands on it.
        if !self.hidden {
            self.child.paint(window, cx);
        }
    }
}

fn shifted(
    state: &Entity<SortableState>,
    id: SharedString,
    child: AnyElement,
    draggable_only: bool,
    cx: &App,
) -> AnyElement {
    let s = state.read(cx);
    let lifted = s
        .drag
        .as_ref()
        .is_some_and(|d| d.active == id && !d.keyboard && !s.overlay);
    let hidden = s.landing.as_ref().is_some_and(|l| l.id == id);
    let el = Shifted {
        child,
        state: state.clone(),
        id,
        draggable_only,
        hidden,
    };
    if lifted {
        // Above the items it passes.
        deferred(el).with_priority(LIFT_PRIORITY).into_any_element()
    } else {
        el.into_any_element()
    }
}

/// `KeyboardSensor`'s keys (and Escape for a pointer drag), taken before
/// any key binding or element while the drag is on.
fn listen_keys(state: &Entity<SortableState>, cx: &mut App) {
    let weak = state.downgrade();
    let sub = cx.intercept_keystrokes(move |e, window, cx| {
        let Some(state) = weak.upgrade() else {
            return;
        };
        let Some(keyboard) = state.read(cx).drag.as_ref().map(|d| d.keyboard) else {
            return;
        };
        let k = &e.keystroke;
        let plain = !k.modifiers.modified();
        let key = k.key.as_str();
        match (keyboard, key) {
            (_, "escape") => end_drag(&state, true, window, cx),
            (true, "space" | "enter" | "tab") if plain => end_drag(&state, false, window, cx),
            (true, "up" | "down" | "left" | "right") if plain => {
                state.update(cx, |s, cx| {
                    s.keyboard_move(key);
                    cx.notify();
                });
            }
            _ => return,
        }
        cx.stop_propagation();
    });
    state.update(cx, |s, _| s.keys = Some(sub));
}

fn end_drag(state: &Entity<SortableState>, canceled: bool, window: &mut Window, cx: &mut App) {
    let (end, on_end) = state.update(cx, |s, cx| {
        let end = s.finish(canceled);
        cx.notify();
        (end, s.on_end.clone())
    });
    if let (Some(end), Some(on_end)) = (end, on_end) {
        on_end(&end, window, cx);
    }
}

/// `DndContext` + `SortableContext`: the element the items are laid out in
/// (style it like a `div`), the order of `items`, and the drag's pointer
/// and key handling.
#[derive(IntoElement)]
pub struct SortableArea {
    state: Entity<SortableState>,
    items: Vec<SharedString>,
    base: Div,
    overlay: Option<OverlayFn>,
}

impl SortableArea {
    pub fn new<I: Into<SharedString>>(
        state: &Entity<SortableState>,
        items: impl IntoIterator<Item = I>,
    ) -> Self {
        Self {
            state: state.clone(),
            items: items.into_iter().map(Into::into).collect(),
            base: div(),
            overlay: None,
        }
    }
    /// `DragOverlay`'s content for the dragged item (with
    /// [`SortableState::overlay`]); it is drawn the item's size.
    pub fn overlay(
        mut self,
        f: impl Fn(&SharedString, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.overlay = Some(Rc::new(f));
        self
    }
}

impl Styled for SortableArea {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl ParentElement for SortableArea {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.base.extend(elements);
    }
}

impl RenderOnce for SortableArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self.state;
        let viewport = window.viewport_size();
        let cancel = state.update(cx, |s, _| {
            s.items = self.items;
            s.last_viewport = viewport;
            s.frame += 1;
            s.targets.clear();
            if s.settle.as_ref().is_some_and(|(f, _)| s.frame > f + 2) {
                s.settle = None;
            }
            s.update_over();
            s.drag.as_ref().is_some_and(|d| d.viewport != viewport)
        });
        if cancel {
            // The pointer sensor cancels when the window resizes.
            let state = state.clone();
            window.defer(cx, move |window, cx| end_drag(&state, true, window, cx));
        }

        let watch = {
            let measure = state.clone();
            let listen = state.clone();
            canvas(
                move |bounds, _, cx| measure.update(cx, |s, _| s.area = Some(bounds)),
                move |bounds, _, window, cx| {
                    let (busy, scrolling) = {
                        let s = listen.read(cx);
                        (
                            s.pending.is_some() || s.drag.is_some(),
                            s.drag.as_ref().is_some_and(|d| !d.keyboard),
                        )
                    };
                    if !busy {
                        return;
                    }
                    if scrolling {
                        let visible = window.content_mask().bounds;
                        let wheel = listen.update(cx, |s, _| {
                            if s.scroll.is_none() {
                                return s.auto_wheel(bounds, visible);
                            }
                            if s.auto_scroll() {
                                s.update_over();
                            }
                            None
                        });
                        if let Some(event) = wheel {
                            // Not while painting.
                            window.defer(cx, move |window, cx| {
                                let _ = window.dispatch_event(PlatformInput::Scroll(event), cx);
                            });
                        }
                        // Keep checking while the pointer rests near an edge.
                        window.request_animation_frame();
                    }
                    let on_move = listen.clone();
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        let started = on_move.update(cx, |s, cx| {
                            if let Some(p) = s.pending.clone() {
                                if e.pressed_button != Some(MouseButton::Left) {
                                    s.pending = None;
                                    return false;
                                }
                                let d = e.position - p.at;
                                if crate::scale::css(d.x).hypot(crate::scale::css(d.y)) > s.distance
                                {
                                    let started = s.start(p.id, p.at, false, s.area_viewport());
                                    if started {
                                        if let Some(d) = s.drag.as_mut() {
                                            d.pointer = e.position;
                                        }
                                        s.update_over();
                                    }
                                    cx.notify();
                                    return started;
                                }
                            } else if let Some(d) = s.drag.as_mut().filter(|d| !d.keyboard) {
                                d.pointer = e.position;
                                s.update_over();
                                cx.notify();
                            }
                            false
                        });
                        if started {
                            listen_keys(&on_move, cx);
                        }
                    });
                    let on_up = listen.clone();
                    window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                        if phase != DispatchPhase::Capture || e.button != MouseButton::Left {
                            return;
                        }
                        let pointer_drag = on_up.update(cx, |s, _| {
                            s.pending = None;
                            s.drag.as_ref().is_some_and(|d| !d.keyboard)
                        });
                        if pointer_drag {
                            end_drag(&on_up, false, window, cx);
                            // No click on whatever was dragged.
                            cx.stop_propagation();
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };

        let overlay = self.overlay.and_then(|f| {
            let (id, at, size) = {
                let s = state.read(cx);
                if !s.overlay {
                    return None;
                }
                if let Some(d) = &s.drag {
                    (d.active.clone(), d.origin(), d.size)
                } else {
                    let l = s.landing.clone()?;
                    let to = s.rect(&l.id).map_or(l.from, |r| r.origin);
                    let t = Instant::now()
                        .saturating_duration_since(l.since)
                        .as_secs_f32()
                        / DROP.as_secs_f32();
                    if t >= 1. {
                        state.update(cx, |s, cx| {
                            s.landing = None;
                            cx.notify();
                        });
                        return None;
                    }
                    window.request_animation_frame();
                    (l.id.clone(), lerp(l.from, to, ease(t)), l.size)
                }
            };
            let area = state.read(cx).area.map_or(zero(), |a| a.origin);
            let content = f(&id, window, cx);
            Some(
                deferred(
                    div()
                        .absolute()
                        .left(at.x - area.x)
                        .top(at.y - area.y)
                        .w(size.width)
                        .h(size.height)
                        .cursor(CursorStyle::ClosedHand)
                        .child(content),
                )
                .with_priority(OVERLAY_PRIORITY),
            )
        });

        self.base.relative().child(watch).children(overlay)
    }
}

impl SortableState {
    fn area_viewport(&self) -> Size<Pixels> {
        self.drag
            .as_ref()
            .map_or(self.last_viewport, |d| d.viewport)
    }
}

/// `useSortable`: one item of the area, moved while others are dragged and
/// draggable itself through a [`DragHandle`] inside it, or as a whole with
/// [`whole`](Self::whole).
#[derive(IntoElement)]
pub struct SortableItem {
    state: Entity<SortableState>,
    id: SharedString,
    child: AnyElement,
    whole: bool,
    disabled: bool,
    label: Option<SharedString>,
}

impl SortableItem {
    pub fn new(
        state: &Entity<SortableState>,
        id: impl Into<SharedString>,
        child: impl IntoElement,
    ) -> Self {
        Self {
            state: state.clone(),
            id: id.into(),
            child: child.into_any_element(),
            whole: false,
            disabled: false,
            label: None,
        }
    }
    /// The whole item takes the press and the keyboard (`listeners` and
    /// `attributes` spread on the item itself).
    pub fn whole(mut self) -> Self {
        self.whole = true;
        self
    }
    /// `disabled`: neither dragged nor dropped on; it still makes room.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// The accessible name of the whole item's handle.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
}

impl RenderOnce for SortableItem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (id, disabled) = (self.id.clone(), self.disabled);
        self.state.update(cx, |s, _| {
            if disabled {
                s.disabled.insert(id.clone());
            } else {
                s.disabled.remove(&id);
            }
        });
        let child = if self.whole {
            let mut handle =
                DragHandle::new(&self.state, self.id.clone(), self.child).disabled(self.disabled);
            if let Some(label) = self.label {
                handle = handle.label(label);
            }
            handle.into_any_element()
        } else {
            self.child
        };
        shifted(&self.state, self.id, child, false, cx)
    }
}

/// `useDraggable`: an element outside the sorted items that can be dragged
/// onto them or onto a [`Droppable`]; it follows the pointer and jumps back.
#[derive(IntoElement)]
pub struct Draggable {
    state: Entity<SortableState>,
    id: SharedString,
    child: AnyElement,
    disabled: bool,
}

impl Draggable {
    pub fn new(
        state: &Entity<SortableState>,
        id: impl Into<SharedString>,
        child: impl IntoElement,
    ) -> Self {
        Self {
            state: state.clone(),
            id: id.into(),
            child: child.into_any_element(),
            disabled: false,
        }
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Draggable {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle =
            DragHandle::new(&self.state, self.id.clone(), self.child).disabled(self.disabled);
        shifted(&self.state, self.id, handle.into_any_element(), true, cx)
    }
}

/// `useDroppable`: a drop target; [`SortableState::is_over`] says when the
/// drag is over it.
#[derive(IntoElement)]
pub struct Droppable {
    state: Entity<SortableState>,
    id: SharedString,
    child: AnyElement,
    disabled: bool,
}

impl Droppable {
    pub fn new(
        state: &Entity<SortableState>,
        id: impl Into<SharedString>,
        child: impl IntoElement,
    ) -> Self {
        Self {
            state: state.clone(),
            id: id.into(),
            child: child.into_any_element(),
            disabled: false,
        }
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Droppable {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id.clone();
        if !self.disabled {
            self.state.update(cx, |s, _| {
                if !s.targets.contains(&id) {
                    s.targets.push(id.clone());
                }
            });
        }
        let measure = self.state.clone();
        div().relative().child(self.child).child(
            canvas(
                move |bounds, _, cx| {
                    measure.update(cx, |s, _| {
                        s.rects.insert(id.clone(), (bounds, s.frame));
                    })
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    }
}

/// `listeners` and `attributes` on a grip: a press starts a pointer drag of
/// item `id`, Space or Enter a keyboard one; a Tab stop with the browser's
/// focus outline (`outline-ring/50`), `cursor-grab`.
#[derive(IntoElement)]
pub struct DragHandle {
    state: Entity<SortableState>,
    id: SharedString,
    child: AnyElement,
    disabled: bool,
    label: Option<SharedString>,
}

impl DragHandle {
    pub fn new(
        state: &Entity<SortableState>,
        id: impl Into<SharedString>,
        child: impl IntoElement,
    ) -> Self {
        Self {
            state: state.clone(),
            id: id.into(),
            child: child.into_any_element(),
            disabled: false,
            label: None,
        }
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// `aria-label`.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
}

impl RenderOnce for DragHandle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key =
            ElementId::Name(format!("dnd-{}-{}", self.state.entity_id().as_u64(), self.id).into());
        let focus = crate::components::focus_for(&key, window, cx);
        let focus = focus.tab_stop(!self.disabled);
        let visible = focus.is_focused(window) && window.last_input_was_keyboard();
        let ring = theme(cx).palette().get("ring/50");
        let mut el = div()
            .id(key)
            .relative()
            .track_focus(&focus)
            .role(gpui::accesskit::Role::Button)
            .aria_description(SharedString::from(
                "Press space or enter to pick up, the arrow keys to move, space or enter to drop, escape to cancel.",
            ))
            .when_some(self.label, |el, label| el.aria_label(label))
            .child(self.child);
        if !self.disabled {
            let (state, id) = (self.state.clone(), self.id.clone());
            let press_focus = focus;
            el = el.cursor(CursorStyle::OpenHand).on_mouse_down(
                MouseButton::Left,
                move |e: &MouseDownEvent, window, cx| {
                    // As a browser focuses a focusable item on press, unless a
                    // control inside it took the focus.
                    if !press_focus.contains_focused(window, cx) {
                        press_focus.focus(window, cx);
                    }
                    state.update(cx, |s, cx| {
                        if s.drag.is_none() {
                            s.pending = Some(Pending {
                                id: id.clone(),
                                at: e.position,
                            });
                            cx.notify();
                        }
                    });
                },
            );
            let (state, id) = (self.state.clone(), self.id);
            el = el.on_key_down(move |e: &KeyDownEvent, window, cx| {
                if !matches!(e.keystroke.key.as_str(), "space" | "enter") {
                    return;
                }
                let viewport = window.viewport_size();
                let started = state.update(cx, |s, cx| {
                    if s.drag.is_some() || !s.keyboard {
                        return false;
                    }
                    let at = s.rect(&id).map_or(zero(), |r| r.origin);
                    let started = s.start(id.clone(), at, true, viewport);
                    cx.notify();
                    started
                });
                if started {
                    listen_keys(&state, cx);
                    cx.stop_propagation();
                }
            });
        }
        if visible {
            // Chrome's `outline: auto` in the outline colour.
            el = el.child(
                div()
                    .absolute()
                    .top(px(-2.))
                    .left(px(-2.))
                    .right(px(-2.))
                    .bottom(px(-2.))
                    .rounded(px(3.))
                    .border(px(2.))
                    .border_color(ring),
            );
        }
        el
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    fn ids(n: usize) -> Vec<SharedString> {
        (0..n).map(|i| SharedString::from(format!("{i}"))).collect()
    }

    #[test]
    fn scrolls_only_near_an_edge_that_hides_the_list() {
        let view = r(0., 0., 100., 100.);
        assert_eq!(edge_speed(view, point(px(50.), px(50.))), (0., 0.));
        assert_eq!(edge_speed(view, point(px(150.), px(50.))), (0., 0.));
        let (dx, dy) = edge_speed(view, point(px(90.), px(10.)));
        assert!(dx > 0. && dy < 0.);
        // A row of columns wider than the view, at its left end.
        let area = r(0., 0., 300., 100.);
        assert_eq!(toward_hidden(area, view, 5., 5.), (5., 0.));
        assert_eq!(toward_hidden(area, view, -5., -5.), (0., 0.));
    }

    #[test]
    fn vertical_list_makes_room_like_dnd_kit() {
        // Rows 40 tall, 8 apart.
        let rects: Vec<_> = (0..4).map(|i| r(0., i as f32 * 48., 100., 40.)).collect();
        // Row 0 over row 2: rows 1 and 2 move up a row and the gap.
        let at = |i| strategy_offset(Strategy::VerticalList, &rects, 0, 2, i);
        assert_eq!(at(1), point(px(0.), px(-48.)));
        assert_eq!(at(2), point(px(0.), px(-48.)));
        assert_eq!(at(3), zero());
        // The active row itself lands on row 2's place.
        assert_eq!(at(0), point(px(0.), px(96.)));
        // Row 3 over row 1: rows 1 and 2 move down.
        let up = |i| strategy_offset(Strategy::VerticalList, &rects, 3, 1, i);
        assert_eq!(up(1), point(px(0.), px(48.)));
        assert_eq!(up(2), point(px(0.), px(48.)));
        assert_eq!(up(0), zero());
        assert_eq!(up(3), point(px(0.), px(-96.)));
    }

    #[test]
    fn horizontal_list_uses_widths_and_gaps() {
        let rects = vec![
            r(0., 0., 100., 30.),
            r(110., 0., 60., 30.),
            r(180., 0., 80., 30.),
        ];
        let at = |i| strategy_offset(Strategy::HorizontalList, &rects, 0, 2, i);
        assert_eq!(at(1), point(px(-110.), px(0.)));
        assert_eq!(at(2), point(px(-110.), px(0.)));
        assert_eq!(at(0), point(px(160.), px(0.)));
    }

    #[test]
    fn rect_strategy_moves_tiles_into_the_new_order() {
        // A 2x2 grid of 50px tiles, 10 apart.
        let rects = vec![
            r(0., 0., 50., 50.),
            r(60., 0., 50., 50.),
            r(0., 60., 50., 50.),
            r(60., 60., 50., 50.),
        ];
        let at = |i| strategy_offset(Strategy::Rect, &rects, 0, 3, i);
        assert_eq!(at(0), point(px(60.), px(60.)));
        assert_eq!(at(1), point(px(-60.), px(0.)));
        assert_eq!(at(2), point(px(60.), px(-60.)));
        assert_eq!(at(3), point(px(-60.), px(0.)));
    }

    #[test]
    fn closest_center_and_moves() {
        let items = ids(3);
        let rects: Vec<_> = (0..3)
            .map(|i| (items[i].clone(), r(0., i as f32 * 50., 100., 40.)))
            .collect();
        assert_eq!(
            closest_center(r(0., 70., 100., 40.), &rects).as_deref(),
            Some("1")
        );
        assert_eq!(
            closest_center(r(0., 95., 100., 40.), &rects).as_deref(),
            Some("2")
        );
        let end = DragEnd {
            active: "0".into(),
            over: Some("2".into()),
            canceled: false,
        };
        assert_eq!(end.moved(&items), Some((0, 2)));
        let mut v = vec!["a", "b", "c"];
        array_move(&mut v, 0, 2);
        assert_eq!(v, ["b", "c", "a"]);
    }

    #[test]
    fn keyboard_moves_to_the_next_item_and_back() {
        let mut s = SortableState::new(Strategy::VerticalList);
        s.items = ids(3);
        s.frame = 1;
        for (i, id) in s.items.clone().iter().enumerate() {
            s.rects
                .insert(id.clone(), (r(0., i as f32 * 50., 100., 40.), 1));
        }
        let viewport = size(px(800.), px(600.));
        assert!(s.start("0".into(), point(px(0.), px(0.)), true, viewport));
        assert_eq!(s.over().map(|o| o.as_ref()), Some("0"));
        s.keyboard_move("down");
        assert_eq!(s.over().map(|o| o.as_ref()), Some("1"));
        s.keyboard_move("down");
        assert_eq!(s.over().map(|o| o.as_ref()), Some("2"));
        s.keyboard_move("down");
        assert_eq!(s.over().map(|o| o.as_ref()), Some("2"));
        s.keyboard_move("up");
        assert_eq!(s.over().map(|o| o.as_ref()), Some("1"));
        let end = s.finish(false).unwrap();
        assert_eq!(end.moved(&ids(3)), Some((0, 1)));
    }

    #[test]
    fn axis_and_parent_limit_the_drag() {
        let mut s = SortableState::new(Strategy::HorizontalList).axis(Axis::Horizontal);
        let layout = r(10., 10., 50., 20.);
        let drag = Drag {
            active: "a".into(),
            keyboard: false,
            grab: point(px(5.), px(5.)),
            pointer: point(px(100.), px(80.)),
            target: zero(),
            size: layout.size,
            over: None,
            items: vec![],
            rects: vec![],
            viewport: size(px(800.), px(600.)),
            scrolled_at: Instant::now(),
        };
        assert_eq!(s.drag_offset(&drag, layout), point(px(85.), px(0.)));
        s.axis = None;
        s.within_parent = true;
        s.area = Some(r(0., 0., 120., 60.));
        assert_eq!(s.drag_offset(&drag, layout), point(px(60.), px(30.)));
    }
}
