//! The `charts-mutual` page (`MutualFriendsPage.tsx`,
//! `MutualFriendsPageImpl.tsx`): the mutual-friends graph of the friends
//! list. The cached snapshot is read from the local database; fetching it
//! from VRChat only starts from the user's click on Start/Fetch Again (the
//! page never fetches by itself; `MutualFriendsAutoFetch`'s `?fetch=1`
//! route parameter has no native route to carry it).
//!
//! The web page draws with sigma and lays out with ForceAtlas2 in a worker;
//! here the stage is a GPUI canvas and the layout runs on a background
//! thread. Click selects a node (the node card), double click opens the
//! user, dragging pans and the wheel zooms.
//!
//! Parts: [`model`] (snapshot, graph, filters, settings), [`community`]
//! (palette and Louvain), [`layout`] (ForceAtlas2, noverlap, community
//! separation), [`label_placement`] (label sides without overlaps),
//! [`strangers`] (circles of non-friends), [`view`] (scene, camera, hit
//! test, paint), [`fetch`] (the
//! backend calls and the fetch status) and [`panels`] (HUD, legend, node
//! card, settings sheet, stage overlays).

pub mod community;
pub mod context;
pub mod ego;
mod fetch;
mod label_placement;
mod layout;
pub mod model;
mod panels;
pub mod strangers;
mod view;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, prelude::*, px, App, Bounds, Context, Entity, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::input_state;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::theme::theme;

use self::community::{assign, hsla, GraphTheme};
use self::fetch::{FetchStatus, Outcome, Progress};
use self::label_placement::{place_node_labels, LabelPlacementNode, LabelSide, Viewport};
use self::layout::{fallback_layout, node_sizes, run_layout, LayoutRequest, MIN_NODE_SIZE};
use self::model::{
    apply_view_filters, build_base_graph, build_exclude_picker_options, clamp_number,
    normalize_ids, FriendInfo, Graph, LayoutKey, LayoutSettings, PickerOption, Snapshot,
    ViewFilters, EXCLUDED_FRIENDS_KEY, LAYOUT_DEFAULTS, MIN_DEGREE_MAX, MIN_DEGREE_MIN,
};
use self::view::{
    choose_labels, hit_test, lit_set, node_look, paint_stage, Camera, Frame, Scene, Transition,
    HOVER_ENTER_MS, HOVER_LEAVE_MS, SELECTION_MS,
};
use crate::entity::actions::{open_user, toast};
use crate::entity::modal::{confirm, Confirm};
use crate::entity::user::image_url;
use crate::roster::locale_compare;
use crate::session::Session;

/// `avoidLabelCollisions`: off on the page (`useMutualFriendsPageState` does
/// not pass it; only the user dialog's graph does), so the labels follow
/// sigma's grid and sit on the right of their node. On, they are placed on
/// a free side by [`label_placement`].
const AVOID_LABEL_COLLISIONS: bool = false;

/// The width of a label's text at the label size.
fn measure_label(text: &str, window: &Window) -> f64 {
    if text.is_empty() {
        return 0.;
    }
    let run = gpui::TextRun {
        len: text.len(),
        font: gpui::font(vrcx_0_native_kit::theme::FONT),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f64::from(f32::from(
        window
            .text_system()
            .shape_line(
                SharedString::from(text.to_string()),
                px(view::LABEL_FONT),
                &[run],
                None,
            )
            .width,
    ))
}

/// `MutualFriendsSnapshotStatus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SnapshotStatus {
    Idle,
    Running,
    Ready,
    Error,
}

/// A slider whose value is committed a moment after the last change
/// (`CommitSlider` commits on release).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Slot {
    Layout(LayoutKey),
    MinDegree,
}

/// A pointer press on the stage.
struct Drag {
    last: (f64, f64),
    start: (f64, f64),
    moved: bool,
    node: Option<usize>,
    clicks: usize,
}

/// A layout's input that decides whether a new layout is needed.
#[derive(Clone, PartialEq)]
struct LayoutKeyed {
    ids: Vec<String>,
    links: Vec<(usize, usize)>,
    iterations: u32,
    spacing: u32,
}

