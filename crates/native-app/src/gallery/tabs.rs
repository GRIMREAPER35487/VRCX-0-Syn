//! The gallery's tabs: `GalleryTabs`, `GalleryFileTab`, `GalleryPrintsTab`,
//! `GallerySelectionBar` and `MediaLibraryToolbar`.

use std::collections::BTreeSet;
use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, Context, FontWeight, SharedString, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::{
    alert, AlertVariant, Button, ButtonSize, ButtonVariant, ToggleGroup, ToggleGroupVariant,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::MenuItem;
use vrcx_0_native_kit::page::{loading_state, toolbar_overflow_menu};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::model::{
    extract_file_id, favorite_warning_key, file_id, latest_file_url, print_image,
    usable_without_vrc_plus, useful_display_name, visible_prints, ProfileField, Tab, PRINT_FILTERS,
    PRINT_TILE_ASPECT_RATIO,
};
use super::tiles::{Fit, GridSpec, MediaAction, MediaAssetTile, MediaBadge};
use super::GalleryPage;
use crate::entity::actions::image_preview;
use crate::entity::user::image_url;

/// `GalleryViewParts`' `min-h-72`.
const STATE_MIN_HEIGHT: f32 = 288.;

/// What a selection bar acts on.
struct Bar {
    tab: Tab,
    selected: Vec<String>,
    deletable: Vec<String>,
    all_selected: bool,
}

impl GalleryPage {
    /// The keys the tab's selection is made of: every file, or the prints
    /// the filter shows.
    pub(super) fn visible_keys(&self, tab: Tab) -> Vec<String> {
        let rows = &self.assets[tab.index()];
        match tab {
            Tab::Prints => visible_prints(rows, self.filter, &self.favorites.ids)
                .iter()
                .map(|print| file_id(print).to_string())
                .collect(),
            _ => rows.iter().map(|file| file_id(file).to_string()).collect(),
        }
    }

    /// The profile field a file tab sets.
    fn field_of(tab: Tab) -> Option<ProfileField> {
        tab.profile_field()
    }

    /// The file the profile uses now on a file tab.
    fn active_file_id(&self, tab: Tab) -> String {
        let Some(field) = Self::field_of(tab) else {
            return String::new();
        };
        extract_file_id(
            self.profile
                .as_ref()
                .and_then(|p| p.get(field.url_field()))
                .and_then(Value::as_str)
                .unwrap_or(""),
        )
    }

    /// `GalleryTabs`: the tab list and the active tab.
    pub(super) fn tabs_section(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = cx.weak_entity();
        let labels: Vec<SharedString> = super::model::TAB_ORDER
            .iter()
            .map(|tab| {
                format!(
                    "{} {}",
                    t(tab.title_key(), cx),
                    super::model::tab_count(self.assets[tab.index()].len())
                )
                .into()
            })
            .collect();
        let tabs = vrcx_0_native_kit::components::Tabs::new("gallery-tabs", labels)
            .selected(self.tab.index())
            .on_select(move |index, _, cx| {
                if let Some(tab) = super::model::TAB_ORDER.get(index) {
                    let tab = *tab;
                    let _ = page.update(cx, |page, cx| page.set_tab(tab, cx));
                }
            });
        let content = match self.tab {
            Tab::Prints => self.prints_tab(window, cx),
            tab => self.file_tab(tab, window, cx),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(8.))
            .child(div().flex().flex_wrap().child(tabs))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .flex_col()
                    .relative()
                    .child(content),
            )
            .into_any_element()
    }

    /// `MediaLibraryToolbar`.
    fn library_toolbar(leading: Option<AnyElement>, actions: Vec<AnyElement>) -> AnyElement {
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .py(px(8.))
            .child(div().flex().min_w_0().flex_1().children(leading))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .children(actions),
            )
            .into_any_element()
    }

    /// The Upload and Paste image buttons.
    fn upload_buttons(&self, tab: Tab, disabled: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let id = tab.key();
        vec![
            Button::new((id, 1usize), t("dialog.gallery_icons.upload", cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("upload")
                .disabled(disabled)
                .on_click(cx.listener(move |page, _, _, cx| page.begin_upload(tab, cx)))
                .into_any_element(),
            Button::new((id, 2usize), t("dialog.gallery_icons.paste_upload", cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("clipboard-paste")
                .disabled(disabled)
                .on_click(cx.listener(move |page, _, _, cx| page.paste_upload(tab, cx)))
                .into_any_element(),
        ]
    }

    /// `EmptyState` of the gallery.
    fn empty(title: impl Into<SharedString>, icon: &'static str) -> Empty {
        Empty::new(title).variant(EmptyVariant::Page).icon(icon)
    }

    // ------------------------------------------------------------ File tab

    /// `GalleryFileTab`.
    fn file_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let index = tab.index();
        let field = Self::field_of(tab).unwrap_or(ProfileField::Banner);
        let supporter = self.is_supporter(cx);
        let files = self.assets[index].clone();
        let loading = self.loading[index] || self.profile_loading;
        let upload_busy = self.uploading.is_some() || self.clipboard_pasting || self.upload_pending;
        let active_id = self.active_file_id(tab);
        let is_locked = move |file: &Value| !supporter && !usable_without_vrc_plus(field, file);
        let has_locked = files.iter().any(is_locked);
        let selection = &self.selections[index];
        let keys = self.visible_keys(tab);
        let selected: Vec<String> = keys
            .iter()
            .filter(|k| selection.contains(k))
            .cloned()
            .collect();
        let deletable: Vec<String> = selected
            .iter()
            .filter(|id| **id != active_id)
            .cloned()
            .collect();
        let selection_active = selection.has_selection();
        let all_selected = selection.is_all_selected(&keys);

        // The clear action of the overflow menu.
        let clear_label = t(
            if tab == Tab::Gallery {
                "dialog.gallery_icons.clear_banner"
            } else {
                "dialog.gallery_icons.clear_profile_icon"
            },
            cx,
        );
        let can_clear = !active_id.is_empty()
            && !self.profile_loading
            && self.profile_error.is_empty()
            && self.mutating.is_empty();
        let page = cx.weak_entity();
        let overflow =
            toolbar_overflow_menu(("gallery-overflow", index), cx).entries([MenuItem::new(
                clear_label,
            )
            .icon("x")
            .destructive()
            .disabled(!can_clear)
            .on_select(move |_, cx| {
                let _ = page.update(cx, |page, cx| {
                    page.set_profile_field(field, String::new(), cx)
                });
            })]);
        let mut actions = self.upload_buttons(tab, upload_busy, cx);
        actions.push(overflow.into_any_element());
        let toolbar = Self::library_toolbar(None, actions);

        let notice = (has_locked && !loading).then(|| {
            div().mb(px(8.)).child(alert(
                t("dialog.gallery_icons.locked_title", cx),
                t("dialog.gallery_icons.locked_description", cx),
                AlertVariant::Default,
                cx,
            ))
        });

        let body = if loading {
            div()
                .min_h(px(STATE_MIN_HEIGHT))
                .child(loading_state("gallery-loading", "", EmptyVariant::Page, cx))
                .into_any_element()
        } else if !self.profile_error.is_empty() {
            Self::empty(self.profile_error.clone(), "image").into_any_element()
        } else if !files.is_empty() {
            let endpoint = self.session.read(cx).endpoint.clone();
            let page = cx.weak_entity();
            let picked: Rc<BTreeSet<String>> = Rc::new(selected.iter().cloned().collect());
            let mutating = self.mutating.clone();
            let has_user = self.target.is_some();
            let density = self.density.config();
            let grid = self.grids[index].clone();
            let spec = GridSpec {
                min_tile_width: density.file_tile_min_width,
                gap: density.tile_grid_gap,
                aspect_ratio: tab.tile_aspect(),
                extra_height: 0.,
            };
            let render =
                move |file: &Value, width: f32, height: f32, _: &mut Window, cx: &mut gpui::App| {
                    file_tile(
                        FileTile {
                            tab,
                            field,
                            file,
                            endpoint: &endpoint,
                            active_id: &active_id,
                            locked: is_locked(file),
                            mutating: &mutating,
                            has_user,
                            selected: picked.contains(file_id(file)),
                            selection_active,
                            page: page.clone(),
                        },
                        width,
                        height,
                        cx,
                    )
                };
            grid.render(
                "gallery-file-grid",
                Rc::new(files),
                spec,
                tab.key(),
                render,
                window,
                cx,
            )
        } else {
            let upload = Button::new("gallery-empty-upload", t("dialog.gallery_icons.upload", cx))
                .variant(ButtonVariant::Link)
                .disabled(upload_busy)
                .on_click(cx.listener(move |page, _, _, cx| page.begin_upload(tab, cx)));
            Self::empty(t("empty_state.gallery_images_title", cx), "upload")
                .description(t("empty_state.gallery_images_description", cx))
                .child(upload)
                .into_any_element()
        };

        let bar = (!selected.is_empty()).then(|| {
            self.selection_bar(
                Bar {
                    tab,
                    selected,
                    deletable,
                    all_selected,
                },
                cx,
            )
        });
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(toolbar)
            .children(notice)
            .child(div().flex_1().min_h_0().child(body))
            .children(bar)
            .into_any_element()
    }

    // ------------------------------------------------------------ Prints tab

    /// `GalleryPrintsTab`.
    fn prints_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tab = Tab::Prints;
        let index = tab.index();
        let supporter = self.is_supporter(cx);
        let loading = self.loading[index];
        let upload_disabled =
            !supporter || self.uploading.is_some() || self.clipboard_pasting || self.upload_pending;
        let favorites = self.favorites.ids.clone();
        let prints = visible_prints(&self.assets[index], self.filter, &favorites);
        let keys = self.visible_keys(tab);
        let selection = &self.selections[index];
        let selected: Vec<String> = keys
            .iter()
            .filter(|k| selection.contains(k))
            .cloned()
            .collect();
        let deletable: Vec<String> = selected
            .iter()
            .filter(|id| !favorites.contains(id))
            .cloned()
            .collect();
        let selection_active = selection.has_selection();
        let all_selected = selection.is_all_selected(&keys);

        // The notice: a favourite warning, a cleanup warning, or what the
        // last cleanup deleted.
        let notice = self.print_notice(cx);

        let filter_labels: Vec<SharedString> = PRINT_FILTERS
            .iter()
            .map(|filter| t(filter.label_key(), cx))
            .collect();
        let page = cx.weak_entity();
        let leading = ToggleGroup::new("gallery-prints-filter", filter_labels)
            .variant(ToggleGroupVariant::Outline)
            .separators()
            .selected(Some(self.filter.index()))
            .on_select(move |i, _, cx| {
                if let Some(filter) = PRINT_FILTERS.get(i) {
                    let filter = *filter;
                    let _ = page.update(cx, |page, cx| page.set_filter(filter, cx));
                }
            })
            .into_any_element();
        let toolbar =
            Self::library_toolbar(Some(leading), self.upload_buttons(tab, upload_disabled, cx));

        let body = if loading {
            div()
                .min_h(px(STATE_MIN_HEIGHT))
                .child(loading_state("gallery-loading", "", EmptyVariant::Page, cx))
                .into_any_element()
        } else if !prints.is_empty() {
            let endpoint = self.session.read(cx).endpoint.clone();
            let page = cx.weak_entity();
            let picked: Rc<BTreeSet<String>> = Rc::new(selected.iter().cloned().collect());
            let mutating = self.mutating.clone();
            let favorite_mutating = self.favorite_mutating.clone();
            let bulk_running = self.bulk_running;
            let favorite_ids: Rc<BTreeSet<String>> = Rc::new(favorites.iter().cloned().collect());
            let density = self.density.config();
            let grid = self.grids[index].clone();
            let spec = GridSpec {
                min_tile_width: density.prints_tile_min_width,
                gap: density.tile_grid_gap,
                aspect_ratio: PRINT_TILE_ASPECT_RATIO,
                extra_height: 0.,
            };
            let render = move |print: &Value,
                               width: f32,
                               height: f32,
                               _: &mut Window,
                               cx: &mut gpui::App| {
                let id = file_id(print).to_string();
                let favorite = favorite_ids.contains(&id);
                let busy =
                    mutating == format!("prints:{id}") || favorite_mutating == id || bulk_running;
                print_tile(
                    PrintTile {
                        print,
                        id,
                        endpoint: &endpoint,
                        favorite,
                        busy,
                        selected: picked.contains(file_id(print)),
                        selection_active,
                        page: page.clone(),
                    },
                    width,
                    height,
                    cx,
                )
            };
            grid.render(
                "gallery-print-grid",
                Rc::new(prints),
                spec,
                self.filter.key(),
                render,
                window,
                cx,
            )
        } else {
            let refresh = Button::new(
                "gallery-prints-refresh",
                t("dialog.gallery_icons.refresh", cx),
            )
            .variant(ButtonVariant::Link)
            .on_click(cx.listener(|page, _, _, cx| page.refresh_tab(Tab::Prints, cx)));
            Self::empty(t("empty_state.prints_title", cx), "image")
                .description(t("empty_state.prints_description", cx))
                .child(refresh)
                .into_any_element()
        };

        let bar = (!selected.is_empty()).then(|| {
            self.selection_bar(
                Bar {
                    tab,
                    selected,
                    deletable,
                    all_selected,
                },
                cx,
            )
        });
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(toolbar)
            .children(notice)
            .child(div().flex_1().min_h_0().child(body))
            .children(bar)
            .into_any_element()
    }

    /// The prints notice (`noticeMessage`).
    fn print_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = theme(cx).palette().clone();
        let warning = self.favorites.warning.as_ref().map(|w| {
            let key = favorite_warning_key(Some("too_many_favorites"));
            t_with(
                key,
                &[
                    ("favorites", w.favorites.to_string()),
                    ("max", w.max.to_string()),
                    ("over", w.over.to_string()),
                ],
                cx,
            )
        });
        // No session event reports an auto-cleanup yet (`lastCleanup`), so
        // only the favourite warning shows.
        let is_warning = warning.is_some();
        let message = warning?;
        let color = if is_warning {
            p.get("destructive")
        } else {
            p.get("card-foreground")
        };
        Some(
            div()
                .mb(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(10.))
                .py(px(8.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.get("border"))
                .bg(p.get("card"))
                .text_size(px(text::SM))
                .text_color(color)
                .when(is_warning, |el| {
                    el.child(vrcx_0_native_kit::components::icon(
                        "triangle-alert",
                        16.,
                        color,
                    ))
                })
                .child(message)
                .into_any_element(),
        )
    }

    // ------------------------------------------------------------ Selection bar

    /// `GallerySelectionBar`.
    fn selection_bar(&self, bar: Bar, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let tab = bar.tab;
        let count = bar.selected.len();
        let disabled = self.bulk_running;
        let ghost = |id: &'static str, label: SharedString| {
            Button::new(id, label)
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
        };

        let status: SharedString = match self.bulk_progress {
            Some((done, total)) => t_with(
                "view.tools.gallery_selection.deleting_progress",
                &[("done", done.to_string()), ("total", total.to_string())],
                cx,
            ),
            None => t_with(
                "view.tools.gallery_selection.count",
                &[("count", count.to_string())],
                cx,
            ),
        };
        let mut pill = div()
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
            .child(
                div()
                    .px(px(8.))
                    .text_size(px(text::SM))
                    .font_weight(FontWeight::NORMAL)
                    .child(status),
            );

        if self.bulk_progress.is_some() {
            pill = pill.child(
                ghost("gallery-bar-cancel", t("common.actions.cancel", cx)).on_click(cx.listener(
                    |page, _, _, cx| {
                        page.bulk_cancel.set(true);
                        cx.notify();
                    },
                )),
            );
            return Self::bar_anchor(pill);
        }

        let keys = self.visible_keys(tab);
        pill = pill
            .child(
                ghost(
                    "gallery-bar-select-all",
                    if bar.all_selected {
                        t("view.tools.gallery_selection.deselect_all", cx)
                    } else {
                        t("view.tools.gallery_selection.select_all", cx)
                    },
                )
                .on_click(cx.listener(move |page, _, _, cx| {
                    page.selections[tab.index()].toggle_select_all(&keys);
                    cx.notify();
                })),
            )
            .child(
                ghost("gallery-bar-clear", t("common.actions.clear", cx)).on_click(cx.listener(
                    move |page, _, _, cx| {
                        page.selections[tab.index()].clear();
                        cx.notify();
                    },
                )),
            );

        if tab == Tab::Prints {
            let (a, b) = (bar.selected.clone(), bar.selected.clone());
            pill = pill
                .child(
                    ghost(
                        "gallery-bar-favorite",
                        t("view.tools.prints_favorites.favorite", cx),
                    )
                    .icon("star")
                    .disabled(disabled)
                    .on_click(
                        cx.listener(move |page, _, _, cx| page.bulk_favorite(a.clone(), true, cx)),
                    ),
                )
                .child(
                    ghost(
                        "gallery-bar-unfavorite",
                        t("view.tools.prints_favorites.unfavorite", cx),
                    )
                    .icon("star-off")
                    .disabled(disabled)
                    .on_click(
                        cx.listener(move |page, _, _, cx| page.bulk_favorite(b.clone(), false, cx)),
                    ),
                );
        }

        let deletable = bar.deletable.clone();
        let locked = count - deletable.len();
        let mut delete = ghost(
            "gallery-bar-delete",
            if deletable.len() < count {
                t_with(
                    "view.tools.gallery_selection.delete_unlocked",
                    &[("count", deletable.len().to_string())],
                    cx,
                )
            } else {
                t("common.actions.delete", cx)
            },
        )
        .icon("trash-2")
        .disabled(disabled || deletable.is_empty())
        .on_click(cx.listener(move |page, _, window, cx| {
            page.bulk_delete(tab, deletable.clone(), locked, window, cx)
        }));
        if bar.deletable.is_empty() {
            delete = delete.title(t("view.tools.gallery_selection.delete_locked", cx));
        }
        pill = pill.child(delete);
        Self::bar_anchor(pill)
    }

    /// The bar sits at the bottom of the tab.
    fn bar_anchor(pill: gpui::Div) -> AnyElement {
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
}

// ------------------------------------------------------------ Tiles

struct FileTile<'a> {
    tab: Tab,
    field: ProfileField,
    file: &'a Value,
    endpoint: &'a str,
    active_id: &'a str,
    locked: bool,
    mutating: &'a str,
    has_user: bool,
    selected: bool,
    selection_active: bool,
    page: gpui::WeakEntity<GalleryPage>,
}

