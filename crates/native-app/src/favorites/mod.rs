//! The `favorite-friends`, `favorite-worlds` and `favorite-avatars` pages
//! (`FavoritesPage.tsx`): a rail of the VRChat, local and (for avatars)
//! history groups beside a grid of the chosen group's cards, with search,
//! sorting, density, selection with bulk actions, move and copy between
//! groups, the local custom order, CSV export and world collection sharing.
//!
//! The session does not follow the favourites events, so the page keeps its
//! own copy of what it shows ([`data::FavData`]) and reads it again from the
//! runtime after every change it makes.

mod bulk;
mod card;
mod collections;
mod content;
mod data;
mod density;
mod dialogs;
mod export;
mod load;
pub use load::avatar_refreshed;
mod model;
mod ops;
mod rail;
mod toolbar;
mod transfer;

use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    div, prelude::*, Context, Entity, FocusHandle, Focusable, ListState, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_core::FavoriteEntityKind;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::page::{page_scaffold, toolbar_search_state};
use vrcx_0_native_kit::panels::{ResizablePanelGroup, ResizableState};
use vrcx_0_native_kit::sortable::{Axis, SortableState, Strategy};

use crate::revisions::{ConfigSeen, Seen, Topic, Visit};
use crate::session::Session;
use data::{Ctx, FavData, View};
use density::Density;
use model::{GroupView, Item, SortValue, Source};

/// Which favorites the page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Friend,
    World,
    Avatar,
}

impl Kind {
    /// The kind's name in the backend's payloads.
    pub fn key(self) -> &'static str {
        match self {
            Self::Friend => "friend",
            Self::World => "world",
            Self::Avatar => "avatar",
        }
    }

    fn entity_kind(self) -> FavoriteEntityKind {
        match self {
            Self::Friend => FavoriteEntityKind::Friend,
            Self::World => FavoriteEntityKind::World,
            Self::Avatar => FavoriteEntityKind::Avatar,
        }
    }

    /// `FAVORITES_LAYOUT_CONFIG_KEYS.sort`.
    fn sort_config_key(self) -> &'static str {
        match self {
            Self::Friend => "VRCX_FavoritesFriendSort",
            Self::World => "VRCX_FavoritesWorldSort",
            Self::Avatar => "VRCX_FavoritesAvatarSort",
        }
    }

    /// `FAVORITES_LAYOUT_CONFIG_KEYS.selectedGroup`.
    fn group_config_key(self) -> &'static str {
        match self {
            Self::Friend => "VRCX_FavoritesFriendSelectedGroup",
            Self::World => "VRCX_FavoritesWorldSelectedGroup",
            Self::Avatar => "VRCX_FavoritesAvatarSelectedGroup",
        }
    }
}

/// `WORLD_COLLECTION_SHARE_COACHMARK_SEEN_CONFIG_KEY`.
const COACHMARK_CONFIG_KEY: &str = "worldCollectionShareCoachmarkSeen";

/// The revision key the saved orders are signalled with.
pub(crate) const ORDER_REVISION_KEY: &str = "favorites-local-order";

/// The density each kind last used this run (the web keeps it in local
/// storage).
static DENSITY: std::sync::Mutex<[Option<Density>; 3]> = std::sync::Mutex::new([None; 3]);

fn kind_slot(kind: Kind) -> usize {
    match kind {
        Kind::Friend => 0,
        Kind::World => 1,
        Kind::Avatar => 2,
    }
}

/// How far the page has read what it shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum LoadStatus {
    #[default]
    Running,
    Ready,
    Error(String),
}

/// The refetch of the favourites baseline that a remote change without its
/// details asks for. It is kept on the [`Session`], so one change is fetched
/// once however many favorites pages and panels there are.
#[derive(Debug, Default)]
pub(crate) struct RefreshClaim {
    /// How many such changes came.
    asked: u64,
    /// The last of them a fetch was started for.
    tried: u64,
    running: bool,
}

impl RefreshClaim {
    pub(crate) fn ask(&mut self) {
        self.asked += 1;
    }

    pub(crate) fn asked(&self) -> u64 {
        self.asked
    }

    /// Whether a change came that no fetch was started for.
    fn wanted(&self) -> bool {
        self.asked > self.tried
    }

    /// Takes the fetch: false when another page runs one, or nothing new
    /// came since the last one (a failed one is not repeated).
    fn claim(&mut self) -> bool {
        if self.running || !self.wanted() {
            return false;
        }
        self.running = true;
        self.tried = self.asked;
        true
    }

