//! The drawing of the stage: the links and the nodes, as views that keep
//! what they drew until it changes.
//!
//! The links of a big graph take far longer to draw than a frame lasts, and
//! as long again for the graphics card in every frame that shows them. So
//! they are drawn into a picture on other threads. While the camera moves,
//! that picture moves and grows with it; where it does not reach, and before
//! there is one, a sample of the links stands in. A graph small enough is
//! always drawn as it is.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    canvas, prelude::*, quad, size, AnyElement, App, Background, BorderStyle, Bounds, ContentMask,
    Context, Corners, Edges, Entity, FillRule, PathBuilder, PathStyle, Pixels, Point, RenderImage,
    StyleRefinement, Task, Window,
};
use vrcx_0_native_kit::scale::{css, px};

use super::community::{fade, hsla, mix, GraphTheme, Rgba};
use super::raster::{blend, in_bands, Curve, Rows};
use super::view::{lit_set, node_look, Camera, Frame, NodeLook, Scene};
use crate::revisions::route_visits;

const NODE_RING_SIZE: f64 = 0.1;
const EDGE_DIM_STRENGTH: f32 = 0.85;
const INTRA_EDGE_SIZE: f64 = 0.4;
const CROSS_EDGE_SIZE: f64 = 0.75;
const INTRA_EDGE_MUTE_STRENGTH: f32 = 0.82;

/// How long the camera rests before every link is drawn again.
const SETTLE: Duration = Duration::from_millis(90);
/// The cost of a link next to that of a pixel of its length. About 300 of
/// these take a microsecond.
const LINK_COST: f64 = 200.;
/// What the links may cost in a frame while the camera moves.
const MOVING_COST: f64 = 750_000.;
/// How many links the cost of all of them is estimated from.
const SAMPLE: usize = 4096;
/// How much bigger or smaller than it was drawn the picture is still shown.
const STRETCH: std::ops::Range<f64> = 0.4..8.;
/// How long after another page opened the picture is dropped.
const LET_GO: Duration = Duration::from_secs(20);
/// How far outside its part a link is cut off, so the cut does not show.
const CUT_MARGIN: f64 = 4.;

// ------------------------------------------------------------------ Geometry

fn point_of(origin: Point<Pixels>, x: f64, y: f64) -> Point<Pixels> {
    Point::new(origin.x + px(x as f32), origin.y + px(y as f32))
}

/// A rectangle in stage pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Area {
    fn of_stage((right, bottom): (f64, f64)) -> Self {
        Self {
            left: 0.,
            top: 0.,
            right,
            bottom,
        }
    }

    fn grown(&self, by: f64) -> Self {
        Self {
            left: self.left - by,
            top: self.top - by,
            right: self.right + by,
            bottom: self.bottom + by,
        }
    }

    fn holds(&self, p: (f64, f64)) -> bool {
        p.0 >= self.left && p.0 <= self.right && p.1 >= self.top && p.1 <= self.bottom
    }
}

/// Where `a t² + b t + c` is 0; not a number or out of 0..1 where it is not.
fn roots(a: f64, b: f64, c: f64) -> [f64; 2] {
    if a.abs() < 1e-9 {
        return [-c / b, f64::NAN];
    }
    let discriminant = b * b - 4. * a * c;
    if discriminant < 0. {
        return [f64::NAN; 2];
    }
    let q = -0.5 * (b + discriminant.sqrt().copysign(b));
    [q / a, c / q]
}

/// A link as it is drawn: a line from `a` to `b`, bent towards `control`,
/// and as wide as `side` to each side.
///
/// A filled ribbon, not a stroke: outlining tens of thousands of strokes
/// takes longer than the rest of the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ribbon {
    a: (f64, f64),
    control: (f64, f64),
    b: (f64, f64),
    curved: bool,
    side: (f64, f64),
}

