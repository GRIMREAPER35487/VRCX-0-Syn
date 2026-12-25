//! The read-only external screenshot folders (`ScreenshotMetadataPage.tsx`'s
//! `externalDirectories`, `screenshotExternalDirectories.ts`) and
//! `ScreenshotExternalDirectoriesDialog.tsx`: the header button and the
//! dialog that adds and removes them. Screenshots in an external folder
//! cannot be deleted and their metadata cannot be removed.

use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, PathPromptOptions, ScrollHandle,
    SharedString, Subscription, WeakEntity, Window,
};
use vrcx_0_core::screenshots::{ScreenshotExternalDirectory, ScreenshotExternalDirectoryChange};
use vrcx_0_native_kit::components::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::values::{active_external_directories, external_directory_for_path};
use super::ScreenshotMetadataPage;
use crate::dialogs::chrome::{band, header, width_lg};
use crate::dialogs::host;

const DIALOG: &str = "screenshot-external-directories";
/// `strings`.
const STRINGS: &str = "dialog.screenshot_metadata.external_directories";
/// `pollDirectories`' delay.
const POLL_INTERVAL: Duration = Duration::from_millis(15_000);

fn key(name: &str) -> String {
    format!("{STRINGS}.{name}")
}

impl ScreenshotMetadataPage {
    /// `activeExternalDirectories`.
    pub(crate) fn active_external_directories(&self) -> Vec<ScreenshotExternalDirectory> {
        active_external_directories(&self.external_directories)
    }

    /// `detailDirectory`: the external folder of the screenshot the viewer
    /// shows (`routePath`); `Some` makes the viewer read-only.
    pub(crate) fn detail_directory(&self) -> Option<ScreenshotExternalDirectory> {
        if self.route_path.is_empty() {
            return None;
        }
        let active = self.active_external_directories();
        external_directory_for_path(&self.route_path, &active).cloned()
    }

    /// `reloadExternalDirectories`
    /// (`appGetScreenshotExternalDirectories`): the newest request wins.
    pub(super) fn reload_external_directories(&mut self, cx: &mut Context<Self>) {
        self.directory_request += 1;
        let request = self.directory_request;
        self.run(
            cx,
            |h| h.screenshot_external_directories(),
            move |page, directories, cx| {
                if page.directory_request != request {
                    return;
                }
                if page.external_directories != directories {
                    // A folder back online: the host scans it.
                    if came_online(&page.external_directories, &directories) {
                        page.follow_scan(cx);
                    }
                    page.external_directories = directories;
                    page.gallery_grid.invalidate();
                    page.results_grid.invalidate();
                    cx.notify();
                }
            },
        );
    }

    /// `pollDirectories`: the folders now and every 15 s while the page
    /// lives and the window is shown (an offline folder coming back starts
    /// a scan).
    pub(super) fn poll_external_directories(&mut self, cx: &mut Context<Self>) {
        if !Self::cache_status().0 {
            return;
        }
        self.directory_poll = Some(cx.spawn(async move |this, cx| loop {
            // `!document.hidden`: no reads while the window is hidden (the
            // first read always runs).
            let alive = this
                .update(cx, |page, cx| {
                    if page.external_directories_polled
                        && !crate::platform::window_control::is_visible()
                    {
                        return;
                    }
                    page.external_directories_polled = true;
                    page.reload_external_directories(cx)
                })
                .is_ok();
            if !alive {
                return;
            }
            cx.background_executor().timer(POLL_INTERVAL).await;
        }));
    }

    /// `refreshScreenshotDirectories`: after a folder was added or
    /// removed, the tree (and with it the facets), the folders, the
    /// favorites and the open search (`refreshSearchForDirectories`, kept
    /// on screen) are read again.
    pub(super) fn refresh_screenshot_directories(&mut self, cx: &mut Context<Self>) {
        // Adding a folder starts a scan: the reads below are repeated when
        // it ends.
        self.follow_scan(cx);
        self.load_tree(false, cx);
        self.reload_external_directories(cx);
        self.reload_favorites(cx);
        let scope = self.scope.clone();
        self.run_search_with(scope, true, cx);
        self.changed_here(cx);
        cx.notify();
    }

    /// `ScreenshotExternalDirectoriesDialog`'s trigger (`outline sm`).
    pub(super) fn external_directories_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        Button::new("screenshot-external-directories-open", t(&key("title"), cx))
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .icon("folder-plus")
            .on_click(move |_, window, cx| open(page.clone(), window, cx))
            .into_any_element()
    }
}

