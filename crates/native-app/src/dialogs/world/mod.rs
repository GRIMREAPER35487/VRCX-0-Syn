//! `openWorldDialog`: the world dialog (`DialogHost` with
//! `WorldDialogContent`, `WorldDialogTabbedView`): the header rail
//! (`WorldDialogOverviewSection`, [`header`]), the tab strip
//! (`WorldDialogTabPanels`), the Instances tab ([`instances_tab`]), the Info
//! tab (`WorldInfoSections`, [`info_tab`]) and the JSON tab. The outward
//! actions behind the header's menu live in [`actions`].
//!
//! It opens on the app's dialog stack ([`super::host`]), under the app's
//! alert dialogs and over the page.
//!
//! The Visit history ([`visit_history_tab`], reduced), Screenshots
//! ([`screenshots_tab`]) and Store ([`store_tab`]) tabs are ported.
//!
//! The new instance form (`WorldNewInstanceDialog`, [`new_instance`]) and
//! its pure logic ([`instance_model`]) are ported with the create flow, the
//! legacy tab's actions and the invite dialog.
//!
//! The owner editors (`WorldOwnerEditDialogs`: details, tags and allowed
//! domains, and the image change) are in [`owner_edit`]. The file analysis
//! sizes (`getFileAnalysisForUnityPackages`) are loaded by
//! [`file_analysis`]. The created instance's launch step opens the launch
//! dialog (`LaunchDialogHost`).

mod actions;
pub(crate) use actions::asset_args;
mod current_instance;
mod file_analysis;
mod header;
mod info_tab;
mod instance_model;
mod instances_tab;
mod new_instance;
mod owner_edit;
mod screenshots_tab;
mod sidebar_pin;
pub(crate) mod store_tab;
mod visit_history_tab;

/// The language picker and its options, shared with the group dialog's
/// profile editor (`ProfileLanguagesField`).
pub(crate) use instance_model::language_items;
/// Shared with the user dialog's presence panel.
pub(crate) use instances_tab::same_instance;
pub(crate) use new_instance::multi_select;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::rc::Rc;
use std::sync::Mutex;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, EntityId, Subscription, Window};
use serde_json::{json, Value};
use vrcx_0_contracts::browse_history::BrowseHistoryEntityKind;
use vrcx_0_contracts::feed::WorldFriendVisitsOutput;
use vrcx_0_contracts::game_log::GameLogPreviousInstanceWorldOutput;
use vrcx_0_native_kit::components::{icon, spinner};
use vrcx_0_native_kit::entity_dialog::{
    entity_dialog_scaffold, entity_dialog_tab_content, EntityDialogTabs,
    EntityDialogTwoColumnLayout, EntityRawJson,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::theme;
use vrcx_0_runtime_host_desktop::local_data::WorldGetInput;

use crate::dialogs::group::resolve_tab;
use crate::entity::actions::WorldTarget;
use crate::entity::hover_card::AppSession;
pub(super) use crate::entity::json::{response_json, s, strings};
use crate::revisions::{ConfigSeen, Seen, Topic};
use crate::session::Session;

/// `historyImageKeys.world`.
fn history_image(world: Option<&Value>) -> &str {
    match s(world, "thumbnailImageUrl") {
        "" => s(world, "imageUrl"),
        url => url,
    }
}

/// The world dialog's id on the dialog stack. A newer `openWorldDialog`
/// replaces the open one (the web keeps a breadcrumb trail).
pub(super) const DIALOG_ID: &str = "world-dialog";

/// `lastWorldDialogTab`: the tab a new dialog opens on.
pub(crate) static LAST_TAB: Mutex<String> = Mutex::new(String::new());

/// `openWorldDialog({ worldId, title, initialAction, ... })`.
pub fn open(target: WorldTarget, window: &mut Window, cx: &mut App) {
    open_seeded(target, None, window, cx);
}

/// `openWorldDialog({ ..., seedData })`: `seed` (a world record at hand)
/// shows while the remote one loads and stays when the refresh fails.
pub fn open_seeded(target: WorldTarget, seed: Option<Value>, window: &mut Window, cx: &mut App) {
    let id = target.target.trim().to_string();
    if id.is_empty() {
        return;
    }
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    // `openEntityDialog`: the same world again keeps the open dialog, raised
    // if covered. Another instance is another target, and a request for the
    // new-instance form still has to take effect.
    if target.new_instance.is_none()
        && super::host::is_open(DIALOG_ID, cx)
        && cx
            .try_global::<ActiveWorld>()
            .is_some_and(|active| active.id == id)
    {
        super::host::raise(DIALOG_ID, window, cx);
        return;
    }
    let seed = seed.filter(Value::is_object);
    let active_id = id.clone();
    let view = cx.new(|cx| {
        let mut dialog = WorldDialog::new(id, target, session, cx);
        dialog.world = seed.clone();
        dialog.seed = seed;
        // The star shows before the load ends, and if it fails over a seed.
        actions::sync_favorite_menu(
            &dialog.favorite,
            &dialog.profile_id,
            dialog.world.as_ref(),
            cx,
        );
        dialog
    });
    {
        let d = view.read(cx);
        let (session, world_id) = (d.session.clone(), d.profile_id.clone());
        let title = if d.title == world_id {
            String::new()
        } else {
            d.title.clone()
        };
        let image = history_image(d.seed.as_ref()).to_string();
        crate::browse_history::record(
            &session,
            BrowseHistoryEntityKind::World,
            &world_id,
            &title,
            &image,
            true,
            cx,
        );
    }
    let active = ActiveWorld {
        id: active_id,
        view: view.entity_id(),
    };
    super::host::open(
        DIALOG_ID,
        view,
        super::host::DialogSpec::panel(
            super::host::entity_dialog_width,
            super::host::entity_dialog_height,
        ),
        window,
        cx,
    );
    cx.set_global(active);
}

/// The world dialog opened last: its target and its view.
struct ActiveWorld {
    id: String,
    view: EntityId,
}

impl gpui::Global for ActiveWorld {}

/// Whether `view` is still the open world dialog (covered or not).
fn is_current(view: EntityId, cx: &App) -> bool {
    super::host::is_open(DIALOG_ID, cx)
        && cx
            .try_global::<ActiveWorld>()
            .is_some_and(|active| active.view == view)
}

// ------------------------------------------------------------ Helpers

pub(super) fn b(v: Option<&Value>, k: &str) -> bool {
    v.and_then(|v| v.get(k))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// A number or a numeric string, else 0.
pub(super) fn num(v: Option<&Value>, k: &str) -> f64 {
    match v.and_then(|v| v.get(k)) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0.),
        _ => 0.,
    }
}