impl Ribbon {
    fn new(a: (f64, f64), b: (f64, f64), curvature: f64, half: f64) -> Option<Self> {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx.hypot(dy);
        if length < f64::EPSILON {
            return None;
        }
        let bend = curvature.max(0.);
        Some(Self {
            a,
            b,
            // `pathCurved`: the control point stands off the middle of the
            // link by `curvature` of its length.
            control: ((a.0 + b.0) / 2. + dy * bend, (a.1 + b.1) / 2. - dx * bend),
            curved: bend > 0.,
            side: (dy / length * half, -dx / length * half),
        })
    }

    /// The control point of the piece from `s` to `t`; its ends are at
    /// `(s, s)` and `(t, t)`.
    fn blossom(&self, s: f64, t: f64) -> (f64, f64) {
        let (first, second, third) = ((1. - s) * (1. - t), (1. - s) * t + s * (1. - t), s * t);
        (
            first * self.a.0 + second * self.control.0 + third * self.b.0,
            first * self.a.1 + second * self.control.1 + third * self.b.1,
        )
    }

    /// The shortest piece with everything of it inside `area`.
    fn cut_to(&self, area: &Area) -> Option<Self> {
        let of = |a: f64, b: f64, c: f64| (a.min(b).min(c), a.max(b).max(c));
        let x = of(self.a.0, self.control.0, self.b.0);
        let y = of(self.a.1, self.control.1, self.b.1);
        if x.1 < area.left || x.0 > area.right || y.1 < area.top || y.0 > area.bottom {
            return None;
        }
        if area.holds((x.0, y.0)) && area.holds((x.1, y.1)) {
            return Some(*self);
        }
        // The ends, and where the line crosses a side of the area.
        let mut cuts = [0.; 10];
        let mut last = 0;
        for (a, control, b, low, high) in [
            (self.a.0, self.control.0, self.b.0, area.left, area.right),
            (self.a.1, self.control.1, self.b.1, area.top, area.bottom),
        ] {
            for side in [low, high] {
                for t in roots(a - 2. * control + b, 2. * (control - a), a - side) {
                    if t > 0. && t < 1. {
                        last += 1;
                        cuts[last] = t;
                    }
                }
            }
        }
        last += 1;
        cuts[last] = 1.;
        let cuts = &mut cuts[..=last];
        cuts.sort_unstable_by(f64::total_cmp);
        let mut kept: Option<(f64, f64)> = None;
        for piece in cuts.windows(2) {
            let middle = (piece[0] + piece[1]) / 2.;
            if area.holds(self.blossom(middle, middle)) {
                kept = Some((kept.map_or(piece[0], |(from, _)| from), piece[1]));
            }
        }
        let (from, to) = kept?;
        Some(Self {
            a: self.blossom(from, from),
            control: self.blossom(from, to),
            b: self.blossom(to, to),
            ..*self
        })
    }

    fn cost(&self) -> f64 {
        LINK_COST + (self.b.0 - self.a.0).abs() + (self.b.1 - self.a.1).abs()
    }

    fn add_to(&self, path: &mut PathBuilder, origin: Point<Pixels>) {
        let at = |p: (f64, f64), side: f64| {
            point_of(origin, p.0 + self.side.0 * side, p.1 + self.side.1 * side)
        };
        path.move_to(at(self.a, 1.));
        if self.curved {
            path.curve_to(at(self.b, 1.), at(self.control, 1.));
            path.line_to(at(self.b, -1.));
            path.curve_to(at(self.a, -1.), at(self.control, -1.));
        } else {
            path.line_to(at(self.b, 1.));
            path.line_to(at(self.b, -1.));
            path.line_to(at(self.a, -1.));
        }
        path.close();
    }
}

/// The links of a scene on the stage.
struct Links<'a> {
    links: &'a [(usize, usize)],
    cross: &'a [bool],
    /// The nodes' radii.
    sizes: &'a [f64],
    /// The nodes in stage pixels.
    screen: &'a [(f64, f64)],
    stage: (f64, f64),
    /// What is drawn, in stage pixels.
    area: Area,
    curvature: f64,
}

