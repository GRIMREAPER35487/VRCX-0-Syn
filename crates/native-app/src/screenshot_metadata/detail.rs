//! `ScreenshotDetailViewer`, `ScreenshotDetailStage`, `ScreenshotFilmstrip`
//! and `ScreenshotMetadataDetailsCard`: the viewer's toolbar, the image
//! stage with its previous and next buttons, the filmstrip and the details.

use gpui::{
    div, point, prelude::*, AnyElement, Context, FontWeight, ScrollHandle, SharedString, Window,
};
use vrcx_0_native_kit::components::{icon, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::format_screenshot_date_time;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuEntry, MenuItem, Tooltip};
use vrcx_0_native_kit::page::{empty_state, toolbar_icon_button};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::results::loading_empty;
use super::values::{
    centred_offset, filmstrip_window, format_bytes, FILM_GAP, FILM_PADDING, FILM_WIDTH,
};
use super::{ScreenshotMetadataPage, Thumb};
use crate::entity::actions::{open_user, open_world, WorldTarget};
use crate::entity::json::is_vrc_plus;
use crate::entity::text::date_prefs;

impl ScreenshotMetadataPage {
    pub(super) fn detail_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let has_file = self.metadata.is_some();
        let (prev, next) = (self.can_navigate(true), self.can_navigate(false));
        let file_path = self
            .metadata
            .as_ref()
            .map(|m| m.file_path.clone())
            .unwrap_or_default();
        let favorite = self.favorite_paths.contains(&file_path);
        // `readOnly` / `offline`: the screenshot is in an external folder.
        let directory = self.detail_directory();
        let read_only = directory.is_some();
        let offline = directory.as_ref().is_some_and(|d| !d.online);
        let png = file_path.to_ascii_lowercase().ends_with(".png");
        let search_nav = self.is_search_navigation() && !self.search_rows.is_empty();
        let back_label = if search_nav {
            t_with(
                "dialog.screenshot_metadata.back_to_results",
                &[("count", self.search_rows.len().to_string())],
                cx,
            )
        } else {
            t("dialog.screenshot_metadata.gallery", cx)
        };
        let (images, paths) = if self.is_search_navigation() {
            (self.sorted_images.clone(), self.search_paths.clone())
        } else {
            (self.browse_images.clone(), self.browse_paths.clone())
        };
        let index = paths.iter().position(|p| *p == self.selected_path);
        let position = match index {
            Some(i) if paths.len() > 1 => format!("{}/{}", i + 1, paths.len()),
            _ => String::new(),
        };
        let supporter = is_vrc_plus(&self.session.read(cx).current_user);
        let page = cx.weak_entity();
        let icon_button = |id: &'static str,
                           glyph: &'static str,
                           label: SharedString,
                           active: bool,
                           disabled: bool,
                           on: fn(
            &mut ScreenshotMetadataPage,
            &mut Window,
            &mut Context<ScreenshotMetadataPage>,
        )| {
            let page = page.clone();
            toolbar_icon_button(
                id,
                glyph,
                label,
                active,
                disabled,
                false,
                move |_, window, cx| {
                    let _ = page.update(cx, |page, cx| on(page, window, cx));
                },
            )
        };

