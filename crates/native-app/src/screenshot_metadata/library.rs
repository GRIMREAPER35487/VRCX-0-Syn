//! `useScreenshotGalleryController`, `useScreenshotFavorites`,
//! `useScreenshotSearchFacets`, `useScreenshotPeopleSections` and
//! `useScreenshotBrowseImages`: the library scan, the folder tree and its
//! images, the favorites, the people and world facets.

use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use gpui::{Context, Window};
use vrcx_0_contracts::friend_log::FriendLogHistoryQueryInput;
use vrcx_0_core::screenshots::{ScreenshotFilter, ScreenshotLibraryImage};
use vrcx_0_native_kit::i18n::{t, t_with};

use super::gallery::{albums_changed, AlbumSection};
use super::values::{
    self, resolve_gallery_folder, sort_grid_images, FAVORITES_FOLDER, TIMELINE_FOLDER,
};
use super::ScreenshotMetadataPage;
use crate::entity::modal::{confirm, Confirm};

/// `FACET_LIMIT`.
const FACET_LIMIT: i64 = 5000;

/// The backend error, or the generic gallery load failure text when empty.
fn gallery_load_error(error: String, cx: &gpui::App) -> String {
    if error.trim().is_empty() {
        t("dialog.screenshot_metadata.gallery_load_failed", cx).to_string()
    } else {
        error
    }
}

impl ScreenshotMetadataPage {
    // ------------------------------------------------------------ Scan

    /// The first scan status (`getCurrentScreenshotLibraryScanStatus`): a
    /// running scan is followed, otherwise a normal scan starts.
    pub(super) fn init_gallery(&mut self, cx: &mut Context<Self>) {
        // Loading until the first tree read ends, so the empty state does not
        // show while the scan starts.
        self.tree_loading = true;
        self.run(
            cx,
            |h| h.screenshots().scan_status(),
            |page, status, cx| {
                if status.running {
                    page.scan_status = Some(status);
                    page.load_tree(false, cx);
                    page.follow_scan(cx);
                } else {
                    page.refresh_gallery(false, cx);
                }
            },
        );
    }