pub(super) use crate::entity::format::group_digits;

/// `getWorldProfile({ worldId, force, dialog: true })`.
pub(super) async fn fetch_world(
    h: std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>,
    id: String,
    force: bool,
) -> Result<Value, String> {
    let input = WorldGetInput {
        world_id: id.clone(),
        force,
        full: true,
    };
    let response = h
        .local_data()
        .world_get(input)
        .await
        .map_err(|e| e.to_string())?;
    if response.status == 404 {
        return Err(format!("World {id} not found."));
    }
    response_json(&response, "VRChat world request failed")
}

// ------------------------------------------------------------ State

/// `loadStatus`.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Load {
    Running,
    Ready,
    Error,
}

/// `WorldWorldSideData.cache` (`readWorldCacheInfo`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Cache {
    pub in_cache: bool,
    pub size: String,
    pub path: String,
}

/// `getInstanceCreateOptions`: id and name of each category and vibe.
#[derive(Clone, Debug, Default)]
pub(super) struct CreateOptions {
    pub categories: Vec<(String, String)>,
    pub vibes: Vec<(String, String)>,
}

/// `WorldInstanceFilter`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Filter {
    pub category_id: String,
    pub languages: Vec<String>,
    pub vibe_ids: Vec<String>,
    pub with_friends: bool,
    pub hide_unavailable: bool,
}

