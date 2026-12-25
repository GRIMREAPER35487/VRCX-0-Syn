//! The `tool-screenshot-metadata` page (`ScreenshotMetadataPage.tsx`): the
//! screenshot library as a folder tree with a virtual thumbnail grid (and
//! the timeline, favorites, world and people albums), metadata search, and
//! the detail viewer with its details.
//!
//! `values` holds the pure logic (`screenshotMetadataValues.ts`,
//! `screenshotTimeline.ts`, ...), `library` the gallery controller,
//! favorites and facets (`useScreenshotGalleryController` and friends),
//! `actions` the search, the viewer's and the bulk actions, `toolbar` the
//! header and the search box, `gallery` the folder panel and its content,
//! `grid` the virtual grid, `detail` the viewer, `results` the search
//! results, `external` the read-only external folders and their dialog and
//! `backfill` the wizard that fills in missing players from game history.

mod actions;
mod backfill;
mod detail;
mod external;
mod gallery;
mod grid;
mod library;
mod results;
mod scrubber;
mod toolbar;
mod values;

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, ExternalPaths, FocusHandle, Focusable,
    FontWeight, KeyDownEvent, ListState, SharedString, Subscription, Task, Window,
};
use vrcx_0_contracts::{resolve_config_key, ConfigWriteEntry};
use vrcx_0_core::screenshots::{
    ScreenshotExternalDirectory, ScreenshotFacet, ScreenshotFolderTree, ScreenshotLibraryImage,
    ScreenshotLibraryScanStatus,
};
use vrcx_0_host_desktop::host_capabilities::current_host_capabilities;
use vrcx_0_native_kit::chips_combobox::ChipsComboboxState;
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::i18n::{self, t};
use vrcx_0_native_kit::input::TEXT_ENTRY_CONTEXT;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::page::{empty_state, page_scaffold};
use vrcx_0_native_kit::panels::{ResizableState, ToastKind};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_xl, text, theme};
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use self::values::{
    Density, GridSort, NormalizedMetadata, SearchRow, SearchScope, SearchSort, TIMELINE_FOLDER,
};
use crate::entity::actions::toast;
use crate::entity::table_prefs;
use crate::revisions::{self, Seen, Topic, Visit};
use crate::session::Session;

const DETAILS_VISIBLE_KEY: &str = "VRCX_nativeScreenshotDetailsVisible";
const DENSITY_KEY: &str = "VRCX_nativeScreenshotGridDensity";
const SORT_KEY: &str = "VRCX_nativeScreenshotGridSort";
/// `STORAGE_KEYS.screenshotGalleryScrollPositions`.
const SCROLL_KEY: &str = "VRCX_nativeScreenshotGalleryScrollPositions";
/// `SCREENSHOT_GALLERY_SCROLL_SAVE_DELAY_MS`.
const SCROLL_SAVE_DELAY_MS: u64 = 500;
/// `SCREENSHOT_GALLERY_CONFIG_KEYS`.
const FOLDER_KEY: &str = "screenshotGalleryFolder";
const LAYOUT_KEY: &str = "screenshotSearchResultLayout";
/// `MAX_ACTIVE_THUMBNAIL_REQUESTS`.
const MAX_ACTIVE_THUMBNAILS: usize = 2;
/// How many paths wait for a thumbnail: more than one screen shows.
const MAX_QUEUED_THUMBNAILS: usize = 256;

/// The paths waiting for a thumbnail. Those asked for in the latest frame
/// (on screen) load first, in the order asked; the rest were scrolled past,
/// and the oldest of them are dropped.
#[derive(Default)]
struct ThumbQueue {
    /// Frame last asked for and path, oldest frame first.
    entries: VecDeque<(u64, String)>,
    frame: u64,
}

impl ThumbQueue {
    fn next_frame(&mut self) {
        self.frame += 1;
    }

    /// Queues `path`; returns a path that no longer fits.
    fn push(&mut self, path: &str) -> Option<String> {
        self.entries.push_back((self.frame, path.to_string()));
        if self.entries.len() > MAX_QUEUED_THUMBNAILS {
            return self.entries.pop_front().map(|(_, path)| path);
        }
        None
    }