impl<'a> Links<'a> {
    fn of(scene: &'a Scene, screen: &'a [(f64, f64)], stage: (f64, f64), curvature: f64) -> Self {
        Self {
            links: &scene.graph.links,
            cross: &scene.cross,
            sizes: &scene.sizes,
            screen,
            stage,
            area: Area::of_stage(stage).grown(CUT_MARGIN),
            curvature,
        }
    }

    /// Link `e` as far as it can be seen.
    fn ribbon(&self, e: usize) -> Option<Ribbon> {
        let (s, t) = self.links[e];
        let (a, b) = (self.screen[s], self.screen[t]);
        let (w, h) = self.stage;
        // Off the stage on one side: skipped.
        if (a.0 < 0. && b.0 < 0.)
            || (a.1 < 0. && b.1 < 0.)
            || (a.0 > w && b.0 > w)
            || (a.1 > h && b.1 > h)
        {
            return None;
        }
        let width = if self.cross[e] {
            CROSS_EDGE_SIZE
        } else {
            INTRA_EDGE_SIZE
        };
        let half = width / 2.;
        // Under the bigger of its nodes, which is drawn at least this big.
        let hidden = self.sizes[s].max(self.sizes[t]) - half - 2.;
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        if hidden > 0. && dx * dx + dy * dy <= hidden * hidden {
            return None;
        }
        Ribbon::new(a, b, self.curvature, half)?.cut_to(&self.area)
    }

    /// Paints `links` until their cost reaches `budget`: those within a
    /// community first, each kind in one path of its own colour.
    fn paint(
        &self,
        links: impl Iterator<Item = usize>,
        budget: f64,
        color: impl Fn(bool) -> Rgba,
        origin: Point<Pixels>,
        window: &mut Window,
    ) {
        let mut paths: [Option<PathBuilder>; 2] = [None, None];
        let mut cost = 0.;
        for e in links {
            let Some(ribbon) = self.ribbon(e) else {
                continue;
            };
            let path = paths[usize::from(self.cross[e])].get_or_insert_with(|| {
                PathBuilder::fill().with_style(PathStyle::Fill(gpui::FillOptions {
                    fill_rule: FillRule::NonZero,
                }))
            });
            ribbon.add_to(path, origin);
            cost += ribbon.cost();
            if cost >= budget {
                break;
            }
        }
        for (path, cross) in paths.into_iter().zip([false, true]) {
            if let Some(Ok(path)) = path.map(PathBuilder::build) {
                window.paint_path(path, hsla(color(cross)));
            }
        }
    }
}

fn stage_size(bounds: Bounds<Pixels>) -> (f64, f64) {
    (
        f64::from(css(bounds.size.width)),
        f64::from(css(bounds.size.height)),
    )
}

fn on_screen(scene: &Scene, camera: &Camera, (w, h): (f64, f64)) -> Vec<(f64, f64)> {
    let projection = camera.projection(scene.bounds, w, h);
    scene
        .positions
        .iter()
        .map(|p| projection.project(*p))
        .collect()
}

fn fill(bounds: Bounds<Pixels>, color: Rgba, window: &mut Window) {
    window.paint_quad(quad(
        bounds,
        Corners::all(px(0.)),
        Background::from(hsla(color)),
        Edges::all(px(0.)),
        hsla(color),
        BorderStyle::default(),
    ));
}

// --------------------------------------------------------------------- Links

/// What the resting links are drawn from.
#[derive(Clone)]
struct LinkLook {
    scene: Rc<Scene>,
    camera: Camera,
    cross_only: bool,
    dark: bool,
    curvature: f64,
    size: (f64, f64),
}

impl LinkLook {
    /// Whether at most the camera and the stage's size differ.
    fn same_links(&self, other: &Self) -> bool {
        self.cross_only == other.cross_only
            && self.dark == other.dark
            && self.curvature == other.curvature
            && (Rc::ptr_eq(&self.scene, &other.scene) || self.scene.same_links(&other.scene))
    }

    fn same_place(&self, other: &Self) -> bool {
        self.camera == other.camera && self.size == other.size
    }

