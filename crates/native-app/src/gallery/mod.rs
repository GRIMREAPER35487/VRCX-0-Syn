//! The `tool-gallery` page (`GalleryPage.tsx`): the signed-in user's
//! gallery images, profile icons and prints, with upload, delete, the
//! profile banner and icon, print favourites and bulk actions.
//!
//! [`tiles`] holds the media tile and the virtual tile grid, and [`emoji`]
//! the emoji upload settings and animated emoji image, for the Inventory
//! page to reuse.

mod actions;
pub(crate) mod emoji;
pub(crate) mod model;
mod tabs;
pub(crate) mod tiles;
mod upload;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, AnyWindowHandle, Context, Entity, ExternalPaths, FocusHandle,
    FontWeight, KeyDownEvent, Subscription, Window,
};
use vrcx_0_application::social::PrintFavoriteState;
use vrcx_0_native_kit::components::{Badge, BadgeVariant, ToggleGroup, ToggleGroupVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::{Align, Popover};
use vrcx_0_native_kit::page::{
    page_back_button, page_body, page_header, page_scaffold, page_title, page_toolbar,
    page_toolbar_row, toolbar_actions, toolbar_menu_trigger, toolbar_refresh_button,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use self::model::{
    is_vrc_plus, Density, ListRequests, PrintFilter, Selection, Tab, DENSITY_OPTIONS,
};
use self::tiles::TileGrid;
use crate::entity::actions::navigate;
use crate::entity::table_prefs;
use crate::revisions::{self, Seen, Topic, Visit};
use crate::session::Session;

/// `STORAGE_KEYS.galleryGridDensity` as the native app stores it.
const DENSITY_KEY: &str = "VRCX_nativeGalleryGridDensity";

/// `usePrintFavoriteStore`'s warning.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FavoriteWarning {
    pub favorites: u32,
    pub max: u32,
    pub over: u32,
}

/// `usePrintFavoriteStore`: the favourite print ids, the limit and a
/// warning.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Favorites {
    pub ids: Vec<String>,
    pub max: u32,
    pub warning: Option<FavoriteWarning>,
}

impl Favorites {
    /// `hydratePrintFavorites`.
    pub(crate) fn from_state(state: PrintFavoriteState) -> Self {
        Self {
            ids: state.favorite_ids,
            max: state.max_favorites,
            warning: state.warning.map(|w| FavoriteWarning {
                favorites: w.favorites,
                max: w.max,
                over: w.over,
            }),
        }
    }
}

pub struct GalleryPage {
    session: Entity<Session>,
    focus: FocusHandle,
    window: AnyWindowHandle,
    tab: Tab,
    /// `assets`: the rows of each tab, by [`Tab::index`].
    assets: [Vec<serde_json::Value>; 3],
    /// `loadingByTab`.
    loading: [bool; 3],
    list_requests: [ListRequests; 3],
    uploading: Option<Tab>,
    /// A file is being read, or a print's note asked for.
    upload_pending: bool,
    clipboard_pasting: bool,
    /// `mutatingKey`.
    mutating: String,
    bulk_running: bool,
    bulk_progress: Option<(usize, usize)>,
    bulk_cancel: Rc<Cell<bool>>,
    density: Density,
    /// The user's appearance profile (`mediaProfile`).
    profile: Option<serde_json::Value>,
    /// The current user's banner and icon as last seen.
    current_media: [Option<String>; 2],
    /// The uploaded images changed somewhere else.
    uploads_seen: Seen,
    /// The page was opened again: VRChat or the game may have added images.
    visit: Visit,
    /// Only the newest profile and favourite reads are applied.
    profile_request: u64,
    favorites_request: u64,
    profile_loading: bool,
    profile_error: String,
    favorites: Favorites,
    favorite_mutating: String,
    filter: PrintFilter,
    selections: [Selection; 3],
    grids: [TileGrid; 3],
    /// The sign-in the lists belong to: user id and endpoint.
    target: Option<(String, String)>,
    _subscriptions: Vec<Subscription>,
}