    /// `path` was asked for again: if still waiting, it is on screen now.
    fn touch(&mut self, path: &str) {
        let Some(index) = self.entries.iter().position(|(_, p)| p == path) else {
            return;
        };
        if self.entries[index].0 != self.frame {
            if let Some((_, path)) = self.entries.remove(index) {
                self.entries.push_back((self.frame, path));
            }
        }
    }

    fn pop(&mut self) -> Option<String> {
        let newest = self.entries.back()?.0;
        let first = self.entries.partition_point(|(frame, _)| *frame < newest);
        self.entries.remove(first).map(|(_, path)| path)
    }
}

/// A thumbnail's request (`useScreenshotThumbnailUrl`'s `loadState`).
#[derive(Clone, Debug)]
pub(crate) enum Thumb {
    Loading,
    Ready(String),
    Failed,
}

/// `searchViewMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ViewMode {
    Detail,
    Results,
}

/// `ScreenshotSearchLayout`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SearchLayout {
    Grid,
    List,
}

/// `useScreenshotBrowseSelection` / `useTileSelectionState`.
#[derive(Default)]
pub(crate) struct Selection {
    pub paths: Vec<String>,
    pub set: Rc<HashSet<String>>,
    last: Option<String>,
}

impl Selection {
    pub fn has(&self) -> bool {
        !self.set.is_empty()
    }

    fn rebuild(&mut self, paths: Vec<String>) {
        self.set = Rc::new(paths.iter().cloned().collect());
        self.paths = paths;
    }

    pub fn clear(&mut self) {
        self.rebuild(Vec::new());
        self.last = None;
    }

    pub fn remove(&mut self, removed: &[String]) {
        let gone: HashSet<&String> = removed.iter().collect();
        let kept = self
            .paths
            .iter()
            .filter(|p| !gone.contains(p))
            .cloned()
            .collect();
        self.rebuild(kept);
    }

    /// `isAllSelected` for the open list `keys`.
    pub fn all_selected(&self, keys: &[String]) -> bool {
        !keys.is_empty() && keys.iter().all(|k| self.set.contains(k))
    }

    /// `toggleSelectAll`.
    pub fn toggle_all(&mut self, keys: &[String]) {
        if self.all_selected(keys) {
            self.remove(keys);
            self.last = None;
            return;
        }
        let mut paths = self.paths.clone();
        let mut seen: HashSet<String> = paths.iter().cloned().collect();
        for key in keys {
            if seen.insert(key.clone()) {
                paths.push(key.clone());
            }
        }
        self.rebuild(paths);
        self.last = keys.last().cloned();
    }

    /// `selectItem`: a shift click selects the range from the last pick.
    pub fn select(&mut self, keys: &[String], key: &str, checked: bool, shift: bool) {
        let Some(index) = keys.iter().position(|k| k == key) else {
            return;
        };
        let last_index = if shift {
            self.last
                .as_ref()
                .and_then(|last| keys.iter().position(|k| k == last))
        } else {
            None
        };
        let range = match last_index {
            Some(from) => values::selection_range_keys(keys, from, index),
            None => vec![key.to_string()],
        };
        let mut paths = self.paths.clone();
        for item in range {
            if checked {
                if !paths.contains(&item) {
                    paths.push(item);
                }
            } else {
                paths.retain(|p| *p != item);
            }
        }
        self.rebuild(paths);
        self.last = Some(key.to_string());
    }
}

pub struct ScreenshotMetadataPage {
    pub(crate) session: Entity<Session>,
    focus: FocusHandle,
    /// The viewer was opened from a card, which leaves the page with it: the
    /// next render takes the focus so the shortcuts work.
    focus_page: bool,
    started: bool,
    config_requested: bool,
    /// The screenshot the viewer shows (`?path=`); empty shows the gallery.
    route_path: String,
    /// Route params (`path`, `filter`) waiting for the page to start.
    pending_route: Option<HashMap<String, String>>,

