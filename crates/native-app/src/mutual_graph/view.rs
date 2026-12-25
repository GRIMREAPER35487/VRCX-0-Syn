//! The stage: the laid-out scene, its camera (pan and zoom), the hover and
//! selection transitions, hit testing, label choice and the paint of
//! edges and nodes (`mutualFriendsSigmaGraph.ts`'s reducers and sigma's
//! renderer).

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    canvas, prelude::*, quad, size, Background, BorderStyle, Bounds, Context, Corners, Edges,
    FillRule, PathBuilder, PathStyle, Pixels, Point, Window,
};
use vrcx_0_native_kit::scale::{css, px};

use super::community::{fade, hsla, mix, Assignment, GraphTheme, Rgba};
use super::label_placement::LabelSide;
use super::layout::{node_sizes, separate_communities, MIN_NODE_SIZE};
use super::model::{is_unavailable, Graph, LayoutSettings};

/// `NODE_LABEL_THRESHOLD`: nodes drawn smaller than this get no resting label.
pub const LABEL_THRESHOLD: f64 = 10.;
/// `LABEL_GRID_CELL_SIZE`.
pub const LABEL_CELL: f64 = 140.;
/// `LABEL_DENSITY`: labels per grid cell at the fitted zoom, scaled by the
/// zoom squared as sigma's label grid does.
pub const LABEL_DENSITY: f64 = 0.7;
/// `LABEL_FONT_SIZE` and `LABEL_MARGIN`.
pub const LABEL_FONT: f32 = 14.;
pub const LABEL_MARGIN: f64 = 5.;
const NODE_RING_SIZE: f64 = 0.1;
const HOVER_IMAGE_NODE_SIZE: f64 = 12.;
const SELECTED_SIZE_SCALE: f64 = 0.35;
const HOVER_SIZE_SCALE: f64 = 0.55;
const NODE_DIM_STRENGTH: f32 = 0.9;
const EDGE_DIM_STRENGTH: f32 = 0.85;
const INTRA_EDGE_SIZE: f32 = 0.4;
const CROSS_EDGE_SIZE: f32 = 0.75;
const INTRA_EDGE_MUTE_STRENGTH: f32 = 0.82;
/// `HOVER_ENTER_DURATION`, `HOVER_LEAVE_DURATION`, `SELECTION_DURATION` (ms).
pub const HOVER_ENTER_MS: f32 = 140.;
pub const HOVER_LEAVE_MS: f32 = 110.;
pub const SELECTION_MS: f32 = 180.;
/// The ring colour of a node (`NODE_RING_COLOR`).
const RING: Rgba = [242., 242., 242., 1.];
/// The room left around the graph when it is fitted to the stage (sigma's
/// default `stagePadding`).
const FIT_PADDING: f64 = 30.;
const ZOOM_MIN: f64 = 0.05;
const ZOOM_MAX: f64 = 60.;

/// Everything about the laid-out graph that painting and hit testing read.
pub struct Scene {
    pub graph: Graph,
    /// Node index to community (-1 when unassigned) and whether named.
    pub community: Vec<i64>,
    pub named: Vec<bool>,
    pub base_positions: Vec<(f64, f64)>,
    pub positions: Vec<(f64, f64)>,
    pub sizes: Vec<f64>,
    pub hollow: Vec<bool>,
    /// Per link: joins two different (assigned) communities.
    pub cross: Vec<bool>,
    pub neighbors: Vec<Vec<usize>>,
    pub index_of: HashMap<String, usize>,
    pub bounds: (f64, f64, f64, f64),
}

