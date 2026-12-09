//! The graph stage's pointer state, shared by the full mutual graph and the
//! ego graph: the camera, hover transition and drag, and the pan, zoom and
//! hover handling `MutualFriendsGraph` and `EgoGraph` both do.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use gpui::{Bounds, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, ScrollEvent};
use vrcx_0_native_kit::scale::{css, px};

use super::view::{hit_test, Camera, Scene, Transition, HOVER_ENTER_MS, HOVER_LEAVE_MS};

/// A press on the stage: a pan, or a click on a node.
pub(super) struct Drag {
    pub last: (f64, f64),
    pub start: (f64, f64),
    pub moved: bool,
    pub node: Option<usize>,
    pub clicks: usize,
}

pub(super) struct Stage {
    pub camera: Camera,
    pub hovered: Option<usize>,
    pub pointer_over: bool,
    pub hover: Transition,
    pub drag: Option<Drag>,
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl Stage {
    pub fn new() -> Self {
        Self {
            camera: Camera::fitted((0., 0., 1., 1.)),
            hovered: None,
            pointer_over: false,
            hover: Transition::new(0.),
            drag: None,
            bounds: Rc::new(Cell::new(Bounds::default())),
        }
    }

    /// A new scene: drops the hover at once.
    pub fn reset_hover(&mut self) {
        self.hovered = None;
        self.pointer_over = false;
        self.hover.run(0., 0., Instant::now());
    }

    pub fn size(&self) -> (f64, f64) {
        let b = self.bounds.get();
        (f64::from(css(b.size.width)), f64::from(css(b.size.height)))
    }

    /// A window position relative to the stage.
    pub fn point(&self, position: gpui::Point<Pixels>) -> (f64, f64) {
        let b = self.bounds.get();
        (
            f64::from(css(position.x - b.origin.x)),
            f64::from(css(position.y - b.origin.y)),
        )
    }

    pub fn hit(&self, scene: Option<&Scene>, point: (f64, f64)) -> Option<usize> {
        let scene = scene?;
        let (w, h) = self.size();
        let projection = self.camera.projection(scene.bounds, w, h);
        hit_test(scene, &projection, point, |i| scene.sizes[i] + 1.)
    }

    /// Starts a drag; the node pressed, if any.
    pub fn press(&mut self, scene: Option<&Scene>, e: &MouseDownEvent) -> Option<usize> {
        let point = self.point(e.position);
        let node = self.hit(scene, point);
        self.drag = Some(Drag {
            last: point,
            start: point,
            moved: false,
            node,
            clicks: e.click_count,
        });
        node
    }

    /// Pans while dragging, else tracks the hovered node; true to repaint.
    pub fn pointer_move(&mut self, scene: Option<&Scene>, e: &MouseMoveEvent) -> bool {
        let point = self.point(e.position);
        if let Some(drag) = &mut self.drag {
            if e.pressed_button == Some(MouseButton::Left) {
                let delta = (point.0 - drag.last.0, point.1 - drag.last.1);
                if !drag.moved
                    && ((point.0 - drag.start.0).powi(2) + (point.1 - drag.start.1).powi(2)) < 16.
                {
                    return false;
                }
                drag.moved = true;
                drag.last = point;
                if let Some(scene) = scene {
                    let (w, h) = self.size();
                    self.camera.pan_by(scene.bounds, w, h, delta);
                }
                return true;
            }
            self.drag = None;
        }
        match self.hit(scene, point) {
            Some(node) => {
                if self.hovered != Some(node) || !self.pointer_over {
                    self.hovered = Some(node);
                    self.pointer_over = true;
                    self.hover.run(1., HOVER_ENTER_MS, Instant::now());
                    return true;
                }
            }
            None => {
                if self.pointer_over {
                    self.pointer_over = false;
                    self.hover.run(0., HOVER_LEAVE_MS, Instant::now());
                    return true;
                }
            }
        }
        false
    }

    /// The pointer left the stage; true to repaint.
    pub fn pointer_left(&mut self) -> bool {
        self.drag = None;
        if self.pointer_over {
            self.pointer_over = false;
            self.hover.run(0., HOVER_LEAVE_MS, Instant::now());
            return true;
        }
        false
    }

    /// Zooms around the pointer; true to repaint.
    pub fn scroll(&mut self, scene: Option<&Scene>, e: &ScrollEvent) -> bool {
        let Some(scene) = scene else {
            return false;
        };
        let dy = f64::from(css(e.delta.pixel_delta(px(20.)).y));
        if dy == 0. {
            return false;
        }
        let point = self.point(e.position);
        let (w, h) = self.size();
        self.camera
            .zoom_at(scene.bounds, w, h, point, (dy * 0.0025).exp());
        true
    }

    /// Advances the hover transition; true while it is still moving.
    pub fn tick(&mut self, now: Instant) -> bool {
        let moving = self.hover.tick(now);
        if !self.pointer_over && self.hover.value == 0. && !moving {
            self.hovered = None;
        }
        moving
    }
}
