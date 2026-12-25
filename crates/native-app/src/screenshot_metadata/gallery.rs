//! `ScreenshotGalleryView`, `ScreenshotAlbumGrid` and `GallerySelectionBar`:
//! the folder panel (the virtual folders and the tree), the folder's header
//! and settings menu, the grid, the world and people albums and the
//! selection bar.

use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui::{
    canvas, div, list, prelude::*, AnyElement, Context, Entity, EntityId, FontWeight, ListOffset,
    ScrollHandle, SharedString, Window,
};
use vrcx_0_core::screenshots::ScreenshotFacet;
use vrcx_0_native_kit::components::{icon, skeleton, spinner, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{current_locale, t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuEntry, MenuItem};
use vrcx_0_native_kit::page::{
    empty_state, loading_state, toolbar_actions, toolbar_icon_button, toolbar_view_menu,
};
use vrcx_0_native_kit::panels::ResizablePanelGroup;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{radius_md, text, theme};
use vrcx_0_native_kit::tile::TileShell;

use super::actions::error_or;
use super::grid::{scrolling_list, GridKind};
use super::values::{
    build_folder_tree, external_directory_for_path, find_folder, folder_contains, Density,
    FolderNode, GridSort, FAVORITES_FOLDER, PEOPLE_FOLDER, TIMELINE_FOLDER, WORLDS_FOLDER,
};
use super::{ScreenshotMetadataPage, Thumb};
use crate::dialogs::screenshot_share::{print_button, share_menu};

/// `ALBUM_TILE_MIN_WIDTH`, `ALBUM_TILE_GAP`, `ALBUM_CAPTION_HEIGHT`.
const ALBUM_MIN_WIDTH: f32 = 180.;
const ALBUM_GAP: f32 = 12.;
const ALBUM_CAPTION_HEIGHT: f32 = 60.;
const ALBUM_SECTION_HEIGHT: f32 = 40.;

/// Bumped when the facets or the unfriended ids change.
static ALBUM_REVISION: AtomicU64 = AtomicU64::new(0);

/// The cached album sections are stale.
pub(super) fn albums_changed() {
    ALBUM_REVISION.fetch_add(1, Ordering::Relaxed);
}

/// What the album sections are built from.
#[derive(PartialEq)]
struct AlbumsKey {
    page: EntityId,
    world: bool,
    revision: u64,
    roster: u64,
    user: SharedString,
    locale: &'static str,
}

/// One section of an album list: its label and its facets, as indices into
/// the world or people facets.
pub(super) struct AlbumSection {
    pub label: SharedString,
    pub items: Vec<usize>,
}

/// The album list's sections and rows, kept between frames.
#[derive(Default)]
struct Albums {
    key: Option<AlbumsKey>,
    sections: Rc<Vec<AlbumSection>>,
    /// The rows of `sections` and the column count they were built for.
    rows: Option<(usize, Rc<Vec<AlbumRow>>)>,
}

/// The rows: a header per labelled section, then runs of `columns` tiles.
fn album_rows(sections: &[AlbumSection], columns: usize) -> Vec<AlbumRow> {
    let mut rows = Vec::new();
    for (section, AlbumSection { label, items }) in sections.iter().enumerate() {
        if !label.is_empty() {
            rows.push(AlbumRow::Header(section));
        }
        for start in (0..items.len()).step_by(columns.max(1)) {
            let range = start..(start + columns.max(1)).min(items.len());
            rows.push(AlbumRow::Tiles { section, range });
        }
    }
    rows
}

/// `FolderTreeNode` / `VirtualFolderButton`'s row: `ghost sm`, full width.
#[allow(clippy::too_many_arguments)]
fn folder_row(
    id: SharedString,
    depth: usize,
    chevron: Option<bool>,
    glyph: &'static str,
    label: String,
    muted_label: bool,
    offline: Option<SharedString>,
    count: u32,
    selected: bool,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
    cx: &gpui::App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let fg = p.get("foreground");
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(32.))
        .px(px(8.))
        .ml(px(20. * depth as f32))
        .rounded(radius_md())
        .cursor_pointer()
        .text_size(px(text::SM))
        .when(selected, |d| d.bg(p.get("state-selected-surface")))
        .when(!selected, |d| {
            d.hover(|s| s.bg(p.get("state-hover-surface")))
        })
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(match chevron {
            Some(open) => icon(
                if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                14.,
                fg,
            )
            .flex_none()
            .into_any_element(),
            None => div().size(px(14.)).flex_none().into_any_element(),
        })
        .child(icon(glyph, 14., if muted_label { muted } else { fg }).flex_none())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(muted_label, |d| d.text_color(muted))
                .child(label),
        )
        // An offline external folder
        // (`dialog.screenshot_metadata.external_directories.offline`).
        .when_some(offline, |d, offline| {
            d.child(
                div()
                    .flex_none()
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(offline),
            )
        })
        .when(count > 0, |d| {
            d.child(
                div()
                    .flex_none()
                    .min_w(px(20.))
                    .text_right()
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(count.to_string()),
            )
        })
        .into_any_element()
}

