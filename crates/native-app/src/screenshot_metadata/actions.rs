//! The page's own logic (`ScreenshotMetadataPage.tsx`, the
//! `useScreenshot*` hooks): the search, loading and navigating the viewer,
//! and the screenshot actions (favorite, copy, show in folder, delete,
//! upload, bulk delete, ZIP export).

use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{App, Context, Entity, ListOffset, Window};
use serde_json::Value;
use vrcx_0_core::screenshots::{ScreenshotExportProgress, ScreenshotLibraryImage};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::{ToastKind, ToastOptions, Toaster};

use super::grid::GridKind;
use super::values::{
    export_toast_view, filter_from_scope, has_search, is_virtual_folder, library_image_search_row,
    normalize_metadata, path_after_delete, sort_search_rows, ExportToastView, GridSort, NavTarget,
    SearchScope,
};
use super::{ScreenshotMetadataPage, ViewMode};
use crate::dialogs::screenshot_share::{copy_saved_print, open_print};
use crate::entity::actions::{toast, EntityActions};
use crate::entity::json::response_json;
use crate::entity::modal::{confirm, Confirm};
use crate::revisions::{self, Topic};

/// `useScreenshotBulkDelete`'s upload limit counterpart: files over this
/// many bytes are not uploaded.
const MAX_UPLOAD_BYTES: i64 = 10_000_000;
const INVALID_FILE: &str = "\u{0}invalid-file";
/// `SCREENSHOT_EXPORT_TOAST_ID`.
const EXPORT_TOAST_KEY: &str = "screenshot-export-progress";
/// How often the runtime's `screenshotExportProgress` event is read.
const EXPORT_POLL: Duration = Duration::from_millis(150);

fn export_toaster(cx: &App) -> Option<Entity<Toaster>> {
    cx.try_global::<EntityActions>()
        .and_then(|actions| actions.toaster.clone())
}

/// `startScreenshotExportProgressToast().update`: one loading toast, updated
/// in place by its id, with a progress bar (or a spinner once the archive is
/// being finalized) and a cancel action.
fn show_export_progress(
    progress: &ScreenshotExportProgress,
    finalizing_for: Duration,
    backend: &Option<crate::backend::Backend>,
    cx: &mut App,
) {
    let Some(toaster) = export_toaster(cx) else {
        return;
    };
    let view = export_toast_view(progress, finalizing_for.as_millis() as u64);
    let cancel = t("common.actions.cancel", cx);
    let options = match view {
        ExportToastView::Spinner { .. } => ToastOptions::new(
            ToastKind::Loading,
            t("dialog.screenshot_metadata.export_finalizing", cx),
        )
        .spinner(),
        ExportToastView::Progress {
            percent,
            written_files,
        } => ToastOptions::new(
            ToastKind::Loading,
            t_with(
                "dialog.screenshot_metadata.exporting_progress",
                &[
                    ("done", written_files.to_string()),
                    ("total", progress.total_files.to_string()),
                ],
                cx,
            ),
        )
        .progress(percent as f32),
    };
    let backend = backend.clone();
    let options = options
        .key(EXPORT_TOAST_KEY)
        .timeout(None)
        .action(cancel, move |_, cx| {
            // `appCancelScreenshotExport`.
            if let Some(backend) = backend.clone() {
                cx.spawn(async move |_| {
                    backend
                        .call(|h| h.screenshots().request_export_cancel())
                        .await;
                })
                .detach();
            }
        });
    toaster.update(cx, |toaster, cx| {
        toaster.show(options, cx);
    });
}

fn close_export_progress(cx: &mut App) {
    if let Some(toaster) = export_toaster(cx) {
        toaster.update(cx, |toaster, cx| toaster.dismiss_key(EXPORT_TOAST_KEY, cx));
    }
}

/// The error text, or `fallback()` when it is blank.
pub(super) fn error_or(error: String, fallback: impl FnOnce() -> String) -> String {
    if error.trim().is_empty() {
        fallback()
    } else {
        error
    }
}

fn destructive(
    title: String,
    description: String,
    confirm_text: String,
    cx: &gpui::App,
) -> Confirm {
    Confirm {
        details: String::new(),
        title,
        description,
        confirm_text,
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: true,
    }
}