impl Scene {
    /// `buildSigmaGraph` for a graph whose base positions are known.
    pub fn new(
        graph: Graph,
        assignment: &Assignment,
        base_positions: Vec<(f64, f64)>,
        settings: &LayoutSettings,
    ) -> Self {
        let community: Vec<i64> = graph
            .nodes
            .iter()
            .map(|n| assignment.community_of.get(&n.id).map_or(-1, |c| *c as i64))
            .collect();
        let named: Vec<bool> = community
            .iter()
            .map(|c| {
                *c >= 0
                    && assignment
                        .communities
                        .get(*c as usize)
                        .is_some_and(|c| c.is_named)
            })
            .collect();
        let cross = graph
            .links
            .iter()
            .map(|(s, t)| {
                community[*s] != community[*t] && community[*s] >= 0 && community[*t] >= 0
            })
            .collect();
        let mut neighbors = vec![Vec::new(); graph.nodes.len()];
        for (s, t) in &graph.links {
            neighbors[*s].push(*t);
            neighbors[*t].push(*s);
        }
        let index_of = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.clone(), i))
            .collect();
        let mut scene = Self {
            sizes: node_sizes(&graph, MIN_NODE_SIZE),
            hollow: graph.nodes.iter().map(is_unavailable).collect(),
            positions: Vec::new(),
            bounds: (0., 0., 1., 1.),
            graph,
            community,
            named,
            base_positions,
            cross,
            neighbors,
            index_of,
        };
        scene.apply_separation(settings);
        scene
    }

    /// The base positions, only for a graph with the same nodes in the same
    /// order as the one they were laid out for: a scene built from any other
    /// graph would misplace names or index past the positions.
    pub fn positions_for(&self, graph: &Graph) -> Option<Vec<(f64, f64)>> {
        let same = self.base_positions.len() == graph.nodes.len()
            && self.graph.nodes.len() == graph.nodes.len()
            && self
                .graph
                .nodes
                .iter()
                .zip(&graph.nodes)
                .all(|(a, b)| a.id == b.id);
        same.then(|| self.base_positions.clone())
    }

    /// `applyMutualFriendsCommunitySeparation` (live, without a new layout).
    pub fn apply_separation(&mut self, settings: &LayoutSettings) {
        self.positions = separate_communities(&self.base_positions, &self.community, settings);
        let mut b = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        for (x, y) in &self.positions {
            b = (b.0.min(*x), b.1.min(*y), b.2.max(*x), b.3.max(*y));
        }
        self.bounds = if self.positions.is_empty() {
            (0., 0., 1., 1.)
        } else {
            b
        };
    }

    /// The community colour of node `i`.
    pub fn base_color(&self, i: usize, theme: &GraphTheme) -> Rgba {
        theme.community_color(self.community[i], self.named[i])
    }
}

// -------------------------------------------------------------------- Camera

/// The camera: a zoom over the fitted graph and its centre in graph units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub zoom: f64,
    pub centre: (f64, f64),
}

impl Camera {
    /// The default camera for a scene (everything in view).
    pub fn fitted(bounds: (f64, f64, f64, f64)) -> Self {
        Self {
            zoom: 1.,
            centre: ((bounds.0 + bounds.2) / 2., (bounds.1 + bounds.3) / 2.),
        }
    }

    pub fn projection(&self, bounds: (f64, f64, f64, f64), width: f64, height: f64) -> Projection {
        let span = (bounds.2 - bounds.0).max(bounds.3 - bounds.1).max(1e-6);
        let room = (width.min(height) - 2. * FIT_PADDING).max(10.);
        Projection {
            scale: room / span * self.zoom,
            centre: self.centre,
            width,
            height,
        }
    }

    /// Zooms by `factor`, keeping the point under `cursor` where it is.
    pub fn zoom_at(
        &mut self,
        bounds: (f64, f64, f64, f64),
        width: f64,
        height: f64,
        cursor: (f64, f64),
        factor: f64,
    ) {
        let before = self.projection(bounds, width, height);
        let anchor = before.unproject(cursor);
        self.zoom = (self.zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        let after = self.projection(bounds, width, height);
        self.centre = (
            anchor.0 - (cursor.0 - width / 2.) / after.scale,
            anchor.1 - (cursor.1 - height / 2.) / after.scale,
        );
    }

    /// Drags the view by a pointer movement in pixels.
    pub fn pan_by(
        &mut self,
        bounds: (f64, f64, f64, f64),
        width: f64,
        height: f64,
        delta: (f64, f64),
    ) {
        let p = self.projection(bounds, width, height);
        self.centre = (
            self.centre.0 - delta.0 / p.scale,
            self.centre.1 - delta.1 / p.scale,
        );
    }
}

/// Graph units to stage pixels.
#[derive(Clone, Copy, Debug)]
pub struct Projection {
    pub scale: f64,
    pub centre: (f64, f64),
    pub width: f64,
    pub height: f64,
}

impl Projection {
    pub fn project(&self, p: (f64, f64)) -> (f64, f64) {
        (
            self.width / 2. + (p.0 - self.centre.0) * self.scale,
            self.height / 2. + (p.1 - self.centre.1) * self.scale,
        )
    }