impl ScreenshotMetadataPage {
    pub(super) fn gallery_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let folders = self.folder_panel(window, cx);
        let content = self.content_panel(window, cx);
        ResizablePanelGroup::new("screenshot-gallery-splitter", &self.split)
            .panel(folders)
            .handle(true)
            .panel(content)
            .size_full()
            .into_any_element()
    }

    // ------------------------------------------------------------ Folders

    fn tree_rows(
        &self,
        node: &FolderNode,
        depth: usize,
        rows: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        let contains = folder_contains(node, &self.selected_folder);
        let open = self
            .folder_open
            .get(&node.path)
            .copied()
            .unwrap_or(contains);
        let has_children = !node.children.is_empty();
        let selected = !node.synthetic && node.path == self.selected_folder;
        let label = if node.synthetic {
            t_with(
                "dialog.screenshot_metadata.year_group",
                &[("year", node.name.clone())],
                cx,
            )
            .to_string()
        } else {
            node.name.clone()
        };
        let path = node.path.clone();
        let synthetic = node.synthetic;
        let page = cx.weak_entity();
        rows.push(folder_row(
            SharedString::from(format!("screenshot-folder-{}", node.path)),
            depth,
            has_children.then_some(open),
            if synthetic {
                "calendar-range"
            } else {
                "folder"
            },
            label,
            synthetic,
            node.offline.then(|| {
                t(
                    "dialog.screenshot_metadata.external_directories.offline",
                    cx,
                )
            }),
            node.image_count,
            selected,
            move |_, cx| {
                let path = path.clone();
                let _ = page.update(cx, |page, cx| {
                    if has_children {
                        page.folder_open.insert(path.clone(), !open);
                    }
                    if !synthetic {
                        page.select_folder(&path, cx);
                    }
                    cx.notify();
                });
            },
            cx,
        ));
        if has_children && open {
            for child in &node.children {
                self.tree_rows(child, depth + 1, rows, cx);
            }
        }
    }

    fn folder_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let scanning = self.scan_status.as_ref().is_some_and(|s| s.running);
        let page = cx.weak_entity();
        let refresh = {
            let page = page;
            toolbar_icon_button(
                "screenshot-folders-refresh",
                "refresh-cw",
                t("common.actions.refresh", cx),
                false,
                false,
                scanning,
                move |_, _, cx| {
                    let _ = page.update(cx, |page, cx| page.refresh_gallery(true, cx));
                },
            )
        };
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .px(px(4.))
            .pb(px(8.))
            .child(
                div()
                    .text_size(px(text::SM))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("dialog.screenshot_metadata.folders", cx)),
            )
            .when(scanning, |d| {
                d.child(
                    div()
                        .truncate()
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .child(t("dialog.screenshot_metadata.scanning", cx)),
                )
            })
            .child(div().ml_auto().child(refresh));

        let external = self.active_external_directories();
        let roots = build_folder_tree(self.folder_tree.as_ref(), &external);
        let body: AnyElement = if self.tree_loading && self.folder_tree.is_none() {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(
                    [
                        ("screenshot-folders-skeleton-1", 220.),
                        ("screenshot-folders-skeleton-2", 180.),
                        ("screenshot-folders-skeleton-3", 140.),
                    ]
                    .map(|(id, width)| skeleton(id, width, 28., false, cx)),
                )
                .into_any_element()
        } else if !roots.is_empty() {
            let mut rows: Vec<AnyElement> = Vec::new();
            let people_count = if self.selected_folder == PEOPLE_FOLDER {
                self.albums(window, cx).1.len() as u32
            } else {
                0
            };
            let virtual_row = |id: &'static str,
                               glyph: &'static str,
                               key: &str,
                               count: u32,
                               folder: &'static str,
                               cx: &mut Context<Self>| {
                let page = cx.weak_entity();
                folder_row(
                    SharedString::from(id),
                    0,
                    None,
                    glyph,
                    t(key, cx).to_string(),
                    false,
                    None,
                    count,
                    self.selected_folder == folder,
                    move |_, cx| {
                        let _ = page.update(cx, |page, cx| page.select_folder(folder, cx));
                    },
                    cx,
                )
            };
            rows.push(virtual_row(
                "screenshot-folder-timeline",
                "gallery-vertical-end",
                "dialog.screenshot_metadata.timeline",
                roots.iter().map(|root| root.total_image_count).sum(),
                TIMELINE_FOLDER,
                cx,
            ));
            rows.push(virtual_row(
                "screenshot-folder-favorites",
                "star",
                "dialog.screenshot_metadata.favorites",
                self.favorite_images.len() as u32,
                FAVORITES_FOLDER,
                cx,
            ));
            rows.push(virtual_row(
                "screenshot-folder-worlds",
                "globe",
                "dialog.screenshot_metadata.worlds",
                self.world_facets.len() as u32,
                WORLDS_FOLDER,
                cx,
            ));
            rows.push(virtual_row(
                "screenshot-folder-people",
                "users",
                "dialog.screenshot_metadata.people",
                people_count,
                PEOPLE_FOLDER,
                cx,
            ));
            for root in &roots {
                self.tree_rows(root, 0, &mut rows, cx);
            }
            let handle = window
                .use_keyed_state("screenshot-folders-scroll", cx, |_, _| ScrollHandle::new())
                .read(cx)
                .clone();
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id("screenshot-folders-viewport")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&handle)
                        .p(px(4.))
                        .child(div().flex().flex_col().gap(px(4.)).children(rows)),
                )
                .child(smooth_wheel(
                    "screenshot-folders-smooth",
                    ScrollTarget::Handle(handle),
                    window,
                    cx,
                ))
                .into_any_element()
        } else {
            empty_state(
                t("dialog.screenshot_metadata.empty_folders", cx),
                Some(&t(
                    "dialog.screenshot_metadata.empty_folders_description",
                    cx,
                )),
                EmptyVariant::Panel,
                cx,
            )
            .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .pr(px(12.))
            .child(header)
            .child(body)
            .into_any_element()
    }

    // ------------------------------------------------------------ Content

    fn content_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let folder = self.selected_folder.clone();
        let is_favorites = folder == FAVORITES_FOLDER;
        let is_timeline = folder == TIMELINE_FOLDER;
        let album = folder == WORLDS_FOLDER || folder == PEOPLE_FOLDER;
        let loaded_list = is_favorites || is_timeline;
        let tree = build_folder_tree(self.folder_tree.as_ref(), &[]);
        let active = find_folder(&tree, &folder).or(tree.first());
        let active_path = if loaded_list || album {
            String::new()
        } else {
            self.folder_tree
                .as_ref()
                .and_then(|t| {
                    (!folder.is_empty())
                        .then(|| folder.clone())
                        .or_else(|| active.map(|a| a.path.clone()))
                        .or_else(|| Some(t.root_path.clone()))
                })
                .unwrap_or_default()
        };
        let mut title = active
            .map(|a| a.name.clone())
            .unwrap_or_else(|| t("dialog.screenshot_metadata.gallery", cx).to_string());
        let mut subtitle = if active_path.is_empty() {
            "\u{2014}".to_string()
        } else {
            active_path.clone()
        };
        if is_favorites {
            title = t("dialog.screenshot_metadata.favorites", cx).to_string();
            subtitle = if self.favorites_missing > 0 {
                t_with(
                    "dialog.screenshot_metadata.favorites_missing",
                    &[("count", self.favorites_missing.to_string())],
                    cx,
                )
                .to_string()
            } else {
                "\u{2014}".to_string()
            };
        } else if is_timeline {
            title = t("dialog.screenshot_metadata.timeline", cx).to_string();
            subtitle = t("dialog.screenshot_metadata.timeline_description", cx).to_string();
        } else if folder == WORLDS_FOLDER {
            title = t("dialog.screenshot_metadata.worlds", cx).to_string();
            subtitle = t("dialog.screenshot_metadata.worlds_description", cx).to_string();
        } else if folder == PEOPLE_FOLDER {
            title = t("dialog.screenshot_metadata.people", cx).to_string();
            subtitle = t("dialog.screenshot_metadata.people_description", cx).to_string();
        }

        let albums = album.then(|| self.albums(window, cx));
        let album_count: usize = albums.as_ref().map_or(0, |(_, sections)| {
            sections.iter().map(|s| s.items.len()).sum()
        });
        let count_label = if album {
            t_with(
                if folder == WORLDS_FOLDER {
                    "dialog.screenshot_metadata.world_album_count"
                } else {
                    "dialog.screenshot_metadata.people_album_count"
                },
                &[("count", album_count.to_string())],
                cx,
            )
        } else {
            t_with(
                "dialog.screenshot_metadata.image_count",
                &[("count", self.browse_images.len().to_string())],
                cx,
            )
        };

        let mut actions = toolbar_actions().child(
            div()
                .text_size(px(text::XS))
                .text_color(muted)
                .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                .child(count_label),
        );
        if is_favorites && self.favorites_missing > 0 {
            actions = actions.child(
                Button::new(
                    "screenshot-forget-missing",
                    t("dialog.screenshot_metadata.forget_missing_favorites", cx),
                )
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("trash-2")
                .on_click(
                    cx.listener(|page, _, window, cx| page.confirm_forget_missing(window, cx)),
                ),
            );
        }
        if !album {
            let can_pick = if loaded_list {
                !self.browse_images.is_empty()
            } else {
                active.is_some_and(|a| a.total_image_count > 0)
            };
            actions = actions
                .child(
                    Button::new(
                        "screenshot-lucky",
                        t("dialog.screenshot_metadata.feeling_lucky", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon("dices")
                    .disabled(!can_pick)
                    .on_click(cx.listener(move |page, _, _, cx| {
                        page.feeling_lucky(loaded_list, active_path.clone(), cx)
                    })),
                )
                .child(self.settings_menu(cx));
        }
        let header = div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(text::SM))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(text::XS))
                            .text_color(muted)
                            .child(subtitle),
                    ),
            )
            .child(actions);

        let body: AnyElement = match albums {
            Some((state, sections)) => self.album_grid(state, sections, window, cx),
            None => self.browse_body(window, cx),
        };
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .gap(px(12.))
            .pl(px(12.))
            .child(header)
            .child(body)
            .when(self.browse_sel.has() && !album, |d| {
                d.child(self.selection_bar(GridKind::Gallery, window, cx))
            })
            .into_any_element()
    }

    /// `ScreenshotGridSettingsMenu`.
    fn settings_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut menu = toolbar_view_menu("screenshot-grid-view", cx)
            .label(t("dialog.screenshot_metadata.grid_density", cx));
        for density in Density::ALL {
            menu = menu.entry(
                MenuItem::new(t(density.label_key(), cx))
                    .checked(self.density == density)
                    .keep_open()
                    .on_select(Self::act(cx, move |page, _, cx| {
                        page.density = density;
                        page.gallery_grid.invalidate();
                        page.results_grid.invalidate();
                        page.save_config(
                            vec![(super::DENSITY_KEY, density.value().to_string())],
                            cx,
                        );
                        cx.notify();
                    })),
            );
        }
        menu = menu
            .separator()
            .label(t("dialog.screenshot_metadata.sort", cx));
        for sort in GridSort::ALL {
            menu = menu.entry(
                MenuItem::new(t(sort.label_key(), cx))
                    .checked(self.gallery_sort == sort)
                    .keep_open()
                    .on_select(Self::act(cx, move |page, _, cx| {
                        page.gallery_sort = sort;
                        page.rebuild_browse();
                        // Another order starts at the top.
                        page.gallery_grid.reset();
                        page.save_config(vec![(super::SORT_KEY, sort.value().to_string())], cx);
                        cx.notify();
                    })),
            );
        }
        menu.into_any_element()
    }

    /// The "I'm Feeling Lucky" button.
    fn feeling_lucky(&mut self, loaded_list: bool, folder: String, cx: &mut Context<Self>) {
        if loaded_list {
            let count = self.browse_images.len();
            if count == 0 {
                return;
            }
            let index = (std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos() as usize)
                .unwrap_or(0))
                % count;
            let path = self.browse_images[index].path.clone();
            self.reset_search_results(false);
            self.open_detail_path(&path, true, cx);
            return;
        }
        self.run(
            cx,
            move |h| {
                h.screenshots()
                    .random_path_in_folder_tree(&folder)
                    .map_err(|e| e.to_string())
            },
            |page, result, cx| match result {
                Ok(Some(path)) => {
                    page.reset_search_results(false);
                    page.open_detail_path(&path, true, cx);
                }
                Ok(None) => {}
                Err(error) => {
                    let message =
                        error_or(error, || t("common.error.action_failed", cx).to_string());
                    Self::error_toast(message, cx);
                }
            },
        );
    }

    /// `ScreenshotGalleryGrid`: the error, the loading state, the empty
    /// state or the grid.
    fn browse_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let error = [&self.scan_error, &self.tree_error, &self.images_error]
            .into_iter()
            .find(|e| !e.is_empty())
            .cloned()
            .unwrap_or_default();
        let is_favorites = self.selected_folder == FAVORITES_FOLDER;
        let loading = if is_favorites {
            self.favorites_loading && self.favorite_images.is_empty()
        } else {
            (self.images_loading && self.browse_images.is_empty())
                || (self.tree_loading && self.folder_tree.is_none())
        };
        if !error.is_empty() && self.browse_images.is_empty() {
            return empty_state(
                t("dialog.screenshot_metadata.gallery_load_failed", cx),
                Some(&error),
                EmptyVariant::Panel,
                cx,
            )
            .into_any_element();
        }
        if loading {
            return loading_state(
                "screenshot-gallery-loading",
                t("dialog.screenshot_metadata.loading_gallery_description", cx),
                EmptyVariant::Panel,
                cx,
            )
            .into_any_element();
        }
        if self.browse_images.is_empty() {
            let (title, description) = if is_favorites {
                (
                    "dialog.screenshot_metadata.empty_favorites",
                    "dialog.screenshot_metadata.empty_favorites_description",
                )
            } else {
                (
                    "dialog.screenshot_metadata.empty_gallery",
                    "dialog.screenshot_metadata.empty_gallery_description",
                )
            };
            return empty_state(
                t(title, cx),
                Some(&t(description, cx)),
                EmptyVariant::Panel,
                cx,
            )
            .into_any_element();
        }
        let images = self.browse_images.clone();
        let timeline = self.is_timeline();
        self.image_grid(GridKind::Gallery, images, timeline, window, cx)
    }

    // ------------------------------------------------------------ Selection

    /// `GallerySelectionBar` with the export and share actions.
    pub(super) fn selection_bar(
        &self,
        kind: GridKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let count = self.sel(kind).paths.len();
        let all = self.sel(kind).all_selected(&self.keys(kind));
        let disabled = self.bulk_running;
        let selected: Vec<String> = self.sel(kind).paths.clone();
        // `deletablePaths`: the selection without the read-only external
        // folders' screenshots.
        let external = self.active_external_directories();
        let deletable: Vec<String> = selected
            .iter()
            .filter(|path| external_directory_for_path(path, &external).is_none())
            .cloned()
            .collect();
        let deletable_count = deletable.len();
        let ghost = |id: &'static str, label: SharedString| {
            Button::new(id, label)
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
        };
        let export = DropdownMenu::new(
            "screenshot-bar-export",
            ghost(
                "screenshot-bar-export-button",
                t("view.tools.gallery_selection.export_zip", cx),
            )
            .icon("file-archive")
            .disabled(disabled),
        )
        .align(Align::Center)
        .entry(MenuEntry::from(
            MenuItem::new(t("view.tools.gallery_selection.export_grouped", cx))
                .icon("folder-tree")
                .on_select(Self::act(cx, move |page, _, cx| {
                    let paths = page.sel(kind).paths.clone();
                    page.export_screenshots(paths, true, cx)
                })),
        ))
        .entry(MenuEntry::from(
            MenuItem::new(t("view.tools.gallery_selection.export_flat", cx))
                .icon("layers")
                .on_select(Self::act(cx, move |page, _, cx| {
                    let paths = page.sel(kind).paths.clone();
                    page.export_screenshots(paths, false, cx)
                })),
        ));
        let pill = div()
            // Clicks on the pill must not reach the tiles under it; the
            // wheel still scrolls them.
            .block_mouse_except_scroll()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .max_w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("popover"))
            .shadow_md()
            .px(px(8.))
            .py(px(4.))
            .child(div().px(px(8.)).text_size(px(text::SM)).child(t_with(
                "view.tools.gallery_selection.count",
                &[("count", count.to_string())],
                cx,
            )))
            .child(
                ghost(
                    "screenshot-bar-select-all",
                    if all {
                        t("view.tools.gallery_selection.deselect_all", cx)
                    } else {
                        t("view.tools.gallery_selection.select_all", cx)
                    },
                )
                .on_click(cx.listener(move |page, _, _, cx| {
                    let keys = page.keys(kind);
                    page.sel_mut(kind).toggle_all(&keys);
                    cx.notify();
                })),
            )
            .child(
                ghost("screenshot-bar-clear", t("common.actions.clear", cx)).on_click(cx.listener(
                    move |page, _, _, cx| {
                        page.sel_mut(kind).clear();
                        cx.notify();
                    },
                )),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.))
                    .child(export)
                    .child(print_button(
                        "screenshot-bar-print",
                        &self.session,
                        selected.clone(),
                        disabled,
                        cx,
                    ))
                    .child(share_menu(
                        "screenshot-bar-share",
                        &self.session,
                        selected,
                        disabled,
                        window,
                        cx,
                    ))
                    // No delete when nothing selected can be deleted
                    // (`onDelete` unset).
                    .when(deletable_count > 0, |d| {
                        let label = if deletable_count < count {
                            t_with(
                                "view.tools.gallery_selection.delete_unlocked",
                                &[("count", deletable_count.to_string())],
                                cx,
                            )
                        } else {
                            t("common.actions.delete", cx)
                        };
                        d.child(
                            ghost("screenshot-bar-delete", label)
                                .icon("trash-2")
                                .disabled(disabled)
                                .on_click(cx.listener(move |page, _, window, cx| {
                                    page.delete_screenshots(deletable.clone(), window, cx)
                                })),
                        )
                    }),
            );
        div()
            .absolute()
            .bottom(px(16.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .px(px(8.))
            .child(pill)
            .into_any_element()
    }

    // ------------------------------------------------------------ Albums

    /// The sections of the album list: the worlds in one, the people in
    /// friends, former friends and others.
    fn albums(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<Albums>, Rc<Vec<AlbumSection>>) {
        let state = window.use_keyed_state("screenshot-albums", cx, |_, _| Albums::default());
        let world = self.selected_folder == WORLDS_FOLDER;
        let session = self.session.read(cx);
        let key = AlbumsKey {
            page: cx.entity_id(),
            world,
            revision: ALBUM_REVISION.load(Ordering::Relaxed),
            roster: session.roster_revision,
            user: session.user_id.clone(),
            locale: current_locale(cx),
        };
        if state.read(cx).key.as_ref() != Some(&key) {
            let sections = if world {
                vec![AlbumSection {
                    label: SharedString::default(),
                    items: (0..self.world_facets.len()).collect(),
                }]
            } else {
                self.people_sections(cx)
            };
            state.update(cx, |albums, _| {
                albums.key = Some(key);
                albums.sections = Rc::new(sections);
                albums.rows = None;
            });
        }
        let sections = state.read(cx).sections.clone();
        (state, sections)
    }

    /// The facets an album list's indices point into.
    fn album_facets(&self, world: bool) -> &[ScreenshotFacet] {
        if world {
            &self.world_facets
        } else {
            &self.people_facets
        }
    }

    /// `ScreenshotAlbumGrid`.
    fn album_grid(
        &mut self,
        albums: Entity<Albums>,
        sections: Rc<Vec<AlbumSection>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !sections.iter().any(|s| !s.items.is_empty()) {
            return empty_state(
                t("dialog.screenshot_metadata.empty_albums", cx),
                Some(&t(
                    "dialog.screenshot_metadata.empty_albums_description",
                    cx,
                )),
                EmptyVariant::Panel,
                cx,
            )
            .into_any_element();
        }
        let width = window.use_keyed_state("screenshot-album-width", cx, |_, _| 0f32);
        let measured = *width.read(cx);
        let columns = (((measured - 12. + ALBUM_GAP) / (ALBUM_MIN_WIDTH + ALBUM_GAP)).floor()
            as usize)
            .max(1);
        let tile_width =
            ((measured - 12. - ALBUM_GAP * (columns as f32 - 1.)) / columns as f32).max(80.);
        let cover_height = (tile_width * 9. / 16.).round();
        let row_height = cover_height + ALBUM_CAPTION_HEIGHT + ALBUM_GAP;

        let cached = albums
            .read(cx)
            .rows
            .as_ref()
            .filter(|(built_for, _)| *built_for == columns)
            .map(|(_, rows)| rows.clone());
        let rows = cached.unwrap_or_else(|| {
            let rows = Rc::new(album_rows(&sections, columns));
            albums.update(cx, |albums, _| albums.rows = Some((columns, rows.clone())));
            rows
        });
        let key = format!("{}:{columns}:{}", self.selected_folder, rows.len());
        if self.album_key != key {
            let old = self.album_list.item_count();
            self.album_list.splice(0..old, rows.len());
            if !self.album_key.starts_with(&self.selected_folder) {
                self.album_list.scroll_to(ListOffset {
                    item_ix: 0,
                    offset_in_item: px(0.),
                });
            }
            self.album_key = key;
        }
        let world = self.selected_folder == WORLDS_FOLDER;
        let state = self.album_list.clone();
        let rows_list = list(
            state.clone(),
            cx.processor(move |this, ix: usize, _window, cx| match rows.get(ix) {
                None => div().into_any_element(),
                Some(AlbumRow::Header(section)) => {
                    let Some(AlbumSection { label, items }) = sections.get(*section) else {
                        return div().into_any_element();
                    };
                    let muted = theme(cx).palette().get("muted-foreground");
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(ALBUM_SECTION_HEIGHT))
                        .px(px(4.))
                        .child(
                            div()
                                .text_size(px(text::SM))
                                .font_weight(FontWeight::MEDIUM)
                                .child(label.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(text::XS))
                                .text_color(muted)
                                .child(items.len().to_string()),
                        )
                        .into_any_element()
                }
                Some(AlbumRow::Tiles { section, range }) => {
                    let items = sections
                        .get(*section)
                        .and_then(|s| s.items.get(range.clone()))
                        .unwrap_or_default();
                    for &index in items {
                        let wanted = this
                            .album_facets(world)
                            .get(index)
                            .filter(|f| this.thumb(&f.cover_path).is_none())
                            .map(|f| f.cover_path.clone());
                        if let Some(path) = wanted {
                            this.request_thumbnail(&path, cx);
                        }
                    }
                    let page: &Self = this;
                    let facets = page.album_facets(world);
                    div()
                        .flex()
                        .gap(px(ALBUM_GAP))
                        .w_full()
                        .h(px(row_height))
                        .pb(px(ALBUM_GAP))
                        .children(items.iter().filter_map(|&i| facets.get(i)).map(|facet| {
                            div().flex_none().w(px(tile_width)).child(album_card(
                                page,
                                facet,
                                tile_width,
                                cover_height,
                                world,
                                cx,
                            ))
                        }))
                        .into_any_element()
                }
            }),
        )
        .size_full();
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
            .child(measure)
            .child(scrolling_list(
                "screenshot-album-grid",
                &state,
                rows_list,
                window,
                cx,
            ))
            .into_any_element()
    }

    /// `openScreenshotAlbum`.
    fn open_album(&mut self, world: bool, id: String, cx: &mut Context<Self>) {
        let (people, worlds) = if world {
            (vec![], vec![id])
        } else {
            (vec![id], vec![])
        };
        self.scope = super::values::SearchScope {
            people,
            worlds,
            ..Default::default()
        };
        self.draft.clear();
        self.combo_text_stale = true;
        let scope = self.scope.clone();
        self.run_search(scope, cx);
    }
}

