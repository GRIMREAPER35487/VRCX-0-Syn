//! The user dialog's mutual-friends graph (`UserDialogMutualGraphImpl.tsx`,
//! `userDialogMutualEgoGraph.ts`): only the mutual friends of the shown
//! user and the links between them, taken from the cached friends graph,
//! drawn with the same stage as the `charts-mutual` page. Nodes are
//! pictures, labels avoid each other, a click opens the person, and a
//! popover holds the layout settings the page shares.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, prelude::*, px, AnyElement, App, Bounds, Context, Entity, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, SharedString, Subscription,
    Window,
};
use vrcx_0_native_kit::components::{spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::forms::Slider;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::overlay::{Align, Popover};
use vrcx_0_native_kit::theme::theme;

use super::community::{assign_communities_with, hsla, Assignment, GraphTheme};
use super::context::{build_hint, load_layout_settings, GraphContext};
use super::label_placement::{place_node_labels, LabelPlacementNode, LabelSide, Viewport};
use super::layout::{fallback_layout, node_sizes, run_layout, LayoutRequest};
use super::model::{truncate_label, Graph, LayoutKey, LayoutSettings, Node, LAYOUT_DEFAULTS};
use super::strangers::mutual_friend_ids_of;
use super::view::{
    choose_labels, hit_test, lit_set, node_look, paint_stage, Camera, Frame, Scene, Transition,
    HOVER_ENTER_MS, HOVER_LEAVE_MS,
};
use super::{measure_label, Drag, LayoutKeyed};
use crate::entity::actions::open_user;
use crate::session::Session;

/// `EGO_MIN_NODE_SIZE`.
const EGO_MIN_NODE_SIZE: f64 = 10.;
/// `EGO_COMMUNITY_OPTIONS`.
const EGO_RESOLUTION: f64 = 0.6;
const EGO_NAMED_LIMIT: usize = 3;
const EGO_MIN_NAMED_SIZE: usize = 3;
/// `NODE_IMAGE_RESOLUTION`: the pictures' size to request.
pub const NODE_IMAGE_RESOLUTION: u32 = 128;
/// `NODE_DIM_STRENGTH` and `NODE_RING_SIZE` of the sigma graph.
const NODE_DIM_STRENGTH: f32 = 0.9;
const NODE_RING_SIZE: f64 = 0.1;
/// `LABEL_GAP`.
const LABEL_GAP: f64 = 2.;

/// A mutual friend of the shown user: its id, name and picture.
#[derive(Clone, Debug, PartialEq)]
pub struct EgoRow {
    pub id: String,
    pub name: String,
    /// The picture's url at [`NODE_IMAGE_RESOLUTION`], empty for none.
    pub image_url: String,
}

// ------------------------------------------------------------------ Model

/// `buildUserMutualEgoGraph`: `friends` are `(id, label)`, `links` the
/// friends graph's links as id pairs and `node_of` its nodes. Only the
/// links between the friends stay; each node's degree counts those.
pub fn build_ego_graph<'a>(
    friends: &[(String, String)],
    links: impl IntoIterator<Item = (&'a str, &'a str)>,
    node_of: &dyn Fn(&str) -> Option<&'a Node>,
) -> Graph {
    let index: HashMap<&str, usize> = friends
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (id.as_str(), i))
        .collect();
    let mut ego_links: Vec<(usize, usize)> = Vec::new();
    let mut degree = vec![0u32; friends.len()];
    for (source, target) in links {
        if let (Some(s), Some(t)) = (index.get(source), index.get(target)) {
            ego_links.push((*s, *t));
            degree[*s] += 1;
            degree[*t] += 1;
        }
    }
    let nodes = friends
        .iter()
        .enumerate()
        .map(|(i, (id, label))| {
            let node = node_of(id);
            Node {
                id: id.clone(),
                label: label.clone(),
                last_fetched_at: node.and_then(|n| n.last_fetched_at.clone()),
                opted_out: node.is_some_and(|n| n.opted_out),
                degree: degree[i],
                mutual_count: node.map_or(0, |n| n.mutual_count),
            }
        })
        .collect();
    Graph {
        nodes,
        links: ego_links,
    }
}

/// `assignUserMutualEgoCommunities`.
pub fn assign_ego_communities(graph: &Graph) -> Assignment {
    let palette_len = GraphTheme::new(true).palette.len();
    assign_communities_with(
        graph,
        EGO_NAMED_LIMIT.min(palette_len),
        EGO_MIN_NAMED_SIZE,
        EGO_RESOLUTION,
    )
}