    // The search (`useScreenshotMetadataSearch`).
    pub(crate) combo: Entity<ChipsComboboxState>,
    scope: SearchScope,
    draft: String,
    /// `draft` was set from outside the search box, whose text must follow.
    combo_text_stale: bool,
    search_rows: Vec<SearchRow>,
    search_images: Vec<ScreenshotLibraryImage>,
    without_people: i64,
    view_mode: ViewMode,
    layout: SearchLayout,
    search_sort: SearchSort,
    selected_path: String,
    search_loading: bool,
    search_request: u64,
    sorted_rows: Rc<Vec<SearchRow>>,
    sorted_images: Rc<Vec<ScreenshotLibraryImage>>,
    search_paths: Rc<Vec<String>>,
    search_sel: Selection,
    /// The typed text and chips the combobox's items were built for; `None`
    /// after the facets change.
    combo_synced: Option<(String, Vec<SharedString>)>,

    // The viewer.
    metadata: Option<NormalizedMetadata>,
    metadata_error: String,
    metadata_request: u64,
    metadata_loading: bool,
    details_visible: bool,
    /// Bumped by a metadata delete, so the image reloads.
    image_version: u32,
    deleting_metadata: bool,
    deleting_file: bool,
    uploading: bool,

    // The gallery controller (`useScreenshotGalleryController`).
    folder_tree: Option<ScreenshotFolderTree>,
    gallery_images: Vec<ScreenshotLibraryImage>,
    gallery_images_folder: String,
    selected_folder: String,
    stored_folder: String,
    prefs_loaded: bool,
    scan_status: Option<ScreenshotLibraryScanStatus>,
    scan_error: String,
    tree_error: String,
    images_error: String,
    tree_loading: bool,
    images_loading: bool,
    revision: u64,
    images_key: String,
    images_request: u64,
    scan_task: Option<Task<()>>,
    /// `galleryScrollPositionsRef`: the scroll top of each folder, oldest first.
    scroll_positions: Vec<(String, f64)>,
    scroll_save_task: Option<Task<()>>,
    folder_open: HashMap<String, bool>,

    // Favorites, facets and people.
    favorite_images: Vec<ScreenshotLibraryImage>,
    favorite_paths: Rc<HashSet<String>>,
    favorites_missing: u32,
    favorites_loading: bool,
    people_facets: Vec<ScreenshotFacet>,
    world_facets: Vec<ScreenshotFacet>,
    unfriended: HashSet<String>,
    /// Whose former friends `unfriended` holds.
    unfriended_owner: String,
    /// The account and friend count they were last read for.
    unfriended_key: Option<(String, usize)>,
    unfriended_request: u64,
    friend_log_seen: Seen,

    /// The library's files, favorites or metadata changed somewhere else.
    screenshots_seen: Seen,
    /// The page was opened again: there may be new photos.
    visit: Visit,

    // Browse (`useScreenshotBrowseImages` / `Selection`).
    gallery_sort: GridSort,
    density: Density,
    browse_images: Rc<Vec<ScreenshotLibraryImage>>,
    browse_paths: Rc<Vec<String>>,
    browse_sel: Selection,
    bulk_running: bool,

    // The external folders (`externalDirectories`), read-only.
    external_directories: Vec<ScreenshotExternalDirectory>,
    /// `directoryRequest`: only the newest read is kept.
    directory_request: u64,
    /// The 15 s poll of the folders (`pollDirectories`).
    directory_poll: Option<Task<()>>,
    /// The poll has read the folders once.
    external_directories_polled: bool,

    // Thumbnails (`screenshotThumbnailQueueService`).
    thumbs: HashMap<String, Thumb>,
    queue: ThumbQueue,
    active_thumbs: usize,

    // Layout.
    gallery_grid: grid::GridView,
    results_grid: grid::GridView,
    /// The open fullscreen viewer (`isFullscreenOpen`).
    viewer: Option<gpui::WeakEntity<crate::dialogs::image_viewer::ImageViewer>>,
    results_list: ListState,
    results_list_key: String,
    album_list: ListState,
    album_key: String,
    split: Entity<ResizableState>,
    _subs: Vec<Subscription>,
}