impl GalleryPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut page = Self {
            visit: Visit::preloaded(Duration::from_secs(60)),
            profile_request: 0,
            favorites_request: 0,
            focus: cx.focus_handle(),
            window: window.window_handle(),
            tab: Tab::Gallery,
            assets: Default::default(),
            loading: [false; 3],
            list_requests: Default::default(),
            uploading: None,
            upload_pending: false,
            clipboard_pasting: false,
            mutating: String::new(),
            bulk_running: false,
            bulk_progress: None,
            bulk_cancel: Rc::new(Cell::new(false)),
            density: Density::default(),
            profile: None,
            current_media: [None, None],
            uploads_seen: Seen::new(Topic::Gallery),
            profile_loading: false,
            profile_error: String::new(),
            favorites: Favorites::default(),
            favorite_mutating: String::new(),
            filter: PrintFilter::All,
            selections: Default::default(),
            grids: [TileGrid::new(), TileGrid::new(), TileGrid::new()],
            target: None,
            _subscriptions: vec![cx.observe(&session, |page, _, cx| page.on_session(cx))],
            session,
        };
        table_prefs::read_saved_density(
            &page.session,
            DENSITY_KEY,
            cx,
            |page: &mut Self, density| page.density = density,
        );
        page.on_session(cx);
        page
    }

    /// The signed-in user and endpoint, once the session is ready.
    fn auth_target(&self, cx: &gpui::App) -> Option<(String, String)> {
        let s = self.session.read(cx);
        (s.ready() && !s.user_id.is_empty()).then(|| (s.user_id.to_string(), s.endpoint.clone()))
    }

    /// `isRuntimeAuthTarget`: the lists still belong to the sign-in.
    pub(crate) fn is_current(&self, target: &(String, String), cx: &gpui::App) -> bool {
        self.auth_target(cx).as_ref() == Some(target)
    }

    /// `isVrcPlusSupporter`.
    pub(crate) fn is_supporter(&self, cx: &gpui::App) -> bool {
        is_vrc_plus(&self.session.read(cx).current_user)
    }

    fn on_session(&mut self, cx: &mut Context<Self>) {
        let target = self.auth_target(cx);
        if target != self.target {
            self.target = target;
            self.reset_for_target(cx);
            self.current_media = [None, None];
        }
        let user = &self.session.read(cx).current_user;
        if model::follow_current_media(&mut self.current_media, user, self.profile.as_mut()) {
            cx.notify();
        }
    }

    /// Everything again, keeping the rows on screen while it loads.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.refresh_all(cx);
        self.load_favorites(cx);
    }

    /// This page changed the uploaded images and already shows it: the other
    /// screens are told.
    pub(crate) fn changed_here(&mut self, cx: &mut Context<Self>) {
        // A change of another screen not yet read must not be lost.
        let stale = self.uploads_seen.changed();
        revisions::bump(Topic::Gallery, cx);
        self.uploads_seen.mark();
        if stale {
            self.reload(cx);
        }
    }

    /// `setActiveTab`.
    pub(crate) fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            // The selection starts over with the tab (`resetToken`), except
            // while a bulk delete runs: its progress and Cancel are on the
            // selection bar.
            if self.bulk_progress.is_none() {
                self.selections[tab.index()].clear();
            }
            cx.notify();
        }
    }

    /// The print filter; the selection starts over with it.
    pub(crate) fn set_filter(&mut self, filter: PrintFilter, cx: &mut Context<Self>) {
        if self.filter != filter {
            self.filter = filter;
            self.selections[Tab::Prints.index()].clear();
            cx.notify();
        }
    }

    /// `GalleryGridDensityMenu`.
    fn density_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let density = self.density;
        let labels: Vec<_> = DENSITY_OPTIONS
            .iter()
            .map(|d| t(d.label_key(), cx))
            .collect();
        let heading = t("dialog.gallery_icons.grid_density", cx);
        Popover::new(
            "gallery-grid-density",
            toolbar_menu_trigger(
                "gallery-grid-density-trigger",
                "settings-2",
                t("common.actions.view_options", cx),
            ),
        )
        .align(Align::End)
        .width(288.)
        .content(move |_, _, cx| {
            let p = theme(cx).palette().clone();
            let page = page.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.get("foreground"))
                        .child(heading.clone()),
                )
                .child(
                    ToggleGroup::new("gallery-density", labels.clone())
                        .variant(ToggleGroupVariant::Outline)
                        .separators()
                        .selected(Some(density.index()))
                        .on_select(move |i, _, cx| {
                            if let Some(next) = DENSITY_OPTIONS.get(i) {
                                let next = *next;
                                let _ = page.update(cx, |page, cx| {
                                    table_prefs::set_density(
                                        &page.session,
                                        DENSITY_KEY,
                                        &mut page.density,
                                        next,
                                        cx,
                                    )
                                });
                            }
                        }),
                )
        })
        .into_any_element()
    }

    /// `GalleryHeader`.
    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let back = page_back_button(
            "gallery-back",
            t("nav_tooltip.tools", cx),
            |_, window, cx| navigate("tools".to_string(), window, cx),
            cx,
        );
        let mut row = page_toolbar_row().items_center().child(back).child(
            page_header()
                .min_w_0()
                .p(px(0.))
                .child(page_title(t("view.tools.pictures.gallery", cx), cx)),
        );
        if let Some(tab) = self.uploading {
            row = row.child(
                Badge::new(format!("{} {}", t("message.upload.loading", cx), tab.key()))
                    .variant(BadgeVariant::Outline),
            );
        }
        let refresh = toolbar_refresh_button(
            "gallery-refresh",
            self.loading.iter().any(|l| *l),
            self.target.is_none(),
            move |_, cx| {
                let _ = page.update(cx, |page, cx| page.refresh_all(cx));
            },
            cx,
        );
        page_toolbar()
            .child(
                row.child(div().flex_1()).child(
                    toolbar_actions()
                        .child(self.density_menu(cx))
                        .child(refresh),
                ),
            )
            .into_any_element()
    }

    /// `FileDropOverlay`: shown while files are dragged over the page.
    fn drop_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let label = t_with(
            "view.tools.file_drop.upload_to",
            &[("target", t(self.tab.title_key(), cx).to_string())],
            cx,
        );
        div()
            .invisible()
            .group_drag_over::<ExternalPaths>("gallery-page", |style| style.visible())
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(p.alpha("background", 80.))
            .child(
                div()
                    .px(px(24.))
                    .py(px(16.))
                    .rounded(px(12.))
                    .border_2()
                    .border_dashed()
                    .border_color(p.get("primary"))
                    .bg(p.get("popover"))
                    .text_size(px(text::BASE))
                    .font_weight(FontWeight::MEDIUM)
                    .child(label),
            )
            .into_any_element()
    }
}