    /// `refreshGallery`: starts a scan (`force` rescans everything).
    pub(super) fn refresh_gallery(&mut self, force: bool, cx: &mut Context<Self>) {
        self.scan_error.clear();
        self.tree_error.clear();
        self.images_error.clear();
        // A refresh tries the failed thumbnails again.
        self.thumbs
            .retain(|_, thumb| !matches!(thumb, super::Thumb::Failed));
        self.run(
            cx,
            move |h| h.start_screenshot_library_scan(force),
            move |page, status, cx| {
                let running = status.running;
                page.scan_status = Some(status);
                page.load_tree(force, cx);
                if running {
                    page.follow_scan(cx);
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    /// Polls the scan until it ends (`subscribeScreenshotLibraryScanStatus`),
    /// then reads the tree again and the facets and favorites.
    pub(super) fn follow_scan(&mut self, cx: &mut Context<Self>) {
        if self.scan_task.is_some() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.scan_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                let Some(status) = backend.call(|h| h.screenshots().scan_status()).await else {
                    break;
                };
                let running = status.running;
                let alive = this
                    .update(cx, |page, cx| {
                        page.scan_error = status.error.clone().unwrap_or_default();
                        page.scan_status = Some(status);
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    return;
                }
                if !running {
                    break;
                }
            }
            let _ = this.update(cx, |page, cx| {
                page.scan_task = None;
                page.load_tree(true, cx);
                page.reload_favorites(cx);
                page.load_facets(cx);
                // `lastScanAt` changed: the folders' state again.
                page.reload_external_directories(cx);
                let found = page
                    .scan_status
                    .as_ref()
                    .is_some_and(|s| s.changed > 0 || s.deleted > 0);
                if found {
                    // The open search may match the new photos.
                    let scope = page.scope.clone();
                    page.run_search_with(scope, true, cx);
                    page.changed_here(cx);
                }
            });
        }));
    }

    // ------------------------------------------------------------ Tree

    /// `loadGalleryTree`.
    pub(super) fn load_tree(&mut self, prefer_populated: bool, cx: &mut Context<Self>) {
        self.tree_loading = true;
        self.run(
            cx,
            |h| h.screenshots().folder_tree().map_err(|e| e.to_string()),
            move |page, result, cx| {
                page.tree_loading = false;
                match result {
                    Ok(tree) => {
                        page.tree_error.clear();
                        let current = page.selected_folder.clone();
                        let stored = page.stored_folder.clone();
                        let preferred: Vec<&str> = if prefer_populated {
                            vec![current.as_str(), stored.as_str()]
                        } else {
                            vec!["", current.as_str(), stored.as_str()]
                        };
                        let folder = resolve_gallery_folder(Some(&tree), &preferred);
                        page.folder_tree = Some(tree);
                        page.revision += 1;
                        page.set_selected_folder(folder, cx);
                        page.load_facets(cx);
                    }
                    Err(error) => {
                        let message = gallery_load_error(error, cx);
                        page.tree_error = message.clone();
                        Self::error_toast(message, cx);
                    }
                }
                cx.notify();
            },
        );
    }

    /// `selectGalleryFolder` without the user's click: stores the folder and
    /// loads its images.
    fn set_selected_folder(&mut self, folder: String, cx: &mut Context<Self>) {
        let changed = folder != self.selected_folder;
        self.selected_folder = folder.clone();
        if changed {
            self.browse_sel.clear();
            self.persist_scroll_positions(cx);
            let top = self.saved_scroll_top(&folder);
            self.gallery_grid.reset();
            self.gallery_grid.restore = (top > 0.).then_some(top);
        }
        if !folder.is_empty() && folder != self.stored_folder {
            self.stored_folder = folder.clone();
            self.save_config(vec![(super::FOLDER_KEY, folder)], cx);
        }
        self.load_images(cx);
        self.rebuild_browse();
    }

    /// `selectGalleryFolder`.
    pub(super) fn select_folder(&mut self, folder: &str, cx: &mut Context<Self>) {
        if folder == values::PEOPLE_FOLDER {
            // Opening the album reads the former friends again.
            self.unfriended_key = None;
        }
        if folder == self.selected_folder {
            return;
        }
        self.set_selected_folder(folder.to_string(), cx);
        cx.notify();
    }

    /// The images of the selected folder (`loadGalleryFolderImages`).
    fn load_images(&mut self, cx: &mut Context<Self>) {
        let folder = self.selected_folder.clone();
        if folder.is_empty() || (values::is_virtual_folder(&folder) && folder != TIMELINE_FOLDER) {
            self.images_request += 1;
            self.images_key.clear();
            self.gallery_images.clear();
            self.gallery_images_folder.clear();
            self.images_loading = false;
            return;
        }
        let key = format!("{}:{folder}", self.revision);
        if self.images_key == key {
            return;
        }
        self.images_key = key;
        self.images_request += 1;
        let request = self.images_request;
        self.images_loading = true;
        let requested = folder.clone();
        self.run(
            cx,
            move |h| {
                if folder == TIMELINE_FOLDER {
                    h.screenshots()
                        .query(&ScreenshotFilter::default(), None)
                        .map(|r| r.images)
                        .map_err(|e| e.to_string())
                } else {
                    h.screenshots()
                        .folder_images(&folder)
                        .map_err(|e| e.to_string())
                }
            },
            move |page, result, cx| {
                if page.images_request != request {
                    return;
                }
                page.images_loading = false;
                match result {
                    Ok(images) => {
                        page.images_error.clear();
                        page.gallery_images = images;
                    }
                    Err(error) => {
                        page.images_key.clear();
                        let message = gallery_load_error(error, cx);
                        page.images_error = message.clone();
                        // A failed reload of the same folder keeps its images.
                        if page.gallery_images_folder != requested {
                            page.gallery_images.clear();
                        }
                        Self::error_toast(message, cx);
                    }
                }
                page.gallery_images_folder = requested;
                page.rebuild_browse();
                page.sync_viewer(cx);
                cx.notify();
            },
        );
    }

    /// `removeGalleryImages`.
    pub(super) fn remove_gallery_images(&mut self, paths: &[String]) {
        let gone: HashSet<&String> = paths.iter().collect();
        self.gallery_images.retain(|i| !gone.contains(&i.path));
        self.rebuild_browse();
    }

    /// `useScreenshotBrowseImages`: the open list in the chosen order.
    pub(super) fn rebuild_browse(&mut self) {
        let source: &[ScreenshotLibraryImage] = if self.selected_folder == FAVORITES_FOLDER {
            &self.favorite_images
        } else if self.gallery_images_folder == self.selected_folder {
            &self.gallery_images
        } else {
            &[]
        };
        let sorted = sort_grid_images(source, self.gallery_sort);
        let paths: Vec<String> = sorted.iter().map(|i| i.path.clone()).collect();
        // `useScreenshotBrowseSelection`: only visible paths stay selected.
        if self.browse_sel.has() {
            let visible: HashSet<&String> = paths.iter().collect();
            let stale: Vec<String> = self
                .browse_sel
                .paths
                .iter()
                .filter(|p| !visible.contains(p))
                .cloned()
                .collect();
            if !stale.is_empty() {
                self.browse_sel.remove(&stale);
            }
        }
        self.browse_images = Rc::new(sorted);
        self.browse_paths = Rc::new(paths);
        self.gallery_grid.invalidate();
    }

    // ------------------------------------------------------------ Favorites

    /// `reloadFavorites`.
    pub(super) fn reload_favorites(&mut self, cx: &mut Context<Self>) {
        self.favorites_loading = true;
        self.run(
            cx,
            |h| h.screenshots().favorites().map_err(|e| e.to_string()),
            |page, result, cx| {
                page.favorites_loading = false;
                match result {
                    Ok(favorites) => {
                        page.favorite_images = favorites.images;
                        page.favorite_paths = Rc::new(favorites.paths.into_iter().collect());
                        page.favorites_missing = favorites.missing_count;
                        page.rebuild_browse();
                        page.sync_viewer(cx);
                    }
                    Err(error) => Self::error_toast(error, cx),
                }
                cx.notify();
            },
        );
    }

    /// `forgetFavoritePaths`.
    pub(super) fn forget_favorite_paths(&mut self, paths: &[String]) {
        let gone: HashSet<&String> = paths.iter().collect();
        self.favorite_images.retain(|i| !gone.contains(&i.path));
        self.favorite_paths = Rc::new(
            self.favorite_paths
                .iter()
                .filter(|p| !gone.contains(p))
                .cloned()
                .collect(),
        );
        self.rebuild_browse();
    }

    /// `setFavorite`.
    pub(super) fn set_favorite(&mut self, path: &str, favorite: bool, cx: &mut Context<Self>) {
        let path = path.to_string();
        let target = path.clone();
        self.run(
            cx,
            move |h| {
                h.screenshots()
                    .set_favorite(&target, favorite)
                    .map_err(|e| e.to_string())
            },
            move |page, result, cx| {
                match result {
                    Ok(()) => {
                        if favorite {
                            page.reload_favorites(cx);
                        } else {
                            page.forget_favorite_paths(&[path]);
                            page.sync_viewer(cx);
                        }
                        page.changed_here(cx);
                    }
                    Err(error) => Self::error_toast(error, cx),
                }
                cx.notify();
            },
        );
    }

    /// `confirmForgetMissingFavorites`.
    pub(super) fn confirm_forget_missing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.favorites_missing;
        let options = Confirm {
            details: String::new(),
            title: t(
                "dialog.screenshot_metadata.forget_missing_favorites_confirm_title",
                cx,
            )
            .to_string(),
            description: t_with(
                "dialog.screenshot_metadata.forget_missing_favorites_confirm_description",
                &[("count", count.to_string())],
                cx,
            )
            .to_string(),
            confirm_text: t("dialog.screenshot_metadata.forget_missing_favorites", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                let _ = page.update(cx, |page, cx| {
                    page.run(
                        cx,
                        |h| {
                            h.screenshots()
                                .forget_missing_favorites()
                                .map_err(|e| e.to_string())
                        },
                        |page, result, cx| {
                            match result {
                                Ok(_) => {
                                    page.reload_favorites(cx);
                                    page.changed_here(cx);
                                }
                                Err(error) => Self::error_toast(error, cx),
                            }
                            cx.notify();
                        },
                    );
                });
            },
            window,
            cx,
        );
    }