/// Whether a folder that was offline can be read again.
fn came_online(old: &[ScreenshotExternalDirectory], new: &[ScreenshotExternalDirectory]) -> bool {
    new.iter().any(|folder| {
        folder.online
            && old
                .iter()
                .any(|before| before.path == folder.path && !before.online)
    })
}

/// The dialog's own state; the folders and the scan come from the page.
struct ExternalDirectoriesDialog {
    page: WeakEntity<ScreenshotMetadataPage>,
    /// `busy`.
    busy: bool,
    /// `error`.
    error: SharedString,
    _page_changes: Option<Subscription>,
}

fn open(page: WeakEntity<ScreenshotMetadataPage>, window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|cx| {
        // Follow the page: the folders and the scan status change there.
        let subscription = page
            .upgrade()
            .map(|entity| cx.observe(&entity, |_, _, cx| cx.notify()));
        ExternalDirectoriesDialog {
            page,
            busy: false,
            error: SharedString::default(),
            _page_changes: subscription,
        }
    });
    let footer_dialog = dialog.clone();
    host::open(
        DIALOG,
        dialog,
        host::DialogSpec::popover(width_lg).footer(move |_, cx| footer(&footer_dialog, cx)),
        window,
        cx,
    );
}

/// What a change ended with (`update`'s branches).
enum Outcome {
    /// The dialog was closed or nothing was picked.
    Nothing,
    Changed(ScreenshotExternalDirectoryChange),
    Failed,
}

/// `update(operation)`: busy while `operation` runs; `updated` refreshes
/// the page, the other answers show their message, an error `failed`.
fn begin(dialog: &Entity<ExternalDirectoriesDialog>, cx: &mut App) -> bool {
    let busy = dialog.read(cx).busy;
    if busy {
        return false;
    }
    dialog.update(cx, |d, cx| {
        d.busy = true;
        d.error = SharedString::default();
        cx.notify();
    });
    true
}

fn finish(dialog: &WeakEntity<ExternalDirectoriesDialog>, outcome: Outcome, cx: &mut App) {
    let Some(dialog) = dialog.upgrade() else {
        return;
    };
    let page = dialog.read(cx).page.clone();
    let error = match outcome {
        Outcome::Nothing => None,
        Outcome::Changed(ScreenshotExternalDirectoryChange::Updated) => {
            let _ = page.update(cx, |page, cx| page.refresh_screenshot_directories(cx));
            None
        }
        Outcome::Changed(ScreenshotExternalDirectoryChange::Overlaps) => Some("overlaps"),
        Outcome::Changed(ScreenshotExternalDirectoryChange::Unavailable) => Some("unavailable"),
        Outcome::Changed(ScreenshotExternalDirectoryChange::ScanRunning) => Some("scan_running"),
        Outcome::Failed => Some("failed"),
    };
    dialog.update(cx, |d, cx| {
        d.busy = false;
        if let Some(name) = error {
            d.error = t(&key(name), cx);
        }
        cx.notify();
    });
}

fn backend_of(
    dialog: &Entity<ExternalDirectoriesDialog>,
    cx: &App,
) -> Option<crate::backend::Backend> {
    let page = dialog.read(cx).page.upgrade()?;
    let session = page.read(cx).session.clone();
    let backend = session.read(cx).backend.clone()?;
    Some(backend)
}

/// `appAddScreenshotExternalDirectory`: the folder picker, then the add.
fn add(dialog: &Entity<ExternalDirectoriesDialog>, cx: &mut App) {
    let Some(backend) = backend_of(dialog, cx) else {
        return;
    };
    if !begin(dialog, cx) {
        return;
    }
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: None,
    });
    let weak = dialog.downgrade();
    cx.spawn(async move |cx| {
        let picked = match receiver.await {
            Ok(Ok(Some(paths))) => paths.into_iter().next(),
            _ => None,
        };
        let outcome = match picked {
            None => Outcome::Nothing,
            Some(path) => match backend
                .call(move |h| h.add_screenshot_external_directory(&path).ok())
                .await
            {
                Some(Some(change)) => Outcome::Changed(change),
                _ => Outcome::Failed,
            },
        };
        cx.update(|cx| finish(&weak, outcome, cx));
    })
    .detach();
}

