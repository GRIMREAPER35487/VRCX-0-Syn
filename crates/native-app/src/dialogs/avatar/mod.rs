//! `openAvatarDialog`: the avatar dialog (`DialogHost` with
//! `AvatarDialogContent`, `AvatarDialogTabbedView`): the header rail
//! (`AvatarDialogOverviewSection`, [`header`]), the tab strip and the Info
//! and Gallery tabs ([`info_tab`]). The outward actions behind the header's
//! menu live in [`actions`].
//!
//! The Performance tab ([`performance_tab`], its logic in
//! [`performance_data`]) reads VRChat's file analysis per platform.
//!
//! The owner editors (`AvatarOwnerEditDialogs`) are [`details`] (edit
//! details), [`content_tags`] and [`image_upload`] (change image, with its
//! [`crop_dialog`]); My Avatars opens them through the `open_*` /
//! `change_image` functions below. The gallery's upload, reorder and
//! delete are in [`gallery`].
//!
//! The header menu's cache actions are in [`actions`]; the store listings
//! (`AvatarDialogListings`) are [`listings`].

mod actions;
mod content_tags;
pub(crate) mod crop_dialog;
pub(crate) mod crop_image;
mod crop_math;
mod details;
mod gallery;
mod header;
pub(crate) mod image_upload;
mod info_tab;
mod listings;
mod owner_edit;
pub(crate) mod performance_data;
mod performance_tab;

/// `findAvatarByImageUrl`'s provider search, for the feed's avatar lookup.
pub(crate) use super::user::provider_search;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Subscription, Window};
use serde_json::{json, Value};
use vrcx_0_contracts::browse_history::BrowseHistoryEntityKind;
use vrcx_0_native_kit::components::{icon, spinner};
use vrcx_0_native_kit::entity_dialog::{
    entity_dialog_scaffold, entity_dialog_tab_content, EntityDialogTabs,
    EntityDialogTwoColumnLayout, EntityRawJson,
};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::theme;

use crate::entity::actions::AvatarTarget;
use crate::entity::hover_card::AppSession;
use crate::entity::json::first_text;
pub(super) use crate::entity::json::{s, strings};
use crate::revisions::{Seen, Topic};
use crate::session::Session;

/// `historyImageKeys.avatar`.
fn history_image(avatar: Option<&Value>) -> &str {
    match s(avatar, "thumbnailImageUrl") {
        "" => s(avatar, "imageUrl"),
        url => url,
    }
}

/// What an editor calls with the avatar VRChat saved (`onSavedCurrentAvatar`).
pub(crate) type Saved = std::rc::Rc<dyn Fn(Value, &mut App)>;

/// `AvatarDetailsDialog` for `avatar` (My Avatars' edit details).
pub(crate) fn open_details(avatar: Value, on_saved: Saved, window: &mut Window, cx: &mut App) {
    details::open(avatar, on_saved, window, cx);
}

/// `AvatarContentTagsDialog` for `avatar` (My Avatars' content tags).
pub(crate) fn open_content_tags(avatar: Value, on_saved: Saved, window: &mut Window, cx: &mut App) {
    content_tags::open(avatar, on_saved, window, cx);
}

/// My Avatars' change image: the file picker, the crop dialog and the
/// upload. `on_start` and `on_finish` bracket the upload (the page's
/// `uploadingImageAvatarId`); `on_saved` gets the avatar VRChat answered
/// with.
pub(crate) fn change_image(
    avatar: Value,
    on_start: std::rc::Rc<dyn Fn(&mut App)>,
    on_finish: std::rc::Rc<dyn Fn(&mut App)>,
    on_saved: Saved,
    window: &mut Window,
    cx: &mut App,
) {
    image_upload::begin(
        image_upload::ImageChange {
            avatar,
            crop_title: t("view.my_avatars.action.change_avatar_image", cx),
            keys: image_upload::MY_AVATARS_KEYS,
            on_start,
            on_finish,
            on_saved,
            on_detail: std::rc::Rc::new(|_, _| {}),
        },
        window,
        cx,
    );
}

/// The avatar dialog's id on the dialog stack. A newer `openAvatarDialog`
/// replaces the open one (the web keeps a breadcrumb trail).
const DIALOG_ID: &str = "avatar-dialog";