impl Render for GalleryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // `?tab=` (`navigate_with("tool-gallery", ..)`), read once.
        if let Some(params) = crate::route_params::take("tool-gallery", cx) {
            let tab = Tab::sanitize(params.get("tab").map(String::as_str).unwrap_or_default());
            self.set_tab(tab, cx);
        }
        let reopened = self.visit.reopened() && !self.loading.iter().any(|l| *l);
        if self.uploads_seen.changed() || reopened {
            self.reload(cx);
        }
        let header = self.header(cx);
        let tabs = self.tabs_section(window, cx);
        let overlay = self.drop_overlay(cx);
        let enabled = self.upload_enabled() && !self.clipboard_pasting;
        div()
            .id("gallery-page")
            .group("gallery-page")
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|page, _, window, cx| window.focus(&page.focus, cx)),
            )
            .on_key_down(cx.listener(move |page, event: &KeyDownEvent, _, cx| {
                let key = event.keystroke.key.as_str();
                // `useClearSelectionOnEscape`.
                if key == "escape" {
                    let tab = page.tab;
                    if page.selections[tab.index()].has_selection() {
                        page.selections[tab.index()].clear();
                        cx.notify();
                    }
                // `useImagePasteShortcut`.
                } else if key == "v" && event.keystroke.modifiers.control && enabled {
                    let tab = page.tab;
                    page.paste_upload(tab, cx);
                }
            }))
            .on_drop(cx.listener(|page, paths: &ExternalPaths, _, cx| {
                page.drop_upload(paths.paths().to_vec(), cx);
            }))
            .child(
                page_scaffold(false)
                    .child(header)
                    .child(page_body().child(tabs)),
            )
            .child(overlay)
    }
}