impl ScreenshotMetadataPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let combo = toolbar::search_state(window, cx);
        let split = cx.new(|_| ResizableState::new([22., 78.]));
        let subs = vec![cx.observe(&session, |page, _, cx| page.on_session(cx))];
        let mut page = Self {
            visit: Visit::preloaded(Duration::from_secs(10)),
            screenshots_seen: Seen::new(Topic::Screenshots),
            session,
            focus: cx.focus_handle(),
            focus_page: false,
            started: false,
            config_requested: false,
            route_path: String::new(),
            pending_route: None,
            combo,
            scope: SearchScope::default(),
            draft: String::new(),
            combo_text_stale: false,
            search_rows: Vec::new(),
            search_images: Vec::new(),
            without_people: 0,
            view_mode: ViewMode::Detail,
            layout: SearchLayout::Grid,
            search_sort: SearchSort::default(),
            selected_path: String::new(),
            search_loading: false,
            search_request: 0,
            sorted_rows: Rc::default(),
            sorted_images: Rc::default(),
            search_paths: Rc::default(),
            search_sel: Selection::default(),
            combo_synced: None,
            metadata: None,
            metadata_error: String::new(),
            metadata_request: 0,
            metadata_loading: false,
            details_visible: true,
            image_version: 0,
            deleting_metadata: false,
            deleting_file: false,
            uploading: false,
            folder_tree: None,
            gallery_images: Vec::new(),
            gallery_images_folder: String::new(),
            selected_folder: String::new(),
            stored_folder: String::new(),
            prefs_loaded: false,
            scan_status: None,
            scan_error: String::new(),
            tree_error: String::new(),
            images_error: String::new(),
            tree_loading: false,
            images_loading: false,
            revision: 0,
            images_key: String::new(),
            images_request: 0,
            scan_task: None,
            scroll_positions: Vec::new(),
            scroll_save_task: None,
            folder_open: HashMap::new(),
            favorite_images: Vec::new(),
            favorite_paths: Rc::default(),
            favorites_missing: 0,
            favorites_loading: false,
            people_facets: Vec::new(),
            world_facets: Vec::new(),
            unfriended: HashSet::new(),
            unfriended_owner: String::new(),
            unfriended_key: None,
            unfriended_request: 0,
            friend_log_seen: Seen::new(Topic::FriendLog),
            gallery_sort: GridSort::default(),
            density: Density::default(),
            browse_images: Rc::default(),
            browse_paths: Rc::default(),
            browse_sel: Selection::default(),
            bulk_running: false,
            external_directories: Vec::new(),
            directory_request: 0,
            directory_poll: None,
            external_directories_polled: false,
            thumbs: HashMap::new(),
            queue: ThumbQueue::default(),
            active_thumbs: 0,
            gallery_grid: grid::GridView::new(),
            results_grid: grid::GridView::new(),
            viewer: None,
            results_list: ListState::new(0, gpui::ListAlignment::Top, gpui::px(360.)),
            results_list_key: String::new(),
            album_list: ListState::new(0, gpui::ListAlignment::Top, gpui::px(360.)),
            album_key: String::new(),
            split,
            _subs: subs,
        };
        page.wire_combo(cx);
        // The search box keeps the placeholder it was built with: another
        // language builds it again, and `sync_combo` fills it.
        i18n::on_locale_change(window, cx, |page, window, cx| {
            page.combo = toolbar::search_state(window, cx);
            page.wire_combo(cx);
            page.combo_synced = None;
            page.combo_text_stale = true;
            cx.notify();
        });
        page.on_session(cx);
        page
    }

    // ------------------------------------------------------------ Helpers

    /// A handler that updates the page (`Fn(&mut Window, &mut App)`).
    pub(crate) fn act<F>(cx: &Context<Self>, f: F) -> impl Fn(&mut Window, &mut App) + 'static
    where
        F: Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    {
        let page = cx.weak_entity();
        move |window, cx| {
            let _ = page.update(cx, |page, cx| f(page, window, cx));
        }
    }

    /// Runs `work` on the runtime and applies its result to the page.
    pub(crate) fn run<T: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&DesktopRuntimeHostState) -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            if let Some(value) = backend.call(work).await {
                let _ = this.update(cx, |page, cx| done(page, value, cx));
            }
        })
        .detach();
    }

    /// Runs an async `work` on the runtime and applies its result.
    pub(crate) fn run_async<T, F, Fut>(
        &self,
        cx: &mut Context<Self>,
        work: F,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) where
        T: Send + 'static,
        F: FnOnce(std::sync::Arc<DesktopRuntimeHostState>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = T> + Send + 'static,
    {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            if let Some(value) = backend.call_async(work).await {
                let _ = this.update(cx, |page, cx| done(page, value, cx));
            }
        })
        .detach();
    }

    /// `configRepository.setString`, off the UI.
    pub(crate) fn save_config(&self, entries: Vec<(&str, String)>, cx: &mut App) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let entries: Vec<ConfigWriteEntry> = entries
            .into_iter()
            .map(|(key, value)| ConfigWriteEntry {
                key: resolve_config_key(key),
                value,
            })
            .collect();
        cx.background_spawn(async move {
            let _ = backend.call(move |h| h.config_set_values(entries)).await;
        })
        .detach();
    }

    pub(crate) fn error_toast(message: impl Into<SharedString>, cx: &mut App) {
        toast(ToastKind::Error, message, cx);
    }

    // ------------------------------------------------------------ Session

    fn on_session(&mut self, cx: &mut Context<Self>) {
        let ready = {
            let s = self.session.read(cx);
            s.ready() && !s.preferences.is_null() && s.backend.is_some()
        };
        if ready && !self.config_requested {
            self.config_requested = true;
            self.read_saved_state(cx);
        }
        cx.notify();
    }

    /// The stored folder, layout, density, sort and details switch, read
    /// once (`configRepository.getString` and the localStorage reads), then
    /// the library starts.
    fn read_saved_state(&mut self, cx: &mut Context<Self>) {
        self.run(
            cx,
            |h| h.local_data().config_list_values().unwrap_or_default(),
            |page, values, cx| {
                let get = |key: &str| table_prefs::config_value(&values, key).unwrap_or_default();
                page.stored_folder = get(FOLDER_KEY);
                if get(LAYOUT_KEY) == "list" {
                    page.layout = SearchLayout::List;
                }
                page.scroll_positions = serde_json::from_str(&get(SCROLL_KEY))
                    .map(|value| values::normalize_scroll_positions(&value))
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(folder, top)| (folder, top as f64))
                    .collect();
                page.details_visible = get(DETAILS_VISIBLE_KEY) != "false";
                page.density = Density::parse(&get(DENSITY_KEY));
                page.gallery_sort = GridSort::parse(&get(SORT_KEY));
                page.prefs_loaded = true;
                page.started = true;
                page.rebuild_browse();
                page.init_gallery(cx);
                page.reload_favorites(cx);
                page.load_unfriended(cx);
                page.poll_external_directories(cx);
                cx.notify();
            },
        );
    }

    fn cache_status() -> (bool, String) {
        let status = current_host_capabilities().screenshot_cache;
        (status.available, status.reason.unwrap_or_default())
    }

    /// Reads the route params once (`navigate_with`) and applies them when
    /// the page has started: `?path=` opens the viewer, `?filter=` runs the
    /// search (`applyRouteFilter`).
    fn apply_route_params(&mut self, cx: &mut Context<Self>) {
        if let Some(params) = crate::route_params::take("tool-screenshot-metadata", cx) {
            self.pending_route = Some(params);
        }
        if !self.started {
            return;
        }
        let Some(params) = self.pending_route.take() else {
            return;
        };
        let (path, filter) = Self::route_request(&params);
        if let Some(scope) = filter {
            self.draft = scope.text.clone();
            self.combo_text_stale = true;
            self.scope = scope.clone();
            self.run_search(scope, cx);
        }
        if let Some(path) = path {
            self.open_detail_path(&path, true, cx);
        }
    }

    /// The `path` and `filter` params of the page.
    fn route_request(
        params: &HashMap<String, String>,
    ) -> (Option<String>, Option<values::SearchScope>) {
        let path = params.get("path").filter(|p| !p.is_empty()).cloned();
        let filter = params
            .get("filter")
            .and_then(|f| values::parse_filter_param(f))
            .map(|f| values::scope_from_filter(&f));
        (path, filter)
    }

    fn is_gallery_mode(&self) -> bool {
        self.route_path.is_empty()
    }

    fn show_results(&self) -> bool {
        self.view_mode == ViewMode::Results
    }

    fn is_detail_view(&self) -> bool {
        !self.is_gallery_mode() && self.view_mode == ViewMode::Detail
    }

    pub(crate) fn sel(&self, kind: grid::GridKind) -> &Selection {
        match kind {
            grid::GridKind::Gallery => &self.browse_sel,
            grid::GridKind::Results => &self.search_sel,
        }
    }

    pub(crate) fn sel_mut(&mut self, kind: grid::GridKind) -> &mut Selection {
        match kind {
            grid::GridKind::Gallery => &mut self.browse_sel,
            grid::GridKind::Results => &mut self.search_sel,
        }
    }

    pub(crate) fn keys(&self, kind: grid::GridKind) -> Rc<Vec<String>> {
        match kind {
            grid::GridKind::Gallery => self.browse_paths.clone(),
            grid::GridKind::Results => self.search_paths.clone(),
        }
    }

    fn is_timeline(&self) -> bool {
        self.selected_folder == TIMELINE_FOLDER
    }

    /// `isLoadedImageList`: the timeline and the favorites.
    pub(crate) fn is_loaded_image_list(&self) -> bool {
        self.is_timeline() || self.selected_folder == values::FAVORITES_FOLDER
    }

    // ------------------------------------------------------------ Changes

    /// Looks for new and changed files (an incremental scan), keeping what
    /// is shown; nothing while a scan is followed.
    fn rescan(&mut self, cx: &mut Context<Self>) {
        if self.started && self.scan_task.is_none() {
            self.init_gallery(cx);
        }
    }

    /// Another screen changed the library: everything shown is read again.
    fn reload_changed(&mut self, cx: &mut Context<Self>) {
        if !self.started {
            return;
        }
        if !self.route_path.is_empty() {
            let path = self.route_path.clone();
            self.load_screenshot(&path, cx);
        }
        self.reload_favorites(cx);
        let scope = self.scope.clone();
        self.run_search_with(scope, true, cx);
        self.rescan(cx);
    }

    /// This page changed the library and already shows it: the other screens
    /// are told.
    pub(crate) fn changed_here(&mut self, cx: &mut Context<Self>) {
        // A change of another screen not yet read must not be lost.
        let stale = self.screenshots_seen.changed();
        revisions::bump(Topic::Screenshots, cx);
        self.screenshots_seen.mark();
        if stale {
            self.reload_changed(cx);
        }
    }

    // ------------------------------------------------------------ Thumbnails

    /// `requestScreenshotThumbnail`: queued, two at a time.
    pub(crate) fn request_thumbnail(&mut self, path: &str, cx: &mut Context<Self>) {
        if path.is_empty() {
            return;
        }
        if let Some(thumb) = self.thumbs.get(path) {
            if matches!(thumb, Thumb::Loading) {
                self.queue.touch(path);
            }
            return;
        }
        self.thumbs.insert(path.to_string(), Thumb::Loading);
        if let Some(dropped) = self.queue.push(path) {
            self.thumbs.remove(&dropped);
        }
        self.pump_thumbnails(cx);
    }

    fn pump_thumbnails(&mut self, cx: &mut Context<Self>) {
        while self.active_thumbs < MAX_ACTIVE_THUMBNAILS {
            let Some(path) = self.queue.pop() else {
                return;
            };
            self.active_thumbs += 1;
            let key = path.clone();
            self.run(
                cx,
                move |h| {
                    h.screenshots()
                        .ensure_read_allowed(&path)
                        .and_then(|_| h.screenshots().ensure_thumbnail(&path))
                        .map_err(|e| e.to_string())
                },
                move |page, result, cx| {
                    page.active_thumbs = page.active_thumbs.saturating_sub(1);
                    let thumb = match result {
                        Ok(path) => Thumb::Ready(path),
                        Err(_) => Thumb::Failed,
                    };
                    page.thumbs.insert(key, thumb);
                    page.pump_thumbnails(cx);
                    cx.notify();
                },
            );
        }
    }

    pub(crate) fn thumb(&self, path: &str) -> Option<&Thumb> {
        self.thumbs.get(path)
    }

    // ------------------------------------------------------------ Keys

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let typing = self
            .combo
            .read(cx)
            .input()
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        if typing || event.is_held {
            return;
        }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        if key == "escape" {
            self.clear_active_selection(cx);
            return;
        }
        if !self.is_detail_view() {
            return;
        }
        if mods.control || mods.platform {
            if key == "c" && !mods.alt {
                self.copy_shortcut(mods.shift, cx);
            }
            return;
        }
        if mods.shift || mods.alt {
            return;
        }
        match key {
            "left" if self.can_navigate(true) => self.navigate(true, cx),
            "right" if self.can_navigate(false) => self.navigate(false, cx),
            "i" => self.toggle_details(cx),
            "space" => self.open_fullscreen(window, cx),
            "f" => self.toggle_current_favorite(cx),
            "delete" if !self.deleting_file && self.detail_directory().is_none() => {
                self.delete_file(window, cx)
            }
            _ => {}
        }
    }

    /// The page's shortcuts while the fullscreen viewer is open (Space and
    /// the arrows belong to the viewer): `i`, `f`, `Delete` and `Ctrl+C`.
    pub(super) fn viewer_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.is_held || !self.is_detail_view() {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        if mods.control || mods.platform {
            if key == "c" && !mods.alt {
                self.copy_shortcut(mods.shift, cx);
                return true;
            }
            return false;
        }
        if mods.shift || mods.alt {
            return false;
        }
        match key {
            "i" => self.toggle_details(cx),
            "f" => self.toggle_current_favorite(cx),
            "delete" if !self.deleting_file && self.detail_directory().is_none() => {
                self.delete_file(window, cx)
            }
            _ => return false,
        }
        true
    }

    /// `Ctrl+C` copies the image, `Ctrl+Shift+C` the print.
    fn copy_shortcut(&mut self, print: bool, cx: &mut Context<Self>) {
        if print {
            self.copy_print(cx);
        } else {
            self.copy_image(cx);
        }
    }

    /// `useClearSelectionOnEscape`.
    fn clear_active_selection(&mut self, cx: &mut Context<Self>) {
        if self.show_results() {
            if self.search_sel.has() {
                self.search_sel.clear();
                cx.notify();
            }
        } else if self.is_gallery_mode() && self.browse_sel.has() {
            self.browse_sel.clear();
            cx.notify();
        }
    }

    // ------------------------------------------------------------ Render

    /// `FileDropOverlay` (`view.tools.file_drop.open_screenshot`): over the
    /// page while files are dragged onto it.
    fn drop_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        div()
            .invisible()
            .group_drag_over::<ExternalPaths>("screenshot-metadata-page", |style| style.visible())
            .absolute()
            .inset_0()
            .flex()
            .p(px(12.))
            .bg(p.alpha("background", 85.))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .rounded(radius_xl())
                    .border_2()
                    .border_dashed()
                    .border_color(p.alpha("foreground", 25.))
                    .text_color(p.get("foreground"))
                    .child(icon("image", 32., muted))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .line_height(px(text::SM_LINE))
                            .font_weight(FontWeight::MEDIUM)
                            .child(t("view.tools.file_drop.open_screenshot", cx)),
                    ),
            )
            .into_any_element()
    }

    fn unavailable(&self, reason: String, cx: &mut Context<Self>) -> AnyElement {
        let message = if reason.is_empty() {
            t("dialog.screenshot_metadata.cache_unavailable", cx).to_string()
        } else {
            reason
        };
        page_scaffold(false)
            .child(self.tool_header(cx))
            .child(empty_state("", Some(&message), EmptyVariant::Panel, cx).into_any_element())
            .into_any_element()
    }
}