    /// The fetch ended, well or not.
    fn release(&mut self) {
        self.running = false;
    }
}

/// The avatar the signed-in user wears.
fn current_avatar(session: &Session) -> String {
    session
        .current_user
        .get("currentAvatar")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_string()
}

pub struct FavoritesPage {
    pub(crate) session: Entity<Session>,
    pub(crate) kind: Kind,
    pub(crate) data: FavData,
    pub(crate) view: View,
    /// `contentItems`: the search results, or the chosen group's items.
    pub(crate) content: Rc<Vec<Item>>,
    pub(crate) status: LoadStatus,
    pub(crate) sort: SortValue,
    pub(crate) density: Density,
    pub(crate) search: Entity<InputState>,
    pub(crate) query: String,
    /// The world search mode: author tags instead of text.
    pub(crate) tag_mode: bool,
    pub(crate) source: Source,
    pub(crate) group_key: String,
    /// The stored group still to be selected once it exists.
    pub(crate) restore: Option<(Source, String)>,
    pub(crate) restore_pending: bool,
    pub(crate) selected: Rc<HashSet<String>>,
    pub(crate) last_selected: Option<String>,
    pub(crate) editing_order: bool,
    pub(crate) refreshing: bool,
    pub(crate) history_loading: bool,
    /// Whose avatar history the page holds.
    history_user: SharedString,
    /// The history load generation: replies to older ones are dropped.
    pub(crate) history_request: u64,
    /// The card being removed.
    pub(crate) removing: Option<String>,
    pub(crate) busy: bool,
    /// The avatar favorites whose details were read ([`load::AvatarRead`]).
    avatar_read: Option<load::AvatarRead>,
    pub(crate) creating_group: bool,
    pub(crate) new_group: Entity<InputState>,
    pub(crate) list: ListState,
    pub(crate) list_keys: Vec<String>,
    /// The content `list_keys` was read from.
    pub(crate) list_content: Rc<Vec<Item>>,
    /// What the grid's scroll position belongs to, and its column width.
    pub(crate) list_context: String,
    pub(crate) list_col_w: f32,
    pub(crate) content_width: f32,
    pub(crate) split: Entity<ResizableState>,
    pub(crate) sortable: Entity<SortableState>,
    pub(crate) rail_sortable: Entity<SortableState>,
    pub(crate) coachmark_open: bool,
    /// `?export=1`: open the export dialog once the favorites are loaded.
    pub(crate) export_requested: bool,
    pub(crate) focus: FocusHandle,
    roster_revision: u64,
    /// The roster moved on since the view was built.
    roster_changed: bool,
    /// `Session::favorites_revision` last seen.
    favorites_revision: u64,
    /// `reconcilePendingFavoriteRevision`: the debounced silent refresh
    /// ([`RefreshClaim`] lets one page run it).
    pending_refresh: Option<gpui::Task<()>>,
    /// Guards the details request against a newer one.
    pub(crate) details_seq: u64,
    /// The stored sort, group and coachmark flag, which the other view of
    /// this kind writes too.
    pub(crate) saved_seen: ConfigSeen,
    /// The local groups' and cards' order, saved without a backend event.
    order_seen: ConfigSeen,
    /// Your worlds edited or deleted.
    worlds_seen: Seen,
    /// Your avatars edited or deleted, or the history cleared elsewhere.
    avatars_seen: Seen,
    /// The last avatar refreshed in its dialog that was taken over.
    refreshed_avatar: u64,
    visit: Visit,
    /// The avatar the history was last read for.
    history_avatar: String,
    /// The delayed history read after wearing another avatar.
    history_delay: Option<gpui::Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl FavoritesPage {
    pub fn new(
        session: Entity<Session>,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = data::page_config(kind, &|key| t(key, cx).to_string()).search_placeholder;
        let search = toolbar_search_state(Some(&placeholder), window, cx);
        vrcx_0_native_kit::i18n::on_locale_change(window, cx, |page: &mut Self, window, cx| {
            let text = page.search_placeholder(cx);
            page.search
                .update(cx, |input, cx| input.set_placeholder(text, window, cx));
            // The built rows hold translated text too.
            page.rebuild(cx);
        });
        let new_group = vrcx_0_native_kit::input::localized_input_state(
            "view.favorite.worlds.new_group",
            window,
            cx,
        );
        let density = DENSITY.lock().ok().and_then(|d| d[kind_slot(kind)]);
        let this = cx.weak_entity();
        let drag_this = this.clone();
        let sortable = cx.new(|_| {
            SortableState::new(Strategy::Rect)
                .distance(6.)
                .on_drag_end(move |end, _, cx| {
                    let _ = drag_this.update(cx, |page: &mut FavoritesPage, cx| {
                        page.on_card_drag_end(end, cx);
                    });
                })
        });
        let rail_sortable = cx.new(|_| {
            SortableState::new(Strategy::VerticalList)
                .axis(Axis::Vertical)
                .distance(6.)
                .within_parent()
                .on_drag_end(move |end, _, cx| {
                    let _ = this.update(cx, |page: &mut FavoritesPage, cx| {
                        page.on_rail_drag_end(end, cx);
                    });
                })
        });
        let roster_revision = session.read(cx).roster_revision;
        let favorites_revision = session.read(cx).favorites_revision;
        let history_user = session.read(cx).user_id.clone();
        let history_avatar = current_avatar(session.read(cx));
        let subscriptions = vec![
            // Another favourites view's profile reads.
            cx.observe_global::<load::Profiles>(|page, cx| page.take_profiles(cx)),
            cx.subscribe_in(
                &search,
                window,
                |page, input, event: &InputEvent, _window, cx| {
                    if matches!(event, InputEvent::Change) {
                        page.query = input.read(cx).value().to_string();
                        page.rebuild(cx);
                    }
                },
            ),
            cx.subscribe_in(
                &new_group,
                window,
                |page, input, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } if !input.read(cx).is_composing() => {
                        page.confirm_create_group(window, cx)
                    }
                    InputEvent::Blur => page.blur_create_group(window, cx),
                    _ => {}
                },
            ),
            cx.observe(&session, |page, session, cx| {
                // Signed in, out or to another account.
                let user = session.read(cx).user_id.clone();
                if user != page.history_user {
                    page.history_user = user;
                    page.avatar_read = None;
                    page.reset_history(cx);
                }
                page.follow_current_avatar(cx);
                // `handleFavoritesChangedEvent`: another surface changed them.
                let favorites = session.read(cx).favorites_revision;
                if favorites != page.favorites_revision {
                    page.favorites_revision = favorites;
                    page.reload(cx);
                    page.schedule_pending_refresh(cx);
                }
                let revision = session.read(cx).roster_revision;
                if revision != page.roster_revision {
                    page.roster_revision = revision;
                    // Rebuilt when the page is drawn: a friend event comes
                    // every second or so, and most find the page hidden.
                    page.roster_changed = page.kind == Kind::Friend;
                }
                cx.notify();
            }),
        ];
        let mut page = Self {
            session,
            kind,
            data: FavData::default(),
            view: View::default(),
            content: Rc::new(Vec::new()),
            status: LoadStatus::Running,
            sort: SortValue::Date,
            density: density.unwrap_or_else(|| Density::default_for(kind)),
            search,
            query: String::new(),
            tag_mode: false,
            source: Source::Remote,
            group_key: String::new(),
            restore: None,
            restore_pending: true,
            selected: Rc::default(),
            last_selected: None,
            editing_order: false,
            refreshing: false,
            history_loading: false,
            history_user,
            history_request: 0,
            removing: None,
            busy: false,
            avatar_read: None,
            creating_group: false,
            new_group,
            list: ListState::new(0, gpui::ListAlignment::Top, gpui::px(360.)),
            list_keys: Vec::new(),
            list_content: Rc::default(),
            list_context: String::new(),
            list_col_w: 0.,
            content_width: 0.,
            split: cx.new(|_| ResizableState::new([22., 78.])),
            sortable,
            rail_sortable,
            coachmark_open: false,
            export_requested: false,
            focus: cx.focus_handle(),
            roster_revision,
            roster_changed: false,
            favorites_revision,
            pending_refresh: None,
            details_seq: 0,
            saved_seen: ConfigSeen::new(&[
                kind.sort_config_key(),
                kind.group_config_key(),
                COACHMARK_CONFIG_KEY,
            ]),
            order_seen: ConfigSeen::default().storage(ORDER_REVISION_KEY),
            worlds_seen: Seen::new(Topic::Worlds),
            avatars_seen: Seen::new(Topic::Avatars),
            refreshed_avatar: load::latest_refreshed_avatar(cx),
            visit: Visit::preloaded(std::time::Duration::from_secs(60)),
            history_avatar,
            history_delay: None,
            _subscriptions: subscriptions,
        };
        page.load_preferences(cx);
        page.load_all(cx);
        page
    }

    /// Drops the previous user's avatar history and reads the new one's.
    fn reset_history(&mut self, cx: &mut Context<Self>) {
        self.drop_history_loads();
        self.data.avatar_history.clear();
        self.rebuild(cx);
        if self.kind == Kind::Avatar && !self.history_user.is_empty() {
            self.load_history(cx);
        }
    }

    /// Wearing another avatar adds to the history: read it again, a moment
    /// later so the entry is written.
    fn follow_current_avatar(&mut self, cx: &mut Context<Self>) {
        let avatar = current_avatar(self.session.read(cx));
        if avatar == self.history_avatar {
            return;
        }
        self.history_avatar = avatar;
        if self.kind != Kind::Avatar {
            return;
        }
        self.history_delay = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(500))
                .await;
            let _ = this.update(cx, |page, cx| page.reload_history(cx));
        }));
    }

    /// Reads the history again, dropping a load that may predate the change.
    fn reload_history(&mut self, cx: &mut Context<Self>) {
        self.drop_history_loads();
        self.load_history(cx);
    }

    /// Makes an in-flight history load's reply stale.
    pub(crate) fn drop_history_loads(&mut self) {
        self.history_request += 1;
        self.history_loading = false;
    }

    /// Whether the page still holds `user_id`'s history.
    pub(crate) fn history_is_for(&self, user_id: &str) -> bool {
        self.history_user.as_ref() == user_id
    }

    /// The text `t(key)` as the data builders take it.
    fn translate(cx: &gpui::App) -> impl Fn(&str) -> String + '_ {
        move |key| t(key, cx).to_string()
    }

    /// Builds the groups and items again from what is loaded
    /// (`useFavoritesViewData`), then keeps the selected group, the
    /// selection and the list consistent with them.
    pub(crate) fn rebuild(&mut self, cx: &mut Context<Self>) {
        self.rebuild_view(cx);
        cx.notify();
    }

    fn rebuild_view(&mut self, cx: &mut Context<Self>) {
        self.roster_changed = false;
        {
            let s = self.session.read(cx);
            let tr = Self::translate(cx);
            let ctx = Ctx {
                kind: self.kind,
                friends: &s.roster.friends,
                endpoint: &s.endpoint,
                users: &self.data.fetched_users,
                tr: &tr,
            };
            self.view = data::build_view(&ctx, &self.data, self.sort);
        }
        self.sync_group(cx);
        let items = if self.search_active() {
            data::search_items(self.view.all_items(), self.kind, self.tag_mode, &self.query)
        } else {
            self.view
                .selected_items(self.source, &self.group_key)
                .to_vec()
        };
        self.content = Rc::new(items);
        let keys: HashSet<&str> = self.content.iter().map(|i| i.key.as_str()).collect();
        if !self.selected.is_empty() {
            Rc::make_mut(&mut self.selected).retain(|k| keys.contains(k.as_str()));
        }
        if !self.can_save_order() {
            self.editing_order = false;
        }
    }

    /// `useFavoritesSelectedGroupSync`.
    fn sync_group(&mut self, cx: &mut Context<Self>) {
        if let Some((source, key)) = self.restore.clone() {
            if self.view.groups(source).iter().any(|g| g.key == key) {
                self.restore = None;
                self.restore_pending = false;
                self.source = source;
                self.group_key = key;
                return;
            }
        }
        if self
            .view
            .groups(self.source)
            .iter()
            .any(|g| g.key == self.group_key)
        {
            return;
        }
        // Nothing to pick from before the groups have loaded.
        if self.status == LoadStatus::Running && self.view.groups(self.source).is_empty() {
            return;
        }
        match data::auto_select_group(&self.view) {
            Some((source, key)) => {
                self.source = source;
                self.group_key = key;
                self.persist_group(cx);
            }
            None => self.group_key.clear(),
        }
    }

    /// `hasSearchInput`.
    pub(crate) fn has_search_input(&self) -> bool {
        !model::normalize_search_value(&self.query).is_empty()
    }

    /// `isSearchActive`: at least three characters.
    pub(crate) fn search_active(&self) -> bool {
        model::normalize_search_value(&self.query).chars().count() >= 3
    }

    pub(crate) fn selected_group(&self) -> Option<&GroupView> {
        self.view.selected_group(self.source, &self.group_key)
    }

    /// The items of the selection, in the grid's order
    /// (`selectedContentItems`).
    pub(crate) fn selected_items(&self) -> Vec<Item> {
        self.content
            .iter()
            .filter(|i| self.selected.contains(&i.key))
            .cloned()
            .collect()
    }

    /// `avatarSelectionActionsDisabled`.
    pub(crate) fn avatar_actions_disabled(&self) -> bool {
        self.kind == Kind::Avatar
            && self
                .content
                .iter()
                .any(|i| self.selected.contains(&i.key) && i.source != Source::Remote)
    }

    /// `isAllSelected`.
    pub(crate) fn all_selected(&self) -> bool {
        !self.content.is_empty() && self.content.iter().all(|i| self.selected.contains(&i.key))
    }

    /// `selectItem`: toggles one card, or the range from the last one with
    /// shift held.
    pub(crate) fn select_item(
        &mut self,
        key: &str,
        checked: bool,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        let keys: Vec<&str> = self.content.iter().map(|i| i.key.as_str()).collect();
        let Some(index) = keys.iter().position(|k| *k == key) else {
            return;
        };
        let last = self
            .last_selected
            .as_deref()
            .filter(|_| shift)
            .and_then(|last| keys.iter().position(|k| *k == last));
        let range: Vec<String> = match last {
            Some(from) => {
                let (start, end) = (from.min(index), from.max(index));
                keys[start..=end].iter().map(|k| k.to_string()).collect()
            }
            None => vec![key.to_string()],
        };
        let selected = Rc::make_mut(&mut self.selected);
        for k in range {
            if checked {
                selected.insert(k);
            } else {
                selected.remove(&k);
            }
        }
        self.last_selected = Some(key.to_string());
        cx.notify();
    }

    pub(crate) fn toggle_select_all(&mut self, cx: &mut Context<Self>) {
        if self.all_selected() {
            self.clear_selection(cx);
            return;
        }
        self.selected = Rc::new(self.content.iter().map(|i| i.key.clone()).collect());
        self.last_selected = self.content.last().map(|i| i.key.clone());
        cx.notify();
    }

    pub(crate) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selected = Rc::default();
        self.last_selected = None;
        cx.notify();
    }

    /// `canEditOrder`.
    pub(crate) fn can_edit_order(&self) -> bool {
        self.source == Source::Local && self.selected_group().is_some() && !self.has_search_input()
    }

    /// `canSaveOrder`.
    pub(crate) fn can_save_order(&self) -> bool {
        self.can_edit_order() && self.sort == SortValue::Custom
    }

    /// `orderEditingActive`.
    pub(crate) fn order_editing(&self) -> bool {
        self.editing_order && self.can_save_order()
    }

    /// Chooses a group (`selectGroup`): clears the search.
    pub(crate) fn select_group(
        &mut self,
        source: Source,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restore = None;
        self.restore_pending = false;
        if self.has_search_input() {
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
            self.query.clear();
        }
        self.source = source;
        self.group_key = key;
        self.persist_group(cx);
        self.rebuild(cx);
    }

    pub(crate) fn set_density(&mut self, density: Density, cx: &mut Context<Self>) {
        self.density = density;
        if let Ok(mut slots) = DENSITY.lock() {
            slots[kind_slot(self.kind)] = Some(density);
        }
        cx.notify();
    }
}