    // ------------------------------------------------------------ Facets

    /// `useScreenshotSearchFacets`.
    pub(super) fn load_facets(&mut self, cx: &mut Context<Self>) {
        self.run(
            cx,
            |h| {
                let filter = ScreenshotFilter::default();
                let people = h.screenshots().people(&filter, FACET_LIMIT);
                let worlds = h.screenshots().worlds(&filter, FACET_LIMIT);
                (people.ok(), worlds.ok())
            },
            |page, (people, worlds), cx| {
                if let Some(people) = people {
                    page.people_facets = people;
                }
                if let Some(worlds) = worlds {
                    page.world_facets = worlds;
                }
                // The search box's choices follow.
                page.combo_synced = (usize::MAX, usize::MAX);
                albums_changed();
                cx.notify();
            },
        );
    }

    /// The Unfriend rows of the friend log (`useScreenshotPeopleSections`).
    /// Read again for another account, when the friends changed and when
    /// friend log rows were deleted.
    pub(super) fn load_unfriended(&mut self, cx: &mut Context<Self>) {
        let (user, friends) = {
            let session = self.session.read(cx);
            (session.user_id.to_string(), session.roster.friends.len())
        };
        let key = (user.clone(), friends);
        let log_changed = self.friend_log_seen.changed();
        if user.is_empty() || (!log_changed && self.unfriended_key.as_ref() == Some(&key)) {
            return;
        }
        self.unfriended_key = Some(key);
        self.unfriended_request += 1;
        let request = self.unfriended_request;
        let owner = user.clone();
        self.run(
            cx,
            move |h| {
                h.local_data()
                    .friend_log_history_query(FriendLogHistoryQueryInput {
                        user_id: user,
                        types: vec!["Unfriend".to_string()],
                        ..Default::default()
                    })
                    .unwrap_or_default()
            },
            move |page, rows, cx| {
                if page.unfriended_request != request {
                    return;
                }
                page.unfriended = rows.into_iter().map(|r| r.user_id).collect();
                page.unfriended_owner = owner;
                albums_changed();
                cx.notify();
            },
        );
    }