// ------------------------------------------------------------------- View

/// What the label sides were computed for.
#[derive(Clone, Copy, PartialEq)]
struct LabelKey {
    zoom: u64,
    centre: (u64, u64),
    size: (u32, u32),
    scene: usize,
}

pub struct EgoGraph {
    session: Entity<Session>,
    context: Entity<GraphContext>,
    rows: Vec<EgoRow>,
    images: HashMap<String, String>,
    /// `onBeforeNavigate` of the build hint (closes the dialog).
    before_navigate: crate::entity::location::WindowAction,
    layout: LayoutSettings,
    drafts: HashMap<LayoutKey, f64>,
    slider_generation: HashMap<LayoutKey, u64>,
    slider_epoch: u32,
    config_loaded: bool,
    graph: Graph,
    assignment: Assignment,
    scene: Option<Rc<Scene>>,
    layout_keyed: Option<LayoutKeyed>,
    layout_running: bool,
    layout_generation: u64,
    camera: Camera,
    hovered: Option<usize>,
    pointer_over: bool,
    hover: Transition,
    drag: Option<Drag>,
    stage_bounds: Rc<Cell<Bounds<Pixels>>>,
    label_sides: Option<(LabelKey, Rc<HashMap<usize, LabelSide>>)>,
    _subscriptions: Vec<Subscription>,
}

impl EgoGraph {
    pub fn new(
        session: Entity<Session>,
        rows: Vec<EgoRow>,
        before_navigate: crate::entity::location::WindowAction,
        cx: &mut Context<Self>,
    ) -> Self {
        let context = {
            let session = session.clone();
            cx.new(|cx| GraphContext::new(session, false, true, cx))
        };
        let subscriptions = vec![
            cx.observe(&context, |this, _, cx| this.rebuild(cx)),
            cx.observe(&session, |this, _, cx| this.on_session(cx)),
        ];
        let mut graph = Self {
            session,
            context,
            images: HashMap::new(),
            rows: Vec::new(),
            before_navigate,
            layout: LAYOUT_DEFAULTS,
            drafts: HashMap::new(),
            slider_generation: HashMap::new(),
            slider_epoch: 0,
            config_loaded: false,
            graph: Graph::default(),
            assignment: Assignment::default(),
            scene: None,
            layout_keyed: None,
            layout_running: false,
            layout_generation: 0,
            camera: Camera::fitted((0., 0., 1., 1.)),
            hovered: None,
            pointer_over: false,
            hover: Transition::new(0.),
            drag: None,
            stage_bounds: Rc::new(Cell::new(Bounds::default())),
            label_sides: None,
            _subscriptions: subscriptions,
        };
        graph.set_rows(rows, cx);
        graph.on_session(cx);
        graph
    }

    /// The rows the graph shows (`filteredMutualFriends`).
    pub fn set_rows(&mut self, rows: Vec<EgoRow>, cx: &mut Context<Self>) {
        if self.rows == rows {
            return;
        }
        self.images = rows
            .iter()
            .filter(|r| !r.image_url.is_empty())
            .map(|r| (r.id.clone(), r.image_url.clone()))
            .collect();
        self.rows = rows;
        self.rebuild(cx);
    }

    fn on_session(&mut self, cx: &mut Context<Self>) {
        if !self.config_loaded && self.session.read(cx).backend.is_some() {
            self.config_loaded = true;
            self.load_config(cx);
        }
        // Names follow the roster.
        self.rebuild_if_labels_changed(cx);
    }

    fn rebuild_if_labels_changed(&mut self, cx: &mut Context<Self>) {
        let labels = self.labels(cx);
        let changed = self
            .graph
            .nodes
            .iter()
            .any(|n| labels.get(&n.id).is_some_and(|l| *l != n.label));
        if changed {
            self.rebuild(cx);
        }
    }

    /// `useMutualFriendLabels`, then the row's name, then the id.
    fn labels(&self, cx: &App) -> HashMap<String, String> {
        let s = self.session.read(cx);
        self.rows
            .iter()
            .map(|row| {
                let from_roster = s.roster.friends.get(&row.id).and_then(|f| {
                    [f.display_name.as_str(), f.username.as_str(), f.id.as_str()]
                        .into_iter()
                        .find(|s| !s.is_empty())
                        .map(str::to_string)
                });
                let label = from_roster
                    .or_else(|| (!row.name.is_empty()).then(|| row.name.clone()))
                    .unwrap_or_else(|| row.id.clone());
                (row.id.clone(), label)
            })
            .collect()
    }