    /// What all the links on the stage cost to draw.
    fn cost(&self) -> f64 {
        let screen = on_screen(&self.scene, &self.camera, self.size);
        let links = Links::of(&self.scene, &screen, self.size, self.curvature);
        let all = self.scene.graph.links.len();
        let taken = all.min(SAMPLE);
        let cost: f64 = (0..taken)
            .filter_map(|e| links.ribbon(e))
            .map(|ribbon| ribbon.cost())
            .sum();
        cost * all as f64 / taken.max(1) as f64
    }

    /// Everything the picture is drawn from, `width` by `height` of it.
    fn job(&self, (width, height): (usize, usize)) -> Job {
        let theme = GraphTheme::new(self.dark);
        Job {
            links: self.scene.graph.links.clone(),
            cross: self.scene.cross.clone(),
            sizes: self.scene.sizes.clone(),
            screen: on_screen(&self.scene, &self.camera, self.size),
            stage: self.size,
            curvature: self.curvature,
            background: theme.background,
            colors: [false, true].map(|cross| resting_color(&theme, self.cross_only, cross)),
            width,
            height,
        }
    }

    /// Where a picture of `self` lies on the stage of `now`, and how much
    /// bigger it is there.
    fn moved_to(&self, now: &Self) -> (Area, f64) {
        let then = self
            .camera
            .projection(self.scene.bounds, self.size.0, self.size.1);
        let now = now
            .camera
            .projection(now.scene.bounds, now.size.0, now.size.1);
        let (left, top) = now.project(then.unproject((0., 0.)));
        let (right, bottom) = now.project(then.unproject(self.size));
        let area = Area {
            left,
            top,
            right,
            bottom,
        };
        (area, now.scale / then.scale)
    }
}

/// What the picture of the links is drawn from.
struct Job {
    links: Vec<(usize, usize)>,
    cross: Vec<bool>,
    sizes: Vec<f64>,
    screen: Vec<(f64, f64)>,
    stage: (f64, f64),
    curvature: f64,
    background: Rgba,
    /// Of the links within a community, and of the others.
    colors: [Rgba; 2],
    width: usize,
    height: usize,
}

impl Job {
    fn run(&self, stop: &AtomicBool) -> Option<RenderImage> {
        let (kx, ky) = (
            self.width as f64 / self.stage.0,
            self.height as f64 / self.stage.1,
        );
        let bytes = in_bands(self.height, stop, |top, height| {
            let links = Links {
                links: &self.links,
                cross: &self.cross,
                sizes: &self.sizes,
                screen: &self.screen,
                stage: self.stage,
                area: Area {
                    top: top as f64 / ky,
                    bottom: (top + height) as f64 / ky,
                    ..Area::of_stage(self.stage)
                }
                .grown(CUT_MARGIN),
                curvature: self.curvature,
            };
            let mut kinds = [false, true].map(|_| Rows::new(self.width, top, height));
            for e in 0..self.links.len() {
                if e % 1024 == 0 && stop.load(Ordering::Relaxed) {
                    return Vec::new();
                }
                let Some(ribbon) = links.ribbon(e) else {
                    continue;
                };
                let at = |p: (f64, f64)| (p.0 * kx, p.1 * ky);
                kinds[usize::from(self.cross[e])].draw(&Curve {
                    a: at(ribbon.a),
                    control: at(ribbon.control),
                    b: at(ribbon.b),
                    width: 2. * ribbon.side.0.hypot(ribbon.side.1) * kx,
                });
            }
            let [within, between] = &kinds;
            blend(
                self.background,
                (within, self.colors[0]),
                (between, self.colors[1]),
            )
        })?;
        let pixels = image::RgbaImage::from_raw(self.width as u32, self.height as u32, bytes)?;
        Some(RenderImage::new(vec![image::Frame::new(pixels)]))
    }
}

/// The links as they were drawn once.
struct Picture {
    look: LinkLook,
    image: Arc<RenderImage>,
}