        let sep = || div().w(px(1.)).h(px(20.)).mx(px(4.)).bg(p.get("border"));
        let mut more = DropdownMenu::new(
            "screenshot-detail-more",
            Button::new("screenshot-detail-more-button", "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("ellipsis")
                .title(t("common.actions.more_actions", cx))
                .disabled(!has_file),
        )
        .align(Align::End)
        .entry(MenuEntry::from(
            MenuItem::new(t("dialog.screenshot_metadata.upload", cx))
                .icon("upload")
                .disabled(!supporter || self.uploading)
                .on_select(Self::act(cx, |page, _, cx| page.upload_to_gallery(cx))),
        ));
        // Only a PNG has metadata to remove, and not in a read-only folder.
        if !read_only && png {
            more = more.entry(MenuEntry::from(
                MenuItem::new(t("dialog.screenshot_metadata.delete_metadata", cx))
                    .icon("trash-2")
                    .destructive()
                    .disabled(self.deleting_metadata)
                    .on_select(Self::act(cx, |page, window, cx| {
                        page.delete_metadata(window, cx)
                    })),
            ));
        }

        let toolbar = div()
            .flex()
            .flex_none()
            .min_w_0()
            .items_center()
            .gap(px(4.))
            .child(
                Button::new("screenshot-detail-back", back_label)
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .icon("arrow-left")
                    .on_click(cx.listener(|page, _, _, cx| page.back_from_detail(cx))),
            )
            .child(sep())
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_start()
                    .gap(px(8.))
                    .px(px(4.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(text::SM))
                            .line_height(px(text::SM_LINE))
                            .font_weight(FontWeight::MEDIUM)
                            .child(
                                self.metadata
                                    .as_ref()
                                    .map(|m| m.file_name.clone())
                                    .filter(|n| !n.is_empty())
                                    .unwrap_or_else(|| "\u{2014}".to_string()),
                            ),
                    )
                    .when(!position.is_empty(), |d| {
                        d.child(
                            div()
                                .flex_none()
                                .mt(px(vrcx_0_native_kit::theme::baseline_margins(
                                    &[(text::SM, text::SM_LINE), (text::XS, text::XS_LINE)],
                                    cx,
                                )[1]))
                                .text_size(px(text::XS))
                                .line_height(px(text::XS_LINE))
                                .text_color(p.get("muted-foreground"))
                                .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                                .child(position),
                        )
                    }),
            )
            .child(icon_button(
                "screenshot-detail-prev",
                "chevron-left",
                t("message.image.previous", cx),
                false,
                !prev,
                |page, _, cx| page.navigate(true, cx),
            ))
            .child(icon_button(
                "screenshot-detail-next",
                "chevron-right",
                t("message.image.next", cx),
                false,
                !next,
                |page, _, cx| page.navigate(false, cx),
            ))
            .child(sep())
            .child(icon_button(
                "screenshot-detail-favorite",
                if favorite { "star-filled" } else { "star" },
                t(
                    if favorite {
                        "dialog.screenshot_metadata.unfavorite"
                    } else {
                        "dialog.screenshot_metadata.favorite"
                    },
                    cx,
                ),
                favorite,
                !has_file,
                |page, _, cx| page.toggle_current_favorite(cx),
            ))
            .child(icon_button(
                "screenshot-detail-copy",
                "copy",
                t("dialog.screenshot_metadata.copy_image", cx),
                false,
                !has_file,
                |page, _, cx| page.copy_image(cx),
            ))
            .child(icon_button(
                "screenshot-detail-share",
                "image",
                t("view.tools.screenshot_print.menu", cx),
                false,
                !has_file,
                |page, window, cx| {
                    if let Some(path) = page.metadata.as_ref().map(|m| m.file_path.clone()) {
                        page.open_print(vec![path], window, cx);
                    }
                },
            ))
            .child(icon_button(
                "screenshot-detail-folder",
                "folder-open",
                t("dialog.screenshot_metadata.open_folder", cx),
                false,
                !has_file,
                |page, _, cx| page.open_folder(cx),
            ))
            .child(icon_button(
                "screenshot-detail-fullscreen",
                "maximize",
                t("dialog.screenshot_metadata.fullscreen", cx),
                false,
                !has_file,
                |page, window, cx| page.open_fullscreen(window, cx),
            ))
            .child(icon_button(
                "screenshot-detail-details",
                if self.details_visible {
                    "panel-right-close"
                } else {
                    "panel-right-open"
                },
                t(
                    if self.details_visible {
                        "dialog.screenshot_metadata.hide_details"
                    } else {
                        "dialog.screenshot_metadata.show_details"
                    },
                    cx,
                ),
                self.details_visible,
                false,
                |page, _, cx| page.toggle_details(cx),
            ))
            .child(more)
            .when(!read_only, |el| {
                el.child(icon_button(
                    "screenshot-detail-delete",
                    "trash-2",
                    t("dialog.screenshot_metadata.delete_file", cx),
                    false,
                    !has_file || self.deleting_file,
                    |page, window, cx| page.delete_file(window, cx),
                ))
            });