    /// The stored layout settings (`useMutualFriendsLayoutSettings`).
    fn load_config(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let Some(values) = load_layout_settings(&backend).await else {
                return;
            };
            let _ = this.update(cx, |graph, cx| {
                for (key, raw) in values {
                    if let Ok(value) = raw.trim().parse::<f64>() {
                        graph.layout.set(key, value);
                    }
                }
                graph.slider_epoch += 1;
                graph.rebuild(cx);
            });
        })
        .detach();
    }

    // -------------------------------------------------------------- Graph

    /// `egoGraph`, its communities and the layout.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let labels = self.labels(cx);
        let ids = mutual_friend_ids_of(self.rows.iter().map(|r| Some(r.id.as_str())));
        let friends: Vec<(String, String)> = ids
            .into_iter()
            .map(|id| {
                let label = labels.get(&id).cloned().unwrap_or_else(|| id.clone());
                (id, label)
            })
            .collect();
        let graph = {
            let context = self.context.read(cx);
            build_ego_graph(&friends, context.link_ids(), &|id| context.node(id))
        };
        self.assignment = assign_ego_communities(&graph);
        self.graph = graph;
        self.hovered = None;
        self.pointer_over = false;
        self.hover.run(0., 0., Instant::now());
        self.label_sides = None;

        if self.graph.nodes.is_empty() {
            self.layout_generation += 1;
            self.scene = None;
            self.layout_keyed = None;
            self.layout_running = false;
            cx.notify();
            return;
        }
        let keyed = LayoutKeyed {
            ids: self.graph.nodes.iter().map(|n| n.id.clone()).collect(),
            links: self.graph.links.clone(),
            iterations: self.layout.layout_iterations as u32,
            spacing: self.layout.layout_spacing as u32,
        };
        if self.layout_keyed.as_ref() == Some(&keyed) {
            if let Some(scene) = &self.scene {
                // The same structure: the new names and communities on the
                // positions it already has.
                let base_positions = scene.base_positions.clone();
                self.scene = Some(self.build_scene(base_positions));
                cx.notify();
                return;
            }
        }
        self.start_layout(keyed, cx);
    }

    fn build_scene(&self, base_positions: Vec<(f64, f64)>) -> Rc<Scene> {
        let mut scene = Scene::new(
            self.graph.clone(),
            &self.assignment,
            base_positions,
            &self.layout,
        );
        scene.sizes = node_sizes(&self.graph, EGO_MIN_NODE_SIZE);
        Rc::new(scene)
    }

    /// `buildSigmaGraph`'s layout, on a background thread.
    fn start_layout(&mut self, keyed: LayoutKeyed, cx: &mut Context<Self>) {
        self.layout_generation += 1;
        let generation = self.layout_generation;
        self.layout_running = true;
        let request = LayoutRequest {
            node_count: self.graph.nodes.len(),
            links: self.graph.links.clone(),
            sizes: node_sizes(&self.graph, EGO_MIN_NODE_SIZE),
            iterations: f64::from(keyed.iterations),
            spacing: f64::from(keyed.spacing),
            seed: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64),
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let positions = cx
                .background_executor()
                .spawn(async move {
                    if request.node_count > 1 {
                        run_layout(&request)
                    } else {
                        fallback_layout(request.node_count)
                    }
                })
                .await;
            let _ = this.update(cx, |graph, cx| {
                if graph.layout_generation != generation {
                    return;
                }
                graph.layout_running = false;
                let scene = graph.build_scene(positions);
                graph.camera = Camera::fitted(scene.bounds);
                graph.scene = Some(scene);
                graph.layout_keyed = Some(keyed);
                graph.hovered = None;
                graph.pointer_over = false;
                graph.hover.run(0., 0., Instant::now());
                graph.label_sides = None;
                cx.notify();
            });
        })
        .detach();
    }

    // ----------------------------------------------------------- Settings

    /// A slider moved: shown at once, committed a moment after it stops
    /// (`CommitSlider`).
    fn slider_changed(&mut self, key: LayoutKey, value: f64, cx: &mut Context<Self>) {
        self.drafts.insert(key, value);
        let generation = {
            let g = self.slider_generation.entry(key).or_insert(0);
            *g += 1;
            *g
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            let _ = this.update(cx, |graph, cx| {
                if graph.slider_generation.get(&key) == Some(&generation) {
                    graph.commit_slider(key, cx);
                }
            });
        })
        .detach();
    }

    /// `setLayoutSetting`.
    fn commit_slider(&mut self, key: LayoutKey, cx: &mut Context<Self>) {
        let Some(value) = self.drafts.remove(&key) else {
            return;
        };
        self.layout.set(key, value);
        self.persist(&[key], cx);
        match key {
            LayoutKey::Iterations | LayoutKey::Spacing => self.rebuild(cx),
            LayoutKey::Separation => {
                if let Some(scene) = &self.scene {
                    let base_positions = scene.base_positions.clone();
                    self.scene = Some(self.build_scene(base_positions));
                    self.label_sides = None;
                }
                cx.notify();
            }
            LayoutKey::Curvature => cx.notify(),
        }
    }

    /// `resetLayoutSettings`.
    fn reset_layout(&mut self, cx: &mut Context<Self>) {
        self.layout = LAYOUT_DEFAULTS;
        self.drafts.clear();
        self.slider_epoch += 1;
        self.persist(&LayoutKey::ALL, cx);
        self.rebuild(cx);
    }

    fn persist(&self, keys: &[LayoutKey], cx: &mut Context<Self>) {
        let entries: Vec<(&str, String)> = keys
            .iter()
            .map(|k| (k.storage_key(), format!("{}", self.layout.get(*k))))
            .collect();
        self.session.update(cx, |s, cx| s.set_config(entries, cx));
    }

    // -------------------------------------------------------------- Stage

    fn stage_size(&self) -> (f64, f64) {
        let b = self.stage_bounds.get();
        (
            f64::from(f32::from(b.size.width)),
            f64::from(f32::from(b.size.height)),
        )
    }

    fn stage_point(&self, position: gpui::Point<Pixels>) -> (f64, f64) {
        let b = self.stage_bounds.get();
        (
            f64::from(f32::from(position.x - b.origin.x)),
            f64::from(f32::from(position.y - b.origin.y)),
        )
    }

    fn hit(&self, point: (f64, f64)) -> Option<usize> {
        let scene = self.scene.as_ref()?;
        let (w, h) = self.stage_size();
        let projection = self.camera.projection(scene.bounds, w, h);
        hit_test(scene, &projection, point, |i| scene.sizes[i] + 1.)
    }

    /// `openNode`.
    fn open_node(&self, index: usize, window: &mut Window, cx: &mut App) {
        let Some(node) = self
            .scene
            .as_ref()
            .and_then(|scene| scene.graph.nodes.get(index))
        else {
            return;
        };
        open_user((node.id.clone(), node.label.clone()), window, cx);
    }

    fn on_mouse_down(&mut self, e: &MouseDownEvent, _: &mut Window, _: &mut Context<Self>) {
        let point = self.stage_point(e.position);
        let node = self.hit(point);
        self.drag = Some(Drag {
            last: point,
            start: point,
            moved: false,
            node,
            clicks: e.click_count,
        });
    }

    fn on_mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let point = self.stage_point(e.position);
        if let Some(drag) = &mut self.drag {
            if e.pressed_button == Some(MouseButton::Left) {
                let delta = (point.0 - drag.last.0, point.1 - drag.last.1);
                if !drag.moved
                    && ((point.0 - drag.start.0).powi(2) + (point.1 - drag.start.1).powi(2)) < 16.
                {
                    return;
                }
                drag.moved = true;
                drag.last = point;
                if let Some(scene) = &self.scene {
                    let (w, h) = self.stage_size();
                    self.camera.pan_by(scene.bounds, w, h, delta);
                }
                cx.notify();
                return;
            }
            self.drag = None;
        }
        match self.hit(point) {
            Some(node) => {
                if self.hovered != Some(node) || !self.pointer_over {
                    self.hovered = Some(node);
                    self.pointer_over = true;
                    self.hover.run(1., HOVER_ENTER_MS, Instant::now());
                    cx.notify();
                }
            }
            None => {
                if self.pointer_over {
                    self.pointer_over = false;
                    self.hover.run(0., HOVER_LEAVE_MS, Instant::now());
                    cx.notify();
                }
            }
        }
    }

    /// `clickNode` (`onSelectNode` is `openNode` here): a click that did not
    /// drag, not the second click of a double click, opens the person.
    fn on_mouse_up(&mut self, _: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if !drag.moved && drag.clicks <= 1 {
            if let Some(node) = drag.node {
                self.open_node(node, window, cx);
            }
        }
    }

    fn on_pointer_left(&mut self, cx: &mut Context<Self>) {
        self.drag = None;
        if self.pointer_over {
            self.pointer_over = false;
            self.hover.run(0., HOVER_LEAVE_MS, Instant::now());
            cx.notify();
        }
    }

    fn on_scroll(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(scene) = &self.scene else {
            return;
        };
        let dy = f64::from(f32::from(e.delta.pixel_delta(px(20.)).y));
        if dy == 0. {
            return;
        }
        let point = self.stage_point(e.position);
        let (w, h) = self.stage_size();
        self.camera
            .zoom_at(scene.bounds, w, h, point, (dy * 0.0025).exp());
        cx.notify();
    }

    /// Advances the hover transition; true while it is still moving.
    fn tick(&mut self) -> bool {
        let moving = self.hover.tick(Instant::now());
        if !self.pointer_over && self.hover.value == 0. && !moving {
            self.hovered = None;
        }
        moving
    }

    /// `layoutLabels`: the side of each label, recomputed when the view or
    /// the scene changed.
    fn sides_for(
        &mut self,
        scene: &Rc<Scene>,
        projection: &super::view::Projection,
        window: &Window,
    ) -> Rc<HashMap<usize, LabelSide>> {
        let key = LabelKey {
            zoom: self.camera.zoom.to_bits(),
            centre: (
                self.camera.centre.0.to_bits(),
                self.camera.centre.1.to_bits(),
            ),
            size: (projection.width as u32, projection.height as u32),
            scene: Rc::as_ptr(scene) as usize,
        };
        if let Some((cached, sides)) = &self.label_sides {
            if *cached == key {
                return sides.clone();
            }
        }
        let text_of = |i: usize| truncate_label(&scene.graph.nodes[i].label, 20);
        let nodes: Vec<LabelPlacementNode> = (0..scene.graph.nodes.len())
            .map(|i| {
                let (x, y) = projection.project(scene.positions[i]);
                LabelPlacementNode {
                    id: i,
                    x,
                    y,
                    radius: scene.sizes[i],
                    label_width: measure_label(&text_of(i), window),
                    priority: f64::from(scene.graph.nodes[i].degree),
                }
            })
            .collect();
        let sides: Rc<HashMap<usize, LabelSide>> = Rc::new(
            place_node_labels(
                &nodes,
                &Viewport {
                    width: projection.width,
                    height: projection.height,
                    label_height: f64::from(super::view::LABEL_FONT),
                    margin: super::view::LABEL_MARGIN,
                    gap: LABEL_GAP,
                },
            )
            .into_iter()
            .map(|(id, (side, _))| (id, side))
            .collect(),
        );
        self.label_sides = Some((key, sides.clone()));
        sides
    }

    /// The stage: the canvas, the node pictures, labels and the hover card.
    fn stage(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let animating = self.tick();
        if animating {
            window.request_animation_frame();
        }
        let entity = cx.entity();
        let bounds_cell = self.stage_bounds.clone();
        let measure = canvas(
            {
                let bounds_cell = bounds_cell.clone();
                move |bounds, _, cx| {
                    let before = bounds_cell.get();
                    if before.size != bounds.size || before.origin != bounds.origin {
                        bounds_cell.set(bounds);
                        entity.update(cx, |this, cx| {
                            this.label_sides = None;
                            cx.notify()
                        });
                    }
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();

        let mut stage = div()
            .id("user-mutual-graph-stage")
            .absolute()
            .inset_0()
            .overflow_hidden()
            .child(measure)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e, window, cx| this.on_mouse_down(e, window, cx)),
            )
            .on_mouse_move(cx.listener(|this, e, window, cx| this.on_mouse_move(e, window, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e, window, cx| this.on_mouse_up(e, window, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.drag = None),
            )
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered {
                    this.on_pointer_left(cx);
                }
            }))
            .on_scroll(cx.listener(|this, e, _, cx| this.on_scroll(e, cx)));
        if self.pointer_over && self.hovered.is_some() {
            stage = stage.cursor_pointer();
        }

        let Some(scene) = self.scene.clone() else {
            return stage.into_any_element();
        };
        let graph_theme = GraphTheme::new(theme(cx).is_dark());
        let frame = Frame {
            camera: self.camera,
            hovered: self.hovered.filter(|i| *i < scene.graph.nodes.len()),
            selected: None,
            dim: self.hover.value,
            selection: 0.,
            cross_only: false,
            images_on_hover: false,
        };
        let (w, h) = self.stage_size();
        let projection = frame.camera.projection(scene.bounds, w, h);
        let lit = lit_set(&scene, frame.hovered);
        let curvature = self.layout.edge_curvature;
        {
            let (scene, graph_theme) = (scene.clone(), graph_theme.clone());
            let paint = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    paint_stage(
                        &scene,
                        &frame,
                        &graph_theme,
                        curvature,
                        &|_| false,
                        bounds,
                        window,
                    );
                },
            )
            .absolute()
            .size_full();
            stage = stage.child(paint);
        }
        if w > 0. && h > 0. {
            stage = self.overlays(
                window,
                stage,
                &scene,
                &frame,
                &graph_theme,
                &projection,
                &lit,
                cx,
            );
        }
        stage.into_any_element()
    }

    /// Pictures, labels and the hover card, over the canvas.
    #[allow(clippy::too_many_arguments)]
    fn overlays(
        &mut self,
        window: &mut Window,
        mut stage: gpui::Stateful<gpui::Div>,
        scene: &Rc<Scene>,
        frame: &Frame,
        graph_theme: &GraphTheme,
        projection: &super::view::Projection,
        lit: &[bool],
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let looks = |i: usize| node_look(scene, frame, graph_theme, lit, i, false);
        // `drawNodeImages`: every node with a picture, dimmed with the rest
        // while a node is hovered.
        for (i, node) in scene.graph.nodes.iter().enumerate() {
            let Some(url) = self.images.get(&node.id) else {
                continue;
            };
            if scene.hollow[i] {
                continue;
            }
            let look = looks(i);
            let (x, y) = projection.project(scene.positions[i]);
            let r = look.radius * (1. - NODE_RING_SIZE);
            if r < 2.
                || x + r < 0.
                || y + r < 0.
                || x - r > projection.width
                || y - r > projection.height
            {
                continue;
            }
            let alpha = if look.lit {
                1.
            } else {
                1. - frame.dim * NODE_DIM_STRENGTH
            };
            stage = stage.child(
                div()
                    .absolute()
                    .left(px((x - r) as f32))
                    .top(px((y - r) as f32))
                    .size(px((r * 2.) as f32))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(hsla(graph_theme.background))
                    .opacity(alpha)
                    .child(
                        vrcx_0_native_kit::images::RemoteImage::new(SharedString::from(
                            url.clone(),
                        ))
                        .size_hint((r * 2.) as f32)
                        .rounded(r as f32),
                    ),
            );
        }
        // Labels (`avoidLabelCollisions`).
        let text_of = |i: usize| truncate_label(&scene.graph.nodes[i].label, 20);
        let sides = self.sides_for(scene, projection, window);
        let labels = choose_labels(
            scene,
            frame,
            projection,
            &looks,
            lit,
            &text_of,
            Some(&*sides),
        );
        let colour = super::view::label_color(graph_theme, 1.);
        let font = f64::from(super::view::LABEL_FONT);
        let line_height = font * 1.3;
        for label in labels {
            let width = if label.side == LabelSide::Right {
                0.
            } else {
                measure_label(&label.text, window)
            };
            let offset = label.radius + super::view::LABEL_MARGIN;
            let (left, centre_y) = match label.side {
                LabelSide::Right => (label.x + offset, label.y),
                LabelSide::Left => (label.x - offset - width, label.y),
                LabelSide::Below => (label.x - width / 2., label.y + offset + font / 2.),
                LabelSide::Above => (label.x - width / 2., label.y - offset - font / 2.),
            };
            stage = stage.child(
                div()
                    .absolute()
                    .left(px(left as f32))
                    .top(px((centre_y - line_height / 2.) as f32))
                    .text_size(px(super::view::LABEL_FONT))
                    .line_height(px(line_height as f32))
                    .text_color(colour)
                    .whitespace_nowrap()
                    .child(label.text),
            );
        }
        // The hover card.
        if self.pointer_over {
            if let Some(i) = frame.hovered {
                let (x, y) = projection.project(scene.positions[i]);
                let look = looks(i);
                stage = stage.child(hover_card(
                    &scene.graph.nodes[i],
                    x,
                    y,
                    look.radius,
                    &self.session,
                    cx,
                ));
            }
        }
        stage
    }

    // ------------------------------------------------------------ Chrome

    /// The settings button and its popover (`Popover` with
    /// `MutualFriendsLayoutControls`).
    fn settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let epoch = self.slider_epoch;
        let values: Vec<(LayoutKey, f64)> = LayoutKey::ALL
            .iter()
            .map(|k| {
                (
                    *k,
                    self.drafts
                        .get(k)
                        .copied()
                        .unwrap_or_else(|| self.layout.get(*k)),
                )
            })
            .collect();
        let title = t("view.charts.mutual_friend.settings.title", cx);
        let reset_label = t("view.charts.mutual_friend.settings.reset_defaults", cx);
        let trigger = Button::new("user-mutual-graph-settings", "")
            .icon("settings-2")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconSm)
            .title(title.clone());
        div()
            .absolute()
            .top(px(8.))
            .right(px(8.))
            .child(
                Popover::new("user-mutual-graph-settings-popover", trigger)
                    .width(320.)
                    .align(Align::End)
                    .content(move |_, _, cx| {
                        let p = theme(cx).palette().clone();
                        let muted = p.get("muted-foreground");
                        let mut controls = div().flex().flex_col().gap(px(16.));
                        for (key, value) in values {
                            let (label_key, help_key) = key.text_keys();
                            let (min, max) = key.limits();
                            let scale = match key {
                                LayoutKey::Curvature => 100.,
                                LayoutKey::Separation => 10.,
                                _ => 1.,
                            };
                            let step = key.step();
                            let on_change = this.clone();
                            controls = controls.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(t(label_key, cx))
                                            .child(
                                                div().text_color(muted).child(key.format(value)),
                                            ),
                                    )
                                    .child(
                                        Slider::new(
                                            SharedString::from(format!(
                                                "user-mutual-graph-slider-{key:?}-{epoch}"
                                            )),
                                            vec![(value * scale) as f32],
                                        )
                                        .range((min * scale) as f32, (max * scale) as f32)
                                        .on_change(
                                            move |values: &[f32], _, cx| {
                                                let raw = f64::from(
                                                    values.first().copied().unwrap_or(0.),
                                                ) / scale;
                                                let snapped = (raw / step).round() * step;
                                                on_change.update(cx, |graph, cx| {
                                                    graph.slider_changed(key, snapped, cx)
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .line_height(px(16.))
                                            .text_color(muted)
                                            .child(t(help_key, cx)),
                                    ),
                            );
                        }
                        let on_reset = this.clone();
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(16.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child(title),
                            )
                            .child(controls)
                            .child(
                                div().flex().child(
                                    Button::new("user-mutual-graph-reset", reset_label)
                                        .icon("rotate-ccw")
                                        .variant(ButtonVariant::Outline)
                                        .size(ButtonSize::Sm)
                                        .on_click(move |_, _, cx| {
                                            on_reset.update(cx, |graph, cx| graph.reset_layout(cx))
                                        }),
                                ),
                            )
                    }),
            )
            .into_any_element()
    }
}