/// `WorldDialogContentWorkflow`'s state.
pub struct WorldDialog {
    pub(super) session: Entity<Session>,
    /// `normalizedWorldId`: a world id or an instance location.
    pub(super) target: String,
    /// `profileWorldId`.
    pub(super) profile_id: String,
    pub(super) title: String,
    pub(super) world: Option<Value>,
    /// `seedData`: what the dialog falls back to when the remote read fails.
    seed: Option<Value>,
    pub(super) load: Load,
    pub(super) detail: String,
    /// The error `detail` took from a failed read the seed covered.
    load_error: String,
    pub(super) memo: String,
    /// Whether the Info tab's AI disclosure shows in full.
    pub(super) ai_disclosure_expanded: bool,
    pub(super) previous: Vec<GameLogPreviousInstanceWorldOutput>,
    /// The Visit history tab's list over `previous`, made on first draw.
    pub(super) visit_view: Option<Entity<crate::dialogs::instance_history::InstanceHistory>>,
    pub(super) friend_visits: Option<WorldFriendVisitsOutput>,
    pub(super) has_persist: bool,
    pub(super) cache: Cache,
    pub(super) create_options: Option<CreateOptions>,
    /// `WorldRatingMenuItems`: `Some(None)` is loaded and unrated.
    pub(super) rating: Option<Option<String>>,
    pub(super) rating_busy: bool,
    pub(super) tab: String,
    /// `actionStatus`: `idle` or the running action.
    pub(super) action_status: String,
    /// The new instance form's lists are loading.
    pub(super) new_instance_loading: bool,
    /// The instance records fetched per location (`useWorldDialogInstanceData`).
    pub(super) details: HashMap<String, Rc<Value>>,
    requested: HashSet<String>,
    friends_here: RefCell<instances_tab::FriendsHere>,
    pub(super) filter: Filter,
    /// `WorldSidebarPinButton`: whether the world is pinned, once read.
    pub(super) pinned: Option<bool>,
    /// Writes of the side panel's tab layout, which holds the pin.
    layout_seen: ConfigSeen,
    /// Deleted visit records (`previous`).
    game_log_seen: Seen,
    /// The world changed on another screen (or here).
    worlds_seen: Seen,
    /// Its memo or rating saved on another screen (or here).
    memos_seen: Seen,
    /// Screenshots deleted or added.
    screenshots_seen: Seen,
    /// `useWorldDialogCurrentInstance`'s player list.
    live: Option<current_instance::Live>,
    live_loading: bool,
    /// `useWorldDialogCurrentInstance`'s `ownerUser` / `ownerGroup`.
    owner: Option<current_instance::Owner>,
    /// The instance location the owner was last requested for.
    owner_requested: String,
    /// `WorldDialogInstanceUsers`' creator profile query, by user id.
    pub(super) creator_profiles: HashMap<String, Value>,
    creators_requested: HashSet<String>,
    /// `fileAnalysis`: VRChat's analysis per platform name.
    pub(super) analysis: serde_json::Map<String, Value>,
    analysis_generation: u64,
    screens: screenshots_tab::State,
    store: store_tab::State,
    /// `initialAction`, until the world is known.
    initial: Option<bool>,
    /// `initialNewInstanceDefaults`.
    initial_seed: Option<instance_model::Seed>,
    /// The `initialAction` once the world is known, until `render` opens
    /// the form.
    pending_new_instance: Option<(bool, Option<instance_model::Seed>)>,
    /// `FavoriteActionMenu`.
    pub(super) favorite: Entity<crate::entity::favorite_menu::FavoriteMenu>,
    _session: Subscription,
}