impl Render for ScreenshotMetadataPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.queue.next_frame();
        let (available, reason) = Self::cache_status();
        if !available {
            return self.unavailable(reason, cx);
        }
        let stale = self.screenshots_seen.changed();
        let reopened = self.visit.reopened();
        if stale {
            self.reload_changed(cx);
        } else if reopened {
            self.rescan(cx);
        }
        if self.started && self.selected_folder == values::PEOPLE_FOLDER {
            // Guarded by the account and the friend count.
            self.load_unfriended(cx);
        }
        self.apply_route_params(cx);
        self.sync_combo(window, cx);
        if std::mem::take(&mut self.focus_page)
            && !window
                .context_stack()
                .iter()
                .any(|context| context.contains(TEXT_ENTRY_CONTEXT))
        {
            window.focus(&self.focus, cx);
        }
        let body: AnyElement = if !self.started {
            div().flex_1().into_any_element()
        } else if self.show_results() {
            self.results_view(window, cx)
        } else if self.is_gallery_mode() {
            self.gallery_view(window, cx)
        } else {
            self.detail_view(window, cx)
        };
        let overlay = self.drop_overlay(cx);
        page_scaffold(false)
            .id("screenshot-metadata-page")
            .group("screenshot-metadata-page")
            .relative()
            .track_focus(&self.focus)
            .key_context("ScreenshotMetadata")
            .on_drop(cx.listener(|page, paths: &ExternalPaths, _, cx| {
                page.drop_files(paths.paths(), cx);
            }))
            .on_key_down(cx.listener(|page, event: &KeyDownEvent, window, cx| {
                page.on_key_down(event, window, cx)
            }))
            .child(self.tool_header(cx))
            .children(self.show_results().then(|| self.result_bar(cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .gap(px(8.))
                    .child(body),
            )
            .child(overlay)
            .into_any_element()
    }
}