/// `appRemoveScreenshotExternalDirectory(path)`.
fn remove(dialog: &Entity<ExternalDirectoriesDialog>, path: String, cx: &mut App) {
    let Some(backend) = backend_of(dialog, cx) else {
        return;
    };
    if !begin(dialog, cx) {
        return;
    }
    let weak = dialog.downgrade();
    cx.spawn(async move |cx| {
        let outcome = match backend
            .call(move |h| h.remove_screenshot_external_directory(&path).ok())
            .await
        {
            Some(Some(change)) => Outcome::Changed(change),
            _ => Outcome::Failed,
        };
        cx.update(|cx| finish(&weak, outcome, cx));
    })
    .detach();
}

/// `scanRunning`.
fn scan_running(dialog: &ExternalDirectoriesDialog, cx: &App) -> bool {
    dialog
        .page
        .upgrade()
        .and_then(|page| page.read(cx).scan_status.as_ref().map(|s| s.running))
        .unwrap_or(false)
}

/// `DialogFooter`: the scan notice and Add folder.
fn footer(dialog: &Entity<ExternalDirectoriesDialog>, cx: &App) -> AnyElement {
    let d = dialog.read(cx);
    let running = scan_running(d, cx);
    let busy = d.busy;
    let muted = theme(cx).palette().get("muted-foreground");
    let add_dialog = dialog.clone();
    band(cx)
        .flex_wrap()
        .justify_end()
        .when(running, |el| {
            el.child(
                div()
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .text_color(muted)
                    .child(t(&key("scan_running"), cx)),
            )
        })
        .child(
            Button::new("screenshot-external-directories-add", t(&key("add"), cx))
                .disabled(busy || running)
                .on_click(move |_, _, cx| add(&add_dialog, cx)),
        )
        .into_any_element()
}

impl Render for ExternalDirectoriesDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let directories: Vec<ScreenshotExternalDirectory> = self
            .page
            .upgrade()
            .map(|page| page.read(cx).external_directories.clone())
            .unwrap_or_default();
        let busy = self.busy;
        let this = cx.entity();

        let list = (!directories.is_empty()).then(|| {
            let rows: Vec<AnyElement> = directories
                .iter()
                .enumerate()
                .map(|(index, directory)| {
                    // `overlaps_primary` wins over `offline`.
                    let badge = if directory.overlaps_primary {
                        Some(t(&key("overlaps_primary"), cx))
                    } else if !directory.online {
                        Some(t(&key("offline"), cx))
                    } else {
                        None
                    };
                    let remove_dialog = this.clone();
                    let path = directory.path.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(radius_md())
                        .border_1()
                        .border_color(p.get("border"))
                        .p(px(8.))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .text_size(px(text::SM))
                                .line_height(px(text::SM_LINE))
                                .child(directory.path.clone()),
                        )
                        .children(
                            badge.map(|label| Badge::new(label).variant(BadgeVariant::Outline)),
                        )
                        .child(
                            Button::new(
                                SharedString::from(format!(
                                    "screenshot-external-directory-remove-{index}"
                                )),
                                t(&key("remove"), cx),
                            )
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .disabled(busy)
                            .on_click(move |_, _, cx| remove(&remove_dialog, path.clone(), cx)),
                        )
                        .into_any_element()
                })
                .collect();
            // `max-h-[45vh] overflow-y-auto`.
            let max_height = css(window.viewport_size().height) * 0.45;
            let handle = window
                .use_keyed_state("screenshot-external-directories-scroll", cx, |_, _| {
                    ScrollHandle::new()
                })
                .read(cx)
                .clone();
            div()
                .relative()
                .child(
                    div()
                        .id("screenshot-external-directories-list")
                        .max_h(px(max_height))
                        .overflow_y_scroll()
                        .track_scroll(&handle)
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .children(rows),
                )
                .child(smooth_wheel(
                    "screenshot-external-directories-smooth",
                    ScrollTarget::Handle(handle),
                    window,
                    cx,
                ))
        });

        let error = (!self.error.is_empty()).then(|| {
            div()
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .text_color(p.get("destructive"))
                .child(self.error.clone())
        });

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t(&key("title"), cx),
                t(&key("on_demand_hint"), cx),
                cx,
            ))
            .children(list)
            .children(error)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(path: &str, online: bool) -> ScreenshotExternalDirectory {
        ScreenshotExternalDirectory {
            path: path.to_string(),
            online,
            overlaps_primary: false,
        }
    }

    #[test]
    fn only_a_folder_that_was_offline_comes_online() {
        let off = [folder("a", false)];
        let on = [folder("a", true)];
        assert!(came_online(&off, &on));
        assert!(!came_online(&on, &on));
        assert!(!came_online(&on, &off));
        assert!(!came_online(&[], &on));
    }
}