    pub fn unproject(&self, p: (f64, f64)) -> (f64, f64) {
        (
            self.centre.0 + (p.0 - self.width / 2.) / self.scale,
            self.centre.1 + (p.1 - self.height / 2.) / self.scale,
        )
    }
}

// --------------------------------------------------------------- Transitions

fn ease_out(progress: f32) -> f32 {
    1. - (1. - progress).powi(3)
}

/// `GraphTransition`: a value eased towards a target over a duration.
#[derive(Clone, Copy, Debug)]
pub struct Transition {
    pub value: f32,
    from: f32,
    target: f32,
    started: Option<Instant>,
    duration_ms: f32,
}

impl Transition {
    pub const fn new(value: f32) -> Self {
        Self {
            value,
            from: value,
            target: value,
            started: None,
            duration_ms: 0.,
        }
    }

    /// `runTransition`.
    pub fn run(&mut self, target: f32, duration_ms: f32, now: Instant) {
        self.from = self.value;
        self.target = target;
        if self.from == target || duration_ms <= 0. {
            self.value = target;
            self.started = None;
            return;
        }
        self.duration_ms = duration_ms;
        self.started = Some(now);
    }

    /// Advances to `now`; true while it is still moving.
    pub fn tick(&mut self, now: Instant) -> bool {
        let Some(started) = self.started else {
            return false;
        };
        let elapsed = now.saturating_duration_since(started).as_secs_f32() * 1000.;
        let progress = (elapsed / self.duration_ms).min(1.);
        self.value = self.from + (self.target - self.from) * ease_out(progress);
        if progress >= 1. {
            self.value = self.target;
            self.started = None;
            return false;
        }
        true
    }

    #[cfg(test)]
    pub fn active(&self) -> bool {
        self.started.is_some()
    }
}

// ----------------------------------------------------------------- Hit test

/// The node under `point` (stage pixels): the nearest centre among those
/// whose drawn circle holds it, the larger on ties.
pub fn hit_test(
    scene: &Scene,
    projection: &Projection,
    point: (f64, f64),
    radius_of: impl Fn(usize) -> f64,
) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (i, position) in scene.positions.iter().enumerate() {
        let (x, y) = projection.project(*position);
        let d2 = (x - point.0).powi(2) + (y - point.1).powi(2);
        let r = radius_of(i);
        if d2 > r * r {
            continue;
        }
        if best.is_none_or(|(_, current)| d2 < current) {
            best = Some((i, d2));
        }
    }
    best.map(|(i, _)| i)
}

// ------------------------------------------------------------------ Frame

/// What a frame is drawn from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub camera: Camera,
    pub hovered: Option<usize>,
    pub selected: Option<usize>,
    /// `hoverTransition.value` and `selectionTransition.value`.
    pub dim: f32,
    pub selection: f32,
    pub cross_only: bool,
    pub images_on_hover: bool,
}

/// A node as it is drawn this frame.
#[derive(Clone, Copy, Debug)]
pub struct NodeLook {
    pub radius: f64,
    pub fill: Rgba,
    pub border: Rgba,
    pub lit: bool,
    pub z: u8,
}