/// `GalleryFileCard`.
fn file_tile(tile: FileTile, width: f32, height: f32, cx: &mut gpui::App) -> AnyElement {
    let FileTile {
        tab,
        field,
        file,
        endpoint,
        active_id,
        locked,
        mutating,
        has_user,
        selected,
        selection_active,
        page,
    } = tile;
    let id = file_id(file).to_string();
    let url = image_url(
        &latest_file_url(file),
        if tab == Tab::Icons { 256 } else { 512 },
        endpoint,
    );
    let display = useful_display_name(file);
    let is_current = active_id == id;
    let busy = mutating == format!("{}:{id}", tab.key())
        || mutating == format!("{}:{id}", field.key())
        || mutating == format!("{}:clear", field.key());
    let primary_label = t(
        if tab == Tab::Icons {
            "dialog.gallery_icons.use_profile_icon"
        } else {
            "dialog.gallery_icons.use_banner"
        },
        cx,
    );
    let has_primary = !is_current && !locked;
    let primary_disabled = busy || !has_user;
    let can_use = has_primary && !primary_disabled;
    let title = if display.is_empty() {
        t(tab.title_key(), cx).to_string()
    } else {
        display.clone()
    };
    let preview = {
        let (url, title) = (url.clone(), title.clone());
        move |window: &mut gpui::Window, cx: &mut gpui::App| {
            image_preview((url.clone(), title.clone()), window, cx)
        }
    };
    let set_profile = {
        let (page, id) = (page.clone(), id.clone());
        move |_: &mut gpui::Window, cx: &mut gpui::App| {
            let id = id.clone();
            let _ = page.update(cx, |page, cx| page.set_profile_field(field, id, cx));
        }
    };

    let preview_action = (!url.is_empty()).then(|| {
        MediaAction::new("preview", t("common.actions.open", cx))
            .icon("eye")
            .on_select(preview.clone())
    });
    let use_action = (has_primary && !can_use).then(|| {
        MediaAction::new("use-profile-media", primary_label.clone())
            .icon("check")
            .disabled(primary_disabled)
            .on_select(set_profile.clone())
    });
    let delete_action = {
        let (page, id) = (page.clone(), id.clone());
        MediaAction::new(
            "delete",
            t(
                if is_current {
                    "view.tools.gallery_selection.delete_locked_in_use"
                } else {
                    "common.actions.delete"
                },
                cx,
            ),
        )
        .icon("trash-2")
        .destructive()
        .disabled(busy || is_current)
        .on_select({
            move |window, cx| {
                let id = id.clone();
                let _ = page.update(cx, |page, cx| page.delete_file(tab, id, window, cx));
            }
        })
    };
    let toggle = {
        let (page, id) = (page.clone(), id.clone());
        move |checked: bool, shift: bool, _: &mut gpui::Window, cx: &mut gpui::App| {
            let id = id.clone();
            let _ = page.update(cx, |page, cx| {
                let keys = page.visible_keys(tab);
                page.selections[tab.index()].select_item(&keys, &id, checked, shift);
                cx.notify();
            });
        }
    };

    MediaAssetTile::new(
        SharedString::from(format!("gallery-file-{id}")),
        width,
        height,
    )
    .image_url(url)
    .fit(if tab == Tab::Gallery {
        Fit::Cover
    } else {
        Fit::Contain
    })
    .current(is_current, t("dialog.gallery_icons.current", cx))
    .locked(locked)
    .menu_label(t("accessibility.more", cx))
    .placeholder("image")
    .hide_content()
    .selectable(selected, selection_active, toggle)
    .on_preview(preview.clone())
    .on_media_click(move |window, cx| {
        if can_use {
            set_profile(window, cx)
        } else {
            preview(window, cx)
        }
    })
    .media_hover_label(if locked {
        t("dialog.inventory.requires_vrc_plus", cx)
    } else if can_use {
        primary_label
    } else {
        SharedString::default()
    })
    .menu_actions([preview_action, use_action, Some(delete_action)])
    .into_any_element()
}