pub struct MutualGraphPage {
    session: Entity<Session>,
    user_id: String,
    // The snapshot.
    snapshot: Snapshot,
    status: SnapshotStatus,
    detail: String,
    load_generation: u64,
    config_loaded: bool,
    // View settings.
    layout: LayoutSettings,
    excluded: Vec<String>,
    filters: ViewFilters,
    cross_only: bool,
    drafts: HashMap<Slot, f64>,
    slider_generation: HashMap<Slot, u64>,
    slider_epoch: u32,
    // Derived.
    labels: HashMap<String, String>,
    roster_revision: u64,
    base: Graph,
    assignment: community::Assignment,
    filtered: Graph,
    scene: Option<Rc<Scene>>,
    layout_keyed: Option<LayoutKeyed>,
    layout_running: bool,
    layout_generation: u64,
    // Fetching.
    /// `?fetch=1` (`MutualFriendsAutoFetch`): fetch once the account is known.
    auto_fetch: bool,
    fetch_status: FetchStatus,
    accepted: (u64, u64),
    last_handled_run: u64,
    starting: bool,
    // Selection and the stage.
    selected: Option<String>,
    refreshing: String,
    camera: Camera,
    hovered: Option<usize>,
    pointer_over: bool,
    hover: Transition,
    selection: Transition,
    drag: Option<Drag>,
    stage_bounds: Rc<Cell<Bounds<Pixels>>>,
    // Chrome.
    search: Entity<InputState>,
    exclude_search: Entity<InputState>,
    exclude_query: String,
    settings_open: bool,
    _subscriptions: Vec<Subscription>,
}