/// `openAvatarDialog({ avatarId, title, seedData })`.
pub fn open(target: AvatarTarget, window: &mut Window, cx: &mut App) {
    let avatar_id = target.avatar_id.trim().to_string();
    if avatar_id.is_empty() {
        return;
    }
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    // `openEntityDialog`: the same avatar again keeps the open dialog, raised
    // if covered.
    if super::host::is_open(DIALOG_ID, cx)
        && cx
            .try_global::<ActiveAvatar>()
            .is_some_and(|active| active.0 == avatar_id)
    {
        super::host::raise(DIALOG_ID, window, cx);
        return;
    }
    let target = AvatarTarget {
        avatar_id: avatar_id.clone(),
        ..target
    };
    let title = if target.title.trim() == avatar_id {
        ""
    } else {
        target.title.as_str()
    };
    crate::browse_history::record(
        &session,
        BrowseHistoryEntityKind::Avatar,
        &avatar_id,
        title,
        history_image(target.seed.as_ref()),
        true,
        cx,
    );
    let view = cx.new(|cx| AvatarDialog::new(target, session, cx));
    let id = avatar_id.clone();
    let mut spec = super::host::DialogSpec::panel(
        super::host::entity_dialog_width,
        super::host::entity_dialog_height,
    );
    spec.on_close = Some(Box::new(move |_, cx| {
        // A replaced dialog's close must not clear the newer one's id.
        if cx.try_global::<ActiveAvatar>().is_some_and(|a| a.0 == id) {
            cx.set_global(ActiveAvatar(String::new()));
        }
    }));
    super::host::open(DIALOG_ID, view, spec, window, cx);
    cx.set_global(ActiveAvatar(avatar_id));
}

/// The id of the avatar the open avatar dialog shows.
struct ActiveAvatar(String);

impl gpui::Global for ActiveAvatar {}

/// `closeActiveAvatarDialog`: closes the avatar dialog when it shows
/// `avatar_id`.
pub(crate) fn close_active(avatar_id: &str, window: &mut Window, cx: &mut App) {
    let avatar_id = avatar_id.trim();
    if !avatar_id.is_empty()
        && cx
            .try_global::<ActiveAvatar>()
            .is_some_and(|a| a.0 == avatar_id)
    {
        super::host::close(DIALOG_ID, window, cx);
    }
}

// ------------------------------------------------------------ State

/// `loadStatus`.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Load {
    Running,
    Ready,
    Error,
}

/// The gallery's load (`galleryStatus`).
#[derive(Clone, Debug, PartialEq)]
pub(super) enum GalleryLoad {
    Idle,
    Running,
    Ready,
    Error,
}

/// `useAvatarDialogState`'s state.
pub struct AvatarDialog {
    pub(super) session: Entity<Session>,
    pub(super) avatar_id: String,
    pub(super) title: String,
    seed: Option<Value>,
    pub(super) avatar: Option<Value>,
    pub(super) load: Load,
    pub(super) detail: String,
    pub(super) memo: String,
    /// `avatarBlocked`.
    pub(super) blocked: bool,
    pub(super) tab: SharedString,
    /// `actionStatus`: `idle` or the running action.
    pub(super) action_status: String,
    pub(super) gallery: GalleryLoad,
    /// The gallery's full-size image URLs and the one shown.
    pub(super) gallery_images: Vec<String>,
    /// `galleryRows`: every file, with or without an image to show.
    pub(super) gallery_rows: Vec<serde_json::Value>,
    pub(super) gallery_index: usize,
    /// `avatarSideData.cache`: the size text and folder (`$isCached` on the
    /// profile says whether it is in the cache).
    /// `useOwnedEconomyItems`.
    owned: listings::Owned,
    pub(super) cache_size: String,
    pub(super) cache_path: String,
    /// `fileAnalysis` and `fileAnalysisStatus`.
    analysis: performance_tab::Analysis,
    generation: u64,
    /// The avatar changed on another screen (or here).
    avatars_seen: Seen,
    /// Memos saved on another screen (or here).
    memos_seen: Seen,
    /// `FavoriteActionMenu`.
    pub(super) favorite: Entity<crate::entity::favorite_menu::FavoriteMenu>,
    _session: Subscription,
}

// ------------------------------------------------------------ Platforms

/// One platform's row (`getPlatformInfo`): its label and performance rating.
pub(super) struct PlatformRow {
    pub key: &'static str,
    pub name: &'static str,
    pub rating: String,
}

/// `normalizeRating`.
fn normalize_rating(value: Option<&Value>) -> String {
    let rating = value.and_then(Value::as_str).unwrap_or("").trim();
    if rating == "None" {
        String::new()
    } else {
        rating.to_string()
    }
}