/// Stops the threads of a picture nobody waits for any more.
struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The background and the resting links, until their cost reaches `budget`.
struct LinkView {
    look: LinkLook,
    budget: f64,
}

impl LinkView {
    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let look = &self.look;
        let theme = GraphTheme::new(look.dark);
        let stage = stage_size(bounds);
        let screen = on_screen(&look.scene, &look.camera, stage);
        fill(bounds, theme.background, window);
        Links::of(&look.scene, &screen, stage, look.curvature).paint(
            0..look.scene.graph.links.len(),
            self.budget,
            |cross| resting_color(&theme, look.cross_only, cross),
            bounds.origin,
            window,
        );
    }
}

impl Render for LinkView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let view = Self {
            look: self.look.clone(),
            ..*self
        };
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| view.paint(bounds, window),
        )
        .size_full()
    }
}

fn resting_color(theme: &GraphTheme, cross_only: bool, cross: bool) -> Rgba {
    let base = if cross { theme.edge_cross } else { theme.edge };
    if cross_only && !cross {
        mix(base, theme.background, INTRA_EDGE_MUTE_STRENGTH)
    } else {
        base
    }
}

// --------------------------------------------------------------------- Nodes

/// What is drawn over the resting links: the fade of a hover, the links of
/// the hovered node and the nodes.
struct NodeView {
    scene: Rc<Scene>,
    frame: Frame,
    dark: bool,
    curvature: f64,
    /// The nodes drawn with a picture, in order.
    images: Rc<Vec<usize>>,
}

impl NodeView {
    /// Whether `other` paints the same.
    fn same(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.scene, &other.scene)
            && self.frame == other.frame
            && self.dark == other.dark
            && self.curvature == other.curvature
            && self.images == other.images
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let (scene, frame) = (&*self.scene, &self.frame);
        if scene.graph.nodes.is_empty() {
            return;
        }
        let theme = GraphTheme::new(self.dark);
        let stage = stage_size(bounds);
        let screen = on_screen(scene, &frame.camera, stage);
        if frame.dim > 0. {
            // Over the links this gives the colour each has when it is mixed
            // with the background, without drawing them again.
            let veil = fade(theme.background, frame.dim * EDGE_DIM_STRENGTH);
            fill(bounds, veil, window);
            if let Some(hovered) = frame.hovered {
                let links = Links::of(scene, &screen, stage, self.curvature);
                let incident = scene
                    .graph
                    .links
                    .iter()
                    .enumerate()
                    .filter(|(_, (s, t))| *s == hovered || *t == hovered)
                    .map(|(e, _)| e);
                let color = |cross| {
                    let base = resting_color(&theme, false, cross);
                    mix(base, theme.edge_active, frame.dim)
                };
                links.paint(incident, f64::INFINITY, color, bounds.origin, window);
            }
        }

        // Nodes, by z.
        let lit = lit_set(scene, frame.hovered);
        let mut looks: Vec<(usize, NodeLook)> = (0..scene.graph.nodes.len())
            .map(|i| {
                let has_image = self.images.binary_search(&i).is_ok();
                (i, node_look(scene, frame, &theme, &lit, i, has_image))
            })
            .filter(|(i, look)| {
                let ((x, y), r) = (screen[*i], look.radius);
                !(x + r < 0. || y + r < 0. || x - r > stage.0 || y - r > stage.1)
            })
            .collect();
        looks.sort_by_key(|(_, look)| look.z);
        // One layer: placed one by one, thousands of overlapping quads are
        // each looked up against all the others.
        window.paint_layer(|window| {
            for (i, look) in looks {
                let (x, y) = screen[i];
                let centre = point_of(bounds.origin, x, y);
                paint_node(&look, scene.hollow[i], centre, window);
            }
        });
    }
}

impl Render for NodeView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let view = Self {
            scene: self.scene.clone(),
            images: self.images.clone(),
            ..*self
        };
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| view.paint(bounds, window),
        )
        .size_full()
    }
}

