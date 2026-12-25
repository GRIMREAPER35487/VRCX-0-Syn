//! The `search` page (`SearchPage.tsx`): the Explore tab of the busiest
//! worlds, and searches for users, worlds, avatars and groups with their
//! query field, filters, cards and paging.
//!
//! The state of `searchPageStore` lives in the page, which the app keeps
//! between visits, and is reset when the account changes. The page sizes
//! (`readSearchPageSizes`, the WebView's localStorage) are stored in config
//! as `VRCX_nativeSearchPageSizes`.
//!
//! Parts: [`requests`] (the requests and result shaping), [`cards`] (the
//! cards, the states and the pagination) and [`colour`] (random name
//! colours).

mod cards;
pub(crate) mod requests;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{
    canvas, div, prelude::*, AnyElement, App, Context, Entity, FocusHandle, SharedString,
    Subscription, WeakEntity, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::{json, Value};
use vrcx_0_contracts::vrchat_api::VrchatResponse;
use vrcx_0_core::entity_profile::replace_bio_symbols;
use vrcx_0_native_kit::components::{
    Button, ButtonSize, ButtonVariant, ToggleGroup, ToggleGroupVariant,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{addon_icon, TextInput};
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::MenuItem;
use vrcx_0_native_kit::page::{
    page_scaffold, toolbar_actions, toolbar_overflow_menu, toolbar_tabs, toolbar_view_menu,
    SegmentOption,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::theme;
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use self::cards::{EntityCard, Hero, HotFriend, MediaCard, Pager};
use self::requests::{
    aggregate_hot_worlds, avatar_query_long_enough, build_avatar_request, build_group_request,
    build_user_request, build_world_request, dedupe_by_id, normalize_avatar_items,
    provider_search_url, Category, HotWorld, Request, DEFAULT_PAGE_SIZE, PAGE_SIZE_OPTIONS,
};
use crate::dialogs::settings_avatar_provider::{self, AvatarProviderModel};
use crate::entity::actions::{self, toast, AvatarTarget, WorldTarget};
use crate::entity::instance::language_name;
use crate::entity::user::{hex, image_url, trust_color};
use crate::revisions::{self, ConfigSeen, Seen, Topic, Visit};
use crate::roster::{trust_of, Kind};
use crate::session::Session;

/// Where the page sizes are kept.
const PAGE_SIZES_KEY: &str = "VRCX_nativeSearchPageSizes";
/// The width of `max-w-2xl`, the control band's.
const BAND_WIDTH: f32 = 672.;

/// `SearchPageTab`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Hot,
    User,
    World,
    Avatar,
    Group,
}

impl Tab {
    const ALL: [Tab; 5] = [Tab::Hot, Tab::User, Tab::World, Tab::Avatar, Tab::Group];

    fn index(self) -> usize {
        Self::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }

    /// `isSearchPageTab`: the `?tab=` value, anything else is Explore.
    fn from_param(value: &str) -> Tab {
        Self::ALL
            .into_iter()
            .find(|tab| tab.key() == value)
            .unwrap_or(Tab::Hot)
    }

    /// The tab's name in the translation keys.
    pub fn key(self) -> &'static str {
        match self {
            Tab::Hot => "hot",
            Tab::User => "user",
            Tab::World => "world",
            Tab::Avatar => "avatar",
            Tab::Group => "group",
        }
    }

    /// The tab's slot of results (the Explore tab has none).
    fn slot(self) -> Option<usize> {
        match self {
            Tab::Hot => None,
            Tab::User => Some(0),
            Tab::World => Some(1),
            Tab::Avatar => Some(2),
            Tab::Group => Some(3),
        }
    }

    fn from_slot(slot: usize) -> Tab {
        [Tab::User, Tab::World, Tab::Avatar, Tab::Group][slot]
    }
}

/// One tab's request, results and loading flag (`userRequest`,
/// `userResults`, `isUserLoading`, ...).
#[derive(Default)]
struct Slot {
    request: Option<Request>,
    results: Vec<Value>,
    loading: bool,
}

/// `SearchHotMode`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HotMode {
    Active,
    Discover,
}

impl HotMode {
    fn index(self) -> usize {
        match self {
            HotMode::Active => 0,
            HotMode::Discover => 1,
        }
    }
}

/// `SearchHotTabPanel`'s state, per mode.
#[derive(Default)]
struct Hot {
    results: [Option<Vec<HotWorld>>; 2],
    loading: [bool; 2],
    recent: [HashMap<String, i64>; 2],
    /// A load was started since the tab or mode was last chosen
    /// (`loadVisibleWorlds` runs once per change of either).
    attempted: [bool; 2],
}

/// Whether a hot worlds reply still belongs to the state that asked.
fn same_hot(asked: u64, current: u64) -> bool {
    asked == current
}

/// What a search came back with.
enum Outcome {
    Items(Vec<Value>),
    Failed(String),
    /// The avatar provider answered with another status
    /// (`AvatarProviderHttpError`).
    AvatarHttp {
        status: i32,
        blocked: bool,
    },
}

pub struct SearchPage {
    session: Entity<Session>,
    /// The page's focus, which scopes the paging keys.
    focus: FocusHandle,
    tab: Tab,
    input: Entity<InputState>,
    /// `searchText`.
    search_text: String,
    /// `searchUserSortByLastLoggedIn`.
    sort_by_last_login: bool,
    /// `selectedWorldCategory`: a category's `index`.
    category: String,
    /// `includeCommunityLabs`.
    community_labs: bool,
    /// `pageSizes` for user, world, avatar and group.
    page_sizes: [usize; 4],
    slots: [Slot; 4],
    /// `searchSequence`: a search whose number is not current is dropped.
    seq: [u64; 4],
    /// `worldCategories`.
    categories: Vec<Category>,
    avatar: Option<Entity<AvatarProviderModel>>,
    hot: Hot,
    /// Bumped with each reset: a reply for the old `hot` is dropped.
    hot_generation: u64,
    /// A reload that keeps the shown worlds is running.
    hot_reloading: bool,
    hot_mode: HotMode,
    /// Your worlds edited or deleted.
    worlds_seen: Seen,
    /// The page sizes, which the other view (page or dashboard panel) writes
    /// too.
    sizes_seen: ConfigSeen,
    visit: Visit,
    /// The account the state belongs to.
    account: String,
    /// The config and the account's reads were started.
    ready: bool,
    /// The width of the results' area, measured while drawing.
    content_width: f32,
    _subscriptions: Vec<Subscription>,
}