/// `drawMutualFriendHoverCard`: the full name over a connections line and
/// the last-fetched (or unavailable) line, to the right of the node and
/// centred on it.
fn hover_card(
    node: &Node,
    x: f64,
    y: f64,
    radius: f64,
    session: &Entity<Session>,
    cx: &mut App,
) -> AnyElement {
    const PADDING_X: f32 = 10.;
    const PADDING_Y: f32 = 8.;
    const LINE_GAP: f32 = 3.;
    let p = theme(cx).palette().clone();
    let font = super::view::LABEL_FONT;
    let small = (font - 2.).max(9.);
    let mut lines: Vec<String> = vec![format!(
        "{} {}",
        node.mutual_count,
        t("view.charts.label.connections", cx)
    )];
    if node.opted_out {
        lines.push(t("view.charts.mutual_friend.label.mutuals_unavailable", cx).to_string());
    } else if let Some(at) = &node.last_fetched_at {
        let prefs = crate::entity::text::date_prefs(session.read(cx));
        lines.push(format!(
            "{}: {}",
            t("view.charts.mutual_friend.context_menu.last_fetched", cx),
            vrcx_0_native_kit::dates::format_date_filter(
                at.as_str(),
                vrcx_0_native_kit::dates::DateFilter::Long,
                &prefs
            )
        ));
    }
    let count = lines.len() as f32;
    let height = PADDING_Y * 2. + font + LINE_GAP + count * small + (count - 1.) * LINE_GAP;
    let mut card = div()
        .absolute()
        .left(px((x + radius + 6.) as f32))
        .top(px((y - f64::from(height) / 2.) as f32))
        .h(px(height))
        .flex()
        .flex_col()
        .gap(px(LINE_GAP))
        .px(px(PADDING_X))
        .py(px(PADDING_Y))
        .rounded(px(8.))
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("popover"))
        .text_color(p.get("popover-foreground"))
        .shadow_md()
        .whitespace_nowrap()
        .child(
            div()
                .h(px(font))
                .text_size(px(font))
                .line_height(px(font))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(node.label.clone()),
        );
    for line in lines {
        card = card.child(
            div()
                .h(px(small))
                .text_size(px(small))
                .line_height(px(small))
                .text_color(p.get("muted-foreground"))
                .child(line),
        );
    }
    card.into_any_element()
}