impl Render for FavoritesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.roster_changed {
            self.rebuild_view(cx);
            // Someone unfriended needs their profile.
            self.fetch_unknown_users(cx);
        }
        // `?export=1` (`useFavoriteExportDeepLink`), read once. The dialog
        // opens once the favorites have loaded, like the toolbar's Export.
        let route = format!("favorite-{}s", self.kind.key());
        if let Some(params) = crate::route_params::take(&route, cx) {
            self.export_requested |= params.get("export").map(String::as_str) == Some("1");
        }
        if self.export_requested
            && (self.view.all_items().next().is_some() || matches!(self.status, LoadStatus::Ready))
        {
            self.export_requested = false;
            self.open_export(window, cx);
        }
        // Written by the other view of this kind (page or dashboard panel).
        if self.saved_seen.changed() {
            self.restore_pending = true;
            self.load_preferences(cx);
        }
        if self.order_seen.changed() {
            self.load_local(cx);
            self.load_custom_order(cx);
        }
        // All asked every draw, so no change is kept for later.
        let worlds = self.worlds_seen.changed();
        let avatars = self.avatars_seen.changed();
        let reopened = self.visit.reopened();
        if (worlds && self.kind == Kind::World)
            || (avatars && self.kind == Kind::Avatar)
            || (reopened && self.kind != Kind::Friend)
        {
            self.refresh_details(cx);
        }
        let refreshed = load::latest_refreshed_avatar(cx);
        let since = std::mem::replace(&mut self.refreshed_avatar, refreshed);
        let refreshed = refreshed != since;
        if refreshed && self.take_refreshed_avatars(since, cx) {
            cx.defer_in(window, |page, _, cx| page.rebuild(cx));
        }
        if (avatars || reopened || refreshed) && self.kind == Kind::Avatar {
            self.reload_history(cx);
        }
        if let Some(density) = DENSITY.lock().ok().and_then(|d| d[kind_slot(self.kind)]) {
            self.density = density;
        }
        let toolbar = self.toolbar(cx);
        let rail = self.rail(window, cx);
        let content = self.content(window, cx);
        page_scaffold(false)
            .pb_0()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|page, event: &gpui::KeyDownEvent, window, cx| {
                // `handleEscapeKeyDown`: Escape clears the selection unless a
                // text field has the keys.
                if event.keystroke.key == "escape"
                    && !page.selected.is_empty()
                    && !page.search.read(cx).focus_handle(cx).is_focused(window)
                {
                    page.clear_selection(cx);
                }
            }))
            .child(toolbar)
            .child(
                div().flex().flex_1().min_h_0().min_w_0().child(
                    ResizablePanelGroup::new(
                        format!("favorites-{}-splitter", self.kind.key()),
                        &self.split,
                    )
                    .panel(rail)
                    .handle(true)
                    .panel(content)
                    .size_full(),
                ),
            )
    }
}