impl MutualGraphPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t("view.charts.mutual_friend.actions.find_friend", cx).to_string();
        let search = input_state(&placeholder, "", window, cx);
        let exclude_placeholder = t(
            "view.charts.mutual_friend.settings.exclude_friends_placeholder",
            cx,
        )
        .to_string();
        let exclude_search = input_state(&exclude_placeholder, "", window, cx);
        let subscriptions = vec![
            cx.observe(&session, |this, _, cx| this.sync_session(cx)),
            cx.subscribe_in(&search, window, |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = input.read(cx).value().to_string();
                    this.set_search_query(query, cx);
                }
            }),
            cx.subscribe_in(
                &exclude_search,
                window,
                |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.exclude_query = input.read(cx).value().to_string();
                        cx.notify();
                    }
                },
            ),
        ];
        let mut page = Self {
            session,
            user_id: String::new(),
            snapshot: Snapshot::default(),
            status: SnapshotStatus::Idle,
            detail: String::new(),
            load_generation: 0,
            config_loaded: false,
            layout: LAYOUT_DEFAULTS,
            excluded: Vec::new(),
            filters: ViewFilters::default(),
            cross_only: false,
            drafts: HashMap::new(),
            slider_generation: HashMap::new(),
            slider_epoch: 0,
            labels: HashMap::new(),
            roster_revision: u64::MAX,
            base: Graph::default(),
            assignment: community::Assignment::default(),
            filtered: Graph::default(),
            scene: None,
            layout_keyed: None,
            layout_running: false,
            layout_generation: 0,
            auto_fetch: false,
            fetch_status: FetchStatus::default(),
            accepted: (0, 0),
            last_handled_run: 0,
            starting: false,
            selected: None,
            refreshing: String::new(),
            camera: Camera::fitted((0., 0., 1., 1.)),
            hovered: None,
            pointer_over: false,
            hover: Transition::new(0.),
            selection: Transition::new(0.),
            drag: None,
            stage_bounds: Rc::new(Cell::new(Bounds::default())),
            search,
            exclude_search,
            exclude_query: String::new(),
            settings_open: false,
            _subscriptions: subscriptions,
        };
        page.sync_session(cx);
        page
    }

    // ------------------------------------------------------------ Session

    /// Follows the session: the account, the roster's names, the stored
    /// settings and the runtime's fetch status.
    fn sync_session(&mut self, cx: &mut Context<Self>) {
        let (user_id, has_backend, revision, status) = {
            let s = self.session.read(cx);
            (
                s.user_id.to_string(),
                s.backend.is_some(),
                s.roster_revision,
                s.ancillary
                    .get("mutualGraphFetchStatus")
                    .and_then(FetchStatus::from_value),
            )
        };
        if has_backend && !self.config_loaded {
            self.config_loaded = true;
            self.load_config(cx);
        }
        if user_id != self.user_id {
            self.user_id = user_id;
            self.selected = None;
            self.hovered = None;
            self.refreshing.clear();
            self.last_handled_run = 0;
            self.reload_snapshot(String::new(), self.user_id.clone(), cx);
        }
        if revision != self.roster_revision {
            self.roster_revision = revision;
            let labels = self.friend_labels(cx);
            if labels != self.labels {
                self.labels = labels;
                if self.status == SnapshotStatus::Ready {
                    self.refresh_graph(cx);
                }
            }
        }
        if let Some(status) = status {
            self.apply_status(status, cx);
        }
    }

    /// `useMutualFriendLabels`.
    fn friend_labels(&self, cx: &App) -> HashMap<String, String> {
        self.session
            .read(cx)
            .roster
            .friends
            .iter()
            .map(|(id, f)| {
                let label = [f.display_name.as_str(), f.username.as_str(), id.as_str()]
                    .into_iter()
                    .find(|s| !s.is_empty())
                    .unwrap_or("");
                (id.clone(), label.to_string())
            })
            .collect()
    }

    /// The stored layout settings and the excluded friends.
    fn load_config(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let values = backend
                .call(|h| {
                    let layout: Vec<(LayoutKey, String)> = LayoutKey::ALL
                        .iter()
                        .map(|k| (*k, h.config_string(k.storage_key(), "")))
                        .collect();
                    (layout, h.config_string(EXCLUDED_FRIENDS_KEY, ""))
                })
                .await;
            let Some((layout, excluded)) = values else {
                return;
            };
            let _ = this.update(cx, |page, cx| {
                for (key, raw) in layout {
                    if let Ok(value) = raw.trim().parse::<f64>() {
                        page.layout.set(key, value);
                    }
                }
                if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&excluded) {
                    page.excluded =
                        normalize_ids(items.iter().filter_map(Value::as_str).collect::<Vec<_>>());
                }
                page.slider_epoch += 1;
                if page.status == SnapshotStatus::Ready {
                    page.refresh_graph(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ----------------------------------------------------------- Snapshot

    /// `useMutualFriendsSnapshot`: reads the cached graph.
    fn reload_snapshot(&mut self, detail: String, owner: String, cx: &mut Context<Self>) {
        self.load_generation += 1;
        let generation = self.load_generation;
        if owner.is_empty() || owner != self.user_id {
            if owner.is_empty() {
                self.status = SnapshotStatus::Idle;
                self.snapshot = Snapshot::default();
                self.refresh_graph(cx);
            }
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.status = SnapshotStatus::Running;
        if !detail.is_empty() {
            self.detail = detail;
        } else {
            self.detail.clear();
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = fetch::load_snapshot(&backend, owner.clone()).await;
            let _ = this.update(cx, |page, cx| {
                if page.load_generation != generation || page.user_id != owner {
                    return;
                }
                match result {
                    Ok(output) => {
                        page.snapshot = Snapshot::from_output(&output);
                        page.status = SnapshotStatus::Ready;
                        page.detail.clear();
                    }
                    Err(error) => {
                        page.snapshot = Snapshot::default();
                        page.status = SnapshotStatus::Error;
                        page.detail = error;
                    }
                }
                page.refresh_graph(cx);
                cx.notify();
            });
        })
        .detach();
    }

    // -------------------------------------------------------------- Graph

    /// Rebuilds the base graph, the communities and the filtered graph, and
    /// lays it out again when its structure or the layout settings changed.
    fn refresh_graph(&mut self, cx: &mut Context<Self>) {
        self.base = build_base_graph(&self.snapshot, &self.labels, &self.excluded);
        let palette_len = GraphTheme::new(true).palette.len();
        self.assignment = assign(&self.base, palette_len);
        let (filtered, _) =
            apply_view_filters(&self.base, &self.filters, &self.assignment.community_of);
        self.filtered = filtered;
        if let Some(selected) = &self.selected {
            if !self.filtered.nodes.iter().any(|n| &n.id == selected) {
                self.selected = None;
                self.selection.run(0., 0., Instant::now());
            }
        }
        self.hovered = None;
        self.pointer_over = false;
        self.hover.run(0., 0., Instant::now());

        if self.filtered.nodes.is_empty() {
            self.layout_generation += 1;
            self.scene = None;
            self.layout_keyed = None;
            self.layout_running = false;
            cx.notify();
            return;
        }
        let keyed = LayoutKeyed {
            ids: self.filtered.nodes.iter().map(|n| n.id.clone()).collect(),
            links: self.filtered.links.clone(),
            iterations: self.layout.layout_iterations as u32,
            spacing: self.layout.layout_spacing as u32,
        };
        if self.layout_keyed.as_ref() == Some(&keyed) {
            if let Some(scene) = &self.scene {
                // The same structure: the new names and communities on the
                // positions it already has.
                let base_positions = scene.base_positions.clone();
                self.scene = Some(Rc::new(Scene::new(
                    self.filtered.clone(),
                    &self.assignment,
                    base_positions,
                    &self.layout,
                )));
                cx.notify();
                return;
            }
        }
        self.start_layout(keyed, cx);
    }

    /// `buildSigmaGraph`'s layout, on a background thread.
    fn start_layout(&mut self, keyed: LayoutKeyed, cx: &mut Context<Self>) {
        self.layout_generation += 1;
        let generation = self.layout_generation;
        self.layout_running = true;
        let request = LayoutRequest {
            node_count: self.filtered.nodes.len(),
            links: self.filtered.links.clone(),
            sizes: node_sizes(&self.filtered, MIN_NODE_SIZE),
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
            let _ = this.update(cx, |page, cx| {
                if page.layout_generation != generation {
                    return;
                }
                page.layout_running = false;
                page.scene = Some(Rc::new(Scene::new(
                    page.filtered.clone(),
                    &page.assignment,
                    positions,
                    &page.layout,
                )));
                page.layout_keyed = Some(keyed);
                page.hovered = None;
                page.pointer_over = false;
                page.hover.run(0., 0., Instant::now());
                if let Some(scene) = &page.scene {
                    page.camera = Camera::fitted(scene.bounds);
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Filters

    fn set_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        if self.filters.search_query == query {
            return;
        }
        self.filters.search_query = query;
        self.refresh_graph(cx);
    }

    fn set_min_degree(&mut self, value: f64, cx: &mut Context<Self>) {
        let value = clamp_number(
            value,
            f64::from(MIN_DEGREE_MIN),
            f64::from(MIN_DEGREE_MAX),
            f64::from(MIN_DEGREE_MIN),
        ) as u32;
        if self.filters.min_degree == value {
            return;
        }
        self.filters.min_degree = value;
        self.refresh_graph(cx);
    }

    fn toggle_focused_community(&mut self, index: usize, cx: &mut Context<Self>) {
        self.filters.focused_community = if self.filters.focused_community == Some(index) {
            None
        } else {
            Some(index)
        };
        self.refresh_graph(cx);
    }

    fn toggle_cross_only(&mut self, cx: &mut Context<Self>) {
        self.cross_only = !self.cross_only;
        cx.notify();
    }

    /// `clearFilters`.
    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filters = ViewFilters::default();
        self.cross_only = false;
        self.slider_epoch += 1;
        self.drafts.remove(&Slot::MinDegree);
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.refresh_graph(cx);
    }

    // ----------------------------------------------------------- Settings

    fn set_layout_setting(&mut self, key: LayoutKey, value: f64, cx: &mut Context<Self>) {
        self.layout.set(key, value);
        self.persist_layout(&[key], cx);
        self.after_layout_setting(key, cx);
    }

    fn after_layout_setting(&mut self, key: LayoutKey, cx: &mut Context<Self>) {
        match key {
            LayoutKey::Iterations | LayoutKey::Spacing => self.refresh_graph(cx),
            LayoutKey::Separation => {
                if let Some(scene) = &self.scene {
                    let base_positions = scene.base_positions.clone();
                    self.scene = Some(Rc::new(Scene::new(
                        self.filtered.clone(),
                        &self.assignment,
                        base_positions,
                        &self.layout,
                    )));
                }
                cx.notify();
            }
            LayoutKey::Curvature => cx.notify(),
        }
    }

    fn reset_layout_settings(&mut self, cx: &mut Context<Self>) {
        self.layout = LAYOUT_DEFAULTS;
        self.drafts
            .retain(|slot, _| !matches!(slot, Slot::Layout(_)));
        self.slider_epoch += 1;
        self.persist_layout(&LayoutKey::ALL, cx);
        self.refresh_graph(cx);
    }

    fn persist_layout(&self, keys: &[LayoutKey], cx: &mut Context<Self>) {
        let entries: Vec<(&str, String)> = keys
            .iter()
            .map(|k| (k.storage_key(), format!("{}", self.layout.get(*k))))
            .collect();
        self.session.update(cx, |s, cx| s.set_config(entries, cx));
    }

    /// A slider moved: shown at once, committed a moment after it stops.
    fn slider_changed(&mut self, slot: Slot, value: f64, cx: &mut Context<Self>) {
        self.drafts.insert(slot, value);
        let generation = {
            let g = self.slider_generation.entry(slot).or_insert(0);
            *g += 1;
            *g
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.slider_generation.get(&slot) == Some(&generation) {
                    page.commit_slider(slot, cx);
                }
            });
        })
        .detach();
    }

    fn commit_slider(&mut self, slot: Slot, cx: &mut Context<Self>) {
        let Some(value) = self.drafts.remove(&slot) else {
            return;
        };
        match slot {
            Slot::Layout(key) => self.set_layout_setting(key, value, cx),
            Slot::MinDegree => self.set_min_degree(value, cx),
        }
        cx.notify();
    }

    fn set_excluded(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        self.excluded = normalize_ids(ids.iter().map(String::as_str));
        let json = serde_json::to_string(&self.excluded).unwrap_or_else(|_| "[]".into());
        self.session.update(cx, |s, cx| {
            s.set_config(vec![(EXCLUDED_FRIENDS_KEY, json)], cx)
        });
        self.refresh_graph(cx);
    }

    /// `toggleExcludedFriendId`.
    fn toggle_excluded(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = model::normalize_id(id);
        if id.is_empty() {
            return;
        }
        let mut next = self.excluded.clone();
        if let Some(at) = next.iter().position(|e| *e == id) {
            next.remove(at);
        } else {
            next.push(id);
        }
        self.set_excluded(next, cx);
    }

    /// `buildMutualFriendExcludePickerOptions`.
    fn exclude_options(&self, cx: &App) -> Vec<PickerOption> {
        let (friends, endpoint): (HashMap<String, FriendInfo>, String) = {
            let s = self.session.read(cx);
            (
                s.roster
                    .friends
                    .iter()
                    .map(|(id, f)| {
                        (
                            id.clone(),
                            FriendInfo {
                                display_name: f.display_name.clone(),
                                username: f.username.clone(),
                                icon_url: image_url(&f.icon_url, 64, &s.endpoint),
                            },
                        )
                    })
                    .collect(),
                s.endpoint.clone(),
            )
        };
        let _ = endpoint;
        build_exclude_picker_options(&self.snapshot, &friends, &self.user_id, locale_compare)
    }

    // ------------------------------------------------------------ Fetching

    /// `useMutualFriendsGraphFetch`: a status from the runtime.
    fn apply_status(&mut self, status: FetchStatus, cx: &mut Context<Self>) {
        if !status.is_newer_than(self.accepted.0, self.accepted.1) {
            return;
        }
        self.accepted = (status.run_id, status.revision);
        let (outcome, handled) = fetch::outcome_of(&status, &self.user_id, self.last_handled_run);
        self.last_handled_run = handled;
        self.fetch_status = status;
        match outcome {
            Outcome::Reload => {
                let owner = self.fetch_status.owner_user_id.clone();
                let owner = if owner.is_empty() {
                    self.user_id.clone()
                } else {
                    owner
                };
                self.reload_snapshot(String::new(), owner, cx);
            }
            Outcome::Failed(error) => {
                self.detail = error.unwrap_or_else(|| {
                    t("view.charts.toast.failed_to_fetch_mutual_friends_graph", cx).to_string()
                });
            }
            Outcome::None => {}
        }
        cx.notify();
    }

    fn progress(&self) -> Progress {
        Progress::of(&self.fetch_status, &self.user_id)
    }

    /// `handleFetchGraph`: the Start/Fetch Again button (or the empty
    /// state's link). The runtime paces the requests.
    fn fetch_graph(&mut self, cx: &mut Context<Self>) {
        if self.user_id.is_empty() || self.fetch_status.is_active() || self.starting {
            return;
        }
        // The player list is checking a room's mutual friends.
        if context::room_scan_running() {
            let title = t("mutual_graph_hint.room_scan_running", cx);
            toast(ToastKind::Info, title, cx);
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let (friend_ids, endpoint): (Vec<String>, String) = {
            let s = self.session.read(cx);
            (
                s.roster
                    .order()
                    .iter()
                    .filter(|id| s.roster.friends.contains_key(*id))
                    .cloned()
                    .collect(),
                s.endpoint.clone(),
            )
        };
        if friend_ids.is_empty() {
            let title = t(
                "view.charts.empty.no_friends_are_available_for_mutual_graph_fetching",
                cx,
            );
            toast(ToastKind::Info, title, cx);
            return;
        }
        self.starting = true;
        self.detail.clear();
        cx.notify();
        let owner = self.user_id.clone();
        cx.spawn(async move |this, cx| {
            let result = fetch::start_fetch(&backend, owner.clone(), endpoint, friend_ids).await;
            let _ = this.update(cx, |page, cx| {
                page.starting = false;
                if page.user_id != owner {
                    return;
                }
                match result {
                    Ok(status) => {
                        page.apply_status(status, cx);
                        let message = t("view.charts.mutual_friend.prompt.message", cx);
                        toast(ToastKind::Info, message, cx);
                    }
                    Err(message) => {
                        page.detail = message.clone();
                        toast(ToastKind::Error, message, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `handleCancelFetch`.
    fn cancel_fetch(&mut self, cx: &mut Context<Self>) {
        if self.user_id.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let owner = self.user_id.clone();
        cx.spawn(async move |this, cx| {
            let result = fetch::cancel_fetch(&backend, owner).await;
            let _ = this.update(cx, |page, cx| match result {
                Ok(status) => page.apply_status(status, cx),
                Err(message) => toast(ToastKind::Error, message, cx),
            });
        })
        .detach();
    }

    /// `handleRefreshSelectedNode`: asks first for a person who is not a
    /// friend.
    fn refresh_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        if self.user_id.is_empty() || !self.refreshing.is_empty() {
            return;
        }
        let is_friend = self.session.read(cx).roster.friends.contains_key(&id);
        if is_friend {
            self.do_refresh(id, cx);
            return;
        }
        let this = cx.entity();
        confirm(
            Confirm {
                title: t("view.charts.modal.refresh_non_friend_mutuals", cx).to_string(),
                description: t(
                    "view.charts.modal.this_node_is_not_currently_in_the_friend_roster_continue_refreshing_its_mutual_friends_cache",
                    cx,
                )
                .to_string(),
                confirm_text: t("common.actions.refresh", cx).to_string(),
                cancel_text: t("common.actions.cancel", cx).to_string(),
                destructive: false,
            },
            move |ok, _, cx| {
                if ok {
                    this.update(cx, |page, cx| page.do_refresh(id, cx));
                }
            },
            window,
            cx,
        );
    }

    fn do_refresh(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let owner = self.user_id.clone();
        let label = self
            .base
            .nodes
            .iter()
            .find(|n| n.id == id)
            .map(|n| n.label.clone())
            .unwrap_or_else(|| id.clone());
        self.refreshing = id.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = fetch::refresh_friend(&backend, owner.clone(), id).await;
            let _ = this.update(cx, |page, cx| {
                page.refreshing.clear();
                if page.user_id != owner {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(opted_out) => {
                        page.reload_snapshot(String::new(), owner, cx);
                        if opted_out {
                            let title = t_with(
                                "view.charts.dynamic.could_not_load_mutuals_for_value",
                                &[("value", label)],
                                cx,
                            );
                            toast(ToastKind::Warning, title, cx);
                        } else {
                            let title = t_with(
                                "view.charts.dynamic.refreshed_mutuals_for_value",
                                &[("value", label)],
                                cx,
                            );
                            toast(ToastKind::Success, title, cx);
                        }
                    }
                    Err(message) => {
                        let title = if message.is_empty() {
                            t("view.charts.toast.failed_to_refresh_selected_mutuals", cx)
                        } else {
                            SharedString::from(message)
                        };
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // --------------------------------------------------------- Selection

    /// `handleSelectNode`.
    fn select_node(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        let id = id
            .map(|id| model::normalize_id(&id))
            .filter(|id| !id.is_empty());
        if self.selected == id {
            return;
        }
        let on = id.is_some();
        self.selected = id;
        self.selection = Transition::new(0.);
        self.selection
            .run(if on { 1. } else { 0. }, SELECTION_MS, Instant::now());
        cx.notify();
    }

    /// `openNode`.
    fn open_node(&self, id: &str, window: &mut Window, cx: &mut App) {
        let label = self
            .base
            .nodes
            .iter()
            .find(|n| n.id == id)
            .map(|n| n.label.clone())
            .unwrap_or_default();
        open_user((id.to_string(), label), window, cx);
    }

    // ------------------------------------------------------------- Stage

    fn stage_size(&self) -> (f64, f64) {
        let b = self.stage_bounds.get();
        (
            f64::from(f32::from(b.size.width)),
            f64::from(f32::from(b.size.height)),
        )
    }

    /// A window position relative to the stage.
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

    fn on_mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let point = self.stage_point(e.position);
        let node = self.hit(point);
        self.drag = Some(Drag {
            last: point,
            start: point,
            moved: false,
            node,
            clicks: e.click_count,
        });
        // `doubleClickNode`: opens the user.
        if e.click_count == 2 {
            if let Some(node) = node.and_then(|node| self.scene.as_ref()?.graph.nodes.get(node)) {
                let id = node.id.clone();
                self.open_node(&id, window, cx);
            }
        }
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
        let hit = self.hit(point);
        match hit {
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

    fn on_mouse_up(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        let _ = e;
        // `clickNode`: a click that did not drag selects (not the second
        // click of a double click).
        if !drag.moved && drag.clicks <= 1 {
            if let Some(node) = drag
                .node
                .and_then(|node| self.scene.as_ref()?.graph.nodes.get(node))
            {
                let id = node.id.clone();
                self.select_node(Some(id), cx);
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

    /// Advances the transitions; true while one is still moving.
    fn tick(&mut self) -> bool {
        let now = Instant::now();
        let hover = self.hover.tick(now);
        let selection = self.selection.tick(now);
        if !self.pointer_over && self.hover.value == 0. && !hover {
            self.hovered = None;
        }
        hover || selection
    }

    /// The stage: the canvas, the node pictures, labels and hover card.
    fn stage(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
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
                        entity.update(cx, |_, cx| cx.notify());
                    }
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();

        let mut stage = div()
            .id("mutual-stage")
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
        let dark = theme(cx).is_dark();
        let graph_theme = GraphTheme::new(dark);
        let frame = Frame {
            camera: self.camera,
            hovered: self.hovered.filter(|i| *i < scene.graph.nodes.len()),
            selected: self
                .selected
                .as_ref()
                .and_then(|id| scene.index_of.get(id).copied()),
            dim: self.hover.value,
            selection: self.selection.value,
            cross_only: self.cross_only,
            images_on_hover: true,
        };
        let (w, h) = self.stage_size();
        let projection = frame.camera.projection(scene.bounds, w, h);
        let lit = lit_set(&scene, frame.hovered);

        // Node pictures for the hovered node and its neighbours.
        let images = self.hover_images(&scene, &frame, &lit, cx);
        let curvature = self.layout.edge_curvature;
        {
            let (scene, theme, images) = (scene.clone(), graph_theme.clone(), images.clone());
            let paint = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    paint_stage(
                        &scene,
                        &frame,
                        &theme,
                        curvature,
                        &|i| images.contains_key(&i),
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
                &images,
                cx,
            );
        }
        stage.into_any_element()
    }

    /// The pictures of the hovered node and its neighbours (`nodeImagesOnHover`).
    fn hover_images(
        &self,
        scene: &Scene,
        frame: &Frame,
        lit: &[bool],
        cx: &App,
    ) -> Rc<HashMap<usize, String>> {
        let mut images = HashMap::new();
        let Some(hovered) = frame.hovered else {
            return Rc::new(images);
        };
        if frame.dim <= 0. {
            return Rc::new(images);
        }
        let s = self.session.read(cx);
        let mut add = |i: usize| {
            if scene.hollow[i] {
                return;
            }
            if let Some(friend) = s.roster.friends.get(&scene.graph.nodes[i].id) {
                let url = image_url(&friend.icon_url, 128, &s.endpoint);
                if !url.is_empty() {
                    images.insert(i, url);
                }
            }
        };
        add(hovered);
        for (i, on) in lit.iter().enumerate() {
            if *on {
                add(i);
            }
        }
        Rc::new(images)
    }

    /// Labels, node pictures and the hover card, over the canvas.
    #[allow(clippy::too_many_arguments)]
    fn overlays(
        &self,
        window: &mut Window,
        mut stage: gpui::Stateful<gpui::Div>,
        scene: &Rc<Scene>,
        frame: &Frame,
        graph_theme: &GraphTheme,
        projection: &view::Projection,
        lit: &[bool],
        images: &Rc<HashMap<usize, String>>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let looks =
            |i: usize| node_look(scene, frame, graph_theme, lit, i, images.contains_key(&i));
        // Pictures.
        for (i, url) in images.iter() {
            let look = looks(*i);
            let (x, y) = projection.project(scene.positions[*i]);
            let r = look.radius * 0.9;
            if r < 5. {
                continue;
            }
            stage = stage.child(
                div()
                    .absolute()
                    .left(px((x - r) as f32))
                    .top(px((y - r) as f32))
                    .size(px((r * 2.) as f32))
                    .rounded_full()
                    .overflow_hidden()
                    // `drawMutualFriendNodeImage` fills the circle with the
                    // background before the picture.
                    .bg(hsla(graph_theme.background))
                    .opacity(frame.dim)
                    .child(
                        vrcx_0_native_kit::images::RemoteImage::new(SharedString::from(
                            url.clone(),
                        ))
                        .size_hint((r * 2.) as f32)
                        .rounded(r as f32),
                    ),
            );
        }
        // Labels.
        let text_of = |i: usize| model::truncate_label(&scene.graph.nodes[i].label, 20);
        let sides = AVOID_LABEL_COLLISIONS.then(|| {
            // `layoutLabels`: every node competes, busiest first.
            let widths: Vec<f64> = (0..scene.graph.nodes.len())
                .map(|i| measure_label(&text_of(i), window))
                .collect();
            let nodes: Vec<LabelPlacementNode> = (0..scene.graph.nodes.len())
                .map(|i| {
                    let (x, y) = projection.project(scene.positions[i]);
                    LabelPlacementNode {
                        id: i,
                        x,
                        y,
                        radius: scene.sizes[i],
                        label_width: widths[i],
                        priority: f64::from(scene.graph.nodes[i].degree),
                    }
                })
                .collect();
            place_node_labels(
                &nodes,
                &Viewport {
                    width: projection.width,
                    height: projection.height,
                    label_height: f64::from(view::LABEL_FONT),
                    margin: view::LABEL_MARGIN,
                    gap: 2.,
                },
            )
            .into_iter()
            .map(|(id, (side, _))| (id, side))
            .collect::<HashMap<usize, LabelSide>>()
        });
        let labels = choose_labels(
            scene,
            frame,
            projection,
            &looks,
            lit,
            &text_of,
            sides.as_ref(),
        );
        let colour = view::label_color(graph_theme, 1.);
        let line_height = f64::from(view::LABEL_FONT) * 1.3;
        for label in labels {
            let width = if label.side == LabelSide::Right {
                0.
            } else {
                measure_label(&label.text, window)
            };
            let offset = label.radius + view::LABEL_MARGIN;
            let (left, centre_y) = match label.side {
                LabelSide::Right => (label.x + offset, label.y),
                LabelSide::Left => (label.x - offset - width, label.y),
                LabelSide::Below => (
                    label.x - width / 2.,
                    label.y + offset + f64::from(view::LABEL_FONT) / 2.,
                ),
                LabelSide::Above => (
                    label.x - width / 2.,
                    label.y - offset - f64::from(view::LABEL_FONT) / 2.,
                ),
            };
            stage = stage.child(
                div()
                    .absolute()
                    .left(px(left as f32))
                    .top(px((centre_y - line_height / 2.) as f32))
                    .text_size(px(view::LABEL_FONT))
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
                stage = stage.child(self.hover_card(scene, i, x, y, look.radius, cx));
            }
        }
        stage
    }

    /// `drawMutualFriendHoverCard`: the full name over a connections line and
    /// the last-fetched (or unavailable) line, to the right of the node and
    /// centred on it.
    fn hover_card(
        &self,
        scene: &Scene,
        i: usize,
        x: f64,
        y: f64,
        radius: f64,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        const PADDING_X: f32 = 10.;
        const PADDING_Y: f32 = 8.;
        const LINE_GAP: f32 = 3.;
        let node = &scene.graph.nodes[i];
        let p = theme(cx).palette().clone();
        let font = view::LABEL_FONT;
        let small = (font - 2.).max(9.);
        let mut lines: Vec<String> = vec![format!(
            "{} {}",
            node.mutual_count,
            t("view.charts.label.connections", cx)
        )];
        if node.opted_out {
            lines.push(t("view.charts.mutual_friend.label.mutuals_unavailable", cx).to_string());
        } else if let Some(at) = &node.last_fetched_at {
            let prefs = crate::entity::text::date_prefs(self.session.read(cx));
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

    /// The selected node, from the base graph.
    fn selected_node(&self) -> Option<&model::Node> {
        let id = self.selected.as_ref()?;
        self.base.nodes.iter().find(|n| &n.id == id)
    }
}

impl Render for MutualGraphPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // `?fetch=1` (`navigate_with("charts-mutual", ..)`), read once.
        for route in ["charts-mutual", "charts"] {
            if let Some(params) = crate::route_params::take(route, cx) {
                self.auto_fetch |= wants_auto_fetch(&params);
            }
        }
        if self.auto_fetch && !self.user_id.is_empty() {
            self.auto_fetch = false;
            self.fetch_graph(cx);
        }
        let p = theme(cx).palette().clone();
        let stage = self.stage(window, cx);
        div()
            .id("mutual-friends-page")
            .relative()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .bg(p.get("background"))
            .text_color(p.get("foreground"))
            .child(stage)
            .child(self.hud(window, cx))
            .children(self.layout_badge(cx))
            .children(self.legend(cx))
            .children(self.node_card(cx))
            .children(self.stage_overlay(cx))
            .children(self.settings_panel(window, cx))
    }
}

/// `MUTUAL_GRAPH_AUTO_FETCH_PARAM` is `fetch`, and `1` asks for the fetch.
fn wants_auto_fetch(params: &HashMap<String, String>) -> bool {
    params.get("fetch").map(String::as_str) == Some("1")
}

#[cfg(test)]
mod route_param_tests {
    use super::*;

    #[test]
    fn fetch_param_must_be_one() {
        let mut params = HashMap::new();
        assert!(!wants_auto_fetch(&params));
        params.insert("fetch".to_string(), "0".to_string());
        assert!(!wants_auto_fetch(&params));
        params.insert("fetch".to_string(), "1".to_string());
        assert!(wants_auto_fetch(&params));
    }
}