impl Render for EgoGraph {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let needs_build = self.context.read(cx).needs_graph_build();
        let stage = self.stage(window, cx);
        let hint = needs_build.then(|| {
            let before = self.before_navigate.clone();
            build_hint(
                "user-mutual-graph-build-hint",
                move |window, cx| before(window, cx),
                cx,
            )
            .self_start()
        });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(6.))
            .children(hint)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(240.))
                    .w_full()
                    .overflow_hidden()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.get("border"))
                    .child(stage)
                    .child(self.settings(cx))
                    .when(self.layout_running, |el| {
                        el.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(spinner_sized(
                                    "user-mutual-graph-spinner",
                                    16.,
                                    p.get("muted-foreground"),
                                )),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn friends(ids: &[&str]) -> Vec<(String, String)> {
        ids.iter()
            .map(|id| (id.to_string(), id.to_uppercase()))
            .collect()
    }

    #[test]
    fn lays_out_only_the_mutual_friends_and_the_edges_between_them() {
        let known = Node {
            id: "usr_a".into(),
            label: "A".into(),
            last_fetched_at: Some("2026-09-01T00:00:00.000Z".into()),
            opted_out: false,
            degree: 40,
            mutual_count: 42,
        };
        let graph = build_ego_graph(
            &[
                ("usr_a".into(), "A".into()),
                ("usr_b".into(), "B".into()),
                ("usr_c".into(), "C".into()),
            ],
            [("usr_a", "usr_b"), ("usr_a", "usr_outside")],
            &|id| (id == "usr_a").then_some(&known),
        );
        assert_eq!(graph.links, vec![(0, 1)]);
        assert_eq!(
            graph.nodes,
            vec![
                Node {
                    id: "usr_a".into(),
                    label: "A".into(),
                    last_fetched_at: Some("2026-09-01T00:00:00.000Z".into()),
                    opted_out: false,
                    degree: 1,
                    mutual_count: 42,
                },
                Node {
                    id: "usr_b".into(),
                    label: "B".into(),
                    last_fetched_at: None,
                    opted_out: false,
                    degree: 1,
                    mutual_count: 0,
                },
                Node {
                    id: "usr_c".into(),
                    label: "C".into(),
                    last_fetched_at: None,
                    opted_out: false,
                    degree: 0,
                    mutual_count: 0,
                },
            ]
        );
    }

    #[test]
    fn finds_circles_among_the_mutual_friends_shown_here() {
        let ids = ["usr_a", "usr_b", "usr_c", "usr_d", "usr_e", "usr_f"];
        let graph = build_ego_graph(
            &friends(&ids),
            [
                ("usr_a", "usr_b"),
                ("usr_b", "usr_c"),
                ("usr_a", "usr_c"),
                ("usr_d", "usr_e"),
                ("usr_e", "usr_f"),
                ("usr_d", "usr_f"),
            ],
            &|_| None,
        );
        let assignment = assign_ego_communities(&graph);
        let sizes: Vec<usize> = assignment.communities.iter().map(|c| c.size).collect();
        assert_eq!(sizes, vec![3, 3]);
        let of = |id: &str| assignment.community_of[id];
        assert_eq!(of("usr_a"), of("usr_c"));
        assert_ne!(of("usr_a"), of("usr_d"));
        assert!(assignment.communities.iter().all(|c| c.is_named));
    }
}