/// A handler that updates the page (`Fn(&mut Window, &mut App)`).
pub(crate) fn act<F>(
    cx: &Context<FavoritesPage>,
    f: F,
) -> impl Fn(&mut Window, &mut gpui::App) + 'static
where
    F: Fn(&mut FavoritesPage, &mut Window, &mut Context<FavoritesPage>) + 'static,
{
    let page = cx.weak_entity();
    move |window, cx| {
        let _ = page.update(cx, |page, cx| f(page, window, cx));
    }
}

/// Where the entry at `top` of `old` is in `new`: its index, and true. When it
/// is gone, the first entry after it that stayed, else the nearest before it,
/// and false.
pub(crate) fn kept_top(old: &[String], new: &[String], top: usize) -> Option<(usize, bool)> {
    let at: std::collections::HashMap<&str, usize> = new
        .iter()
        .enumerate()
        .map(|(index, key)| (key.as_str(), index))
        .collect();
    let top = top.min(old.len());
    old[top..]
        .iter()
        .enumerate()
        .chain(old[..top].iter().rev().map(|key| (1, key)))
        .find_map(|(after, key)| at.get(key.as_str()).map(|&index| (index, after == 0)))
}

#[cfg(test)]
mod refresh_claim_tests {
    use super::RefreshClaim;

