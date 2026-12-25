//! `ScreenshotSelectableImageGrid` (`useVirtualTileGrid`) and
//! `ScreenshotThumbnailCard`: the virtual thumbnail grid with its section
//! headers, selection and favorite buttons, and the scroll container the
//! page's lists share.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    canvas, div, linear_color_stop, linear_gradient, list, prelude::*, AnyElement, Context,
    FontWeight, ListOffset, ListState, SharedString, Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use vrcx_0_core::screenshots::{ScreenshotExternalDirectory, ScreenshotLibraryImage};
use vrcx_0_native_kit::components::{icon, spinner, Checkbox};
use vrcx_0_native_kit::dates::{format_screenshot_date_time, format_screenshot_day, DatePrefs};
use vrcx_0_native_kit::i18n::{active_locale, t};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{text, theme};
use vrcx_0_native_kit::tile::TileShell;

use super::scrubber::{self, Mark, Rail};
use super::values::{
    build_grid_rows, captured_time, day_key, external_directory_for_path, file_name_from_path,
    find_current_section, grid_columns, Density, GridRow, GridRowKind, GRID_HORIZONTAL_INSET,
};
use super::{ScreenshotMetadataPage, Thumb};
use crate::entity::text::date_prefs;

/// The room the scrollbar keeps free on the right.
const LANE: f32 = 12.;

/// Which list a grid shows: the gallery's or the search results'.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum GridKind {
    Gallery,
    Results,
}

/// One grid's list and the rows it was built for.
pub(super) struct GridView {
    pub list: ListState,
    key: String,
    rows: Rc<Vec<GridRow>>,
    /// The images of `rows`, to find the same photo after a rebuild.
    images: Rc<Vec<ScreenshotLibraryImage>>,
    /// The grid's measured width and height: kept here, so that they survive
    /// the frames the grid is not drawn.
    size: Rc<Cell<(f32, f32)>>,
    /// The timeline scrubber's month marks of `rows`.
    marks: Rc<Vec<Mark>>,
    count: usize,
    dirty: bool,
    to_top: bool,
    /// A path to scroll into view once the rows exist.
    pub reveal: Option<String>,
    /// A scroll top to restore once the rows exist (`initialScrollTop`).
    pub restore: Option<f32>,
}

impl GridView {
    pub fn new() -> Self {
        Self {
            list: ListState::new(0, gpui::ListAlignment::Top, px(360.)),
            key: String::new(),
            rows: Rc::default(),
            images: Rc::default(),
            size: Rc::default(),
            marks: Rc::default(),
            count: 0,
            dirty: true,
            to_top: false,
            reveal: None,
            restore: None,
        }
    }

    /// The images changed.
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    /// A new folder or search: start at the top.
    pub fn reset(&mut self) {
        self.dirty = true;
        self.to_top = true;
    }
}

/// The first photo on screen: its path and how far below the top of its row
/// the view is. `None` at the very top, so that new photos there are seen.
fn scroll_anchor(
    rows: &[GridRow],
    images: &[ScreenshotLibraryImage],
    top: f32,
) -> Option<(String, f32)> {
    if top <= 0.5 {
        return None;
    }
    let first = rows.iter().rposition(|r| r.top <= top).unwrap_or_default();
    rows[first..].iter().find_map(|row| match row.kind {
        GridRowKind::Cards { start, .. } => images
            .get(start)
            .map(|image| (image.path.clone(), top - row.top)),
        GridRowKind::Header(_) => None,
    })
}

/// The scroll top that shows the anchor's photo where it was, or `fallback`
/// when the photo is gone.
fn anchored_top(
    rows: &[GridRow],
    images: &[ScreenshotLibraryImage],
    anchor: Option<&(String, f32)>,
    fallback: f32,
) -> f32 {
    let found = anchor.and_then(|(path, below)| {
        let index = images.iter().position(|i| &i.path == path)?;
        let row = rows.iter().find(|r| {
            matches!(r.kind, GridRowKind::Cards { start, end } if (start..end).contains(&index))
        })?;
        Some((row.top + below).max(0.))
    });
    found.unwrap_or(fallback)
}