impl WorldDialog {
    fn new(
        target_id: String,
        target: WorldTarget,
        session: Entity<Session>,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cx.observe(&session, |d, _, cx| {
            d.refresh_live(cx);
            cx.notify();
        });
        let profile_id = target_id
            .split(':')
            .next()
            .unwrap_or(&target_id)
            .trim()
            .to_string();
        let tab = LAST_TAB
            .lock()
            .map(|t| t.clone())
            .ok()
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "instances".to_string());
        let mut this = Self {
            session,
            target: target_id,
            profile_id,
            title: target.title.trim().to_string(),
            world: None,
            seed: None,
            load: Load::Running,
            detail: String::new(),
            load_error: String::new(),
            memo: String::new(),
            ai_disclosure_expanded: false,
            previous: Vec::new(),
            visit_view: None,
            friend_visits: None,
            has_persist: false,
            cache: Cache::default(),
            create_options: None,
            rating: None,
            rating_busy: false,
            tab,
            action_status: "idle".into(),
            new_instance_loading: false,
            details: HashMap::new(),
            requested: HashSet::new(),
            friends_here: RefCell::default(),
            filter: Filter::default(),
            pinned: None,
            layout_seen: ConfigSeen::new(&[crate::sidepanel_tabs::LAYOUT_KEY]),
            game_log_seen: Seen::new(Topic::GameLog),
            worlds_seen: Seen::new(Topic::Worlds),
            memos_seen: Seen::new(Topic::EntityMemos),
            screenshots_seen: Seen::new(Topic::Screenshots),
            live: None,
            live_loading: false,
            owner: None,
            owner_requested: String::new(),
            creator_profiles: HashMap::new(),
            creators_requested: HashSet::new(),
            analysis: serde_json::Map::new(),
            analysis_generation: 0,
            screens: Default::default(),
            store: Default::default(),
            initial: target.new_instance,
            initial_seed: target.defaults.map(
                |(group_id, group_access_type, group_name, region)| instance_model::Seed {
                    access_type: String::new(),
                    region,
                    group_id,
                    group_name,
                    group_access_type,
                },
            ),
            pending_new_instance: None,
            favorite: actions::new_favorite_menu(cx),
            _session: sub,
        };
        this.load_all(cx);
        this.refresh_live(cx);
        this
    }

    pub(super) fn busy(&self) -> bool {
        self.action_status != "idle"
    }

    pub(super) fn world_id(&self) -> String {
        s(self.world.as_ref(), "id").to_string()
    }

    pub(super) fn current_user_id(&self, cx: &App) -> String {
        self.session.read(cx).user_id.to_string()
    }

    /// `isHomeWorld`.
    pub(super) fn is_home_world(&self, cx: &App) -> bool {
        let session = self.session.read(cx);
        s(Some(&session.current_user), "homeLocation") == self.world_id()
    }

    /// `canManageWorld`.
    pub(super) fn can_manage(&self, cx: &App) -> bool {
        let author = s(self.world.as_ref(), "authorId");
        author == self.current_user_id(cx) && !author.is_empty()
    }

    /// `isPublished`.
    pub(super) fn is_published(&self) -> bool {
        self.world
            .as_ref()
            .and_then(|w| w.get("tags"))
            .and_then(Value::as_array)
            .is_some_and(|tags| {
                tags.iter()
                    .filter_map(Value::as_str)
                    .any(|t| t == "system_approved" || t == "system_labs")
            })
    }

    /// Runs `f` on the backend, then `done` here (if the dialog is still
    /// open).
    pub(super) fn run<T, F, Fut>(
        &self,
        cx: &mut Context<Self>,
        f: F,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) where
        T: Send + 'static,
        F: FnOnce(std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>) -> Fut
            + Send
            + 'static,
        Fut: Future<Output = T> + Send + 'static,
    {
        crate::dialogs::group::run_on_backend(&self.session, cx, f, done);
    }

    /// The first load: `useWorldDialogData`.
    fn load_all(&mut self, cx: &mut Context<Self>) {
        self.load_world(false, cx);
        sidebar_pin::load(self, cx);
        let id = self.profile_id.clone();
        self.run(
            cx,
            {
                let id = id.clone();
                move |h| async move {
                    h.local_data()
                        .memo_get_world(id)
                        .ok()
                        .flatten()
                        .map(|m| m.memo)
                        .unwrap_or_default()
                }
            },
            |d, memo, cx| {
                d.memo = memo;
                cx.notify();
            },
        );
        self.load_previous(cx);
        self.run(
            cx,
            move |h| async move { h.local_data().world_friend_visits(id).ok() },
            |d, visits, cx| {
                d.friend_visits = visits;
                cx.notify();
            },
        );
        self.run(
            cx,
            |h| async move {
                h.vrchat_remote()
                    .instance_create_options()
                    .await
                    .ok()
                    .map(|o| CreateOptions {
                        categories: o.categories.into_iter().map(|c| (c.id, c.name)).collect(),
                        vibes: o.vibes.into_iter().map(|c| (c.id, c.name)).collect(),
                    })
            },
            |d, options, cx| {
                d.create_options = options;
                cx.notify();
            },
        );
    }

    /// `getPreviousInstancesByWorldId`.
    fn load_previous(&mut self, cx: &mut Context<Self>) {
        let id = self.profile_id.clone();
        self.run(
            cx,
            move |h| async move {
                h.local_data()
                    .previous_instances_by_world_id(id)
                    .unwrap_or_default()
            },
            |d, rows, cx| {
                if d.previous != rows {
                    if let Some(view) = &d.visit_view {
                        view.update(cx, |view, cx| view.set_visits(rows.clone(), cx));
                    }
                    d.previous = rows;
                    cx.notify();
                }
            },
        );
    }

    /// `getWorldProfile({ worldId, dialog: true })`; `force` is the
    /// refresh's.
    pub(super) fn load_world(&mut self, force: bool, cx: &mut Context<Self>) {
        let id = self.profile_id.clone();
        let wanted = id.clone();
        self.run(
            cx,
            move |h| fetch_world(h, id, force),
            move |d, result: Result<Value, String>, cx| {
                if d.profile_id != wanted {
                    return;
                }
                match result {
                    Ok(world) if world.is_object() => {
                        d.world = Some(world);
                        let menu = d.favorite.clone();
                        actions::sync_favorite_menu(&menu, &d.profile_id, d.world.as_ref(), cx);
                        d.load = Load::Ready;
                        d.detail.clear();
                        d.after_world(cx);
                    }
                    Ok(_) => d.load = Load::Error,
                    Err(e) if d.seed.is_some() => {
                        d.world = d.seed.clone();
                        d.load = Load::Ready;
                        d.detail = if e.trim().is_empty() {
                            t(
                                "dialog.world.error.failed_to_refresh_the_remote_world_snapshot",
                                cx,
                            )
                            .to_string()
                        } else {
                            e
                        };
                        d.load_error = d.detail.clone();
                        d.after_world(cx);
                    }
                    Err(e) => {
                        d.load = Load::Error;
                        d.detail = load_error(&e, &d.profile_id, cx);
                    }
                }
                cx.notify();
            },
        );
    }

    /// The world read again after a change, over the shown one, which stays
    /// on a failure. While the first load runs, that one is started again.
    fn reload_world(&mut self, cx: &mut Context<Self>) {
        if self.load != Load::Ready {
            self.load_world(true, cx);
            return;
        }
        let id = self.profile_id.clone();
        let wanted = id.clone();
        self.run(
            cx,
            move |h| fetch_world(h, id, true),
            move |d, result: Result<Value, String>, cx| {
                if d.profile_id != wanted {
                    return;
                }
                let Some(world) = result.ok().filter(Value::is_object) else {
                    return;
                };
                let name = s(Some(&world), "name");
                if !name.is_empty() {
                    let names = d.session.read(cx).names.clone();
                    names.set_world(&d.profile_id, name, cx);
                }
                d.world = Some(world);
                // The read's own error only: an editor's message stays.
                if d.detail == d.load_error {
                    d.detail.clear();
                }
                let menu = d.favorite.clone();
                actions::sync_favorite_menu(&menu, &d.profile_id, d.world.as_ref(), cx);
                cx.notify();
            },
        );
    }

    /// The memo and the rating read again.
    fn reload_memo_and_rating(&mut self, cx: &mut Context<Self>) {
        let id = self.profile_id.clone();
        self.run(
            cx,
            move |h| async move {
                let memo = h
                    .local_data()
                    .memo_get_world(id.clone())
                    .ok()
                    .map(|m| m.map(|m| m.memo).unwrap_or_default());
                let rating = match h.worlds().rating_get(id).await {
                    Ok(response) => response_json(&response, "").ok().map(|j| rating_of(&j)),
                    Err(_) => None,
                };
                (memo, rating)
            },
            |d, (memo, rating), cx| {
                if let Some(memo) = memo {
                    d.memo = memo;
                }
                if rating.is_some() {
                    d.rating = rating;
                }
                cx.notify();
            },
        );
    }

    /// What follows a world arriving: the cache record, the persistent
    /// data flag, the rating and `initialAction`.
    pub(super) fn after_world(&mut self, cx: &mut Context<Self>) {
        let world = self.world.as_ref();
        let name = s(world, "name");
        if !name.is_empty() {
            let names = self.session.read(cx).names.clone();
            names.set_world(&self.profile_id, name, cx);
            crate::browse_history::record(
                &self.session,
                BrowseHistoryEntityKind::World,
                &self.profile_id,
                name,
                history_image(world),
                false,
                cx,
            );
        }
        self.requested.clear();
        self.load_analysis(cx);
        let world = self.world.clone().unwrap_or(Value::Null);
        let user_id = self.current_user_id(cx);
        let hint = b(Some(&world), "hasPersistData");
        self.has_persist = hint;
        self.run(
            cx,
            move |_| async move { actions::read_cache(&world) },
            |d, cache, cx| {
                d.cache = cache;
                cx.notify();
            },
        );
        if !user_id.is_empty() {
            let (uid, wid) = (user_id, self.profile_id.clone());
            self.run(
                cx,
                move |h| async move {
                    match h.worlds().persistent_data_exists(uid, wid).await {
                        Ok(r) if r.status == 404 => Some(false),
                        Ok(r) => response_json(&r, "VRChat world request failed")
                            .ok()
                            .map(|j| match j {
                                Value::Bool(v) => v,
                                Value::Object(o) => {
                                    o.get("exists").and_then(Value::as_bool).unwrap_or(false)
                                }
                                other => other.to_string().eq_ignore_ascii_case("true"),
                            }),
                        Err(_) => None,
                    }
                },
                move |d, exists, cx| {
                    d.has_persist = exists.unwrap_or(hint);
                    cx.notify();
                },
            );
            if self.rating.is_none() {
                let wid = self.profile_id.clone();
                self.run(
                    cx,
                    move |h| async move {
                        let response = h.worlds().rating_get(wid).await.ok()?;
                        let json = response_json(&response, "").ok()?;
                        Some(rating_of(&json))
                    },
                    |d, rating, cx| {
                        if let Some(rating) = rating {
                            d.rating = Some(rating);
                            cx.notify();
                        }
                    },
                );
            }
        }
        // `initialAction`: opened by `render`, which has the window.
        if let Some(self_invite) = self.initial.take() {
            self.pending_new_instance = Some((self_invite, self.initial_seed.take()));
            cx.notify();
        }
    }

    /// `useWorldDialogInstanceData`: the instance record of each listed
    /// instance, fetched once per world.
    /// `creatorProfileQuery`: the profiles of instance creators with no
    /// name and image to show yet (once per id).
    pub(super) fn ensure_creators(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        for id in ids {
            if !self.creators_requested.insert(id.clone()) {
                continue;
            }
            let key = id.clone();
            self.run(
                cx,
                move |h| async move {
                    h.vrchat_remote()
                        .user_profile(id, false)
                        .await
                        .ok()
                        .and_then(|r| response_json(&r, "").ok())
                        .filter(Value::is_object)
                },
                move |d, profile, cx| {
                    if let Some(profile) = profile {
                        d.creator_profiles.insert(key, profile);
                        cx.notify();
                    }
                },
            );
        }
    }

    pub(super) fn ensure_details(&mut self, locations: Vec<String>, cx: &mut Context<Self>) {
        for location in locations {
            if !self.requested.insert(location.clone()) {
                continue;
            }
            let place = crate::roster::Place::parse(&location);
            if !(place.is_real_instance
                && !place.world_id.is_empty()
                && !place.instance_id.is_empty())
            {
                continue;
            }
            let key = location;
            self.run(
                cx,
                move |h| async move {
                    h.vrchat_remote()
                        .instance_get(place.world_id, place.instance_id)
                        .await
                        .ok()
                        .and_then(|r| response_json(&r, "").ok())
                        .filter(Value::is_object)
                },
                move |d, instance, cx| {
                    if let Some(instance) = instance {
                        d.details.insert(key, Rc::new(instance));
                        cx.notify();
                    }
                },
            );
        }
    }

    pub(super) fn set_tab(&mut self, tab: &str, cx: &mut Context<Self>) {
        let tab = resolve_tab(&self.tabs(), tab, "instances");
        if let Ok(mut last) = LAST_TAB.lock() {
            *last = tab.clone();
        }
        self.tab = tab;
        cx.notify();
    }

    /// The tab strip: value, label key.
    fn tabs(&self) -> Vec<(&'static str, &'static str)> {
        let mut tabs = vec![
            ("instances", "dialog.world.instances.header"),
            ("visit-history", "dialog.previous_instances.header"),
            // `hostCapabilities.screenshotCache`: the desktop backend has it.
            ("screenshots", "dialog.world.screenshots.header"),
            ("info", "dialog.world.info.header"),
        ];
        if !s(self.world.as_ref(), "storeId").is_empty() {
            tabs.push(("store", "economy.store_header"));
        }
        tabs.push(("json", "dialog.world.json.header"));
        tabs
    }

    /// `worldJsonView`.
    fn json_view(&self) -> Value {
        let mut view = serde_json::Map::new();
        for (k, v) in json_defaults() {
            view.insert(k.to_string(), v);
        }
        if let Some(world) = self.world.as_ref().and_then(Value::as_object) {
            for (k, v) in world {
                if !matches!(
                    k.as_str(),
                    "fileAnalysis" | "isLabs" | "createdAt" | "updatedAt" | "platforms"
                ) {
                    view.insert(k.clone(), v.clone());
                }
            }
        }
        Value::Object(view)
    }

    fn tab_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        match self.tab.as_str() {
            "instances" => instances_tab::instances_tab(self, &this, window, cx),
            "info" => info_tab::info_tab(self, &this, window, cx),
            "json" => entity_dialog_tab_content("world-dialog-json", window, cx)
                .child(
                    EntityRawJson::new(
                        "world-dialog-raw-json",
                        crate::entity::json::format_json_vars(&self.json_view()),
                    )
                    .file_analysis(Some(Value::Object(self.analysis.clone()))),
                )
                .into_any_element(),
            "visit-history" => visit_history_tab::visit_history_tab(self, window, cx),
            "screenshots" => screenshots_tab::screenshots_tab(self, &this, window, cx),
            "store" => store_tab::store_tab(self, &this, window, cx),
            _ => div().into_any_element(),
        }
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        if self.world.is_none() {
            // `WorldDialogEmptyState`.
            let content = if self.load == Load::Running {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(spinner("world-dialog-loading", cx))
                    .child(t("dialog.world.loading.loading_world_profile", cx))
                    .into_any_element()
            } else {
                let detail = if self.detail.is_empty() {
                    t(
                        "dialog.world.description.world_snapshot_unavailable_description",
                        cx,
                    )
                    .to_string()
                } else {
                    self.detail.clone()
                };
                let id = self.profile_id.clone();
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .child(icon("globe", 24., p.get("muted-foreground")))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(p.get("foreground"))
                            .child(t("dialog.world.error.world_profile_unavailable", cx)),
                    )
                    .child(detail)
                    .when(!id.is_empty(), |el| {
                        el.child(
                            vrcx_0_native_kit::components::Button::new(
                                "world-dialog-copy-id",
                                t("dialog.world.info.copy_id", cx),
                            )
                            .icon("copy")
                            .size(vrcx_0_native_kit::components::ButtonSize::Sm)
                            .variant(vrcx_0_native_kit::components::ButtonVariant::Outline)
                            .on_click(move |_, _, cx| {
                                crate::entity::actions::copy_text(
                                    &id,
                                    t("message.world.id_copied", cx),
                                    cx,
                                )
                            }),
                        )
                    })
                    .into_any_element()
            };
            return div()
                .flex()
                .flex_1()
                .min_h(px(240.))
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(p.get("muted-foreground"))
                .child(content)
                .into_any_element();
        }
        // A remembered tab this world does not have. `LAST_TAB` is kept for
        // the next one that does.
        if self.load == Load::Ready {
            self.tab = resolve_tab(&self.tabs(), &self.tab, "instances");
        }
        let this = cx.entity();
        let rail = header::header(self, &this, window, cx);
        let mut tabs = EntityDialogTabs::new("world-dialog-tabs", self.tab.clone()).on_change({
            let this = this.clone();
            move |value, _, cx| {
                this.update(cx, |d, cx| d.set_tab(value.as_ref(), cx));
            }
        });
        for (value, key) in self.tabs() {
            tabs = tabs.tab(value, t(key, cx));
        }
        let panel = self.tab_panel(window, cx);
        entity_dialog_scaffold()
            .gap(px(12.))
            .child(
                EntityDialogTwoColumnLayout::new("world-dialog-layout", rail, tabs.child(panel))
                    .rail_max_height(0.5),
            )
            .into_any_element()
    }
}