    #[test]
    fn one_change_is_fetched_once_and_a_failure_frees_the_claim() {
        let mut claim = RefreshClaim::default();
        assert!(!claim.claim(), "nothing changed");
        claim.ask();
        assert!(claim.claim());
        assert!(!claim.claim(), "another page");
        claim.ask();
        assert!(!claim.claim(), "still running");
        claim.release();
        assert!(claim.claim(), "the change that came meanwhile");
        claim.release();
        assert!(!claim.claim(), "a failed fetch is not repeated");
        claim.ask();
        assert!(claim.claim(), "a later change runs");
    }
}

#[cfg(test)]
mod kept_top_tests {
    use super::kept_top;

    fn keys(text: &str) -> Vec<String> {
        text.chars().map(String::from).collect()
    }

    #[test]
    fn the_top_entry_is_followed_or_its_neighbour_taken() {
        let old = keys("abcd");
        // Removed above, added, reordered.
        assert_eq!(kept_top(&old, &keys("bcd"), 2), Some((1, true)));
        assert_eq!(kept_top(&old, &keys("xabcd"), 2), Some((3, true)));
        assert_eq!(kept_top(&old, &keys("cabd"), 2), Some((0, true)));
        // The top one removed: the next, or at the end the one before.
        assert_eq!(kept_top(&old, &keys("abd"), 2), Some((2, false)));
        assert_eq!(kept_top(&old, &keys("abc"), 3), Some((2, false)));
        assert_eq!(kept_top(&old, &keys(""), 1), None);
        assert_eq!(kept_top(&old, &keys("z"), 9), None);
    }
}