/// The scroll container of a gpui `list`: a thin always-on scrollbar and the
/// eased wheel.
pub(super) fn scrolling_list(
    id: &'static str,
    state: &ListState,
    content: impl IntoElement,
    window: &mut Window,
    cx: &mut Context<ScreenshotMetadataPage>,
) -> AnyElement {
    scrolling_list_with(id, state, content, true, window, cx)
}

/// [`scrolling_list`], with the scrollbar optional (the timeline grid hides
/// it beside the scrubber, `[scrollbar-width:none]`).
pub(super) fn scrolling_list_with(
    id: &'static str,
    state: &ListState,
    content: impl IntoElement,
    scrollbar: bool,
    window: &mut Window,
    cx: &mut Context<ScreenshotMetadataPage>,
) -> AnyElement {
    let thumb = theme(cx).palette().get("border");
    let bar = Scrollbar::new(state)
        .axis(ScrollbarAxis::Vertical)
        .id(SharedString::from(format!("{id}-bar")))
        .mode(ScrollbarMode::Always)
        .viewport_from_layout()
        .styles(move |s| {
            let t = move |t: gpui_component::scroll::ScrollbarThumbStyle| {
                t.bg(thumb).width(px(7.)).inset(px(1.)).radius(px(3.5))
            };
            s.track(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                .track_hover(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                .track_active(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                .thumb(t)
                .thumb_hover(t)
                .thumb_active(t)
        });
    div()
        .id(id)
        .relative()
        .size_full()
        .overflow_hidden()
        .child(div().size_full().pr(px(LANE)).child(content))
        .children(scrollbar.then(|| div().absolute().inset_0().child(bar)))
        .child(smooth_wheel(
            SharedString::from(format!("{id}-smooth")),
            ScrollTarget::List(state.clone()),
            window,
            cx,
        ))
        .into_any_element()
}

/// The grid's total height (`totalHeight`).
fn scrubber_total_height(rows: &[GridRow]) -> f32 {
    rows.last().map_or(0., |row| row.top + row.height)
}

/// Scrolls `list` so scroll top `top` of `rows` is at its top (`setScrollTop`).
fn scroll_list_to(list: &ListState, rows: &[GridRow], top: f32) {
    if rows.is_empty() {
        return;
    }
    let row = rows.iter().rposition(|r| r.top <= top).unwrap_or_default();
    list.scroll_to(ListOffset {
        item_ix: row,
        offset_in_item: px((top - rows[row].top).max(0.)),
    });
}

/// The scroll top of `list` over `rows`.
fn scroll_top_at(list: &ListState, rows: &[GridRow]) -> Option<f32> {
    let offset = list.logical_scroll_top();
    rows.get(offset.item_ix)
        .map(|row| row.top + css(offset.offset_in_item))
}

/// `formatScreenshotDay` for a timeline section.
fn day_label(time_ms: i64, prefs: &DatePrefs) -> String {
    jiff::Timestamp::from_millisecond(time_ms)
        .ok()
        .filter(|_| time_ms > 0)
        .map_or_else(
            || "\u{2014}".to_string(),
            |at| format_screenshot_day(at, None, prefs),
        )
}

impl ScreenshotMetadataPage {
    fn grid_view(&mut self, kind: GridKind) -> &mut GridView {
        match kind {
            GridKind::Gallery => &mut self.gallery_grid,
            GridKind::Results => &mut self.results_grid,
        }
    }

    /// The grid of `images`: sections when `sections` (the timeline), the
    /// cards, selection and the favorite star.
    pub(super) fn image_grid(
        &mut self,
        kind: GridKind,
        images: Rc<Vec<ScreenshotLibraryImage>>,
        sections: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = match kind {
            GridKind::Gallery => "screenshot-gallery-grid",
            GridKind::Results => "screenshot-results-grid",
        };
        let size = self.grid_view(kind).size.clone();
        let (measured, measured_height) = size.get();
        let density = self.density;
        let gap = density.grid_gap();
        let card_height = density.card_height();
        let columns = grid_columns(measured, density.card_min_width(), gap);
        let card_width = ((measured - GRID_HORIZONTAL_INSET - LANE - gap * (columns as f32 - 1.))
            / columns as f32)
            .max(density.card_min_width().min(80.));
        let prefs = date_prefs(self.session.read(cx));

        // `iso` and the locale: the section headers' day format.
        let key = format!(
            "{columns}:{}:{sections}:{}:{}:{}:{}",
            density.value(),
            prefs.iso,
            active_locale(),
            images.len(),
            images.first().map(|i| i.path.as_str()).unwrap_or("")
        );
        let view = self.grid_view(kind);
        // Nothing is laid out (or scrolled to) before the width is known.
        if measured > 0. && (view.dirty || view.key != key) {
            // Where the view is now, to stay there.
            let top = scroll_top_at(&view.list, &view.rows).unwrap_or(0.);
            let anchor = scroll_anchor(&view.rows, &view.images, top);
            let section_of = |index: usize| {
                let time = captured_time(&images[index]);
                (day_key(time), day_label(time, &prefs))
            };
            let (rows, _) = build_grid_rows(
                images.len(),
                columns,
                card_height,
                gap,
                sections.then_some(&section_of as &dyn Fn(usize) -> (String, String)),
            );
            let old = view.count;
            view.count = rows.len();
            view.marks = Rc::new(if sections {
                scrubber::build_marks(&rows)
            } else {
                Vec::new()
            });
            view.rows = Rc::new(rows);
            view.images = images.clone();
            view.key = key;
            view.dirty = false;
            view.list.splice(0..old, view.count);
            if view.to_top {
                view.to_top = false;
                view.list.scroll_to(ListOffset {
                    item_ix: 0,
                    offset_in_item: px(0.),
                });
            } else if top > 0. {
                let top = anchored_top(&view.rows, &view.images, anchor.as_ref(), top);
                scroll_list_to(&view.list, &view.rows, top);
            }
        }
        let ready = measured > 0. && !view.rows.is_empty();
        if ready {
            if let Some(top) = view.restore.take() {
                scroll_list_to(&view.list, &view.rows, top);
            }
        }
        if let Some(path) = ready.then(|| view.reveal.take()).flatten() {
            if let Some(index) = images.iter().position(|i| i.path == path) {
                if let Some(row) = view.rows.iter().position(|r| {
                    matches!(&r.kind, GridRowKind::Cards { start, end } if (*start..*end).contains(&index))
                }) {
                    view.list.scroll_to_reveal_item(row);
                }
            }
        }
        let rows = view.rows.clone();
        let scrub_rows = rows.clone();
        let marks = view.marks.clone();
        let state = view.list.clone();
        // The scroll top the folder is left at; every scroll re-renders the
        // page, so it is read here (`onScrollPositionChange`).
        let scrolled = (kind == GridKind::Gallery
            && view.restore.is_none()
            && !rows.is_empty()
            && !self.selected_folder.is_empty())
        .then(|| scroll_top_at(&state, &rows))
        .flatten();
        if let Some(top) = scrolled {
            let folder = self.selected_folder.clone();
            self.update_scroll_position(&folder, top, cx);
        }

        let selection = match kind {
            GridKind::Gallery => self.browse_sel.set.clone(),
            GridKind::Results => self.search_sel.set.clone(),
        };
        let favorites = self.favorite_paths.clone();
        // `keys` is `images`' paths, unless a search row has no image.
        let keys = self.keys(kind);
        let paths = if keys.iter().eq(images.iter().map(|i| &i.path)) {
            keys
        } else {
            Rc::new(images.iter().map(|i| i.path.clone()).collect())
        };
        // The external folders whose screenshots get the badge: in the
        // gallery only the loaded lists (timeline, favorites) mix folders.
        let external = match kind {
            GridKind::Results => self.active_external_directories(),
            GridKind::Gallery if self.is_loaded_image_list() => self.active_external_directories(),
            GridKind::Gallery => Vec::new(),
        };
        let env = Rc::new(CardEnv {
            external: Rc::new(external),
            kind,
            density,
            card_width,
            card_height,
            selection,
            favorites,
            paths,
        });
        let rows_list = list(
            state.clone(),
            cx.processor(move |this, ix: usize, _window, cx| {
                let Some(row) = rows.get(ix) else {
                    return div().into_any_element();
                };
                match &row.kind {
                    GridRowKind::Header(section) => {
                        section_header(&section.label, section.count, row.height, cx)
                    }
                    GridRowKind::Cards { start, end } => {
                        let items = &images[*start..*end];
                        for item in items {
                            this.request_thumbnail(&item.path, cx);
                        }
                        div()
                            .flex()
                            .w_full()
                            .gap(px(gap))
                            .h(px(row.height))
                            .pl(px(GRID_HORIZONTAL_INSET / 2.))
                            .pb(px(row.height - env.card_height))
                            .children(items.iter().map(|item| {
                                div()
                                    .flex_none()
                                    .w(px(env.card_width))
                                    .h(px(env.card_height))
                                    .child(thumbnail_card(this, &env, item, cx))
                            }))
                            .into_any_element()
                    }
                }
            }),
        )
        .size_full();

        let owner = window.current_view();
        let measure = canvas(
            move |bounds, _, cx| {
                let (w, h) = (css(bounds.size.width), css(bounds.size.height));
                let (old_w, old_h) = size.get();
                if (w - old_w).abs() > 0.5 || (h - old_h).abs() > 0.5 {
                    size.set((w, h));
                    cx.notify(owner);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();

        // `ScreenshotTimelineScrubber`: beside the grid once the timeline
        // has two months and more rows than fit.
        let rail = (marks.len() >= 2)
            .then(|| {
                let total_height = scrubber_total_height(&scrub_rows);
                let scroll_top = scroll_top_at(&state, &scrub_rows).unwrap_or(0.);
                let (list, rows) = (state.clone(), scrub_rows.clone());
                let weak = cx.weak_entity();
                let rail = Rail {
                    marks: marks.clone(),
                    total_height,
                    viewport_height: measured_height,
                    scroll_top,
                    on_scrub: Rc::new(move |top, cx| {
                        scroll_list_to(&list, &rows, top);
                        let _ = weak.update(cx, |_, cx| cx.notify());
                    }),
                    prefs: date_prefs(self.session.read(cx)),
                };
                scrubber::scrubber(id, rail, window, cx)
            })
            .flatten();
        let list_element = scrolling_list_with(id, &state, rows_list, rail.is_none(), window, cx);
        // `stickySection`: the current day's header pinned over the top once
        // the grid has scrolled (`findCurrentSection`).
        let sticky = sections
            .then(|| scroll_top_at(&state, &scrub_rows))
            .flatten()
            .filter(|top| *top > 0.)
            .and_then(|top| {
                let section = find_current_section(&scrub_rows, top)?;
                let height = scrub_rows
                    .iter()
                    .find(|r| matches!(&r.kind, GridRowKind::Header(s) if s.key == section.key))
                    .map_or(0., |r| r.height);
                Some(sticky_header(&section.label, section.count, height, cx))
            });
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(measure)
                    .child(list_element)
                    .children(sticky),
            )
            .children(rail)
            .into_any_element()
    }

    /// `selectItem` for a grid's selection.
    fn select_in(
        &mut self,
        kind: GridKind,
        path: &str,
        checked: bool,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        match kind {
            GridKind::Gallery => {
                let keys = self.browse_paths.clone();
                self.browse_sel.select(&keys, path, checked, shift);
            }
            GridKind::Results => {
                let keys = self.search_paths.clone();
                self.search_sel.select(&keys, path, checked, shift);
            }
        }
        cx.notify();
    }
}

/// What a card needs from the page, shared by the rows.
struct CardEnv {
    kind: GridKind,
    density: Density,
    card_width: f32,
    card_height: f32,
    selection: Rc<HashSet<String>>,
    favorites: Rc<HashSet<String>>,
    paths: Rc<Vec<String>>,
    /// `externalDirectories`: screenshots in these show the badge.
    external: Rc<Vec<ScreenshotExternalDirectory>>,
}

/// A section header (`GALLERY_GRID_SECTION_HEADER_HEIGHT`): the day and its
/// count (`flex items-end gap-2 px-1 pb-2`).
fn section_header(
    label: &str,
    count: usize,
    height: f32,
    cx: &mut Context<ScreenshotMetadataPage>,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .items_end()
        .gap(px(8.))
        .h(px(height))
        .px(px(4.))
        .pb(px(8.))
        .child(
            div()
                .truncate()
                .text_size(px(text::SM))
                .font_weight(FontWeight::MEDIUM)
                .child(label.to_string()),
        )
        .child(
            div()
                .text_size(px(text::XS))
                .text_color(p.get("muted-foreground"))
                .child(count.to_string()),
        )
        .into_any_element()
}

/// The pinned header: `bg-background/85 absolute inset-x-0 top-0 z-10`.
fn sticky_header(
    label: &str,
    count: usize,
    height: f32,
    cx: &mut Context<ScreenshotMetadataPage>,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bg(p.alpha("background", 85.))
        .child(section_header(label, count, height, cx))
        .into_any_element()
}

/// `ScreenshotThumbnailCard`.
fn thumbnail_card(
    page: &ScreenshotMetadataPage,
    env: &CardEnv,
    item: &ScreenshotLibraryImage,
    cx: &mut Context<ScreenshotMetadataPage>,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let compact = env.density.compact_card();
    let has_selection = !env.selection.is_empty();
    let selected = env.selection.contains(&item.path);
    let favorite = env.favorites.contains(&item.path);
    let date = {
        let prefs = date_prefs(page.session.read(cx));
        format_screenshot_date_time(captured_time(item), None, &prefs)
    };
    let title = item
        .world_name
        .clone()
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| {
            if item.file_name.is_empty() {
                file_name_from_path(&item.path)
            } else {
                item.file_name.clone()
            }
        });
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
    let media_body: AnyElement = match page.thumb(&item.path) {
        Some(Thumb::Ready(path)) => RemoteImage::new(path.clone())
            .size_hint(env.card_width.max(env.card_height).ceil())
            .fallback(failed(cx))
            .into_any_element(),
        Some(Thumb::Failed) => failed(cx),
        _ => div()
            .flex()
            .size_full()
            .items_center()
            .justify_center()
            .child(spinner(format!("shot-spin-{}", item.path), cx))
            .into_any_element(),
    };
    let group = SharedString::from(format!("shot-card-{}", item.path));
    let weak = cx.weak_entity();

    let check = {
        let (kind, path, weak) = (env.kind, item.path.clone(), weak.clone());
        div()
            .absolute()
            .top(px(6.))
            .left(px(6.))
            .when(!has_selection && !selected, |d| {
                d.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
            })
            .child(
                Checkbox::new(format!("shot-check-{}", item.path), selected).on_change(
                    move |checked, window, cx| {
                        let shift = window.modifiers().shift;
                        let path = path.clone();
                        let _ = weak.update(cx, |page, cx| {
                            page.select_in(kind, &path, checked, shift, cx)
                        });
                    },
                ),
            )
    };
    let star = {
        let (path, weak) = (item.path.clone(), weak.clone());
        let color = if favorite {
            p.get("primary")
        } else {
            gpui::hsla(0., 0., 1., 0.9)
        };
        div()
            .absolute()
            .top(px(6.))
            .right(px(6.))
            .when(!favorite, |d| {
                d.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
            })
            .child(
                div()
                    .id(SharedString::from(format!("shot-fav-{}", item.path)))
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let path = path.clone();
                        let _ = weak.update(cx, |page, cx| page.set_favorite(&path, !favorite, cx));
                    })
                    .child(icon(
                        if favorite { "star-filled" } else { "star" },
                        16.,
                        color,
                    )),
            )
    };
    // `external`: `absolute right-2 bottom-2 rounded bg-black/70 px-1.5
    // py-0.5 text-xs text-white`.
    let external = external_directory_for_path(&item.path, &env.external).is_some();
    let badge = external.then(|| {
        div()
            .absolute()
            .right(px(8.))
            .bottom(px(8.))
            .rounded(px(4.))
            .bg(gpui::hsla(0., 0., 0., 0.7))
            .px(px(6.))
            .py(px(2.))
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .text_color(gpui::white())
            .child(t(
                "dialog.screenshot_metadata.external_directories.badge",
                cx,
            ))
    });
    let footer = div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .flex()
        .flex_col()
        .px(px(8.))
        .pt(px(20.))
        .pb(px(6.))
        .text_size(px(text::XS))
        .line_height(px(text::XS_LINE))
        .text_color(gpui::hsla(0., 0., 1., 0.9))
        .bg(linear_gradient(
            0.,
            linear_color_stop(gpui::hsla(0., 0., 0., 0.7), 0.),
            linear_color_stop(gpui::hsla(0., 0., 0., 0.), 1.),
        ))
        .when(!compact, |d| {
            d.child(
                div()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
        })
        .child(div().truncate().child(date));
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
        .children(badge)
        .child(footer)
        .child(check)
        .child(star);

    let (path, kind) = (item.path.clone(), env.kind);
    let paths = env.paths.clone();
    TileShell::new(format!("shot-{}", item.path), selected, cx)
        .on_activate(move |window, cx| {
            let path = path.clone();
            let paths = paths.clone();
            let _ = weak.update(cx, |page, cx| {
                if window.modifiers().shift && page.has_selection(kind) {
                    page.select_in(kind, &path, true, true, cx);
                } else {
                    page.open_from_grid(kind, &path, &paths, cx);
                }
            });
        })
        .w_full()
        .h(px(env.card_height))
        .flex()
        .flex_col()
        .child(
            div()
                .group(group)
                .flex()
                .flex_col()
                .size_full()
                .child(media),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photos(names: &[&str]) -> Vec<ScreenshotLibraryImage> {
        names
            .iter()
            .map(|name| ScreenshotLibraryImage {
                path: (*name).to_string(),
                ..Default::default()
            })
            .collect()
    }

    fn rows(count: usize, columns: usize) -> Vec<GridRow> {
        let section = |_: usize| ("day".to_string(), "Day".to_string());
        let section: &dyn Fn(usize) -> (String, String) = &section;
        build_grid_rows(count, columns, 100., 10., Some(section)).0
    }

    #[test]
    fn a_rebuilt_grid_stays_on_the_same_photo() {
        let images = photos(&["a", "b", "c", "d", "e", "f"]);
        let old = rows(6, 2);
        // 30px into the second row of cards ("c" and "d").
        let top = old[2].top + 30.;
        let anchor = scroll_anchor(&old, &images, top);
        assert_eq!(anchor, Some(("c".to_string(), 30.)));
        // One column: "c" is the third row of cards.
        let new = rows(6, 1);
        assert_eq!(
            anchored_top(&new, &images, anchor.as_ref(), top),
            new[3].top + 30.
        );
    }

    #[test]
    fn a_deleted_anchor_keeps_the_pixel_top_and_the_top_stays_the_top() {
        let images = photos(&["a", "b"]);
        let old = rows(2, 1);
        assert_eq!(scroll_anchor(&old, &images, 0.), None);
        let anchor = Some(("gone".to_string(), 5.));
        assert_eq!(anchored_top(&old, &images, anchor.as_ref(), 77.), 77.);
    }
}
