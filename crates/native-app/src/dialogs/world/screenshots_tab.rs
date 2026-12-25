//! The Screenshots tab: `useWorldDialogScreenshots` (the library scan, then
//! `appGetWorldScreenshots`), `WorldScreenshotsEmptyState`,
//! `WorldScreenshotsGrid` (`useScreenshotGalleryGrid`, density `compact`)
//! and `ScreenshotThumbnailCard` (`compact`, `hideWorldTitle`), whose
//! thumbnails come from `appEnsureScreenshotThumbnail`
//! (`screenshotThumbnailQueueService`: two at a time).

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use gpui::{
    canvas, div, linear_color_stop, linear_gradient, prelude::*, AnyElement, Context, Entity,
    FontWeight, Window,
};
use vrcx_0_core::screenshots::ScreenshotLibraryImage;
use vrcx_0_native_kit::components::{icon, spinner};
use vrcx_0_native_kit::dates::format_screenshot_date_time;
use vrcx_0_native_kit::entity_dialog::{auto_fill_columns, entity_dialog_tab_content};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::Empty;
use vrcx_0_native_kit::page::{toolbar_refresh_button, toolbar_status};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_md, text, theme};
use vrcx_0_native_kit::tile::TileShell;

use super::WorldDialog;
use crate::entity::actions::error_text;
use crate::entity::text::date_prefs;

/// `ScreenshotGridDensity` `compact`: `cardMinWidth`, `cardHeight`,
/// `gridGap`.
const CARD_MIN_WIDTH: f32 = 150.;
const CARD_HEIGHT: f32 = 156.;
const GRID_GAP: f32 = 8.;
/// `GALLERY_GRID_HORIZONTAL_INSET`.
const GRID_INSET: f32 = 8.;
/// `MAX_ACTIVE_THUMBNAIL_REQUESTS`.
const MAX_ACTIVE_THUMBNAILS: usize = 2;

/// `useWorldDialogScreenshots`' status.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Status {
    #[default]
    Idle,
    Loading,
    Ready,
    Error,
}

/// One thumbnail's request (`useScreenshotThumbnailUrl`'s `loadState`).
#[derive(Clone, Debug)]
enum Thumb {
    Loading,
    Ready(String),
    Failed,
}

/// The tab's state.
#[derive(Default)]
pub(super) struct State {
    status: Status,
    items: Vec<ScreenshotLibraryImage>,
    error: String,
    thumbs: HashMap<String, Thumb>,
    queue: VecDeque<String>,
    active: usize,
    /// Bumped by each load, so a stale answer is dropped.
    generation: u64,
}

impl WorldDialog {
    /// `useWorldDialogScreenshots`: wait for (or start) the library scan,
    /// then `appGetWorldScreenshots(worldId)`. `force` is `refresh()`'s
    /// `forceRefresh`.
    pub(super) fn load_screenshots(&mut self, force: bool, cx: &mut Context<Self>) {
        let world_id = self.profile_id.clone();
        if world_id.is_empty() {
            return;
        }
        self.screens.status = Status::Loading;
        self.screens.error.clear();
        self.screens.generation += 1;
        let generation = self.screens.generation;
        self.run(
            cx,
            move |h| async move {
                let mut scan = h.screenshots().scan_status();
                if !scan.running {
                    scan = h.start_screenshot_library_scan(force);
                }
                while scan.running {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    scan = h.screenshots().scan_status();
                }
                let listed = h
                    .screenshots()
                    .world_screenshots(&world_id)
                    .map_err(|e| e.to_string());
                (scan.error.unwrap_or_default(), listed)
            },
            move |d, (scan_error, listed), cx| {
                if d.screens.generation != generation {
                    return;
                }
                match listed {
                    Ok(items) => {
                        let any = !items.is_empty();
                        d.screens.items = items;
                        d.screens.error = scan_error.clone();
                        d.screens.status = if !scan_error.is_empty() && !any {
                            Status::Error
                        } else {
                            Status::Ready
                        };
                    }
                    Err(error) => {
                        d.screens.items.clear();
                        d.screens.error =
                            error_text(&error, "dialog.world.screenshots.load_failed", cx);
                        d.screens.status = Status::Error;
                    }
                }
                cx.notify();
            },
        );
    }

    /// Reads the list again after the library changed, once it was read.
    pub(super) fn reload_screenshots(&mut self, cx: &mut Context<Self>) {
        if self.screens.status != Status::Idle {
            self.load_screenshots(false, cx);
        }
    }