/// `reduceNode`'s colours, size and z for node `i`. `has_image` is whether
/// the node has a picture that grows it while lit.
pub fn node_look(
    scene: &Scene,
    frame: &Frame,
    theme: &GraphTheme,
    lit_neighbors: &[bool],
    i: usize,
    has_image: bool,
) -> NodeLook {
    let base_color = scene.base_color(i, theme);
    let base_size = scene.sizes[i];
    let is_selected = frame.selected == Some(i);
    let is_hovered = frame.hovered == Some(i);
    let is_neighbor = lit_neighbors.get(i).copied().unwrap_or(false);
    let dim = frame.dim;
    let selection = if is_selected { frame.selection } else { 0. };
    let mut radius = base_size * (1. + SELECTED_SIZE_SCALE * f64::from(selection));
    let (color, ring, z, lit);
    if is_hovered {
        color = base_color;
        ring = RING;
        radius = base_size * (1. + HOVER_SIZE_SCALE * f64::from(dim));
        z = 4;
        lit = true;
    } else if is_selected || is_neighbor {
        color = base_color;
        ring = RING;
        z = if is_selected { 3 } else { 2 };
        lit = true;
    } else {
        color = mix(base_color, theme.background, dim * NODE_DIM_STRENGTH);
        ring = mix(RING, theme.background, dim * NODE_DIM_STRENGTH);
        z = 1;
        lit = false;
    }
    let hollow = scene.hollow[i];
    if frame.images_on_hover && (is_hovered || is_neighbor) && !hollow && has_image {
        radius = radius.max(base_size + (HOVER_IMAGE_NODE_SIZE - base_size) * f64::from(dim));
    }
    NodeLook {
        radius,
        fill: if hollow { theme.background } else { color },
        border: if hollow { color } else { ring },
        lit,
        z,
    }
}

/// The neighbours of the hovered node, for the lit set.
pub fn lit_set(scene: &Scene, hovered: Option<usize>) -> Vec<bool> {
    let mut lit = vec![false; scene.graph.nodes.len()];
    if let Some(h) = hovered {
        for n in &scene.neighbors[h] {
            lit[*n] = true;
        }
    }
    lit
}

/// An edge's colour class: `(cross, incident)`.
fn edge_color(theme: &GraphTheme, frame: &Frame, cross: bool, incident: bool) -> Rgba {
    let base = if cross { theme.edge_cross } else { theme.edge };
    let resting = if frame.cross_only && !cross {
        mix(base, theme.background, INTRA_EDGE_MUTE_STRENGTH)
    } else {
        base
    };
    if frame.dim == 0. {
        return resting;
    }
    if incident {
        mix(base, theme.edge_active, frame.dim)
    } else {
        mix(resting, theme.background, frame.dim * EDGE_DIM_STRENGTH)
    }
}

fn point_of(origin: Point<Pixels>, x: f64, y: f64) -> Point<Pixels> {
    Point::new(origin.x + px(x as f32), origin.y + px(y as f32))
}

/// What [`paint_stage`] draws for one set of inputs, as a view of its own.
/// Placed with [`gpui::Entity::cached`], the drawing is kept while the
/// inputs stay the same: a big graph takes far longer to paint than the rest
/// of the window, which redraws on every friend event.
pub struct StagePainting {
    scene: Rc<Scene>,
    frame: Frame,
    dark: bool,
    curvature: f64,
    /// The nodes drawn with a picture.
    images: Vec<usize>,
}

impl StagePainting {
    pub fn new(
        scene: Rc<Scene>,
        frame: Frame,
        dark: bool,
        curvature: f64,
        images: Vec<usize>,
    ) -> Self {
        Self {
            scene,
            frame,
            dark,
            curvature,
            images,
        }
    }

    /// Whether `other` paints the same.
    pub fn same(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.scene, &other.scene)
            && self.frame == other.frame
            && self.dark == other.dark
            && self.curvature == other.curvature
            && self.images == other.images
    }
}

impl Render for StagePainting {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (scene, frame, curvature) = (self.scene.clone(), self.frame, self.curvature);
        let (theme, images) = (GraphTheme::new(self.dark), self.images.clone());
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let has_image = |i: usize| images.binary_search(&i).is_ok();
                paint_stage(
                    &scene, &frame, &theme, curvature, &has_image, bounds, window,
                );
            },
        )
        .size_full()
    }
}