fn paint_node(look: &NodeLook, hollow: bool, centre: Point<Pixels>, window: &mut Window) {
    let r = look.radius;
    let ring = if hollow {
        r * (NODE_RING_SIZE + 0.24)
    } else {
        r * NODE_RING_SIZE
    };
    let node_bounds = Bounds::new(
        point_of(centre, -r, -r),
        size(px((r * 2.) as f32), px((r * 2.) as f32)),
    );
    window.paint_quad(quad(
        node_bounds,
        Corners::all(px(r as f32)),
        Background::from(hsla(look.fill)),
        Edges::all(px(ring as f32)),
        hsla(look.border),
        BorderStyle::default(),
    ));
}

// --------------------------------------------------------------------- Stage

/// What the stage shows.
pub(super) struct StageLook {
    pub scene: Rc<Scene>,
    pub frame: Frame,
    pub dark: bool,
    pub curvature: f64,
    /// The nodes drawn with a picture, in order.
    pub images: Vec<usize>,
    /// The stage's size.
    pub size: (f64, f64),
}

/// What the stage is drawn with, kept while it draws the same.
#[derive(Default)]
pub(super) struct StagePainter {
    links: Option<LinkLook>,
    /// All the links of a small graph, or a sample of a big one's where the
    /// picture does not reach.
    drawn: Option<Entity<LinkView>>,
    picture: Rc<RefCell<Option<Picture>>>,
    /// The next picture, once it is ready.
    next: Rc<RefCell<Option<Picture>>>,
    drawing: Option<Task<()>>,
    /// Which page opening the stage was last drawn after.
    visit: Rc<Cell<u64>>,
    letting_go: Option<Task<()>>,
    nodes: Option<Entity<NodeView>>,
}

impl StagePainter {
    /// The layers of the stage, the lowest first. `cx` is of the view that
    /// shows them, which is drawn again when the picture is ready.
    pub fn layers<V: 'static>(
        &mut self,
        look: StageLook,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Vec<AnyElement> {
        // Not measured yet.
        if look.size.0 <= 0. || look.size.1 <= 0. {
            return Vec::new();
        }
        self.visit.set(route_visits());
        let picture = self.update_links(
            LinkLook {
                scene: look.scene.clone(),
                camera: look.frame.camera,
                cross_only: look.frame.cross_only,
                dark: look.dark,
                curvature: look.curvature,
                size: look.size,
            },
            window,
            cx,
        );
        let next = NodeView {
            scene: look.scene,
            frame: look.frame,
            dark: look.dark,
            curvature: look.curvature,
            images: Rc::new(look.images),
        };
        let nodes = match self.nodes.take() {
            Some(kept) if kept.read(cx).same(&next) => kept,
            // A new view: nothing kept of the old one applies.
            _ => cx.new(|_| next),
        };
        self.nodes = Some(nodes.clone());

        let style = || StyleRefinement::default().absolute().size_full();
        self.drawn
            .iter()
            .map(|view| view.clone().cached(style()).into_any_element())
            .chain(picture)
            .chain([nodes.cached(style()).into_any_element()])
            .collect()
    }