impl SearchPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tab = Tab::Hot;
        let input =
            vrcx_0_native_kit::input::input_state(&t(placeholder_key(tab), cx), "", window, cx);
        // The placeholder depends on the tab.
        vrcx_0_native_kit::i18n::on_locale_change(window, cx, |this: &mut Self, window, cx| {
            this.apply_placeholder(window, cx)
        });
        let subscriptions = vec![
            cx.subscribe_in(
                &input,
                window,
                |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        this.search_text = input.read(cx).value().to_string();
                        cx.notify();
                    }
                    // `ToolbarSearch commitOnBlur={false}`: Enter only.
                    InputEvent::PressEnter { .. } if !input.read(cx).is_composing() => {
                        this.search_text = input.read(cx).value().to_string();
                        this.handle_search(window, cx);
                    }
                    _ => {}
                },
            ),
            cx.observe_in(&session, window, |this, session, window, cx| {
                let account = {
                    let s = session.read(cx);
                    format!("{}|{}", s.endpoint.trim(), s.user_id.trim())
                };
                if account != this.account {
                    this.account = account;
                    this.reset(window, cx);
                }
                cx.notify();
            }),
        ];
        Self {
            session,
            focus: cx.focus_handle(),
            tab,
            input,
            search_text: String::new(),
            sort_by_last_login: false,
            category: String::new(),
            community_labs: false,
            page_sizes: [DEFAULT_PAGE_SIZE; 4],
            slots: Default::default(),
            seq: [0; 4],
            categories: Vec::new(),
            avatar: None,
            hot: Hot::default(),
            hot_generation: 0,
            hot_reloading: false,
            hot_mode: HotMode::Active,
            worlds_seen: Seen::new(Topic::Worlds),
            sizes_seen: ConfigSeen::new(&[PAGE_SIZES_KEY]),
            visit: Visit::new(std::time::Duration::from_secs(60)),
            account: String::new(),
            ready: false,
            content_width: 0.,
            _subscriptions: subscriptions,
        }
    }

    /// Reads the page sizes another view wrote. The shown results stay.
    fn reload_page_sizes(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let Some(sizes) = backend.call(|h| h.config_string(PAGE_SIZES_KEY, "")).await else {
                return;
            };
            let _ = this.update(cx, |page, cx| {
                page.page_sizes = read_page_sizes(&sizes);
                cx.notify();
            });
        })
        .detach();
    }

    /// `resetSearchPageState`: the account changed or signed out.
    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for seq in &mut self.seq {
            *seq += 1;
        }
        self.slots = Default::default();
        self.tab = Tab::Hot;
        self.set_text("", window, cx);
        self.sort_by_last_login = false;
        self.category.clear();
        self.community_labs = false;
        self.hot = Hot::default();
        self.hot_generation += 1;
        self.hot_reloading = false;
        self.categories.clear();
        self.ready = false;
        cx.notify();
    }

    // ------------------------------------------------------------ Loading

    /// The reads the page makes once the account is signed in: the page
    /// sizes, the world categories (`useSearchConfig`) and the avatar
    /// providers.
    fn ensure_ready(&mut self, cx: &mut Context<Self>) {
        if self.ready || !self.session.read(cx).ready() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.ready = true;
        if self.avatar.is_none() {
            let model = AvatarProviderModel::shared(self.session.clone(), cx);
            self._subscriptions
                .push(cx.observe(&model, |_, _, cx| cx.notify()));
            self.avatar = Some(model);
        }
        cx.spawn(async move |this, cx| {
            let sizes = backend
                .call(|h| h.config_string(PAGE_SIZES_KEY, ""))
                .await
                .unwrap_or_default();
            let categories = backend
                .call_async(|h| async move {
                    let response = h.vrchat_config().get().await.ok()?;
                    serde_json::from_str::<Value>(&response.data).ok()
                })
                .await
                .flatten();
            let _ = this.update(cx, |page, cx| {
                page.page_sizes = read_page_sizes(&sizes);
                match categories {
                    Some(config) => {
                        page.categories = config
                            .get("dynamicWorldRows")
                            .and_then(Value::as_array)
                            .map(|rows| rows.iter().filter_map(Category::from_value).collect())
                            .unwrap_or_default();
                    }
                    None => toast(
                        ToastKind::Error,
                        t("view.search.toast.failed_to_load_world_categories", cx),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `loadVisibleWorlds`: loads the visible mode once per visit.
    fn ensure_hot(&mut self, cx: &mut Context<Self>) {
        let mode = self.hot_mode.index();
        if self.ready
            && self.hot.results[mode].is_none()
            && !self.hot.loading[mode]
            && !self.hot.attempted[mode]
        {
            self.load_hot(self.hot_mode, cx);
        }
    }

    /// Loads the visible worlds again while the old ones stay shown; the
    /// other mode loads when it is chosen.
    fn reload_hot(&mut self, cx: &mut Context<Self>) {
        let mode = self.hot_mode.index();
        let other = 1 - mode;
        if !self.hot.loading[other] {
            self.hot.results[other] = None;
            self.hot.attempted[other] = false;
        }
        if self.hot.results[mode].is_some() && !self.hot.loading[mode] && !self.hot_reloading {
            self.hot_reloading = true;
            self.fetch_hot(self.hot_mode, true, cx);
        }
    }

    /// `loadWorlds`: the instances, summed per world, then the friends'
    /// recent visits.
    fn load_hot(&mut self, mode: HotMode, cx: &mut Context<Self>) {
        self.fetch_hot(mode, false, cx);
    }

    /// The request of [`Self::load_hot`]; `quiet` shows no loading state and
    /// no failure.
    fn fetch_hot(&mut self, mode: HotMode, quiet: bool, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.hot_reloading = false;
            return;
        };
        let i = mode.index();
        self.hot.attempted[i] = true;
        if !quiet {
            self.hot.loading[i] = true;
        }
        let generation = self.hot_generation;
        cx.notify();
        cx.spawn(async move |this, cx| {
            // `loadHotInstances`: `appVrchatInstancesActiveGet` or
            // `appVrchatInstancesDiscoverGet`.
            let loaded = backend
                .call_async(move |h| async move {
                    let rows = match mode {
                        HotMode::Active => h.vrchat_remote().active_instances().await,
                        HotMode::Discover => h.vrchat_remote().discover_instances().await,
                    };
                    rows.map(|rows| rows.into_iter().map(|r| r.into_value()).collect::<Vec<_>>())
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let worlds = loaded.as_ref().ok().map(|rows| aggregate_hot_worlds(rows));
            let ids: Vec<String> = worlds.iter().flatten().map(|w| w.id.clone()).collect();
            let _ = this.update(cx, |page, cx| {
                if !same_hot(generation, page.hot_generation) {
                    return;
                }
                if quiet {
                    page.hot_reloading = false;
                } else {
                    page.hot.loading[i] = false;
                }
                match (worlds, loaded) {
                    (Some(worlds), _) => page.hot.results[i] = Some(worlds),
                    (None, Err(_)) if !quiet => toast(
                        ToastKind::Error,
                        t("view.search.toast.failed_to_load_hot_worlds", cx),
                        cx,
                    ),
                    _ => {}
                }
                cx.notify();
            });
            if ids.is_empty() {
                return;
            }
            // `loadRecentFriendCounts`: `appWorldRecentFriendCounts`; a
            // failure is ignored.
            let counts = backend
                .call(move |h| h.local_data().world_recent_friend_counts(ids))
                .await
                .and_then(Result::ok);
            if let Some(rows) = counts {
                let _ = this.update(cx, |page, cx| {
                    if !same_hot(generation, page.hot_generation) {
                        return;
                    }
                    page.hot.recent[i] = rows
                        .into_iter()
                        .map(|row| (row.world_id, row.friend_count))
                        .collect();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    // ------------------------------------------------------------ Searching

    /// `avatarProviderEnabled && selectedAvatarProvider`.
    fn avatar_configured(&self, cx: &App) -> bool {
        self.avatar
            .as_ref()
            .is_some_and(|m| m.read(cx).enabled && !m.read(cx).selected.is_empty())
    }

    fn selected_category(&self) -> Option<&Category> {
        self.categories.iter().find(|c| c.index == self.category)
    }

    /// `handleSearch`.
    fn handle_search(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let text = self.search_text.clone();
        match self.tab {
            Tab::Hot => {}
            Tab::User => {
                let request =
                    build_user_request(&text, self.sort_by_last_login, self.page_sizes[0], 0);
                self.run(0, request, cx);
            }
            Tab::World => {
                let request = build_world_request(
                    &text,
                    self.selected_category(),
                    self.community_labs,
                    self.page_sizes[1],
                    0,
                );
                self.run(1, request, cx);
            }
            Tab::Group => {
                let request = build_group_request(&text, self.page_sizes[3], 0);
                self.run(3, request, cx);
            }
            Tab::Avatar => {
                if !avatar_query_long_enough(&text) {
                    toast(
                        ToastKind::Warning,
                        t("view.search.avatar.min_chars_warning", cx),
                        cx,
                    );
                    return;
                }
                if !self.avatar_configured(cx) {
                    toast(
                        ToastKind::Warning,
                        t("view.search.avatar.no_provider", cx),
                        cx,
                    );
                    return;
                }
                let provider = self
                    .avatar
                    .as_ref()
                    .map(|m| m.read(cx).selected.clone())
                    .unwrap_or_default();
                self.run(2, build_avatar_request(&text, &provider, 0), cx);
            }
        }
    }

    /// `handleWorldCategoryChange`: picks the category and searches at once.
    fn pick_category(&mut self, index: String, cx: &mut Context<Self>) {
        self.category = index;
        let request = build_world_request(
            &self.search_text,
            self.selected_category(),
            self.community_labs,
            self.page_sizes[1],
            0,
        );
        self.run(1, request, cx);
    }

    /// `runUserSearch`, `runWorldSearch`, `runGroupSearch` and
    /// `runAvatarSearch`: asks, and takes the answer unless a later search
    /// has started.
    fn run(&mut self, slot: usize, request: Request, cx: &mut Context<Self>) {
        self.seq[slot] += 1;
        let seq = self.seq[slot];
        self.slots[slot].loading = true;
        self.slots[slot].request = Some(request.clone());
        cx.notify();
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.slots[slot].loading = false;
            return;
        };
        cx.spawn(async move |this, cx| {
            let outcome = backend
                .call_async(move |h| execute(h, request))
                .await
                .unwrap_or_else(|| Outcome::Failed("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| page.finish(slot, seq, outcome, cx));
        })
        .detach();
    }

    /// The world search asked again after one of your worlds changed; the
    /// shown results stay until the answer, and on a failure.
    fn refresh_world_search(&mut self, cx: &mut Context<Self>) {
        let slot = 1;
        if self.slots[slot].loading || self.slots[slot].results.is_empty() {
            return;
        }
        let (Some(request), Some(backend)) = (
            self.slots[slot].request.clone(),
            self.session.read(cx).backend.clone(),
        ) else {
            return;
        };
        self.seq[slot] += 1;
        let seq = self.seq[slot];
        cx.spawn(async move |this, cx| {
            let outcome = backend.call_async(move |h| execute(h, request)).await;
            if let Some(Outcome::Items(items)) = outcome {
                let _ = this.update(cx, |page, cx| {
                    if page.seq[slot] == seq {
                        page.slots[slot].results = items;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn finish(&mut self, slot: usize, seq: u64, outcome: Outcome, cx: &mut Context<Self>) {
        if self.seq[slot] != seq {
            return;
        }
        self.slots[slot].loading = false;
        match outcome {
            Outcome::Items(items) => {
                self.slots[slot].results = items;
                // `setAvatarRequest({ ...nextRequest, offset: 0 })`.
                if let Some(Request::Avatar { offset, .. }) = &mut self.slots[slot].request {
                    *offset = 0;
                }
            }
            Outcome::Failed(message) => {
                let key = match Tab::from_slot(slot) {
                    Tab::User => "view.search.toast.failed_to_search_users",
                    Tab::World => "view.search.toast.failed_to_search_worlds",
                    Tab::Group => "view.search.toast.failed_to_search_groups",
                    _ => "view.search.toast.failed_to_search_avatars",
                };
                let title = if message.trim().is_empty() {
                    t(key, cx)
                } else {
                    SharedString::from(message)
                };
                toast(ToastKind::Error, title, cx);
            }
            Outcome::AvatarHttp { status, blocked } => {
                let key = if blocked {
                    "view.search.toast.avatar_provider_blocked"
                } else {
                    "view.search.toast.avatar_search_http_error"
                };
                toast(
                    ToastKind::Error,
                    t_with(key, &[("status", status.to_string())], cx),
                    cx,
                );
            }
        }
        cx.notify();
    }

    /// `handleClearSearch`.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for seq in &mut self.seq {
            *seq += 1;
        }
        self.slots = Default::default();
        self.set_text("", window, cx);
        cx.notify();
    }

    /// `setSearchText`.
    fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search_text = text.to_string();
        let text = text.to_string();
        self.input.update(cx, |s, cx| s.set_value(text, window, cx));
    }

    /// The field's placeholder for the tab, in the app's language. The typed
    /// text stays.
    fn apply_placeholder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = t(placeholder_key(self.tab), cx);
        self.input
            .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
    }

    /// `setActiveTab` and the effect that searches again on a new tab.
    fn set_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab == tab {
            return;
        }
        let from_hot = self.tab == Tab::Hot;
        self.tab = tab;
        self.hot.attempted = [false; 2];
        self.apply_placeholder(window, cx);
        let text = self.search_text.trim();
        if tab != Tab::Hot
            && !text.is_empty()
            && (tab != Tab::Avatar || avatar_query_long_enough(text))
        {
            self.handle_search(window, cx);
        }
        // `autoFocus={!searchText}` on the field that appears.
        if from_hot && tab != Tab::Hot && self.search_text.is_empty() {
            self.input.update(cx, |s, cx| s.focus(window, cx));
        }
        cx.notify();
    }

    fn set_hot_mode(&mut self, mode: HotMode, cx: &mut Context<Self>) {
        if self.hot_mode != mode {
            self.hot_mode = mode;
            self.hot.attempted = [false; 2];
            cx.notify();
        }
    }

    /// `handleAvatarProviderChange`.
    fn pick_provider(&mut self, provider: String, cx: &mut Context<Self>) {
        let provider = provider.trim().to_string();
        if let Some(model) = &self.avatar {
            let value = provider.clone();
            model.update(cx, |m, cx| {
                m.selected = value;
                cx.notify();
            });
        }
        if !provider.is_empty() {
            self.session.update(cx, |s, cx| {
                s.set_config(vec![("VRCX_avatarRemoteDatabaseProvider", provider)], cx)
            });
            revisions::bump(Topic::AvatarProviders, cx);
        }
    }

    // ------------------------------------------------------------ Paging

    /// `useSearchPagination`: what the pagination shows for the tab.
    fn pager(&self, tab: Tab) -> Option<Pager> {
        let i = tab.slot()?;
        let slot = &self.slots[i];
        if slot.results.is_empty() || slot.loading {
            return None;
        }
        let request = slot.request.as_ref()?;
        let size = self.page_sizes[i];
        let (page, prev_disabled, next_disabled) = match request {
            Request::Avatar { offset, .. } => (
                offset / size.max(1) + 1,
                *offset == 0,
                offset + size >= slot.results.len(),
            ),
            other => {
                let n = other.n();
                (
                    other.offset() / n.max(1) + 1,
                    other.offset() == 0,
                    slot.results.len() < n,
                )
            }
        };
        Some(Pager {
            page,
            prev_disabled,
            next_disabled,
            page_size: size,
            page_sizes: PAGE_SIZE_OPTIONS.to_vec(),
        })
    }

    /// `onPrev` / `onNext`.
    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(i) = self.tab.slot() else {
            return;
        };
        let Some(pager) = self.pager(self.tab) else {
            return;
        };
        if forward && pager.next_disabled || !forward && pager.prev_disabled {
            return;
        }
        let Some(request) = self.slots[i].request.clone() else {
            return;
        };
        let size = self.page_sizes[i];
        match &request {
            Request::Avatar { offset, .. } => {
                let offset = if forward {
                    offset + size
                } else {
                    offset.saturating_sub(size)
                };
                self.slots[i].request = Some(request.at(0, offset));
                cx.notify();
            }
            other => {
                let step = other.n().max(1);
                let offset = if forward {
                    other.offset() + step
                } else {
                    other.offset().saturating_sub(step)
                };
                self.run(i, request.at(other.n(), offset), cx);
            }
        }
    }

    /// `handlePageSizeChange`.
    fn set_page_size(&mut self, size: usize, cx: &mut Context<Self>) {
        let Some(i) = self.tab.slot() else {
            return;
        };
        self.page_sizes[i] = size;
        let keys = ["user", "world", "avatar", "group"];
        let stored: serde_json::Map<String, Value> = keys
            .iter()
            .zip(self.page_sizes)
            .map(|(key, n)| (key.to_string(), json!(n)))
            .collect();
        self.session.update(cx, |s, cx| {
            s.set_config(
                vec![(PAGE_SIZES_KEY, Value::Object(stored).to_string())],
                cx,
            )
        });
        self.sizes_seen.mark();
        if let Some(request) = self.slots[i].request.clone() {
            match request {
                Request::Avatar { .. } => {
                    self.slots[i].request = Some(request.at(0, 0));
                    cx.notify();
                }
                other => self.run(i, other.at(size, 0), cx),
            }
        }
        cx.notify();
    }

    // ------------------------------------------------------------ Parts

    /// The friends in each hot world (`groupFriendsByWorld`), as the
    /// roster has them online in a public instance.
    fn friends_by_world(&self, cx: &App) -> HashMap<String, Vec<HotFriend>> {
        let session = self.session.read(cx);
        let endpoint = session.endpoint.clone();
        let mut by_world: HashMap<String, Vec<HotFriend>> = HashMap::new();
        for friend in session.roster.ordering()[0].iter() {
            if friend.presence.kind != Kind::Online {
                continue;
            }
            let Some(place) = &friend.presence.location else {
                continue;
            };
            if !place.is_real_instance
                || place.is_private
                || place.is_traveling
                || place.world_id.is_empty()
            {
                continue;
            }
            by_world
                .entry(place.world_id.clone())
                .or_default()
                .push(HotFriend {
                    name: friend.display_name.clone(),
                    image_url: image_url(&friend.icon_url, 64, &endpoint),
                });
        }
        by_world
    }

    /// The columns of a grid of `minmax(min, 1fr)` cells and their width.
    fn columns(&self, window: &Window, min: f32, gap: f32) -> (usize, f32) {
        let width = if self.content_width > 0. {
            self.content_width
        } else {
            (css(window.viewport_size().width) - 320.).max(min)
        };
        let min = min.min(width);
        let cols = (((width + gap) / (min + gap)).floor() as usize).max(1);
        (cols, (width - gap * (cols as f32 - 1.)) / cols as f32)
    }

    /// A grid: rows of `cols` cells.
    fn rows(items: Vec<AnyElement>, cols: usize, width: f32, gap: f32) -> AnyElement {
        let mut rows = Vec::new();
        let mut items = items.into_iter().peekable();
        while items.peek().is_some() {
            let row: Vec<AnyElement> = items
                .by_ref()
                .take(cols)
                .map(|item| {
                    div()
                        .w(px(width))
                        .flex_none()
                        .child(item)
                        .into_any_element()
                })
                .collect();
            rows.push(div().flex().gap(px(gap)).children(row).into_any_element());
        }
        div()
            .flex()
            .flex_col()
            .gap(px(gap))
            .children(rows)
            .into_any_element()
    }

    fn user_card(&self, user: &Value, i: usize, cx: &App) -> AnyElement {
        let s = |key: &str| str_field(user, key);
        let session = self.session.read(cx);
        let id = s("id").to_string();
        let name = s("displayName").to_string();
        let image = match s("iconUrl") {
            "" => s("currentAvatarThumbnailImageUrl"),
            icon => icon,
        };
        let image = image_url(image, 128, &session.endpoint);
        let level = s("$trustLevel").to_string();
        let colour = if session.pref_bool("randomUserColours", false) && !id.is_empty() {
            crate::entity::name_colour::name_colour(
                &id,
                theme(cx).is_dark(),
                session.pref_str("randomUserColourStyle"),
            )
        } else if let Some(colour) = hex(s("$userColour")) {
            colour
        } else {
            trust_color(trust_of(user), &session.preferences)
        };
        let title_meta = (!level.is_empty()).then(|| cards::trust_label(level, colour));
        let languages = profile_languages(user);
        let mut meta = Vec::new();
        for key in languages.iter().take(2) {
            let label = language_name(key, cx);
            meta.push(cards::truncated_badge(
                format!("search-user-{i}-lang-{key}"),
                label.clone(),
                Some(label),
                false,
                cx,
            ));
        }
        if languages.len() > 2 {
            let hidden: Vec<String> = languages[2..]
                .iter()
                .map(|k| language_name(k, cx))
                .collect();
            meta.push(cards::truncated_badge(
                format!("search-user-{i}-lang-more"),
                format!("+{}", hidden.len()),
                Some(hidden.join(", ")),
                true,
                cx,
            ));
        }
        let title = name.clone();
        let open_title = [name, s("username").to_string()]
            .into_iter()
            .find(|n| !n.is_empty())
            .unwrap_or_default();
        cards::entity_card(
            format!("search-user-{id}-{i}"),
            EntityCard {
                image_url: image,
                round: true,
                fallback_icon: "user",
                title,
                title_meta,
                meta,
                description: replace_bio_symbols(s("bio")),
            },
            Box::new(move |window, cx| {
                actions::open_user((id.clone(), open_title.clone()), window, cx)
            }),
            cx,
        )
    }

    fn group_card(&self, group: &Value, i: usize, cx: &App) -> AnyElement {
        let s = |key: &str| str_field(group, key);
        let id = s("id").to_string();
        let name = s("name").to_string();
        let seed = group.clone();
        let code = match (s("shortCode"), s("discriminator")) {
            ("", "") => String::new(),
            (short, "") => short.to_string(),
            ("", disc) => disc.to_string(),
            (short, disc) => format!("{short}.{disc}"),
        };
        let members = group
            .get("memberCount")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let mut meta = Vec::new();
        if !code.is_empty() {
            meta.push(cards::code_badge(
                format!("search-group-{i}-code"),
                code,
                cx,
            ));
        }
        let endpoint = self.session.read(cx).endpoint.clone();
        cards::entity_card(
            format!("search-group-{id}-{i}"),
            EntityCard {
                image_url: image_url(s("iconUrl"), 128, &endpoint),
                round: false,
                fallback_icon: "users-round",
                title: name.clone(),
                title_meta: Some(cards::member_badge(members, cx)),
                meta,
                description: s("description").to_string(),
            },
            // `openGroupDialog({ groupId, title, seedData: group })`.
            Box::new(move |window, cx| {
                crate::dialogs::group::open_seeded(
                    (id.clone(), name.clone()),
                    Some(seed.clone()),
                    window,
                    cx,
                )
            }),
            cx,
        )
    }

    fn world_card(&self, world: &Value, i: usize, width: f32, cx: &App) -> AnyElement {
        let s = |key: &str| str_field(world, key);
        let id = s("id").to_string();
        let name = s("name").to_string();
        let users = world
            .get("occupants")
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(0);
        cards::media_card(
            format!("search-world-{id}-{i}"),
            width,
            MediaCard {
                image_url: s("thumbnailImageUrl").to_string(),
                title: name.clone(),
                subtitle: plain(s("authorName")),
                user_count: users,
                overlay: None,
                fallback_icon: "globe",
            },
            open_world_action(id, name, Some(world.clone())),
            cx,
        )
    }

    fn avatar_card(&self, avatar: &Value, i: usize, width: f32, cx: &App) -> AnyElement {
        let s = |key: &str| str_field(avatar, key);
        let id = s("id").to_string();
        let name = s("name").to_string();
        let image = match s("thumbnailImageUrl") {
            "" => s("imageUrl"),
            thumbnail => thumbnail,
        };
        let seed = avatar.clone();
        let (open_id, open_name) = (id.clone(), name.clone());
        cards::media_card(
            format!("search-avatar-{id}-{i}"),
            width,
            MediaCard {
                image_url: image.to_string(),
                title: name,
                subtitle: plain(s("authorName")),
                user_count: 0,
                overlay: None,
                fallback_icon: "person-standing",
            },
            Box::new(move |window, cx| {
                actions::open_avatar(
                    AvatarTarget {
                        avatar_id: open_id.clone(),
                        title: open_name.clone(),
                        seed: Some(seed.clone()),
                    },
                    window,
                    cx,
                )
            }),
            cx,
        )
    }

    /// `HotWorldCard`.
    fn hot_card(
        &self,
        world: &HotWorld,
        friends: &[HotFriend],
        recent: i64,
        width: f32,
        cx: &App,
    ) -> AnyElement {
        cards::media_card(
            format!("search-hot-{}", world.id),
            width,
            MediaCard {
                image_url: world.thumbnail_url.clone(),
                title: world.name.clone(),
                subtitle: cards::hot_world_subtitle(
                    &format!("search-hot-{}", world.id),
                    &world.author,
                    world.instance_count,
                    recent,
                    cx,
                ),
                user_count: world.user_count,
                overlay: cards::hot_world_friends(&format!("search-hot-{}", world.id), friends, cx),
                fallback_icon: "globe",
            },
            open_world_action(world.id.clone(), world.name.clone(), None),
            cx,
        )
    }

    // ------------------------------------------------------------ Render parts

    /// `SearchControlBand`.
    fn control_band(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let hot = self.tab == Tab::Hot;
        let options: Vec<SegmentOption> = Tab::ALL
            .iter()
            .map(|tab| SegmentOption::new(t(&format!("view.search.{}.header", tab.key()), cx)))
            .collect();
        let tabs = toolbar_tabs(
            "search-tabs",
            &options,
            self.tab.index(),
            select(cx, |page, i, window, cx| {
                page.set_tab(Tab::ALL[i], window, cx)
            }),
        );

        let field = (!hot).then(|| {
            let clear = (!self.search_text.is_empty()).then(|| {
                Button::new("search-clear", "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconXs)
                    .icon("x")
                    .title(t("common.actions.clear", cx))
                    .on_click(cx.listener(|this, _, window, cx| this.set_text("", window, cx)))
            });
            let mut field = TextInput::new(&self.input)
                .compact(40., 14., 20.)
                .fill(p.get("surface-interactive"), gpui::transparent_black())
                .hover_fill(p.get("surface-interactive-hover"))
                .prefix(addon_icon("search", cx));
            if let Some(clear) = clear {
                field = field.suffix(clear);
            }
            field
        });

        let actions = (!hot).then(|| {
            let more = toolbar_overflow_menu("search-more", cx).entry(
                MenuItem::new(t("view.search.clear_results_tooltip", cx))
                    .icon("trash-2")
                    .on_select(act(cx, |page, window, cx| page.clear(window, cx))),
            );
            toolbar_actions()
                .ml_auto()
                .children(self.view_menu(cx))
                .child(more)
        });

        div()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .gap(px(8.))
            .px(px(4.))
            .pb(px(12.))
            .when(!hot, |el| el.max_w(px(BAND_WIDTH)).mx_auto())
            .children(field)
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .child(tabs)
                    .children(actions),
            )
            .into_any_element()
    }

    /// `SearchViewOptionsMenu`: nothing for groups and the Explore tab.
    fn view_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let mut menu = toolbar_view_menu("search-view", cx);
        match self.tab {
            Tab::Hot | Tab::Group => return None,
            Tab::User => {
                menu = menu.entry(
                    MenuItem::new(t("view.search.user.sort_by_last_logged_in", cx))
                        .checked(self.sort_by_last_login)
                        .keep_open()
                        .on_select(act(cx, |page, _, cx| {
                            page.sort_by_last_login = !page.sort_by_last_login;
                            cx.notify();
                        })),
                );
            }
            Tab::World => {
                menu = menu
                    .entry(
                        MenuItem::new(t("view.search.world.community_lab", cx))
                            .checked(self.community_labs)
                            .keep_open()
                            .on_select(act(cx, |page, _, cx| {
                                page.community_labs = !page.community_labs;
                                cx.notify();
                            })),
                    )
                    .label(t("view.search.world.category", cx));
                for category in &self.categories {
                    let index = category.index.clone();
                    menu = menu.entry(
                        MenuItem::new(category.label().to_string())
                            .checked(category.index == self.category)
                            .on_select(act(cx, move |page, _, cx| {
                                page.pick_category(index.clone(), cx)
                            })),
                    );
                }
            }
            Tab::Avatar => {
                menu = menu.label(t("view.search.avatar.search_provider", cx));
                let providers: Vec<String> = self
                    .avatar
                    .as_ref()
                    .map(|m| {
                        m.read(cx)
                            .providers
                            .iter()
                            .filter(|p| !p.is_empty())
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                let selected = self
                    .avatar
                    .as_ref()
                    .map(|m| m.read(cx).selected.clone())
                    .unwrap_or_default();
                if providers.is_empty() {
                    menu = menu.entry(
                        MenuItem::new(t("view.search.avatar.no_provider", cx)).disabled(true),
                    );
                }
                for provider in providers {
                    let value = provider.clone();
                    menu = menu.entry(
                        MenuItem::new(provider.clone())
                            .checked(provider == selected)
                            .on_select(act(cx, move |page, _, cx| {
                                page.pick_provider(value.clone(), cx)
                            })),
                    );
                }
                menu = menu.separator().entry(
                    MenuItem::new(t("view.search.avatar.search_provider", cx))
                        .icon("settings")
                        .on_select(act(cx, |page, window, cx| {
                            page.open_provider_dialog(window, cx)
                        })),
                );
            }
        }
        Some(menu.into_any_element())
    }

    /// `setIsAvatarProviderDialogOpen(true)`.
    fn open_provider_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(model) = &self.avatar {
            settings_avatar_provider::open(model, window, cx);
        }
    }

    /// One tab's panel (`SearchUserTabPanel` and the others): the cards, the
    /// loading or empty state, and the floating pagination.
    fn results_panel(
        &mut self,
        tab: Tab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(i) = tab.slot() else {
            return div().into_any_element();
        };
        let pager = self.pager(tab);
        let body = if self.slots[i].loading {
            cards::loading_state(cx)
        } else {
            // The avatar results are paged here (`avatarPageResults`).
            let results: Vec<&Value> = match &self.slots[i].request {
                Some(Request::Avatar { offset, .. }) => self.slots[i]
                    .results
                    .iter()
                    .skip(*offset)
                    .take(self.page_sizes[2])
                    .collect(),
                _ => self.slots[i].results.iter().collect(),
            };
            if results.is_empty() {
                cards::empty_state(
                    tab,
                    true,
                    self.avatar_configured(cx),
                    act(cx, |page, window, cx| page.clear(window, cx)),
                    act(cx, |page, window, cx| page.open_provider_dialog(window, cx)),
                    cx,
                )
            } else {
                match tab {
                    Tab::User | Tab::Group => {
                        let (cols, width) = self.columns(window, 280., 12.);
                        let items = results
                            .iter()
                            .enumerate()
                            .map(|(n, v)| {
                                if tab == Tab::User {
                                    self.user_card(v, n, cx)
                                } else {
                                    self.group_card(v, n, cx)
                                }
                            })
                            .collect();
                        Self::rows(items, cols, width, 12.)
                    }
                    _ => {
                        let (cols, width) = self.columns(window, 220., 16.);
                        let items = results
                            .iter()
                            .enumerate()
                            .map(|(n, v)| {
                                if tab == Tab::World {
                                    self.world_card(v, n, width, cx)
                                } else {
                                    self.avatar_card(v, n, width, cx)
                                }
                            })
                            .collect();
                        Self::rows(items, cols, width, 16.)
                    }
                }
            }
        };
        let scroll = self.scroller("search-results", body, pager.is_some(), window, cx);
        let bar = pager.map(|pager| {
            cards::pagination(
                &pager,
                Rc::new(act(cx, |page, _, cx| page.step(false, cx))),
                Rc::new(act(cx, |page, _, cx| page.step(true, cx))),
                select_size(cx),
                cx,
            )
        });
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(scroll)
            .children(bar)
            .into_any_element()
    }

    /// The scrolling area (`overflow-y-auto p-1`, `pb-14` under the
    /// pagination) whose content width the grids are laid out to.
    fn scroller(
        &self,
        id: &'static str,
        body: AnyElement,
        paged: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page: WeakEntity<Self> = cx.weak_entity();
        let measure = canvas(
            move |bounds, _, cx| {
                let width = css(bounds.size.width);
                let _ = page.update(cx, |page, cx| {
                    if (page.content_width - width).abs() > 0.5 {
                        page.content_width = width;
                        cx.notify();
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        div()
            .id(id)
            .flex_1()
            .min_h_0()
            .smooth_scroll_y(window, cx)
            .p(px(4.))
            .when(paged, |el| el.pb(px(56.)))
            .child(div().relative().w_full().child(measure).child(body))
            .into_any_element()
    }

    /// `SearchHotTabPanel`.
    fn hot_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mode = self.hot_mode;
        let i = mode.index();
        let loading = self.hot.loading[i];
        let discover = mode == HotMode::Discover;
        let toggle = ToggleGroup::new(
            "search-hot-mode",
            [
                t("view.search.hot.active", cx),
                t("view.search.hot.discover", cx),
            ],
        )
        .variant(ToggleGroupVariant::Default)
        .selected(Some(i))
        .on_select(select(cx, |page, n, _, cx| {
            page.set_hot_mode(
                if n == 0 {
                    HotMode::Active
                } else {
                    HotMode::Discover
                },
                cx,
            )
        }));
        let refresh = Button::new(
            "search-hot-refresh",
            if discover {
                t("view.search.hot.shuffle", cx)
            } else {
                t("common.actions.refresh", cx)
            },
        )
        .variant(ButtonVariant::Outline)
        .size(ButtonSize::Sm)
        .icon(if discover { "shuffle" } else { "refresh-cw" })
        .disabled(loading)
        .on_click(cx.listener(move |this, _, _, cx| this.load_hot(mode, cx)));

        let body = if loading {
            cards::loading_state(cx)
        } else if let Some(hero) = self.hot.results[i].as_ref().and_then(|w| w.first()) {
            let friends = self.friends_by_world(cx);
            let recent = &self.hot.recent[i];
            let none: Vec<HotFriend> = Vec::new();
            let worlds = self.hot.results[i].as_deref().unwrap_or(&[]);
            let width = if self.content_width > 0. {
                self.content_width
            } else {
                (css(window.viewport_size().width) - 320.).max(220.)
            };
            let hero_card = cards::hero(
                "search-hot-hero",
                width,
                Hero {
                    image_url: if hero.image_url.is_empty() {
                        hero.thumbnail_url.clone()
                    } else {
                        hero.image_url.clone()
                    },
                    title: hero.name.clone(),
                    subtitle: cards::hot_world_subtitle(
                        "search-hot-hero",
                        &hero.author,
                        hero.instance_count,
                        recent.get(&hero.id).copied().unwrap_or(0),
                        cx,
                    ),
                    description: hero.description.clone(),
                    friends: cards::hot_world_friends(
                        "search-hot-hero",
                        friends.get(&hero.id).unwrap_or(&none),
                        cx,
                    ),
                    user_count: hero.user_count,
                },
                open_world_action(hero.id.clone(), hero.name.clone(), None),
                cx,
            );
            let (cols, card_width) = self.columns(window, 220., 16.);
            let grid: Vec<AnyElement> = worlds
                .iter()
                .skip(1)
                .map(|world| {
                    self.hot_card(
                        world,
                        friends.get(&world.id).unwrap_or(&none),
                        recent.get(&world.id).copied().unwrap_or(0),
                        card_width,
                        cx,
                    )
                })
                .collect();
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(hero_card)
                .when(!grid.is_empty(), |el| {
                    el.child(Self::rows(grid, cols, card_width, 16.))
                })
                .into_any_element()
        } else {
            Empty::new(t("view.search.hot.empty", cx))
                .icon("globe")
                .variant(EmptyVariant::Panel)
                .into_any_element()
        };
        let scroll = self.scroller("search-hot", body, false, window, cx);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_none()
                    .items_center()
                    .gap(px(12.))
                    .px(px(4.))
                    .pb(px(12.))
                    .child(toggle)
                    .child(div().ml_auto().child(refresh)),
            )
            .child(scroll)
            .into_any_element()
    }
}

impl Render for SearchPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // `?tab=` (`navigate_with("search", ..)`), read once.
        if let Some(params) = crate::route_params::take("search", cx) {
            if let Some(tab) = params.get("tab") {
                self.set_tab(Tab::from_param(tab), window, cx);
            }
        }
        // Before the first read there is nothing to read again.
        if self.sizes_seen.changed() && self.ready {
            self.reload_page_sizes(cx);
        }
        self.ensure_ready(cx);
        // Both are asked every draw, so neither change is kept for later.
        let reopened = self.visit.reopened();
        let changed = self.worlds_seen.changed();
        if changed {
            self.refresh_world_search(cx);
        }
        if reopened || changed {
            self.reload_hot(cx);
        }
        if self.tab == Tab::Hot {
            self.ensure_hot(cx);
        }
        // ←/→ turn the pages while the page is drawn.
        let weak = cx.weak_entity();
        let scope = self.focus.clone();
        window.use_keyed_state("search-page-keys", cx, move |window, cx| {
            page_keys(weak, scope, window, cx)
        });

        let searched = self
            .tab
            .slot()
            .is_some_and(|i| self.slots[i].request.is_some());
        let landing = self.tab != Tab::Hot && !searched;
        let configured = self.avatar_configured(cx);
        let band = self.control_band(cx);
        let content = if landing {
            // The empty state only asks for a provider before any search.
            (self.tab == Tab::Avatar && !configured).then(|| {
                cards::empty_state(
                    Tab::Avatar,
                    false,
                    false,
                    act(cx, |page, window, cx| page.clear(window, cx)),
                    act(cx, |page, window, cx| page.open_provider_dialog(window, cx)),
                    cx,
                )
            })
        } else if self.tab == Tab::Hot {
            Some(self.hot_panel(window, cx))
        } else {
            let tab = self.tab;
            Some(self.results_panel(tab, window, cx))
        };
        page_scaffold(false).track_focus(&self.focus).child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .when(landing, |el| el.justify_center())
                .child(band)
                .children(content),
        )
    }
}

// ------------------------------------------------------------ Helpers

/// A handler that updates the page (`Fn(&mut Window, &mut App)`).
fn act<F>(cx: &Context<SearchPage>, f: F) -> impl Fn(&mut Window, &mut App) + 'static
where
    F: Fn(&mut SearchPage, &mut Window, &mut Context<SearchPage>) + 'static,
{
    let page = cx.weak_entity();
    move |window, cx| {
        let _ = page.update(cx, |page, cx| f(page, window, cx));
    }
}

/// A tab or toggle handler: the chosen index.
fn select<F>(cx: &Context<SearchPage>, f: F) -> impl Fn(usize, &mut Window, &mut App) + 'static
where
    F: Fn(&mut SearchPage, usize, &mut Window, &mut Context<SearchPage>) + 'static,
{
    let page = cx.weak_entity();
    move |index, window, cx| {
        let _ = page.update(cx, |page, cx| f(page, index, window, cx));
    }
}

/// The pagination's page size handler.
fn select_size(cx: &Context<SearchPage>) -> impl Fn(usize, &mut Window, &mut App) + 'static {
    let page = cx.weak_entity();
    move |size, _, cx| {
        let _ = page.update(cx, |page, cx| page.set_page_size(size, cx));
    }
}

type Click = Box<dyn Fn(&mut Window, &mut App)>;

/// A record's string field, untrimmed; empty when missing.
fn str_field<'a>(record: &'a Value, key: &str) -> &'a str {
    record.get(key).and_then(Value::as_str).unwrap_or("")
}

/// A plain subtitle.
fn plain(text: &str) -> AnyElement {
    div()
        .truncate()
        .child(SharedString::from(text.to_string()))
        .into_any_element()
}

/// `openWorldDialog({ worldId, title, seedData })`: the world record at
/// hand (`None` for the hot worlds, which carry only a summary).
fn open_world_action(id: String, name: String, seed: Option<Value>) -> Click {
    Box::new(move |window, cx| {
        crate::dialogs::world::open_seeded(
            WorldTarget {
                target: id.clone(),
                title: name.clone(),
                ..Default::default()
            },
            seed.clone(),
            window,
            cx,
        )
    })
}

/// `normalizeProfileLanguageRows`: the keys of `$languages` and
/// `languages`, then the `language_*` tags, once each.
fn profile_languages(profile: &Value) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    let mut add = |key: &str| {
        let key = key.trim().to_lowercase();
        let key = key.strip_prefix("language_").unwrap_or(&key).to_string();
        if !key.is_empty() && !keys.contains(&key) {
            keys.push(key);
        }
    };
    for field in ["$languages", "languages"] {
        for entry in profile
            .get(field)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            match entry {
                Value::String(s) => add(s),
                Value::Object(o) => {
                    if let Some(key) = ["key", "id", "value", "label", "name"]
                        .iter()
                        .find_map(|k| o.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty()))
                    {
                        add(key);
                    }
                }
                _ => {}
            }
        }
    }
    for tag in profile
        .get("tags")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(tag) = tag.as_str().map(|t| t.trim().to_lowercase()) {
            if tag.starts_with("language_") {
                add(&tag);
            }
        }
    }
    keys
}

/// The search field's placeholder on `tab`.
fn placeholder_key(tab: Tab) -> &'static str {
    if tab == Tab::Avatar {
        "view.search.avatar.search_placeholder_avatar"
    } else {
        "view.search.search_placeholder"
    }
}

/// `readSearchPageSizes`: the stored sizes that are options, else the
/// default.
fn read_page_sizes(stored: &str) -> [usize; 4] {
    let value: Value = serde_json::from_str(stored).unwrap_or(Value::Null);
    let size = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_u64)
            .map(|n| n as usize)
            .filter(|n| PAGE_SIZE_OPTIONS.contains(n))
            .unwrap_or(DEFAULT_PAGE_SIZE)
    };
    [size("user"), size("world"), size("avatar"), size("group")]
}

/// `usePaginationKeyboardShortcuts`: ←/→ anywhere in the window, not with a
/// modifier, not when something handled the key, and not while focus is
/// outside the page.
fn page_keys(
    page: WeakEntity<SearchPage>,
    scope: FocusHandle,
    window: &Window,
    cx: &mut App,
) -> Subscription {
    let home = window.window_handle();
    cx.observe_keystrokes(move |event, window, cx| {
        let k = &event.keystroke;
        let m = &k.modifiers;
        if window.window_handle() != home
            || event.action.is_some()
            || m.alt
            || m.control
            || m.platform
            || m.shift
            || !matches!(k.key.as_str(), "left" | "right")
        {
            return;
        }
        if window.focused(cx).is_some() && !scope.contains_focused(window, cx) {
            return;
        }
        let forward = k.key == "right";
        let _ = page.update(cx, |page, cx| page.step(forward, cx));
    })
}

/// The search itself, on the runtime (`vrchatSearchRepository.getUsers`,
/// `getWorlds`, `getGroups` and `avatarSearchProviderRepository.search`).
async fn execute(h: Arc<DesktopRuntimeHostState>, request: Request) -> Outcome {
    match request {
        Request::User(params) => items_of(h.vrchat_remote().search_users(params).await, "users"),
        Request::World { params, option } => {
            let what = match &option {
                Some(option) => format!("worlds/{option}"),
                None => "worlds".to_string(),
            };
            items_of(h.vrchat_remote().search_worlds(params, option).await, &what)
        }
        Request::Group(params) => items_of(h.vrchat_remote().search_groups(params).await, "groups"),
        Request::Avatar {
            provider, query, ..
        } => {
            let (provider, query) = (provider.trim(), query.trim());
            if provider.is_empty() {
                return Outcome::Failed("Avatar provider is not configured.".into());
            }
            if !avatar_query_long_enough(query) {
                return Outcome::Failed(
                    "Avatar search requires at least 3 English characters or equivalent.".into(),
                );
            }
            match h
                .external_api()
                .avatar_search(provider_search_url(provider, query))
                .await
            {
                Err(e) => Outcome::Failed(e.to_string()),
                Ok(r) if r.status != 200 => Outcome::AvatarHttp {
                    status: r.status,
                    blocked: r.server_blocked,
                },
                Ok(r) => match r.avatars {
                    Some(items) => Outcome::Items(normalize_avatar_items(&items)),
                    None => {
                        Outcome::Failed("Avatar provider returned an unsupported response.".into())
                    }
                },
            }
        }
    }
}

/// `unwrapVrchatResponse` then `dedupeById(response.json)`.
fn items_of<E: std::fmt::Display>(response: Result<VrchatResponse, E>, what: &str) -> Outcome {
    let response = match response {
        Ok(response) => response,
        Err(e) => return Outcome::Failed(e.to_string()),
    };
    if !(200..300).contains(&response.status) {
        return Outcome::Failed(format!(
            "VRChat request failed ({}): {what}",
            response.status
        ));
    }
    match serde_json::from_str::<Value>(&response.data) {
        Ok(Value::Array(items)) => Outcome::Items(dedupe_by_id(items)),
        Ok(_) => Outcome::Items(Vec::new()),
        Err(e) => Outcome::Failed(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_tab_param() {
        assert_eq!(Tab::from_param("world"), Tab::World);
        assert_eq!(Tab::from_param("user"), Tab::User);
        assert_eq!(Tab::from_param("group"), Tab::Group);
        assert_eq!(Tab::from_param("bogus"), Tab::Hot);
    }

    #[test]
    fn only_the_avatar_tab_has_its_own_placeholder() {
        assert_eq!(
            placeholder_key(Tab::Avatar),
            "view.search.avatar.search_placeholder_avatar"
        );
        for tab in [Tab::Hot, Tab::User, Tab::World, Tab::Group] {
            assert_eq!(placeholder_key(tab), "view.search.search_placeholder");
        }
    }

    #[test]
    fn page_sizes_fall_back_to_the_default() {
        assert_eq!(read_page_sizes(""), [10; 4]);
        assert_eq!(
            read_page_sizes(r#"{"user":30,"world":15,"avatar":50}"#),
            [30, 10, 50, 10]
        );
    }

    #[test]
    fn languages_come_from_tags_and_lists_once() {
        let profile = json!({
            "$languages": [{"key": "eng"}, "jpn"],
            "tags": ["language_eng", "language_kor", "system_x"],
        });
        assert_eq!(profile_languages(&profile), ["eng", "jpn", "kor"]);
    }
}