#[cfg(test)]
mod route_tests {
    use super::*;

    #[test]
    fn route_request_reads_path_and_filter() {
        let mut params = HashMap::new();
        params.insert("path".to_string(), "C:/a.png".to_string());
        params.insert(
            "filter".to_string(),
            r#"{"people":["usr_1"],"text":"hi"}"#.to_string(),
        );
        let (path, scope) = ScreenshotMetadataPage::route_request(&params);
        assert_eq!(path.as_deref(), Some("C:/a.png"));
        let scope = scope.unwrap();
        assert_eq!(scope.people, vec!["usr_1".to_string()]);
        assert_eq!(scope.text, "hi");
    }

    #[test]
    fn thumbnails_on_screen_load_first_and_old_ones_drop() {
        let mut queue = ThumbQueue::default();
        queue.push("a");
        queue.push("b");
        queue.next_frame();
        queue.push("c");
        queue.touch("a");
        queue.touch("gone");
        assert_eq!(queue.pop().as_deref(), Some("c"));
        assert_eq!(queue.pop().as_deref(), Some("a"));
        assert_eq!(queue.pop().as_deref(), Some("b"));
        assert_eq!(queue.pop(), None);
        for index in 0..MAX_QUEUED_THUMBNAILS {
            assert_eq!(queue.push(&index.to_string()), None);
        }
        assert_eq!(queue.push("last").as_deref(), Some("0"));
    }

    #[test]
    fn route_request_ignores_bad_values() {
        let mut params = HashMap::new();
        params.insert("path".to_string(), String::new());
        params.insert("filter".to_string(), "{not json".to_string());
        assert_eq!(ScreenshotMetadataPage::route_request(&params), (None, None));
    }
}