    /// Returns the picture where it now belongs, if it shows.
    fn update_links<V: 'static>(
        &mut self,
        look: LinkLook,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Option<AnyElement> {
        let same_links = self.links.as_ref().is_some_and(|l| l.same_links(&look));
        let same_place = self.links.as_ref().is_some_and(|l| l.same_place(&look));
        if let Some(next) = self.next.take() {
            self.drawing = None;
            drop_picture(self.picture.replace(Some(next)), Some(window), cx);
        }
        let changed = !(same_links && same_place);
        if changed {
            self.drawn = None;
            self.drawing = None;
        }
        if !same_links {
            drop_picture(self.picture.take(), Some(window), cx);
        }
        let first = self.links.is_none();
        self.links = Some(look.clone());
        if self.drawn.is_none() && look.cost() <= MOVING_COST {
            drop_picture(self.picture.take(), Some(window), cx);
            self.drawn = Some(cx.new(|_| LinkView {
                look,
                budget: f64::INFINITY,
            }));
            return None;
        }
        if self
            .drawn
            .as_ref()
            .is_some_and(|view| view.read(cx).budget.is_infinite())
        {
            return None;
        }

        let shown = self.picture.borrow().as_ref().and_then(|picture| {
            let (area, stretch) = picture.look.moved_to(&look);
            STRETCH
                .contains(&stretch)
                .then(|| (picture.image.clone(), area))
        });
        let (w, h) = look.size;
        let covers = shown.as_ref().is_some_and(|(_, area)| {
            area.left < 0.5 && area.top < 0.5 && area.right > w - 0.5 && area.bottom > h - 0.5
        });
        if covers {
            self.drawn = None;
        } else if self.drawn.is_none() {
            self.drawn = Some(cx.new(|_| LinkView {
                look: look.clone(),
                budget: MOVING_COST,
            }));
        }
        let current = self
            .picture
            .borrow()
            .as_ref()
            .is_some_and(|picture| picture.look.same_place(&look));
        if !current && self.drawing.is_none() {
            let wait = if first { Duration::ZERO } else { SETTLE };
            self.draw_picture(look, wait, window, cx);
        }
        self.let_go_when_left(cx);
        let (image, area) = shown?;
        let element = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let place = Bounds::from_corners(
                    point_of(bounds.origin, area.left, area.top),
                    point_of(bounds.origin, area.right, area.bottom),
                );
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    let painted =
                        window.paint_image(place, place, Corners::default(), image, 0, false);
                    if let Err(error) = painted {
                        tracing::warn!(%error, "mutual graph: the links were not painted");
                    }
                });
            },
        );
        Some(element.absolute().size_full().into_any_element())
    }

    /// Draws the picture for `look` once the camera has not moved for
    /// `wait`; the next move drops the task.
    fn draw_picture<V: 'static>(
        &mut self,
        look: LinkLook,
        wait: Duration,
        window: &Window,
        cx: &mut Context<V>,
    ) {
        let scale = window.scale_factor();
        let device = |css: f64| ((f32::from(px(css as f32)) * scale).round() as usize).max(1);
        let size = (device(look.size.0), device(look.size.1));
        let next = self.next.clone();
        self.drawing = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(wait).await;
            let job = look.job(size);
            let stop = Arc::new(AtomicBool::new(false));
            let _stop = StopOnDrop(stop.clone());
            let image = cx
                .background_executor()
                .spawn(async move { job.run(&stop) })
                .await;
            let Some(image) = image else {
                return;
            };
            next.replace(Some(Picture {
                look,
                image: Arc::new(image),
            }));
            let _ = view.update(cx, |_, cx| cx.notify());
        }));
    }

    /// Frees the picture a while after another page opened. The page is not
    /// drawn then, so this is not left to the next draw.
    fn let_go_when_left<V: 'static>(&mut self, cx: &mut Context<V>) {
        if self.letting_go.is_some() {
            return;
        }
        let (picture, visit) = (self.picture.clone(), self.visit.clone());
        self.letting_go = Some(cx.spawn(async move |_, cx| loop {
            cx.background_executor().timer(LET_GO).await;
            if visit.get() != route_visits() {
                let old = picture.take();
                cx.update(|cx| drop_picture(old, None, cx));
            }
        }));
    }

    /// Frees the picture, for a view that goes away.
    pub fn release(&mut self, cx: &mut App) {
        drop_picture(self.picture.take(), None, cx);
    }
}

fn drop_picture(picture: Option<Picture>, window: Option<&mut Window>, cx: &mut App) {
    if let Some(picture) = picture {
        cx.drop_image(picture.image, window);
    }
}

#[cfg(test)]
mod tests {
    use super::super::community::Assignment;
    use super::super::model::{Graph, LAYOUT_DEFAULTS};
    use super::*;

    const AREA: Area = Area {
        left: 0.,
        top: 0.,
        right: 100.,
        bottom: 100.,
    };

    fn near(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
    }