    /// `requestScreenshotThumbnail`: queued, two at a time.
    fn request_thumbnail(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.screens.thumbs.contains_key(path) {
            return;
        }
        self.screens.thumbs.insert(path.to_string(), Thumb::Loading);
        self.screens.queue.push_back(path.to_string());
        self.pump_thumbnails(cx);
    }

    /// `runNextThumbnailRequest`.
    fn pump_thumbnails(&mut self, cx: &mut Context<Self>) {
        while self.screens.active < MAX_ACTIVE_THUMBNAILS {
            let Some(path) = self.screens.queue.pop_front() else {
                return;
            };
            self.screens.active += 1;
            let key = path.clone();
            self.run(
                cx,
                move |h| async move {
                    h.screenshots()
                        .ensure_thumbnail(&path)
                        .map_err(|e| e.to_string())
                },
                move |d, result, cx| {
                    d.screens.active = d.screens.active.saturating_sub(1);
                    let thumb = match result {
                        Ok(path) => Thumb::Ready(path),
                        Err(_) => Thumb::Failed,
                    };
                    d.screens.thumbs.insert(key, thumb);
                    d.pump_thumbnails(cx);
                    cx.notify();
                },
            );
        }
    }
}

/// `WorldScreenshotsEmptyState`.
fn empty_card(loading: bool, message: &str, cx: &gpui::App) -> AnyElement {
    let description = if !message.is_empty() {
        message.to_string()
    } else if loading {
        t("dialog.world.screenshots.loading", cx).to_string()
    } else {
        t("empty_state.world_screenshots_description", cx).to_string()
    };
    let mut empty = Empty::new(t("dialog.world.screenshots.header", cx))
        .description(description)
        .bordered()
        .min_h(px(128.));
    if loading {
        empty = empty.child(spinner("world-screenshots-spinner", cx).into_any_element());
    } else if message.is_empty() {
        empty = empty.icon("image");
    }
    empty.into_any_element()
}

/// `ScreenshotThumbnailCard` (`compact`, `hideWorldTitle`).
fn card(
    d: &WorldDialog,
    item: &ScreenshotLibraryImage,
    width: f32,
    cx: &mut gpui::App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let captured = if item.captured_at_ms > 0 {
        item.captured_at_ms
    } else {
        item.modified_at
    };
    let date = {
        let prefs = date_prefs(d.session.read(cx));
        format_screenshot_date_time(captured, None, &prefs)
    };
    let failed = |cx: &gpui::App| {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.))
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .text_color(muted)
            .child(icon("image", 16., muted))
            .child(t("dialog.screenshot_metadata.thumbnail_failed", cx))
            .into_any_element()
    };
    let media_body: AnyElement = match d.screens.thumbs.get(&item.path) {
        Some(Thumb::Ready(path)) => RemoteImage::new(path.clone())
            .size_hint(width.max(CARD_HEIGHT).ceil())
            .fallback(failed(cx))
            .into_any_element(),
        Some(Thumb::Failed) => failed(cx),
        _ => div()
            .flex()
            .size_full()
            .items_center()
            .justify_center()
            .child(spinner(format!("world-shot-spin-{}", item.path), cx))
            .into_any_element(),
    };
    let media = div()
        .relative()
        .flex()
        .flex_1()
        .min_h_0()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .bg(p.get("muted"))
        .child(media_body)
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .truncate()
                .px(px(8.))
                .pt(px(20.))
                .pb(px(6.))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .font_weight(FontWeight::MEDIUM)
                .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                .text_color(gpui::hsla(0., 0., 1., 0.9))
                .bg(linear_gradient(
                    0.,
                    linear_color_stop(gpui::hsla(0., 0., 0., 0.7), 0.),
                    linear_color_stop(gpui::hsla(0., 0., 0., 0.), 1.),
                ))
                .child(date),
        );
    let path = item.path.clone();
    TileShell::new(format!("world-shot-{}", item.path), false, cx)
        .on_activate(move |window, cx| {
            // `openScreenshotMetadata`: `closeDialog()`, then the screenshot
            // page with `?path=`.
            if path.is_empty() {
                return;
            }
            super::super::host::close(super::DIALOG_ID, window, cx);
            crate::route_params::navigate_with(
                "tool-screenshot-metadata",
                &[("path", path.as_str())],
                window,
                cx,
            );
        })
        .w_full()
        .h(px(CARD_HEIGHT))
        .flex()
        .flex_col()
        .child(media)
        .into_any_element()
}