    /// `useScreenshotPeopleSections`: friends, former friends and others, as
    /// indices into `people_facets`.
    pub(super) fn people_sections(&self, cx: &gpui::App) -> Vec<AlbumSection> {
        let session = self.session.read(cx);
        // Never another account's former friends.
        let none = HashSet::new();
        let unfriended = if self.unfriended_owner.as_str() == session.user_id.as_ref() {
            &self.unfriended
        } else {
            &none
        };
        let [friend, former, others] = values::group_people(
            &self.people_facets,
            session.user_id.as_ref(),
            |id| session.roster.friends.contains_key(id),
            unfriended,
        );
        [
            ("dialog.screenshot_metadata.people_section_friends", friend),
            (
                "dialog.screenshot_metadata.people_section_former_friends",
                former,
            ),
            ("dialog.screenshot_metadata.people_section_others", others),
        ]
        .into_iter()
        .filter(|(_, items)| !items.is_empty())
        .map(|(key, items)| AlbumSection {
            label: t(key, cx),
            items,
        })
        .collect()
    }
}

impl ScreenshotMetadataPage {
    /// `galleryScrollPositionsRef.current.get(folder) || 0`.
    fn saved_scroll_top(&self, folder: &str) -> f32 {
        self.scroll_positions
            .iter()
            .find(|(path, _)| path == folder)
            .map(|(_, top)| *top as f32)
            .unwrap_or(0.)
    }

    /// `updateGalleryScrollPosition`: remembers the gallery's scroll top for
    /// the folder and saves it after the delay.
    pub(super) fn update_scroll_position(
        &mut self,
        folder: &str,
        scroll_top: f32,
        cx: &mut Context<Self>,
    ) {
        if folder.is_empty() {
            return;
        }
        let top = values::normalize_scroll_top(f64::from(scroll_top)) as f64;
        if let Some(last) = self.scroll_positions.last() {
            if last.0 == folder && last.1 == top {
                return;
            }
        }
        self.scroll_positions.retain(|(path, _)| path != folder);
        self.scroll_positions.push((folder.to_string(), top));
        self.scroll_save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(super::SCROLL_SAVE_DELAY_MS))
                .await;
            let _ = this.update(cx, |page, cx| page.persist_scroll_positions(cx));
        }));
    }

    /// `persistGalleryScrollPositions`.
    pub(super) fn persist_scroll_positions(&mut self, cx: &mut Context<Self>) {
        self.scroll_save_task = None;
        if self.scroll_positions.is_empty() {
            return;
        }
        let json = values::serialize_scroll_positions(&self.scroll_positions).to_string();
        self.save_config(vec![(super::SCROLL_KEY, json)], cx);
    }
}