/// A row of the album list, by section index.
#[derive(Debug, PartialEq)]
enum AlbumRow {
    Header(usize),
    Tiles { section: usize, range: Range<usize> },
}

/// `ScreenshotAlbumCard`.
fn album_card(
    page: &ScreenshotMetadataPage,
    facet: &ScreenshotFacet,
    width: f32,
    cover_height: f32,
    world: bool,
    cx: &mut Context<ScreenshotMetadataPage>,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let name = if facet.name.is_empty() {
        facet.id.clone()
    } else {
        facet.name.clone()
    };
    let cover: AnyElement = match page.thumb(&facet.cover_path) {
        Some(Thumb::Ready(path)) => RemoteImage::new(path.clone())
            .size_hint(width.ceil())
            .fallback(icon("image", 16., muted))
            .into_any_element(),
        Some(Thumb::Loading) => spinner(format!("album-spin-{}", facet.id), cx).into_any_element(),
        _ => icon("image", 16., muted).into_any_element(),
    };
    let id = facet.id.clone();
    let weak = cx.weak_entity();
    TileShell::new(format!("album-{}", facet.id), false, cx)
        .on_activate(move |_, cx| {
            let id = id.clone();
            let _ = weak.update(cx, |page, cx| page.open_album(world, id, cx));
        })
        .w_full()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .h(px(cover_height))
                .overflow_hidden()
                .bg(p.get("muted"))
                .child(cover),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .p(px(8.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .child(name),
                )
                .child(
                    div()
                        .text_size(px(text::XS))
                        .text_color(muted)
                        .child(t_with(
                            "dialog.screenshot_metadata.image_count",
                            &[("count", facet.count.to_string())],
                            cx,
                        )),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod album_tests {
    use super::*;

    #[test]
    fn rows_head_labelled_sections_and_chunk_their_tiles() {
        let sections = [
            AlbumSection {
                label: SharedString::default(),
                items: vec![4, 2, 0],
            },
            AlbumSection {
                label: "Friends".into(),
                items: vec![1],
            },
        ];
        assert_eq!(
            album_rows(&sections, 2),
            [
                AlbumRow::Tiles {
                    section: 0,
                    range: 0..2
                },
                AlbumRow::Tiles {
                    section: 0,
                    range: 2..3
                },
                AlbumRow::Header(1),
                AlbumRow::Tiles {
                    section: 1,
                    range: 0..1
                },
            ]
        );
    }
}