/// Paints the background, the edges (by colour class, hovered links last)
/// and the nodes (low z first).
pub fn paint_stage(
    scene: &Scene,
    frame: &Frame,
    theme: &GraphTheme,
    curvature: f64,
    has_image: &dyn Fn(usize) -> bool,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    window.paint_quad(quad(
        bounds,
        Corners::all(px(0.)),
        Background::from(hsla(theme.background)),
        Edges::all(px(0.)),
        hsla(theme.background),
        BorderStyle::default(),
    ));
    if scene.graph.nodes.is_empty() {
        return;
    }
    let (w, h) = (
        f64::from(css(bounds.size.width)),
        f64::from(css(bounds.size.height)),
    );
    let projection = frame.camera.projection(scene.bounds, w, h);
    let screen: Vec<(f64, f64)> = scene
        .positions
        .iter()
        .map(|p| projection.project(*p))
        .collect();
    let origin = bounds.origin;
    let lit = lit_set(scene, frame.hovered);

    // Edges: three layers (z 0 intra, 1 cross, 2 incident), each drawn per
    // colour class in one path.
    let mut layers: [Vec<usize>; 3] = Default::default();
    for (e, (s, t)) in scene.graph.links.iter().enumerate() {
        let incident = frame.hovered.is_some_and(|hv| hv == *s || hv == *t) && frame.dim > 0.;
        let z = if incident {
            2
        } else {
            usize::from(scene.cross[e])
        };
        let (a, b) = (screen[*s], screen[*t]);
        // Off the stage on one side: skipped.
        if (a.0 < 0. && b.0 < 0.)
            || (a.1 < 0. && b.1 < 0.)
            || (a.0 > w && b.0 > w)
            || (a.1 > h && b.1 > h)
        {
            continue;
        }
        layers[z].push(e);
    }
    for layer in &layers {
        // Group by (cross, incident) to share a colour.
        for (cross, incident) in [(false, false), (true, false), (false, true), (true, true)] {
            // Filled ribbons, not strokes: outlining tens of thousands of
            // strokes takes longer than the rest of the frame.
            let mut path = PathBuilder::fill().with_style(PathStyle::Fill(gpui::FillOptions {
                fill_rule: FillRule::NonZero,
            }));
            let half = f64::from(if cross {
                CROSS_EDGE_SIZE
            } else {
                INTRA_EDGE_SIZE
            }) / 2.;
            let mut any = false;
            for e in layer {
                let (s, t) = scene.graph.links[*e];
                let is_incident =
                    frame.hovered.is_some_and(|hv| hv == s || hv == t) && frame.dim > 0.;
                if scene.cross[*e] != cross || is_incident != incident {
                    continue;
                }
                let (a, b) = (screen[s], screen[t]);
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let length = dx.hypot(dy);
                if length < f64::EPSILON {
                    continue;
                }
                let (nx, ny) = (dy / length * half, -dx / length * half);
                let at =
                    |p: (f64, f64), side: f64| point_of(origin, p.0 + nx * side, p.1 + ny * side);
                path.move_to(at(a, 1.));
                if curvature > 0. {
                    // `pathCurved`: the control point stands off the middle
                    // of the link by `curvature` of its length.
                    let control = (
                        (a.0 + b.0) / 2. + dy * curvature,
                        (a.1 + b.1) / 2. - dx * curvature,
                    );
                    path.curve_to(at(b, 1.), at(control, 1.));
                    path.line_to(at(b, -1.));
                    path.curve_to(at(a, -1.), at(control, -1.));
                } else {
                    path.line_to(at(b, 1.));
                    path.line_to(at(b, -1.));
                    path.line_to(at(a, -1.));
                }
                path.close();
                any = true;
            }
            if !any {
                continue;
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, hsla(edge_color(theme, frame, cross, incident)));
            }
        }
    }

    // Nodes, by z.
    let mut looks: Vec<(usize, NodeLook)> = (0..scene.graph.nodes.len())
        .map(|i| (i, node_look(scene, frame, theme, &lit, i, has_image(i))))
        .collect();
    looks.sort_by_key(|(_, look)| look.z);
    // One layer: placed one by one, thousands of overlapping quads are each
    // looked up against all the others.
    window.paint_layer(|window| {
        for (i, look) in looks {
            let ((x, y), r) = (screen[i], look.radius);
            if x + r < 0. || y + r < 0. || x - r > w || y - r > h {
                continue;
            }
            paint_node(&look, scene.hollow[i], point_of(origin, x, y), window);
        }
    });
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