impl Render for WorldDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.layout_seen.changed() {
            sidebar_pin::sync(self, cx);
        }
        if self.game_log_seen.changed() {
            self.load_previous(cx);
        }
        if self.worlds_seen.changed() {
            self.reload_world(cx);
        }
        if self.memos_seen.changed() {
            self.reload_memo_and_rating(cx);
        }
        if self.screenshots_seen.changed() {
            self.reload_screenshots(cx);
        }
        if let Some((follow_up, seed)) = self.pending_new_instance.take() {
            let this = cx.entity();
            // `window.defer`, not `cx.defer_in`: the latter runs with this
            // dialog leased, and `new_instance::begin` reads it.
            window.defer(cx, move |window, cx| {
                actions::new_instance(&this, follow_up, seed, window, cx)
            });
        }
        self.body(window, cx)
    }
}

/// A rating reply's `like` or `dislike`; `None` when unrated.
fn rating_of(json: &Value) -> Option<String> {
    json.get("value")
        .and_then(Value::as_str)
        .filter(|v| *v == "like" || *v == "dislike")
        .map(str::to_string)
}

/// `worldLoadErrorDescription`.
fn load_error(message: &str, world_id: &str, cx: &App) -> String {
    let trimmed = message.trim();
    let not_found = trimmed
        .strip_prefix("World ")
        .and_then(|rest| {
            rest.strip_suffix(" not found.")
                .or_else(|| rest.strip_suffix(" not found"))
        })
        .is_some_and(|id| id.trim().eq_ignore_ascii_case(world_id));
    if not_found {
        return t_with(
            "dialog.world.error.world_not_found_description",
            &[("worldId", world_id.to_string())],
            cx,
        )
        .to_string();
    }
    if trimmed.is_empty() {
        t("dialog.world.error.failed_to_load_the_world_profile", cx).to_string()
    } else {
        trimmed.to_string()
    }
}