        let stage = self.stage(prev, next, cx);
        let filmstrip = self.filmstrip(&images, window, cx);
        // `offline`: the original is not there (`role="status"`).
        let offline_notice = offline.then(|| {
            div()
                .px(px(12.))
                .py(px(8.))
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .text_color(p.get("muted-foreground"))
                .child(t(
                    "dialog.screenshot_metadata.external_directories.original_unavailable",
                    cx,
                ))
        });
        let main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .children(offline_notice)
            .child(stage)
            .children(filmstrip);
        let mut body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .rounded(px(12.))
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("muted").opacity(0.3))
            .child(main);
        if self.details_visible {
            let card = self.details_card(window, cx);
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w(px(288.))
                    .overflow_hidden()
                    .border_l_1()
                    .border_color(p.get("border"))
                    .bg(p.get("background").opacity(0.6))
                    .child(card),
            );
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(8.))
            .child(toolbar)
            .child(body)
            .into_any_element()
    }

    /// `ScreenshotDetailStage`: the image with the previous and next buttons.
    fn stage(&self, prev: bool, next: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let content: AnyElement = match &self.metadata {
            Some(m) => {
                let failed = div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(text::SM))
                    .text_color(muted)
                    .child(icon("image-off", 24., muted))
                    .child(t("message.image.load_failed", cx))
                    .into_any_element();
                RemoteImage::new(m.file_path.clone())
                    .fallback(failed)
                    .into_any_element()
            }
            None if self.metadata_loading => loading_empty(
                "screenshot-detail-spin",
                t("view.tools.loading.loading_screenshot", cx),
                t(
                    "view.tools.loading.fetching_embedded_metadata_and_file_details",
                    cx,
                ),
                cx,
            ),
            None => empty_state(
                t("dialog.screenshot_metadata.drag", cx),
                Some(&t(
                    "view.tools.description.browse_for_a_screenshot_load_the_latest_screenshot_or_run_a_metadata_search",
                    cx,
                )),
                EmptyVariant::Panel,
                cx,
            )
            .into_any_element(),
        };
        let arrow = |id: &'static str,
                     glyph: &'static str,
                     label: SharedString,
                     disabled: bool,
                     left: bool,
                     previous: bool| {
            let el = div()
                .absolute()
                .top_1_2()
                .mt(px(-16.))
                .opacity(0.)
                .group_hover("screenshot-stage", |s| s.opacity(1.));
            let el = if left {
                el.left(px(12.))
            } else {
                el.right(px(12.))
            };
            el.child(Tooltip::new(
                (id, 1usize),
                Button::new(id, "")
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Icon)
                    .icon(glyph)
                    .disabled(disabled)
                    .on_click(cx.listener(move |page, _, _, cx| page.navigate(previous, cx))),
                label,
            ))
        };
        div()
            .group("screenshot-stage")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(12.))
                    .child(content),
            )
            .when(prev, |d| {
                d.child(arrow(
                    "screenshot-stage-prev",
                    "chevron-left",
                    t("message.image.previous", cx),
                    false,
                    true,
                    true,
                ))
            })
            .when(next, |d| {
                d.child(arrow(
                    "screenshot-stage-next",
                    "chevron-right",
                    t("message.image.next", cx),
                    false,
                    false,
                    false,
                ))
            })
            .into_any_element()
    }

    /// `ScreenshotFilmstrip`.
    fn filmstrip(
        &mut self,
        images: &[vrcx_0_core::screenshots::ScreenshotLibraryImage],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let current = self.metadata.as_ref().map(|m| m.file_path.clone())?;
        let index = images.iter().position(|i| i.path == current)?;
        if images.len() < 2 {
            return None;
        }
        let p = theme(cx).palette().clone();
        let (start, end) = filmstrip_window(index, images.len());
        let state = window.use_keyed_state("screenshot-filmstrip-scroll", cx, |_, _| {
            (ScrollHandle::new(), None::<(String, usize)>)
        });
        // `scrollIntoView` when the current screenshot changes, and only then,
        // so the wheel can scroll away from it.
        let shown = Some((current.clone(), start));
        let handle = state.update(cx, |(handle, scrolled), _| {
            let viewport = handle.bounds().size.width;
            if *scrolled != shown {
                if viewport > px(0.) {
                    // `inline: 'center'`.
                    let x = centred_offset(index - start, end - start, css(viewport));
                    handle.set_offset(point(px(-x), px(0.)));
                    *scrolled = shown;
                } else {
                    // Not laid out yet: centred on the next frame.
                    window.request_animation_frame();
                }
            }
            handle.clone()
        });
        let mut thumbnails = Vec::with_capacity(end - start);
        for image in &images[start..end] {
            self.request_thumbnail(&image.path, cx);
            let is_current = image.path == current;
            let body: AnyElement = match self.thumb(&image.path) {
                Some(Thumb::Ready(path)) => RemoteImage::new(path.clone())
                    .size_hint(112.)
                    .into_any_element(),
                _ => div().size_full().bg(p.get("muted")).into_any_element(),
            };
            let path = image.path.clone();
            let weak = cx.weak_entity();
            let title = image
                .world_name
                .clone()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| image.file_name.clone());
            thumbnails.push(Tooltip::new(
                SharedString::from(format!("filmstrip-tip-{}", image.path)),
                div()
                    .id(SharedString::from(format!("filmstrip-{}", image.path)))
                    .flex_none()
                    .w(px(FILM_WIDTH))
                    .h(px(56.))
                    .overflow_hidden()
                    .rounded(radius_md())
                    .border_2()
                    .border_color(if is_current {
                        p.get("foreground").opacity(0.8)
                    } else {
                        gpui::transparent_black()
                    })
                    .when(!is_current, |d| d.opacity(0.5).hover(|s| s.opacity(0.9)))
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        let path = path.clone();
                        let _ = weak.update(cx, |page, cx| page.select_detail_path(&path, cx));
                    })
                    .child(body),
                title,
            ));
        }
        let wheel = handle.clone();
        Some(
            div()
                .id("screenshot-filmstrip")
                .flex_none()
                .flex()
                .gap(px(FILM_GAP))
                .px(px(FILM_PADDING))
                .py(px(8.))
                .overflow_x_scroll()
                .track_scroll(&handle)
                .on_scroll(move |event, _, cx| {
                    let delta = event.delta.pixel_delta(px(20.));
                    if delta.y.abs() > delta.x.abs() {
                        let offset = wheel.offset();
                        let max = wheel.max_offset().x;
                        let x = (offset.x + delta.y).clamp(-max, px(0.));
                        wheel.set_offset(point(x, offset.y));
                        cx.stop_propagation();
                    }
                })
                .children(thumbnails)
                .into_any_element(),
        )
    }

    /// `ScreenshotMetadataDetailsCard`.
    fn details_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let handle = window
            .use_keyed_state("screenshot-details-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let heading = |key: &str, suffix: String, cx: &gpui::App| {
            div()
                .text_size(px(text::XS))
                .font_weight(FontWeight::MEDIUM)
                .text_color(muted)
                .child(format!("{}{suffix}", t(key, cx).to_uppercase()))
        };
        let section = || div().flex().flex_col().gap(px(8.));
        let divided = || {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .border_t_1()
                .border_color(p.get("border"))
                .pt(px(16.))
        };
        let content: AnyElement = if !self.metadata_error.is_empty() {
            div()
                .text_size(px(text::XS))
                .text_color(muted)
                .child(self.metadata_error.clone())
                .into_any_element()
        } else if let Some(m) = self.metadata.clone() {
            let prefs = date_prefs(self.session.read(cx));
            let dash = "\u{2014}".to_string();
            // Location: the world, opening its dialog.
            let target = if m.world_instance_id.is_empty() {
                m.world_id.clone()
            } else {
                m.world_instance_id.clone()
            };
            let world_name = if m.world_name.is_empty() {
                dash.clone()
            } else {
                m.world_name.clone()
            };
            let world: AnyElement = if target.is_empty() {
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(text::SM))
                    .child(world_name)
                    .into_any_element()
            } else {
                let title = world_name.clone();
                // The link button keeps its width; a box that may shrink
                // clips a long world name at the panel edge.
                div()
                    .min_w_0()
                    .max_w_full()
                    .overflow_hidden()
                    .child(
                        Button::new("screenshot-detail-world", world_name)
                            .truncate()
                            .variant(ButtonVariant::Link)
                            .size(ButtonSize::Sm)
                            .icon("globe")
                            .on_click(move |_, window, cx| {
                                open_world(
                                    WorldTarget {
                                        target: target.clone(),
                                        title: title.clone(),
                                        ..Default::default()
                                    },
                                    window,
                                    cx,
                                );
                            }),
                    )
                    .into_any_element()
            };
            let author: AnyElement = if m.author_id.is_empty() {
                div()
                    .text_size(px(text::SM))
                    .child(if m.author_name.is_empty() {
                        dash.clone()
                    } else {
                        m.author_name.clone()
                    })
                    .into_any_element()
            } else {
                let (id, name) = (
                    m.author_id.clone(),
                    if m.author_name.is_empty() {
                        m.author_id.clone()
                    } else {
                        m.author_name.clone()
                    },
                );
                Button::new("screenshot-detail-author", name.clone())
                    .truncate()
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .icon("camera")
                    .text_color(muted)
                    .on_click(move |_, window, cx| {
                        open_user((id.clone(), name.clone()), window, cx);
                    })
                    .into_any_element()
            };
            let players: AnyElement = if m.players.is_empty() {
                div()
                    .text_size(px(text::SM))
                    .text_color(muted)
                    .child(t("view.tools.empty.no_player_metadata", cx))
                    .into_any_element()
            } else {
                let mut wrap = div().flex().flex_wrap().gap(px(8.));
                for (ix, (id, name)) in m.players.iter().enumerate() {
                    let label = if !name.is_empty() {
                        name.clone()
                    } else if !id.is_empty() {
                        id.clone()
                    } else {
                        t("dialog.screenshot_metadata.unknown_player", cx).to_string()
                    };
                    if id.is_empty() {
                        wrap = wrap.child(Badge::new(label).variant(BadgeVariant::Secondary));
                    } else {
                        let (id, title) = (id.clone(), label.clone());
                        wrap = wrap.child(
                            Button::new(format!("screenshot-player-{ix}"), label)
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Xs)
                                .icon("user")
                                .on_click(move |_, window, cx| {
                                    open_user((id.clone(), title.clone()), window, cx);
                                }),
                        );
                    }
                }
                wrap.into_any_element()
            };
            let when = m
                .date_ms
                .map(|ms| format_screenshot_date_time(ms, None, &prefs))
                .unwrap_or_else(|| dash.clone());
            let size_line = [m.resolution.clone(), format_bytes(m.file_size_bytes as f64)]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" \u{b7} ");
            let mut col = div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .when(m.inferred_from_history, |col| {
                    col.child(
                        div()
                            .text_size(px(text::XS))
                            .text_color(muted)
                            .child(t("dialog.screenshot_metadata.backfill.inferred", cx)),
                    )
                })
                .child(
                    section()
                        .child(heading(
                            "dialog.screenshot_metadata.section_location",
                            String::new(),
                            cx,
                        ))
                        .child(world)
                        .child(author),
                )
                .child(
                    divided()
                        .child(heading(
                            "dialog.screenshot_metadata.section_players",
                            format!(" ({})", m.players.len()),
                            cx,
                        ))
                        .child(players),
                )
                .child(
                    divided()
                        .child(heading(
                            "dialog.screenshot_metadata.section_file_info",
                            String::new(),
                            cx,
                        ))
                        .child(div().text_size(px(text::SM)).child(when))
                        .child(div().text_size(px(text::SM)).text_color(muted).child(
                            if size_line.is_empty() {
                                dash
                            } else {
                                size_line
                            },
                        ))
                        .child(div().text_size(px(text::XS)).text_color(muted).child(
                            if m.file_name.is_empty() {
                                m.file_path.clone()
                            } else {
                                m.file_name.clone()
                            },
                        )),
                );
            if !m.note.is_empty() {
                col = col.child(
                    divided()
                        .child(heading(
                            "dialog.screenshot_metadata.section_note",
                            String::new(),
                            cx,
                        ))
                        .child(
                            div()
                                .text_size(px(text::SM))
                                .text_color(muted)
                                .child(m.note.clone()),
                        ),
                );
            }
            if !m.application.is_empty() {
                col = col.child(
                    divided()
                        .child(heading(
                            "dialog.screenshot_metadata.source",
                            String::new(),
                            cx,
                        ))
                        .child(
                            div()
                                .text_size(px(text::SM))
                                .text_color(muted)
                                .child(m.application),
                        ),
                );
            }
            col.into_any_element()
        } else {
            empty_state(
                t("view.tools.empty.no_screenshot_selected", cx),
                Some(&t(
                    "view.tools.action.load_a_screenshot_to_inspect_embedded_world_player_and_file_metadata",
                    cx,
                )),
                EmptyVariant::Panel,
                cx,
            )
            .into_any_element()
        };
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("screenshot-details-viewport")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&handle)
                    .p(px(16.))
                    .child(content),
            )
            .child(smooth_wheel(
                "screenshot-details-smooth",
                ScrollTarget::Handle(handle),
                window,
                cx,
            ))
            .into_any_element()
    }
}