impl ScreenshotMetadataPage {
    // ------------------------------------------------------------ Search

    /// `runSearch`.
    pub(super) fn run_search(&mut self, scope: SearchScope, cx: &mut Context<Self>) {
        self.run_search_with(scope, false, cx);
    }

    /// `runSearch(scope, { keepView })`: `keep_view` refreshes the results
    /// without switching to them or leaving the viewer.
    pub(super) fn run_search_with(
        &mut self,
        scope: SearchScope,
        keep_view: bool,
        cx: &mut Context<Self>,
    ) {
        if !has_search(&scope) {
            if keep_view {
                return;
            }
            self.search_request += 1;
            self.search_loading = false;
            self.reset_search_results(false);
            if let Some(path) = self.current_path() {
                self.load_screenshot(&path, cx);
            }
            cx.notify();
            return;
        }
        self.search_request += 1;
        let request = self.search_request;
        // A refresh that takes over a search still loading answers for it:
        // its results are new ones.
        let fresh = !keep_view || self.search_loading;
        if fresh {
            self.search_loading = true;
        }
        if !keep_view {
            self.view_mode = ViewMode::Results;
        }
        let filter = filter_from_scope(&scope);
        self.run(
            cx,
            move |h| {
                h.screenshots()
                    .query(&filter, None)
                    .map_err(|e| e.to_string())
            },
            move |page, result, cx| {
                if page.search_request != request {
                    return;
                }
                page.search_loading = false;
                match result {
                    Ok(found) => {
                        page.search_rows = found
                            .images
                            .iter()
                            .map(|image| library_image_search_row(image, &scope))
                            .collect();
                        page.search_images = found.images;
                        page.without_people = found.without_people;
                        if !keep_view {
                            page.metadata_error.clear();
                            page.selected_path.clear();
                        }
                    }
                    Err(error) => {
                        page.search_rows.clear();
                        page.search_images.clear();
                        page.without_people = 0;
                        page.metadata_error = error.clone();
                        Self::error_toast(error, cx);
                    }
                }
                if !fresh {
                    // The same results again: the selection keeps what is
                    // still there and the list its scroll.
                    let kept: HashSet<&str> =
                        page.search_images.iter().map(|i| i.path.as_str()).collect();
                    let gone: Vec<String> = page
                        .search_sel
                        .paths
                        .iter()
                        .filter(|p| !kept.contains(p.as_str()))
                        .cloned()
                        .collect();
                    page.search_sel.remove(&gone);
                    page.rebuild_search();
                    page.sync_viewer(cx);
                } else {
                    page.search_sel.clear();
                    page.rebuild_search();
                    page.reset_results_scroll();
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    /// `updateSearchScope`.
    pub(super) fn update_scope(
        &mut self,
        patch: impl FnOnce(&mut SearchScope),
        cx: &mut Context<Self>,
    ) {
        patch(&mut self.scope);
        let scope = self.scope.clone();
        self.run_search(scope, cx);
    }

    /// `resetSearchResults`: back to the viewer or the gallery.
    pub(super) fn reset_search_results(&mut self, clear_query: bool) {
        // The search box must drop its old text too (`sync_combo`).
        self.combo_text_stale |= clear_query;
        self.search_rows.clear();
        self.search_images.clear();
        self.without_people = 0;
        self.view_mode = ViewMode::Detail;
        self.search_sel.clear();
        self.rebuild_search();
        if clear_query {
            self.scope = SearchScope::default();
            self.draft.clear();
        }
    }

    /// `sortedSearchRows`, `sortedSearchImages` and the navigation paths.
    pub(super) fn rebuild_search(&mut self) {
        let rows = sort_search_rows(&self.search_rows, &self.search_sort);
        let by_path: std::collections::HashMap<&str, &ScreenshotLibraryImage> = self
            .search_images
            .iter()
            .map(|i| (i.path.as_str(), i))
            .collect();
        let images: Vec<ScreenshotLibraryImage> = rows
            .iter()
            .filter_map(|r| by_path.get(r.file_path.as_str()).map(|i| (*i).clone()))
            .collect();
        self.search_paths = Rc::new(rows.iter().map(|r| r.file_path.clone()).collect());
        self.sorted_rows = Rc::new(rows);
        self.sorted_images = Rc::new(images);
        self.results_grid.invalidate();
        self.results_list_key.clear();
    }

    /// `removeSearchPaths`.
    pub(super) fn remove_search_paths(&mut self, paths: &[String]) {
        let gone: HashSet<&String> = paths.iter().collect();
        self.search_rows.retain(|r| !gone.contains(&r.file_path));
        self.search_images.retain(|i| !gone.contains(&i.path));
        self.search_sel.remove(paths);
        self.rebuild_search();
    }

    /// New results or another order start at the top.
    fn reset_results_scroll(&mut self) {
        self.results_grid.reset();
        self.results_list.scroll_to(ListOffset::default());
    }

    /// `toggleSearchSort`.
    pub(super) fn toggle_search_sort(&mut self, key: &str, cx: &mut Context<Self>) {
        self.search_sort = self.search_sort.toggled(key);
        self.rebuild_search();
        self.reset_results_scroll();
        cx.notify();
    }

    // ------------------------------------------------------------ Viewer

    /// The file path of the shown screenshot.
    fn current_path(&self) -> Option<String> {
        self.metadata.as_ref().map(|m| m.file_path.clone())
    }

    pub(super) fn has_selection(&self, kind: GridKind) -> bool {
        match kind {
            GridKind::Gallery => self.browse_sel.has(),
            GridKind::Results => self.search_sel.has(),
        }
    }

    /// A card was clicked: `onOpenImage` or `openSearchResultPath`.
    pub(super) fn open_from_grid(
        &mut self,
        kind: GridKind,
        path: &str,
        _paths: &[String],
        cx: &mut Context<Self>,
    ) {
        match kind {
            GridKind::Results => self.open_search_result(path, cx),
            GridKind::Gallery => {
                self.reset_search_results(false);
                self.focus_page = true;
                self.open_detail_path(path, true, cx);
            }
        }
    }

    /// `openSearchResultPath`.
    pub(super) fn open_search_result(&mut self, path: &str, cx: &mut Context<Self>) {
        self.selected_path = path.to_string();
        self.view_mode = ViewMode::Detail;
        self.focus_page = true;
        self.open_detail_path(path, true, cx);
    }

    /// `openDetailPath`.
    pub(super) fn open_detail_path(
        &mut self,
        path: &str,
        clear_preview: bool,
        cx: &mut Context<Self>,
    ) {
        if path.is_empty() {
            return;
        }
        if clear_preview {
            self.metadata_request += 1;
            self.metadata = None;
            self.metadata_error.clear();
        }
        self.route_path = path.to_string();
        self.view_mode = ViewMode::Detail;
        self.load_screenshot(path, cx);
        cx.notify();
    }

    /// `loadScreenshot`: the metadata, then the extra data.
    pub(super) fn load_screenshot(&mut self, path: &str, cx: &mut Context<Self>) {
        if path.is_empty() {
            return;
        }
        self.metadata_request += 1;
        let request = self.metadata_request;
        self.metadata_loading = true;
        self.metadata_error.clear();
        let path = path.to_string();
        self.run(
            cx,
            move |h| -> Result<(Value, Value), String> {
                let shots = h.screenshots();
                shots
                    .ensure_read_allowed(&path)
                    .map_err(|e| e.to_string())?;
                let raw = shots.metadata_json(&path).map_err(|e| e.to_string())?;
                let raw: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                let source = raw
                    .get("sourceFile")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if source.is_empty() {
                    return Err(INVALID_FILE.to_string());
                }
                let extra = shots.extra_data(&source, true).map_err(|e| e.to_string())?;
                let extra: Value = serde_json::from_str(&extra).unwrap_or(Value::Null);
                Ok((raw, extra))
            },
            move |page, result, cx| {
                if page.metadata_request != request {
                    return;
                }
                page.metadata_loading = false;
                match result {
                    Ok((raw, extra)) => {
                        let metadata = normalize_metadata(&raw, &extra);
                        page.metadata_error = raw
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        page.selected_path = metadata.file_path.clone();
                        page.gallery_grid.reveal = Some(metadata.file_path.clone());
                        page.metadata = Some(metadata);
                        page.sync_viewer(cx);
                    }
                    Err(error) => {
                        page.metadata = None;
                        let message = if error == INVALID_FILE {
                            t("dialog.screenshot_metadata.invalid_file", cx).to_string()
                        } else {
                            error
                        };
                        page.metadata_error = message.clone();
                        // The picture is gone or unreadable.
                        page.close_viewer(cx);
                        Self::error_toast(message, cx);
                    }
                }
                cx.notify();
            },
        );
    }

    /// `useScreenshotMetadataNavigation`'s targets.
    fn nav_targets(&self) -> (Option<NavTarget>, Option<NavTarget>) {
        super::values::navigation_targets(
            &self.browse_paths,
            !is_virtual_folder(&self.selected_folder),
            self.metadata.as_ref(),
            self.gallery_sort == GridSort::CapturedDesc,
            &self.search_paths,
            &self.selected_path,
        )
    }

    pub(super) fn can_navigate(&self, prev: bool) -> bool {
        let (p, n) = self.nav_targets();
        if prev {
            p.is_some()
        } else {
            n.is_some()
        }
    }

    /// The previous or next screenshot (`navigatePrev` / `navigateNext`).
    pub(super) fn navigate(&mut self, prev: bool, cx: &mut Context<Self>) {
        let (p, n) = self.nav_targets();
        let target = if prev { p } else { n };
        let Some(target) = target else {
            return;
        };
        self.go_to(&target, cx);
    }

    fn go_to(&mut self, target: &NavTarget, cx: &mut Context<Self>) {
        self.selected_path = target.path.clone();
        if !target.folder_path.is_empty() && target.folder_path != self.selected_folder {
            self.select_folder(&target.folder_path.clone(), cx);
        }
        self.open_detail_path(&target.path, false, cx);
    }

    /// `selectDetailPath` (the filmstrip).
    pub(super) fn select_detail_path(&mut self, path: &str, cx: &mut Context<Self>) {
        self.selected_path = path.to_string();
        self.open_detail_path(path, false, cx);
    }

    pub(super) fn is_search_navigation(&self) -> bool {
        self.search_paths.contains(&self.selected_path)
    }

    /// `backFromDetail`.
    pub(super) fn back_from_detail(&mut self, cx: &mut Context<Self>) {
        if self.is_search_navigation() && !self.search_rows.is_empty() {
            self.view_mode = ViewMode::Results;
        } else {
            self.open_gallery_route();
        }
        cx.notify();
    }

    /// `openGalleryRoute`.
    pub(super) fn open_gallery_route(&mut self) {
        self.gallery_grid.reveal =
            (!self.selected_path.is_empty()).then(|| self.selected_path.clone());
        self.route_path.clear();
    }

    pub(super) fn toggle_details(&mut self, cx: &mut Context<Self>) {
        self.details_visible = !self.details_visible;
        self.save_config(
            vec![(super::DETAILS_VISIBLE_KEY, self.details_visible.to_string())],
            cx,
        );
        cx.notify();
    }

    /// `isFullscreenOpen`: the fullscreen viewer on the shown screenshot,
    /// with the thumbnail as its placeholder and previous / next buttons
    /// (`FullscreenImageViewer` with `navigation`). Space toggles it.
    pub(super) fn open_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.viewer_open(cx) {
            crate::dialogs::image_viewer::close(window, cx);
            self.viewer = None;
            return;
        }
        let Some((content, navigation)) = self.viewer_props(cx) else {
            return;
        };
        let viewer = crate::dialogs::image_viewer::open_with(content, Some(navigation), window, cx);
        self.viewer = Some(viewer.downgrade());
    }

    fn viewer_open(&self, cx: &App) -> bool {
        self.viewer.is_some() && crate::dialogs::image_viewer::is_open(cx)
    }

    /// The viewer's props for the shown screenshot: the file, its
    /// thumbnail as the placeholder, and the navigation to its neighbours.
    fn viewer_props(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<(
        crate::dialogs::image_viewer::Content,
        crate::dialogs::image_viewer::Navigation,
    )> {
        let m = self.metadata.as_ref()?;
        let placeholder = match self.thumb(&m.file_path) {
            Some(super::Thumb::Ready(path)) => path.clone(),
            _ => String::new(),
        };
        let content = crate::dialogs::image_viewer::Content {
            url: m.file_path.clone(),
            placeholder,
            file_name: m.file_name.clone(),
            source_path: m.file_path.clone(),
        };
        let page = cx.weak_entity();
        let (prev_page, next_page, key_page) = (page.clone(), page.clone(), page);
        let navigation = crate::dialogs::image_viewer::Navigation {
            can_prev: self.can_navigate(true),
            can_next: self.can_navigate(false),
            on_prev: Rc::new(move |_, cx| {
                let _ = prev_page.update(cx, |page, cx| page.navigate(true, cx));
            }),
            on_next: Rc::new(move |_, cx| {
                let _ = next_page.update(cx, |page, cx| page.navigate(false, cx));
            }),
            close_on_space: true,
            // `handleViewerShortcut` keeps firing under the viewer
            // (`hasOpenDialogOutside` ignores the viewer itself).
            on_key: Some(Rc::new(move |event, window, cx| {
                key_page
                    .update(cx, |page, cx| page.viewer_key(event, window, cx))
                    .unwrap_or(false)
            })),
        };
        Some((content, navigation))
    }

    /// Shows the screenshot that just loaded in the open fullscreen viewer
    /// (`url` and `navigation` follow the page's state).
    pub(super) fn sync_viewer(&mut self, cx: &mut Context<Self>) {
        let Some(viewer) = self.viewer.clone() else {
            return;
        };
        let Some(viewer) = viewer.upgrade() else {
            self.viewer = None;
            return;
        };
        let Some((content, navigation)) = self.viewer_props(cx) else {
            return;
        };
        viewer.update(cx, |viewer, cx| {
            viewer.set_content(content, Some(navigation), cx)
        });
    }

    /// Closes the open fullscreen viewer: its picture is gone.
    fn close_viewer(&mut self, cx: &mut Context<Self>) {
        if let Some(viewer) = self.viewer.take().and_then(|v| v.upgrade()) {
            viewer.update(cx, |viewer, cx| viewer.dismiss(cx));
        }
    }

    /// `useFileDropTarget`'s `onDrop`: the first dropped file opens in the
    /// viewer (a virtual folder follows the file to its own folder).
    pub(super) fn drop_files(&mut self, paths: &[std::path::PathBuf], cx: &mut Context<Self>) {
        self.reset_search_results(true);
        let Some(path) = paths.first().map(|p| p.to_string_lossy().to_string()) else {
            cx.notify();
            return;
        };
        if is_virtual_folder(&self.selected_folder) {
            if let Some((folder, _)) = path.rsplit_once(['/', '\\']) {
                if !folder.is_empty() {
                    self.select_folder(folder, cx);
                }
            }
        }
        self.open_detail_path(&path, true, cx);
    }

    pub(super) fn toggle_current_favorite(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.current_path() else {
            return;
        };
        let favorite = !self.favorite_paths.contains(&path);
        self.set_favorite(&path, favorite, cx);
    }

    /// `openFolder`.
    pub(super) fn open_folder(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.current_path() else {
            return;
        };
        self.run(
            cx,
            move |_| {
                vrcx_0_host_desktop::shell_actions::open_folder_and_select_item(&path, false)
                    .map_err(|e| e.to_string())
            },
            |_, result, cx| {
                if let Err(error) = result {
                    let message = error_or(error, || {
                        t("view.tools.toast.failed_to_open_folder", cx).to_string()
                    });
                    Self::error_toast(message, cx);
                }
            },
        );
    }

    /// `copyImage`.
    pub(super) fn copy_image(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.current_path() else {
            return;
        };
        self.run(
            cx,
            move |_| {
                vrcx_0_host_desktop::clipboard::copy_image_to_clipboard(&path)
                    .map_err(|e| e.to_string())
            },
            |_, result, cx| match result {
                Ok(()) => toast(
                    ToastKind::Success,
                    t("message.image.copied_to_clipboard", cx),
                    cx,
                ),
                Err(error) => {
                    let message = error_or(error, || {
                        t("view.tools.toast.failed_to_copy_image", cx).to_string()
                    });
                    Self::error_toast(message, cx);
                }
            },
        );
    }

    /// `copyPrint`: copies the framed screenshot with the saved options.
    pub(super) fn copy_print(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.current_path() {
            if !path.is_empty() {
                copy_saved_print(&self.session, path, cx);
            }
        }
    }

    /// `onOpenPrint`: the print (frame) dialog for the screenshots.
    pub(super) fn open_print(
        &mut self,
        paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        open_print(&self.session, paths, window, cx);
    }

    // ------------------------------------------------------------ Delete

    /// `deleteMetadata`: not in a read-only external folder.
    pub(super) fn delete_metadata(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.detail_directory().is_some() {
            return;
        }
        let Some((path, name)) = self
            .metadata
            .as_ref()
            .map(|m| (m.file_path.clone(), m.file_name.clone()))
        else {
            return;
        };
        let label = t("dialog.screenshot_metadata.delete_metadata", cx).to_string();
        let options = destructive(
            label.clone(),
            if name.is_empty() { path.clone() } else { name },
            label,
            cx,
        );
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                let _ = page.update(cx, |page, cx| page.run_delete_metadata(path, cx));
            },
            window,
            cx,
        );
    }

    fn run_delete_metadata(&mut self, path: String, cx: &mut Context<Self>) {
        self.deleting_metadata = true;
        let target = path.clone();
        self.run(
            cx,
            move |h| {
                h.screenshots()
                    .delete_metadata(&target)
                    .map_err(|e| e.to_string())
            },
            move |page, result, cx| {
                page.deleting_metadata = false;
                match result {
                    Ok(true) => {
                        toast(
                            ToastKind::Success,
                            t("message.screenshot_metadata.deleted", cx),
                            cx,
                        );
                        page.image_version += 1;
                        page.load_screenshot(&path, cx);
                        // The grid's and the search's world and people.
                        let scope = page.scope.clone();
                        page.run_search_with(scope, true, cx);
                        page.changed_here(cx);
                        page.rescan(cx);
                    }
                    Ok(false) => {
                        Self::error_toast(t("message.screenshot_metadata.delete_failed", cx), cx)
                    }
                    Err(error) => Self::error_toast(error, cx),
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    /// `deleteScreenshotFile`: confirmed first; the file goes to the trash.
    pub(super) fn delete_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.detail_directory().is_some() {
            return;
        }
        let Some(path) = self.current_path() else {
            return;
        };
        let options = destructive(
            t("dialog.screenshot_metadata.delete_file_confirm_title", cx).to_string(),
            t(
                "dialog.screenshot_metadata.delete_file_confirm_description",
                cx,
            )
            .to_string(),
            t("common.actions.delete", cx).to_string(),
            cx,
        );
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                let _ = page.update(cx, |page, cx| page.run_delete_file(path, cx));
            },
            window,
            cx,
        );
    }

    fn run_delete_file(&mut self, path: String, cx: &mut Context<Self>) {
        let (prev, next) = self.nav_targets();
        let neighbor = super::values::neighbor_after_delete(prev, next, &path);
        let fallback = if neighbor.is_some() {
            None
        } else {
            path_after_delete(self.metadata.as_ref())
        };
        self.deleting_file = true;
        let target = path.clone();
        self.run(
            cx,
            move |h| {
                h.screenshots()
                    .delete_file(&target)
                    .map_err(|e| e.to_string())
            },
            move |page, result, cx| {
                page.deleting_file = false;
                match result {
                    Ok(()) => {
                        let removed = [path];
                        page.forget_favorite_paths(&removed);
                        page.remove_gallery_images(&removed);
                        page.remove_search_paths(&removed);
                        toast(
                            ToastKind::Success,
                            t("message.screenshot_metadata.file_deleted", cx),
                            cx,
                        );
                        if let Some(target) = neighbor {
                            page.go_to(&target, cx);
                        } else if let Some((file, folder)) = fallback {
                            page.go_to(
                                &NavTarget {
                                    path: file,
                                    folder_path: folder,
                                    in_list: false,
                                },
                                cx,
                            );
                        } else {
                            page.selected_path.clear();
                            page.open_gallery_route();
                            page.close_viewer(cx);
                        }
                        // The folder tree's, the albums' and the facets'
                        // counts.
                        page.load_tree(true, cx);
                        // Last, once the page no longer shows the file.
                        page.changed_here(cx);
                    }
                    Err(error) => {
                        let message = error_or(error, || {
                            t("message.screenshot_metadata.file_delete_failed", cx).to_string()
                        });
                        Self::error_toast(message, cx);
                    }
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    /// `deleteScreenshots` (`useScreenshotBulkDelete`): confirmed first, then
    /// one file at a time.
    pub(super) fn delete_screenshots(
        &mut self,
        paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.bulk_running || paths.is_empty() {
            return;
        }
        let options = destructive(
            t_with(
                "dialog.screenshot_metadata.delete_file_confirm_title_bulk",
                &[("count", paths.len().to_string())],
                cx,
            )
            .to_string(),
            t(
                "dialog.screenshot_metadata.delete_file_confirm_description",
                cx,
            )
            .to_string(),
            t("common.actions.delete", cx).to_string(),
            cx,
        );
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                let _ = page.update(cx, |page, cx| page.run_bulk_delete(paths, cx));
            },
            window,
            cx,
        );
    }

    fn run_bulk_delete(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.bulk_running = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut deleted: Vec<String> = Vec::new();
            let mut failed = 0usize;
            let mut last_error = String::new();
            for path in paths {
                let target = path.clone();
                let result = backend
                    .call(move |h| {
                        h.screenshots()
                            .delete_file(&target)
                            .map_err(|e| e.to_string())
                    })
                    .await;
                match result {
                    Some(Ok(())) => deleted.push(path),
                    Some(Err(error)) => {
                        failed += 1;
                        last_error = error;
                    }
                    None => failed += 1,
                }
            }
            let _ = this.update(cx, |page, cx| {
                page.bulk_running = false;
                if !deleted.is_empty() {
                    page.remove_gallery_images(&deleted);
                    page.remove_search_paths(&deleted);
                    page.forget_favorite_paths(&deleted);
                    page.browse_sel.remove(&deleted);
                    page.load_tree(true, cx);
                    page.changed_here(cx);
                }
                let count = deleted.len();
                if failed > 0 {
                    Self::error_toast(
                        t_with(
                            "view.tools.gallery_selection.delete_partial_toast",
                            &[
                                ("failed", failed.to_string()),
                                ("succeeded", count.to_string()),
                                ("reason", last_error.clone()),
                            ],
                            cx,
                        ),
                        cx,
                    );
                } else {
                    toast(
                        ToastKind::Success,
                        t_with(
                            "view.tools.gallery_selection.deleted_toast",
                            &[("count", count.to_string())],
                            cx,
                        ),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Export

    /// `exportScreenshots` (`app__export_screenshots_zip`): plans the ZIP,
    /// asks where to save it, then writes it.
    pub(super) fn export_screenshots(
        &mut self,
        paths: Vec<String>,
        group_by_folder: bool,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let total = paths.len();
        let session = self.session.clone();
        cx.spawn(async move |this, cx| {
            let plan_paths = paths.clone();
            let plan = backend
                .call(move |h| {
                    h.screenshots()
                        .plan_export(&plan_paths, group_by_folder)
                        .map_err(|e| e.to_string())
                })
                .await;
            let plan = match plan {
                Some(Ok(plan)) => plan,
                Some(Err(error)) => {
                    cx.update(|cx| Self::error_toast(error, cx));
                    return;
                }
                None => return,
            };
            let dir = std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            let file_name = plan.file_name.clone();
            let picked = cx.update(|cx| cx.prompt_for_new_path(&dir, Some(&file_name)));
            let Some(output) = picked.await.ok().and_then(Result::ok).flatten() else {
                return;
            };
            let _ = this.update(cx, |page, cx| {
                page.start_export_notice(cx);
            });
            // `subscribeScreenshotExportProgress`: reads the latest event
            // while the export runs and updates the toast in place.
            let poller = {
                let session = session.clone();
                let backend = Some(backend.clone());
                cx.spawn(async move |cx| {
                    let mut seen: Option<Value> = cx.update(|cx| {
                        session
                            .read(cx)
                            .ancillary
                            .get("screenshotExportProgress")
                            .cloned()
                    });
                    let mut finalizing_since: Option<Instant> = None;
                    loop {
                        cx.background_executor().timer(EXPORT_POLL).await;
                        let latest: Option<Value> = cx.update(|cx| {
                            session
                                .read(cx)
                                .ancillary
                                .get("screenshotExportProgress")
                                .cloned()
                        });
                        // The event of an earlier export is not this one's.
                        if latest.is_none() || latest == seen {
                            continue;
                        }
                        seen = latest.clone();
                        let Some(progress) = latest
                            .and_then(|v| {
                                serde_json::from_value::<ScreenshotExportProgress>(v).ok()
                            })
                            .filter(|p| p.running)
                        else {
                            continue;
                        };
                        if progress.finalizing {
                            finalizing_since.get_or_insert_with(Instant::now);
                        }
                        let elapsed = finalizing_since.map(|t| t.elapsed()).unwrap_or_default();
                        cx.update(|cx| show_export_progress(&progress, elapsed, &backend, cx));
                    }
                })
            };
            let result = backend
                .call(move |h| {
                    h.register_host_file_access(&output);
                    h.screenshots()
                        .export_zip(&plan, &output)
                        .map_err(|e| e.to_string())
                })
                .await;
            drop(poller);
            cx.update(close_export_progress);
            cx.update(|cx| match result {
                Some(Ok(outcome)) if outcome.cancelled => toast(
                    ToastKind::Warning,
                    t("message.screenshot_metadata.export_cancelled", cx),
                    cx,
                ),
                Some(Ok(outcome)) if outcome.skipped_files > 0 => toast(
                    ToastKind::Warning,
                    t_with(
                        "message.screenshot_metadata.export_partial",
                        &[("count", outcome.skipped_files.to_string())],
                        cx,
                    ),
                    cx,
                ),
                Some(Ok(outcome)) => {
                    let count = if outcome.written_files > 0 {
                        outcome.written_files as usize
                    } else {
                        total
                    };
                    toast(
                        ToastKind::Success,
                        t_with(
                            "message.screenshot_metadata.export_done",
                            &[("count", count.to_string())],
                            cx,
                        ),
                        cx,
                    )
                }
                Some(Err(error)) => {
                    let message = error_or(error, || {
                        t("message.screenshot_metadata.export_failed", cx).to_string()
                    });
                    Self::error_toast(message, cx)
                }
                None => {}
            });
        })
        .detach();
    }

    /// The progress toast is shown by the poller in `export_screenshots`;
    /// this repaints the header badge that shows the export runs.
    fn start_export_notice(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    // ------------------------------------------------------------ Upload

    /// `uploadScreenshotToGallery`.
    pub(super) fn upload_to_gallery(&mut self, cx: &mut Context<Self>) {
        let Some((path, size)) = self
            .metadata
            .as_ref()
            .map(|m| (m.file_path.clone(), m.file_size_bytes))
        else {
            return;
        };
        let supporter = {
            let user = &self.session.read(cx).current_user;
            user.get("$isVRCPlus")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || user
                    .get("tags")
                    .and_then(Value::as_array)
                    .is_some_and(|t| t.iter().any(|v| v.as_str() == Some("system_supporter")))
        };
        if !supporter {
            Self::error_toast(t("message.vrcplus.required", cx), cx);
            return;
        }
        if size > MAX_UPLOAD_BYTES {
            Self::error_toast(t("message.file.too_large", cx), cx);
            return;
        }
        self.uploading = true;
        self.run_async(
            cx,
            move |h| async move {
                h.ensure_host_read_allowed(&path)
                    .map_err(|e| e.to_string())?;
                let body = vrcx_0_host_desktop::shell_actions::file_base64(&path)
                    .map_err(|e| e.to_string())?;
                let response = h
                    .vrchat_remote()
                    .upload_gallery_image(body)
                    .await
                    .map_err(|e| e.to_string())?;
                // A refusal is a reply too; empty takes the fallback below.
                response_json(&response, "").map(|_| ())
            },
            |page, result: Result<(), String>, cx| {
                page.uploading = false;
                match result {
                    Ok(()) => {
                        revisions::bump(Topic::Gallery, cx);
                        toast(ToastKind::Success, t("message.gallery.uploaded", cx), cx);
                    }
                    Err(error) => {
                        let message =
                            error_or(error, || t("message.gallery.failed", cx).to_string());
                        Self::error_toast(message, cx);
                    }
                }
                cx.notify();
            },
        );
        cx.notify();
    }
}