    #[test]
    fn a_link_inside_the_area_is_not_cut() {
        for curvature in [0., 0.2] {
            let ribbon = Ribbon::new((20., 20.), (80., 60.), curvature, 0.2).unwrap();
            assert_eq!(ribbon.cut_to(&AREA), Some(ribbon));
        }
    }

    #[test]
    fn a_link_that_misses_the_area_is_dropped() {
        let beside = Ribbon::new((-50., 0.), (-10., 80.), 0., 0.2).unwrap();
        assert_eq!(beside.cut_to(&AREA), None);
        // Its box overlaps the area, the line does not.
        let past = Ribbon::new((-60., 50.), (50., -60.), 0., 0.2).unwrap();
        assert_eq!(past.cut_to(&AREA), None);
    }

    #[test]
    fn a_cut_link_keeps_its_course() {
        let straight = Ribbon::new((-100., 50.), (300., 50.), 0., 0.2).unwrap();
        let cut = straight.cut_to(&AREA).unwrap();
        assert!(near(cut.a, (0., 50.)) && near(cut.b, (100., 50.)));
        assert_eq!(cut.side, straight.side);

        let curved = Ribbon::new((-100., 30.), (300., 70.), 0.2, 0.2).unwrap();
        let cut = curved.cut_to(&AREA).unwrap();
        assert!(cut.a.0.abs() < 1e-6 || cut.a.1.abs() < 1e-6 || (cut.a.1 - 100.).abs() < 1e-6);
        // The middle of the piece lies on the whole curve.
        let on_piece = cut.blossom(0.5, 0.5);
        let closest = (0..=100_000)
            .map(|i| f64::from(i) / 100_000.)
            .map(|t| curved.blossom(t, t))
            .map(|p| (p.0 - on_piece.0).hypot(p.1 - on_piece.1))
            .fold(f64::INFINITY, f64::min);
        assert!(closest < 0.01);
    }

    #[test]
    fn a_curve_that_leaves_and_returns_stays_whole_between() {
        // Over the top side, with both ends inside.
        let bulging = Ribbon::new((10., 5.), (90., 5.), 0.2, 0.2).unwrap();
        assert!(bulging.blossom(0.5, 0.5).1 < 0.);
        let cut = bulging.cut_to(&AREA).unwrap();
        assert!(near(cut.a, bulging.a) && near(cut.b, bulging.b));
    }

    fn look(camera: Camera, size: (f64, f64)) -> LinkLook {
        let scene = Scene::new(
            Graph::default(),
            &Assignment::default(),
            Vec::new(),
            &LAYOUT_DEFAULTS,
        );
        LinkLook {
            scene: Rc::new(Scene {
                bounds: (0., 0., 10., 10.),
                ..scene
            }),
            camera,
            cross_only: false,
            dark: true,
            curvature: 0.,
            size,
        }
    }

    #[test]
    fn the_picture_follows_the_camera() {
        let size = (400., 300.);
        let camera = |zoom, centre| Camera { zoom, centre };
        let before = look(camera(1., (5., 5.)), size);
        let (area, stretch) = before.moved_to(&before);
        assert_eq!(stretch, 1.);
        assert!(near((area.left, area.top), (0., 0.)));
        assert!(near((area.right, area.bottom), size));
        // Twice as close: twice as big around the middle.
        let (area, stretch) = before.moved_to(&look(camera(2., (5., 5.)), size));
        assert!((stretch - 2.).abs() < 1e-9);
        assert!(near((area.left, area.top), (-200., -150.)));
        assert!(near((area.right, area.bottom), (600., 450.)));
    }

    #[test]
    fn a_picture_no_one_waits_for_stops() {
        let job = look(Camera::fitted((0., 0., 10., 10.)), (40., 30.)).job((40, 30));
        assert!(job.run(&AtomicBool::new(false)).is_some());
        let stop = Arc::new(AtomicBool::new(false));
        drop(StopOnDrop(stop.clone()));
        assert!(job.run(&stop).is_none());
    }
}