/// `WorldScreenshotsGrid`: the known-size rows, only the visible ones built.
fn grid(d: &WorldDialog, window: &mut Window, cx: &mut Context<WorldDialog>) -> AnyElement {
    let width = window.use_keyed_state("world-screenshots-width", cx, |_, _| 0f32);
    let measured = *width.read(cx);
    let columns = auto_fill_columns((measured - GRID_INSET).max(0.), CARD_MIN_WIDTH, GRID_GAP);
    let rows = d.screens.items.len().div_ceil(columns as usize);
    let cell = ((measured - GRID_INSET - GRID_GAP * (columns as f32 - 1.)) / columns as f32)
        .max(CARD_MIN_WIDTH);
    let scroll =
        vrcx_0_native_kit::smooth_scroll::uniform_handle("world-screenshots-scroll", window, cx);
    let list =
        gpui::uniform_list(
            "world-screenshots-rows",
            rows,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let per = columns as usize;
                range
                    .map(|row| {
                        let items: Vec<ScreenshotLibraryImage> = this
                            .screens
                            .items
                            .iter()
                            .skip(row * per)
                            .take(per)
                            .cloned()
                            .collect();
                        for item in &items {
                            this.request_thumbnail(&item.path, cx);
                        }
                        div()
                            .w_full()
                            .h(px(CARD_HEIGHT + GRID_GAP))
                            .pb(px(GRID_GAP))
                            .child(
                                div()
                                    .grid()
                                    .grid_cols(columns)
                                    .gap(px(GRID_GAP))
                                    .size_full()
                                    .children(items.iter().map(|item| {
                                        div().min_w_0().child(card(this, item, cell, cx))
                                    })),
                            )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&scroll)
        .flex_1()
        .min_h_0();
    let measure = canvas(
        move |bounds, _, cx| {
            let w = css(bounds.size.width);
            if (w - *width.read(cx)).abs() > 0.5 {
                width.update(cx, |v, cx| {
                    *v = w;
                    cx.notify();
                });
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full();
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .p(px(4.))
        .child(measure)
        .child(list)
        .child(vrcx_0_native_kit::smooth_scroll::smooth_wheel(
            "world-screenshots-smooth",
            vrcx_0_native_kit::smooth_scroll::ScrollTarget::uniform(&scroll),
            window,
            cx,
        ))
        .into_any_element()
}

/// `WorldDialogTabPanels`' `screenshots` tab.
pub(super) fn screenshots_tab(
    d: &mut WorldDialog,
    this: &Entity<WorldDialog>,
    window: &mut Window,
    cx: &mut Context<WorldDialog>,
) -> AnyElement {
    if d.screens.status == Status::Idle {
        d.load_screenshots(false, cx);
    }
    let p = theme(cx).palette().clone();
    let count = d.screens.items.len();
    let status = if count > 0 {
        t_with(
            "dialog.screenshot_metadata.image_count",
            &[("count", count.to_string())],
            cx,
        )
        .to_string()
    } else {
        String::new()
    };
    let loading = d.screens.status == Status::Loading;
    let refresh = {
        let this = this.clone();
        toolbar_refresh_button(
            "world-screenshots-refresh",
            loading,
            false,
            move |_, cx| {
                this.update(cx, |d, cx| {
                    d.load_screenshots(true, cx);
                    cx.notify();
                })
            },
            cx,
        )
    };
    let toolbar = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .mr_auto()
                .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                .child(toolbar_status(status, cx)),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .child(refresh),
        );
    let banner = (!d.screens.error.is_empty() && count > 0).then(|| {
        div()
            .flex_none()
            .px(px(12.))
            .py(px(8.))
            .rounded(radius_md())
            .border_1()
            .border_color(p.alpha("destructive", 30.))
            .bg(p.alpha("destructive", 5.))
            .text_color(p.get("destructive"))
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .child(d.screens.error.clone())
    });
    // A reload keeps the shown grid.
    let body: AnyElement = if loading && count == 0 {
        empty_card(true, "", cx)
    } else if !d.screens.error.is_empty() && count == 0 {
        empty_card(false, &d.screens.error, cx)
    } else if count > 0 {
        grid(d, window, cx)
    } else {
        empty_card(false, "", cx)
    };
    entity_dialog_tab_content("world-dialog-screenshots", window, cx)
        .flex()
        .flex_col()
        .gap(px(12.))
        .pt(px(12.))
        .child(toolbar)
        .children(banner)
        .child(body)
        .into_any_element()
}