/// The packages `getPlatformInfo` and `getAvailablePlatforms` look at: no
/// variant, `standard` or `security`.
fn standard_packages(avatar: Option<&Value>) -> impl Iterator<Item = &Value> {
    avatar
        .and_then(|a| a.get("unityPackages"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|p| p.is_object())
        .filter(|p| matches!(s(Some(p), "variant"), "" | "standard" | "security"))
}

/// `getAvailablePlatforms`: PC, Quest, iOS.
pub(super) fn available_platforms(avatar: Option<&Value>) -> (bool, bool, bool) {
    let (mut pc, mut quest, mut ios) = (false, false, false);
    for package in standard_packages(avatar) {
        match s(Some(package), "platform") {
            "standalonewindows" => pc = true,
            "android" => quest = true,
            "ios" => ios = true,
            _ => {}
        }
    }
    (pc, quest, ios)
}

/// `getPlatformInfo`: the platforms the avatar has a package, a rating or a
/// file analysis for.
pub(super) fn platform_rows(
    avatar: Option<&Value>,
    analysis: &serde_json::Map<String, Value>,
) -> Vec<PlatformRow> {
    const PLATFORMS: [(&str, &str, &str); 3] = [
        ("pc", "PC", "standalonewindows"),
        ("android", "Android", "android"),
        ("ios", "iOS", "ios"),
    ];
    PLATFORMS
        .into_iter()
        .filter_map(|(key, name, platform)| {
            let mut current: Option<&Value> = None;
            for package in standard_packages(avatar) {
                if s(Some(package), "platform") != platform {
                    continue;
                }
                if normalize_rating(package.get("performanceRating")).is_empty()
                    && current
                        .is_some_and(|c| !normalize_rating(c.get("performanceRating")).is_empty())
                {
                    continue;
                }
                current = Some(package);
            }
            let analysed = analysis.get(platform);
            let mut rating = normalize_rating(analysed.and_then(|a| a.get("performanceRating")));
            if rating.is_empty() {
                rating = normalize_rating(current.and_then(|c| c.get("performanceRating")));
            }
            if rating.is_empty() {
                rating = normalize_rating(
                    avatar
                        .and_then(|a| a.get("performance"))
                        .and_then(|p| p.get(platform)),
                );
            }
            (current.is_some() || !rating.is_empty() || analysed.is_some()).then_some(PlatformRow {
                key,
                name,
                rating,
            })
        })
        .collect()
}

impl AvatarDialog {
    fn new(target: AvatarTarget, session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&session, |_, _, cx| cx.notify());
        let seed = target.seed.filter(Value::is_object);
        let memo = s(seed.as_ref(), "$memo").to_string();
        let mut this = Self {
            session,
            avatar_id: target.avatar_id,
            title: target.title,
            avatar: seed.clone(),
            seed,
            load: Load::Running,
            detail: String::new(),
            memo,
            blocked: false,
            tab: "info".into(),
            action_status: "idle".into(),
            gallery: GalleryLoad::Idle,
            gallery_images: Vec::new(),
            gallery_rows: Vec::new(),
            gallery_index: 0,
            owned: listings::Owned::default(),
            cache_size: String::new(),
            cache_path: String::new(),
            analysis: performance_tab::Analysis::default(),
            generation: 0,
            avatars_seen: Seen::new(Topic::Avatars),
            memos_seen: Seen::new(Topic::EntityMemos),
            favorite: actions::new_favorite_menu(cx),
            _session: sub,
        };
        this.load(false, cx);
        this.load_moderations(cx);
        this
    }

    pub(super) fn busy(&self) -> bool {
        self.action_status != "idle"
    }

    /// `currentUserId`.
    pub(super) fn current_user_id(&self, cx: &App) -> String {
        self.session.read(cx).user_id.to_string()
    }

    /// `isCurrentAvatar`.
    pub(super) fn is_current_avatar(&self, cx: &App) -> bool {
        let current = s(Some(&self.session.read(cx).current_user), "currentAvatar");
        !current.is_empty() && current == s(self.avatar.as_ref(), "id")
    }

    /// `canManageAvatar`.
    pub(super) fn can_manage(&self, cx: &App) -> bool {
        let author = s(self.avatar.as_ref(), "authorId");
        !author.is_empty() && author == self.current_user_id(cx)
    }

    /// `canSelectAvatar`.
    pub(super) fn can_select(&self, cx: &App) -> bool {
        let avatar = self.avatar.as_ref();
        !self.blocked
            && !self.is_current_avatar(cx)
            && !s(avatar, "id").is_empty()
            && (s(avatar, "releaseStatus") != "private" || self.can_manage(cx))
    }

    /// `canSelectFallbackAvatar`.
    pub(super) fn can_select_fallback(&self) -> bool {
        let (_, quest, ios) = available_platforms(self.avatar.as_ref());
        !s(self.avatar.as_ref(), "id").is_empty() && (quest || ios)
    }

    /// The title while loading: the profile's name, else the one given.
    pub(super) fn avatar_title(&self) -> String {
        first_text([s(self.avatar.as_ref(), "name"), &self.title])
    }

    /// [`Self::avatar_title`], else the "no name" fallback.
    pub(super) fn display_title(&self, cx: &App) -> String {
        let name = self.avatar_title();
        if name.is_empty() {
            t("view.favorites.empty.avatar_fallback", cx).to_string()
        } else {
            name
        }
    }

    /// `readAvatarCacheInfo`'s result, with `$isCached` kept on the profile.
    pub(super) fn set_cache(&mut self, in_cache: bool, size: String, path: String) {
        self.cache_size = size;
        self.cache_path = path;
        if let Some(map) = self.avatar.as_mut().and_then(Value::as_object_mut) {
            map.insert("$isCached".into(), json!(in_cache));
        }
    }

    /// Reads the cache folder for the loaded profile.
    pub(super) fn read_cache(&mut self) {
        let (in_cache, size, path) = self
            .avatar
            .as_ref()
            .map(actions::read_cache)
            .unwrap_or_default();
        self.set_cache(in_cache, size, path);
    }

    /// `applyCurrentAvatarUpdate`: the new profile, keeping the local data
    /// (`$tags`, `$timeSpent`, `$memo`, `$isCached`).
    pub(super) fn apply_update(&mut self, next: Value) {
        let Some(mut next) = Some(next).filter(Value::is_object) else {
            return;
        };
        let id = s(Some(&next), "id");
        if !id.is_empty() && id != self.avatar_id {
            return;
        }
        if let (Some(old), Some(map)) = (self.avatar.as_ref(), next.as_object_mut()) {
            for key in ["$tags", "$timeSpent", "$memo", "$isCached"] {
                if let Some(value) = old.get(key) {
                    map.insert(key.into(), value.clone());
                }
            }
        }
        self.avatar = Some(next);
    }

    /// The profile read (`avatarProfileRepository.getAvatarProfile`).
    pub(super) fn fetch(
        session: &Entity<Session>,
        avatar_id: String,
        fresh: bool,
        cx: &App,
    ) -> Option<impl std::future::Future<Output = Result<Value, String>>> {
        let backend = session.read(cx).backend.clone()?;
        Some(async move {
            backend
                .call_async(move |h| async move {
                    let input = serde_json::from_value(json!({
                        "avatarId": avatar_id,
                        "full": true,
                        "fresh": fresh,
                        "withLocalData": true,
                        "allowCachedFallback": !fresh,
                    }))
                    .map_err(|e| e.to_string())?;
                    h.local_data()
                        .avatar_get(input)
                        .await
                        .map_err(|e| e.to_string())?
                        .map(|r| r.into_value())
                        .filter(Value::is_object)
                        .ok_or_else(|| "Avatar request failed".to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()))
        })
    }

    /// The first load (and `refreshAvatarProfile`'s data via [`actions`]).
    pub(super) fn load(&mut self, force: bool, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.load = Load::Running;
        cx.notify();
        let Some(request) = Self::fetch(&self.session, self.avatar_id.clone(), force, cx) else {
            self.fail("not signed in".into());
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |d, cx| {
                if d.generation != generation {
                    return;
                }
                match result {
                    Ok(avatar) => {
                        d.memo = s(Some(&avatar), "$memo").to_string();
                        d.avatar = Some(avatar);
                        d.read_cache();
                        d.load_owned(cx);
                        let avatar = d.avatar.as_ref();
                        crate::browse_history::record(
                            &d.session,
                            BrowseHistoryEntityKind::Avatar,
                            &d.avatar_id,
                            s(avatar, "name"),
                            history_image(avatar),
                            false,
                            cx,
                        );
                        let menu = d.favorite.clone();
                        actions::sync_favorite_menu(&menu, &d.avatar_id, d.avatar.as_ref(), cx);
                        d.load = Load::Ready;
                        d.detail.clear();
                        d.load_analysis(cx);
                    }
                    Err(e) => d.fail(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The profile read again after a change, over the shown one, which
    /// stays on a failure. While the first load runs, that one is started
    /// again.
    fn reload(&mut self, cx: &mut Context<Self>) {
        if self.load != Load::Ready {
            self.load(true, cx);
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        let Some(request) = Self::fetch(&self.session, self.avatar_id.clone(), true, cx) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |d, cx| {
                if d.generation != generation {
                    return;
                }
                if let Ok(avatar) = result {
                    d.avatar = Some(avatar);
                    d.detail.clear();
                    d.read_cache();
                    d.load_owned(cx);
                    let menu = d.favorite.clone();
                    actions::sync_favorite_menu(&menu, &d.avatar_id, d.avatar.as_ref(), cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The memo read again (the field takes it unless it is unchanged).
    fn reload_memo(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let id = self.avatar_id.clone();
        cx.spawn(async move |this, cx| {
            let memo = backend
                .call(move |h| {
                    h.local_data()
                        .memo_get_avatar(id)
                        .map(|m| m.map(|m| m.memo).unwrap_or_default())
                        .ok()
                })
                .await
                .flatten();
            let _ = this.update(cx, |d, cx| {
                if let Some(memo) = memo {
                    if let Some(map) = d.avatar.as_mut().and_then(Value::as_object_mut) {
                        map.insert("$memo".into(), json!(memo));
                    }
                    d.memo = memo;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A failed read: the seed stays when there is one.
    fn fail(&mut self, error: String) {
        if self.seed.is_some() {
            self.avatar = self.seed.clone();
            self.load = Load::Ready;
        } else {
            self.avatar = None;
            self.load = Load::Error;
        }
        self.detail = error;
    }

    /// `avatarProfileRepository.getAvatarModerations`: is this avatar blocked.
    fn load_moderations(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let id = self.avatar_id.clone();
        cx.spawn(async move |this, cx| {
            let blocked = backend
                .call_async(move |h| async move {
                    let response = h.avatars().moderations().await.ok()?;
                    let rows: Value = serde_json::from_str(&response.data).ok()?;
                    Some(rows.as_array()?.iter().any(|row| {
                        s(Some(row), "targetAvatarId") == id
                            && s(Some(row), "avatarModerationType").eq_ignore_ascii_case("block")
                    }))
                })
                .await
                .flatten()
                .unwrap_or(false);
            let _ = this.update(cx, |d, cx| {
                d.blocked = blocked;
                cx.notify();
            });
        })
        .detach();
    }

    /// `avatarProfileRepository.getAvatarGallery`, when the tab opens.
    pub(super) fn load_gallery(&mut self, cx: &mut Context<Self>) {
        if self.gallery != GalleryLoad::Idle {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.gallery = GalleryLoad::Running;
        let (id, endpoint) = (
            self.avatar_id.clone(),
            self.session.read(cx).endpoint.clone(),
        );
        cx.spawn(async move |this, cx| {
            let rows = backend
                .call_async(move |h| async move {
                    let response = h.vrchat_remote().avatar_gallery(id).await.ok()?;
                    gallery::parse_rows(&response.data)
                })
                .await
                .flatten();
            let _ = this.update(cx, |d, cx| {
                match rows {
                    Some(rows) => {
                        d.gallery_index = 0;
                        gallery::apply_rows(d, rows, &endpoint);
                    }
                    None => {
                        d.gallery_images.clear();
                        d.gallery_rows.clear();
                        d.gallery = GalleryLoad::Error;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `AvatarDialogTabbedView`'s tabs: value, label key.
    fn tabs(&self) -> Vec<(&'static str, &'static str)> {
        let mut tabs = vec![("info", "dialog.avatar.info.header")];
        if self.show_performance_tab() {
            tabs.push(("performance", "dialog.avatar.performance.header"));
        }
        tabs.push(("gallery", "dialog.avatar.info.gallery"));
        tabs.push(("json", "dialog.avatar.json.header"));
        tabs
    }

    /// `avatarJsonView`: the API's fields over `createDefaultAvatarRef`'s.
    fn json_view(&self) -> Value {
        let mut view = json!({
            "acknowledgements": "",
            "activeAssetReviewId": "",
            "assetUrl": "",
            "assetUrlObject": {},
            "attribution": null,
            "authorId": "",
            "authorName": "",
            "created_at": "",
            "description": "",
            "featured": false,
            "highestPrice": null,
            "id": "",
            "imageUrl": "",
            "listingDate": null,
            "lock": false,
            "lowestPrice": null,
            "name": "",
            "pendingUpload": false,
            "performance": {},
            "productId": null,
            "publishedListings": [],
            "releaseStatus": "private",
            "searchable": false,
            "styles": {},
            "tags": [],
            "thumbnailImageUrl": "",
            "unityPackageUrl": "",
            "unityPackageUrlObject": {},
            "unityPackages": [],
            "updated_at": "",
            "version": 0,
        });
        if let (Some(map), Some(avatar)) = (
            view.as_object_mut(),
            self.avatar.as_ref().and_then(Value::as_object),
        ) {
            for (key, value) in avatar {
                if key != "fileAnalysis" && key != "galleryImages" {
                    map.insert(key.clone(), value.clone());
                }
            }
        }
        view
    }

    fn tab_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        match self.tab.as_ref() {
            "performance" if self.show_performance_tab() => {
                performance_tab::performance_tab(self, &this, window, cx)
            }
            "gallery" => info_tab::gallery_tab(self, &this, window, cx),
            "json" => entity_dialog_tab_content("avatar-dialog-json", window, cx)
                .child(
                    EntityRawJson::new(
                        "avatar-dialog-raw-json",
                        crate::entity::json::format_json_vars(&self.json_view()),
                    )
                    .file_analysis(Some(Value::Object(self.analysis.records.clone()))),
                )
                .into_any_element(),
            _ => info_tab::info_tab(self, &this, window, cx),
        }
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        if self.avatar.is_none() {
            // `AvatarDialogEmptyState`.
            let content = if self.load == Load::Running {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(spinner("avatar-dialog-loading", cx))
                    .child(t("dialog.avatar.loading.loading_avatar_profile", cx))
                    .child(t(
                        "dialog.avatar.loading.fetching_the_current_vrchat_avatar_snapshot_for_this_dialog",
                        cx,
                    ))
                    .into_any_element()
            } else {
                let detail = if self.detail.is_empty() {
                    t(
                        "dialog.avatar.description.avatar_snapshot_unavailable_description",
                        cx,
                    )
                    .to_string()
                } else {
                    self.detail.clone()
                };
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .child(icon("person-standing", 24., p.get("muted-foreground")))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(p.get("foreground"))
                            .child(t("dialog.avatar.error.avatar_profile_unavailable", cx)),
                    )
                    .child(detail)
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
        if self.tab.as_ref() == "gallery" {
            self.load_gallery(cx);
        }
        let this = cx.entity();
        let rail = header::header(self, &this, window, cx);
        let mut tabs = EntityDialogTabs::new("avatar-dialog-tabs", self.tab.clone()).on_change({
            let this = this.clone();
            move |value, _, cx| {
                this.update(cx, |d, cx| {
                    d.tab = value.clone();
                    cx.notify();
                })
            }
        });
        for (value, key) in self.tabs() {
            tabs = tabs.tab(value, t(key, cx));
        }
        let panel = self.tab_panel(window, cx);
        entity_dialog_scaffold()
            .gap(px(12.))
            .child(EntityDialogTwoColumnLayout::new(
                "avatar-dialog-layout",
                rail,
                tabs.child(panel),
            ))
            .into_any_element()
    }
}

/// `avatarGalleryImageUrl`: the newest version's file, else the file's own URL.
fn gallery_url(file: &Value) -> String {
    if !file.is_object() {
        return String::new();
    }
    let latest = file
        .get("versions")
        .and_then(Value::as_array)
        .and_then(|v| v.last())
        .and_then(|v| v.get("file"))
        .and_then(|f| f.get("url"))
        .and_then(Value::as_str)
        .unwrap_or("");
    [
        latest,
        s(Some(file), "url"),
        s(Some(file), "fileUrl"),
        s(Some(file), "imageUrl"),
    ]
    .into_iter()
    .find(|u| !u.is_empty())
    .unwrap_or("")
    .to_string()
}

impl Render for AvatarDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.avatars_seen.changed() {
            self.reload(cx);
        }
        if self.memos_seen.changed() {
            self.reload_memo(cx);
        }
        self.body(window, cx)
    }
}