struct PrintTile<'a> {
    print: &'a Value,
    id: String,
    endpoint: &'a str,
    favorite: bool,
    busy: bool,
    selected: bool,
    selection_active: bool,
    page: gpui::WeakEntity<GalleryPage>,
}

/// The print card of `GalleryPrintsTab`.
fn print_tile(tile: PrintTile, width: f32, height: f32, cx: &mut gpui::App) -> AnyElement {
    let PrintTile {
        print,
        id,
        endpoint,
        favorite,
        busy,
        selected,
        selection_active,
        page,
    } = tile;
    let url = image_url(&print_image(print), 512, endpoint);
    let note = print
        .get("note")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let title = if note.is_empty() {
        t("dialog.gallery_icons.prints", cx).to_string()
    } else {
        note
    };
    let preview = {
        let (url, title) = (url.clone(), title);
        move |window: &mut gpui::Window, cx: &mut gpui::App| {
            image_preview((url.clone(), title.clone()), window, cx)
        }
    };
    let toggle = {
        let (page, id) = (page.clone(), id.clone());
        move |checked: bool, shift: bool, _: &mut gpui::Window, cx: &mut gpui::App| {
            let id = id.clone();
            let _ = page.update(cx, |page, cx| {
                let keys = page.visible_keys(Tab::Prints);
                page.selections[Tab::Prints.index()].select_item(&keys, &id, checked, shift);
                cx.notify();
            });
        }
    };
    let favorite_action = {
        let (page, id) = (page.clone(), id.clone());
        MediaAction::new(
            if favorite { "unfavorite" } else { "favorite" },
            t(
                if favorite {
                    "view.tools.prints_favorites.unfavorite"
                } else {
                    "view.tools.prints_favorites.favorite"
                },
                cx,
            ),
        )
        .icon(if favorite { "star-off" } else { "star" })
        .disabled(busy)
        .on_select(move |_, cx| {
            let id = id.clone();
            let _ = page.update(cx, |page, cx| page.toggle_favorite(id, !favorite, cx));
        })
    };
    let delete_action = {
        let (page, id) = (page.clone(), id.clone());
        MediaAction::new(
            "delete",
            t(
                if favorite {
                    "view.tools.gallery_selection.delete_locked_favorite"
                } else {
                    "common.actions.delete"
                },
                cx,
            ),
        )
        .icon("trash-2")
        .destructive()
        .disabled(busy || favorite)
        .on_select(move |window, cx| {
            let id = id.clone();
            let _ = page.update(cx, |page, cx| page.delete_print(id, window, cx));
        })
    };
    let badges: Vec<MediaBadge> = favorite
        .then(|| MediaBadge {
            label: t("view.tools.prints_favorites.favorite_badge", cx),
            icon: Some("star"),
            icon_color: Some(gpui::hsla(43. / 360., 0.96, 0.56, 1.)),
        })
        .into_iter()
        .collect();
    MediaAssetTile::new(
        SharedString::from(format!("gallery-print-{id}")),
        width,
        height,
    )
    .image_url(url)
    .fit(Fit::Contain)
    .menu_label(t("accessibility.more", cx))
    .placeholder("image")
    .hide_content()
    .badges(badges)
    .selectable(selected, selection_active, toggle)
    .on_preview(preview)
    .menu_actions([Some(favorite_action), Some(delete_action)])
    .into_any_element()
}