// ------------------------------------------------------------------- Labels

/// A label to draw: node, its text, the stage position of the node, its
/// radius and the side the label sits on.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelSpec {
    pub node: usize,
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    pub text: String,
    pub side: LabelSide,
}

/// The labels of a frame (`labelRenderedSizeThreshold`, `labelGridCellSize`,
/// `labelDensity`): the hovered node, the selected one and the lit
/// neighbours of a dimmed hover are always labelled. The others compete in
/// a grid of 140 px cells laid over the fitted graph (so they do not move
/// when the camera does), the biggest first, `ceil(0.7 * zoom^2)` per cell,
/// and are labelled when drawn at least `LABEL_THRESHOLD` big. A dimmed
/// node that is not lit has no text but still takes its slot.
///
/// With `sides` (`avoidLabelCollisions`) the grid is not used: a node is
/// labelled when it has a side, at that side.
pub fn choose_labels(
    scene: &Scene,
    frame: &Frame,
    projection: &Projection,
    looks: &dyn Fn(usize) -> NodeLook,
    lit_neighbors: &[bool],
    text_of: &dyn Fn(usize) -> String,
    sides: Option<&HashMap<usize, LabelSide>>,
) -> Vec<LabelSpec> {
    let mut out: Vec<LabelSpec> = Vec::new();
    let fitted =
        Camera::fitted(scene.bounds).projection(scene.bounds, projection.width, projection.height);
    let per_cell = (LABEL_DENSITY * frame.camera.zoom * frame.camera.zoom)
        .ceil()
        .max(1.) as usize;
    let mut taken: HashMap<(i64, i64), usize> = HashMap::new();
    let radii: Vec<NodeLook> = (0..scene.graph.nodes.len()).map(looks).collect();
    let mut order: Vec<usize> = (0..scene.graph.nodes.len()).collect();
    order.sort_by(|a, b| {
        radii[*b]
            .radius
            .partial_cmp(&radii[*a].radius)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let dimmed = frame.dim > 0.5;
    for i in order {
        let look = &radii[i];
        let r = look.radius;
        let is_hovered = frame.hovered == Some(i);
        let is_selected = frame.selected == Some(i);
        let is_neighbor = lit_neighbors.get(i).copied().unwrap_or(false);
        let forced = is_hovered || is_selected || (is_neighbor && dimmed);
        let has_text = !(dimmed && !look.lit);
        let in_grid = sides.is_none() && {
            let (fx, fy) = fitted.project(scene.positions[i]);
            let cell = (
                (fx / LABEL_CELL).floor() as i64,
                (fy / LABEL_CELL).floor() as i64,
            );
            let count = taken.entry(cell).or_insert(0);
            let free = *count < per_cell;
            if free {
                *count += 1;
            }
            free
        };
        let resting = match sides {
            Some(sides) => sides.contains_key(&i),
            None => in_grid && r >= LABEL_THRESHOLD,
        };
        if !(forced || (resting && has_text)) {
            continue;
        }
        let (x, y) = projection.project(scene.positions[i]);
        if x + r < 0. || y + r < 0. || x - r > projection.width || y - r > projection.height {
            continue;
        }
        out.push(LabelSpec {
            node: i,
            x,
            y,
            radius: r,
            text: text_of(i),
            side: sides
                .and_then(|sides| sides.get(&i).copied())
                .unwrap_or(LabelSide::Right),
        });
    }
    out
}

/// Colours the overlay draws with.
pub fn label_color(theme: &GraphTheme, alpha: f32) -> gpui::Hsla {
    hsla(fade(theme.label, alpha))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mutual_graph::community::{assign, Assignment};
    use crate::mutual_graph::model::{Node, LAYOUT_DEFAULTS};

    fn node(id: &str, degree: u32) -> Node {
        Node {
            id: id.into(),
            label: id.into(),
            last_fetched_at: Some("x".into()),
            opted_out: false,
            degree,
            mutual_count: degree,
        }
    }

    #[test]
    fn positions_are_only_reused_for_the_nodes_they_were_laid_out_for() {
        let scene = scene();
        let graph = |ids: &[&str]| Graph {
            nodes: ids.iter().map(|id| node(id, 1)).collect(),
            links: Vec::new(),
        };
        assert_eq!(
            scene.positions_for(&graph(&["a", "b", "c"])),
            Some(scene.base_positions.clone())
        );
        assert_eq!(scene.positions_for(&graph(&["a", "b"])), None);
        assert_eq!(scene.positions_for(&graph(&["a", "b", "c", "d"])), None);
        assert_eq!(scene.positions_for(&graph(&["a", "c", "b"])), None);
        assert_eq!(scene.positions_for(&graph(&["a", "b", "d"])), None);
    }

    fn scene() -> Scene {
        let graph = Graph {
            nodes: vec![node("a", 2), node("b", 1), node("c", 1)],
            links: vec![(0, 1), (0, 2)],
        };
        let assignment = assign(&graph, 9);
        let mut settings = LAYOUT_DEFAULTS;
        settings.community_separation = 0.;
        Scene::new(
            graph,
            &assignment,
            vec![(0., 0.), (100., 0.), (-100., 50.)],
            &settings,
        )
    }

    #[test]
    fn projection_round_trips() {
        let s = scene();
        let cam = Camera::fitted(s.bounds);
        let p = cam.projection(s.bounds, 800., 600.);
        let screen = p.project((100., 0.));
        let back = p.unproject(screen);
        assert!((back.0 - 100.).abs() < 1e-9 && back.1.abs() < 1e-9);
        // The fitted graph sits inside the stage.
        for pos in &s.positions {
            let (x, y) = p.project(*pos);
            assert!((0. ..=800.).contains(&x) && (0. ..=600.).contains(&y));
        }
    }

    #[test]
    fn zoom_keeps_the_cursor_point_fixed() {
        let s = scene();
        let mut cam = Camera::fitted(s.bounds);
        let cursor = (300., 200.);
        let before = cam.projection(s.bounds, 800., 600.).unproject(cursor);
        cam.zoom_at(s.bounds, 800., 600., cursor, 1.5);
        let after = cam.projection(s.bounds, 800., 600.);
        let screen = after.project(before);
        assert!((screen.0 - cursor.0).abs() < 1e-6 && (screen.1 - cursor.1).abs() < 1e-6);
        assert!((cam.zoom - 1.5).abs() < 1e-9);
        cam.zoom_at(s.bounds, 800., 600., cursor, 1e9);
        assert_eq!(cam.zoom, ZOOM_MAX);
    }

    #[test]
    fn panning_moves_the_view_with_the_pointer() {
        let s = scene();
        let mut cam = Camera::fitted(s.bounds);
        let before = cam.projection(s.bounds, 800., 600.).project((0., 0.));
        cam.pan_by(s.bounds, 800., 600., (30., -10.));
        let after = cam.projection(s.bounds, 800., 600.).project((0., 0.));
        assert!((after.0 - before.0 - 30.).abs() < 1e-6);
        assert!((after.1 - before.1 + 10.).abs() < 1e-6);
    }

    #[test]
    fn hit_test_picks_the_nearest_node_inside_its_circle() {
        let s = scene();
        let cam = Camera::fitted(s.bounds);
        let p = cam.projection(s.bounds, 800., 600.);
        let target = p.project(s.positions[1]);
        let radius = |i: usize| s.sizes[i];
        assert_eq!(hit_test(&s, &p, (target.0 + 1., target.1), radius), Some(1));
        assert_eq!(
            hit_test(&s, &p, (target.0 + 200., target.1 + 200.), radius),
            None
        );
    }

    #[test]
    fn transitions_ease_to_their_target() {
        let t0 = Instant::now();
        let mut t = Transition::new(0.);
        t.run(1., 100., t0);
        assert!(t.active());
        assert!(t.tick(t0 + std::time::Duration::from_millis(50)));
        assert!(t.value > 0.5 && t.value < 1.);
        assert!(!t.tick(t0 + std::time::Duration::from_millis(150)));
        assert_eq!(t.value, 1.);
        t.run(0., 0., t0);
        assert_eq!(t.value, 0.);
        assert!(!t.active());
    }

    #[test]
    fn hovered_node_grows_and_others_dim() {
        let s = scene();
        let theme = GraphTheme::new(true);
        let frame = Frame {
            camera: Camera::fitted(s.bounds),
            hovered: Some(0),
            selected: None,
            dim: 1.,
            selection: 0.,
            cross_only: false,
            images_on_hover: false,
        };
        let lit = lit_set(&s, frame.hovered);
        assert_eq!(lit, vec![false, true, true]);
        let hovered = node_look(&s, &frame, &theme, &lit, 0, false);
        assert!((hovered.radius - s.sizes[0] * 1.55).abs() < 1e-9);
        assert_eq!(hovered.z, 4);
        let neighbour = node_look(&s, &frame, &theme, &lit, 1, false);
        assert!(neighbour.lit && neighbour.z == 2);
        // A node outside the neighbourhood dims fully towards the background.
        let other = node_look(&s, &frame, &theme, &[false; 3], 2, false);
        assert!(!other.lit);
        assert!(other.fill[0] < theme.neutral[0]);
    }

    #[test]
    fn hollow_nodes_have_a_background_fill() {
        let mut s = scene();
        s.hollow[1] = true;
        let theme = GraphTheme::new(false);
        let frame = Frame {
            camera: Camera::fitted(s.bounds),
            hovered: None,
            selected: None,
            dim: 0.,
            selection: 0.,
            cross_only: false,
            images_on_hover: false,
        };
        let look = node_look(&s, &frame, &theme, &[false; 3], 1, false);
        assert_eq!(look.fill, theme.background);
        assert_eq!(look.border, s.base_color(1, &theme));
    }

    #[test]
    fn labels_need_size_or_a_lit_state_and_one_per_cell() {
        let mut s = scene();
        s.sizes = vec![22., 12., 4.];
        let theme = GraphTheme::new(true);
        let frame = Frame {
            camera: Camera::fitted(s.bounds),
            hovered: None,
            selected: None,
            dim: 0.,
            selection: 0.,
            cross_only: false,
            images_on_hover: false,
        };
        let projection = frame.camera.projection(s.bounds, 800., 600.);
        let lit = vec![false; 3];
        let looks = |i: usize| node_look(&s, &frame, &theme, &lit, i, false);
        let labels = choose_labels(
            &s,
            &frame,
            &projection,
            &looks,
            &lit,
            &|i| format!("n{i}"),
            None,
        );
        let nodes: Vec<usize> = labels.iter().map(|l| l.node).collect();
        // Node 2 is too small; node 0 and 1 sit in different cells.
        assert!(nodes.contains(&0) && !nodes.contains(&2));

        let selected = Frame {
            selected: Some(2),
            ..frame
        };
        let looks = |i: usize| node_look(&s, &selected, &theme, &lit, i, false);
        let labels = choose_labels(
            &s,
            &selected,
            &projection,
            &looks,
            &lit,
            &|i| format!("n{i}"),
            None,
        );
        assert!(labels.iter().any(|l| l.node == 2));
    }

    #[test]
    fn scene_marks_cross_links_and_neighbours() {
        let graph = Graph {
            nodes: vec![node("a", 1), node("b", 1)],
            links: vec![(0, 1)],
        };
        let mut assignment = Assignment::default();
        assignment.community_of.insert("a".into(), 0);
        assignment.community_of.insert("b".into(), 1);
        let s = Scene::new(
            graph,
            &assignment,
            vec![(0., 0.), (1., 1.)],
            &LAYOUT_DEFAULTS,
        );
        assert_eq!(s.cross, vec![true]);
        assert_eq!(s.neighbors[0], vec![1]);
    }
}