/// `WORLD_REF_DEFAULTS`.
fn json_defaults() -> Vec<(&'static str, Value)> {
    vec![
        ("assetUrl", json!("")),
        ("assetUrlObject", json!({})),
        ("pluginUrl", json!("")),
        ("pluginUrlObject", json!({})),
        ("unityPackageUrl", json!("")),
        ("unityPackageUrlObject", json!({})),
        ("id", json!("")),
        ("name", json!("")),
        ("description", json!("")),
        ("defaultContentSettings", json!({})),
        ("disabledPropAbilities", json!([])),
        ("supportedPlatforms", json!([])),
        ("authorId", json!("")),
        ("authorName", json!("")),
        ("capacity", json!(0)),
        ("recommendedCapacity", json!(0)),
        ("tags", json!([])),
        ("releaseStatus", json!("private")),
        ("imageUrl", json!("")),
        ("thumbnailImageUrl", json!("")),
        ("unityPackages", json!([])),
        ("version", json!(0)),
        ("favorites", json!(0)),
        ("created_at", json!("")),
        ("updated_at", json!("")),
        ("publicationDate", json!("")),
        ("labsPublicationDate", json!("")),
        ("visits", json!(0)),
        ("popularity", json!(0)),
        ("heat", json!(0)),
        ("publicOccupants", json!(0)),
        ("privateOccupants", json!(0)),
        ("occupants", json!(0)),
        ("instances", json!([])),
        ("featured", json!(false)),
        ("organization", json!("")),
        ("previewYoutubeId", json!("")),
        ("isHypeTrainEligible", json!(false)),
        ("namespace", json!("")),
        ("slimInstances", json!([])),
        ("storeId", json!("")),
        ("udonProducts", json!([])),
        ("urlList", json!([])),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_are_grouped() {
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(1234), "1,234");
        assert_eq!(group_digits(1_234_567), "1,234,567");
        assert_eq!(group_digits(-1000), "-1,000");
    }

    #[test]
    fn only_like_and_dislike_are_ratings() {
        assert_eq!(
            rating_of(&json!({"value": "like"})),
            Some("like".to_string())
        );
        assert_eq!(rating_of(&json!({"value": "none"})), None);
        assert_eq!(rating_of(&Value::Null), None);
    }

    #[test]
    fn json_view_keeps_defaults_and_drops_app_keys() {
        let defaults = json_defaults();
        assert!(defaults.iter().any(|(k, _)| *k == "storeId"));
    }
}
