//! `BackgroundImageSection.tsx` and `backgroundImageService.ts`: the
//! background image mode, its source, the current image and the dimming.

use gpui::{
    div, prelude::*, AnyElement, Context, FontWeight, PathPromptOptions, SharedString, Window,
};
use vrcx_0_application::profile::{
    BackgroundImageConfigureInput, BackgroundImageCustomSourceKind, BackgroundImageMode,
    BackgroundImageProjection,
};
use vrcx_0_native_kit::components::{
    icon, Button, ButtonSize, ButtonVariant, ToggleGroup, ToggleGroupVariant,
};
use vrcx_0_native_kit::dates::{
    format_date_filter_or_fallback, format_relative_time, parse_date, DateFilter, MinUnit,
    RelativeStyle,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::input::{addon_text, TextInput};
use vrcx_0_native_kit::overlay::{Select, Tipped, Tooltip};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use super::logic::{
    custom_source_rotating, directory_from_path, file_name_from_path, parse_rotation_minutes,
    profile_background_textures, rotation_preset_index, ROTATION_PRESETS, SCRIM_LEVELS,
};
use super::view::heading;
use super::{ThemesPage, CONFIG_DECORATION, CONFIG_SCRIM};
use crate::entity::actions::toast;
use crate::entity::text::date_prefs;

/// What `runBackgroundImageCommand` runs.
pub(super) enum BgOp {
    Configure(BackgroundImageConfigureInput),
    Refresh,
}

const MODES: [&str; 3] = ["custom", "decoration", "daily"];

impl ThemesPage {
    // ------------------------------------------------------------ Commands

    /// `runBackgroundImageCommand` and its toasts. `success` shows when the
    /// result leaves the image enabled.
    pub(super) fn run_background(
        &mut self,
        op: BgOp,
        success: Option<&'static str>,
        failure: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.bg_loading = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result: Option<Result<BackgroundImageProjection, String>> = backend
                .call_async(move |h| async move {
                    match op {
                        BgOp::Configure(input) => h.configure_background_image(input).await,
                        BgOp::Refresh => h.refresh_background_image(true).await,
                    }
                    .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update_in(cx, |page, window, cx| {
                page.bg_loading = false;
                match result {
                    Some(Ok(projection)) => {
                        let enabled = projection.enabled;
                        page.bg = Some(projection);
                        if enabled {
                            if let Some(key) = success {
                                toast(ToastKind::Success, t(key, cx), cx);
                            }
                            page.refresh_community_state(window, cx);
                        }
                    }
                    other => {
                        let message = other.and_then(Result::err).unwrap_or_default();
                        let title = if message.is_empty() {
                            t(failure, cx).to_string()
                        } else {
                            message
                        };
                        toast(ToastKind::Error, title, cx);
                    }
                }
                page.sync_rotation_input(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// A background image enabled over a community theme turns it off in
    /// the host; read the theme state again.
    fn refresh_community_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let projection = backend
                .call_async(|h| async move { h.initialize_community_theme().await.ok() })
                .await
                .flatten();
            let _ = this.update_in(cx, |page, window, cx| {
                page.apply_projection(projection, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn write_config(&self, key: &'static str, value: String, cx: &mut Context<Self>) {
        self.session
            .update(cx, |s, cx| s.set_config(vec![(key, value)], cx));
    }

    /// `clearBackgroundImageDecoration`.
    fn clear_decoration(&mut self, cx: &mut Context<Self>) {
        if self.decoration_url.is_empty() {
            return;
        }
        self.write_config(CONFIG_DECORATION, String::new(), cx);
        self.decoration_url.clear();
        super::apply::set_decoration("", cx);
    }

    /// `setBackgroundImageDecoration`.
    fn set_decoration(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        let url = url.trim().to_string();
        if url.is_empty() {
            return;
        }
        if self.decoration_url.is_empty() {
            self.run_background(
                BgOp::Configure(BackgroundImageConfigureInput::Disable),
                None,
                "view.background_image.toast.failed",
                window,
                cx,
            );
        }
        self.write_config(CONFIG_DECORATION, url.clone(), cx);
        super::apply::set_decoration(&url, cx);
        self.decoration_url = url;
        cx.notify();
    }

    /// `setBackgroundImageMode`.
    pub(super) fn set_background_mode(
        &mut self,
        mode: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        const FAILED: &str = "view.background_image.toast.failed";
        const ENABLED: Option<&str> = Some("view.background_image.toast.enabled");
        match mode {
            "off" => self.disable_background(window, cx),
            "daily" => {
                self.clear_decoration(cx);
                self.run_background(
                    BgOp::Configure(BackgroundImageConfigureInput::EnableDaily {
                        provider_id: None,
                    }),
                    ENABLED,
                    FAILED,
                    window,
                    cx,
                );
            }
            "decoration" => {
                let textures = profile_background_textures();
                let url = textures
                    .iter()
                    .find(|texture| texture.image_url == self.decoration_url)
                    .unwrap_or(&textures[0])
                    .image_url
                    .clone();
                self.set_decoration(url, window, cx);
                toast(
                    ToastKind::Success,
                    t("view.background_image.toast.enabled", cx),
                    cx,
                );
            }
            _ => {
                self.clear_decoration(cx);
                self.run_background(
                    BgOp::Configure(BackgroundImageConfigureInput::EnableCustom),
                    ENABLED,
                    FAILED,
                    window,
                    cx,
                );
            }
        }
    }

    /// `disableBackgroundImage`.
    pub(super) fn disable_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.decoration_url.is_empty() {
            self.clear_decoration(cx);
            cx.notify();
            return;
        }
        self.run_background(
            BgOp::Configure(BackgroundImageConfigureInput::Disable),
            None,
            "view.background_image.toast.failed",
            window,
            cx,
        );
    }

    /// `updateScrim`: kept in config.
    fn update_scrim(&mut self, level: &'static str, cx: &mut Context<Self>) {
        self.scrim = level.to_string();
        super::apply::set_scrim(level, cx);
        self.write_config(CONFIG_SCRIM, level.to_string(), cx);
        cx.notify();
    }

    /// `updateRotationIntervalMinutes`.
    fn set_rotation_minutes(&mut self, minutes: u16, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .bg
            .as_ref()
            .and_then(|b| b.custom_source.as_ref())
            .is_none()
        {
            return;
        }
        self.run_background(
            BgOp::Configure(BackgroundImageConfigureInput::SetRotationIntervalMinutes {
                rotation_interval_minutes: minutes,
            }),
            None,
            "view.background_image.toast.failed",
            window,
            cx,
        );
        toast(ToastKind::Success, t("common.settings_saved", cx), cx);
    }

    /// `commitRotationIntervalDraft`.
    pub(super) fn commit_rotation(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match parse_rotation_minutes(text) {
            Some(minutes) if minutes != self.rotation_minutes() => {
                self.set_rotation_minutes(minutes, window, cx)
            }
            Some(_) => {}
            None => self.sync_rotation_input(window, cx),
        }
    }

    /// `selectFiles` / `selectFolder`: the system picker, then the source.
    fn choose_source(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: !folder,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths: Vec<String> = match receiver.await {
                Ok(Ok(Some(paths))) => paths
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect(),
                Ok(Err(error)) => {
                    let _ = this.update(cx, |_, cx| toast(ToastKind::Error, error.to_string(), cx));
                    return;
                }
                _ => return,
            };
            let Some(first) = paths.first().cloned() else {
                return;
            };
            let input = if folder {
                BackgroundImageConfigureInput::SetCustomFolder { folder_path: first }
            } else {
                BackgroundImageConfigureInput::SetCustomFiles { paths }
            };
            let _ = this.update_in(cx, |page, window, cx| {
                page.run_background(
                    BgOp::Configure(input),
                    Some("view.background_image.toast.enabled"),
                    "view.background_image.toast.no_images",
                    window,
                    cx,
                );
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ View

    /// `CurrentBackgroundImageSummary`.
    fn background_summary(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let page = cx.weak_entity();
        let enabled = self.background_enabled();
        let mode = self.background_mode();
        let bg = self.bg.as_ref();
        let snapshot = bg.filter(|_| enabled).and_then(|b| b.snapshot.as_ref());
        let custom = bg.and_then(|b| b.custom_source.as_ref());
        let textures = profile_background_textures();

        let provider_id = snapshot
            .and_then(|s| s.provider_id)
            .or(bg.map(|b| b.provider_id));
        let provider_name = provider_id
            .map(|id| id.label().to_string())
            .unwrap_or_default();
        let image_count = snapshot
            .and_then(|s| s.image_count)
            .map(|c| c as usize)
            .unwrap_or_else(|| custom.map_or(0, |c| c.paths.len()));
        let local_path = snapshot
            .and_then(|s| s.image_path.clone())
            .or_else(|| {
                custom.and_then(|c| match c.kind {
                    BackgroundImageCustomSourceKind::Folder => Some(c.folder_path.clone()),
                    BackgroundImageCustomSourceKind::Files => c.paths.first().cloned(),
                })
            })
            .filter(|path| !path.is_empty());
        let is_custom =
            snapshot.is_some_and(|s| s.mode == BackgroundImageMode::Custom) || mode == "custom";
        let is_decoration = mode == "decoration";
        let image_url = if !self.decoration_url.is_empty() {
            self.decoration_url.clone()
        } else {
            snapshot
                .map(|s| {
                    if s.image_url.is_empty() {
                        s.image_path.clone().unwrap_or_default()
                    } else {
                        s.image_url.clone()
                    }
                })
                .unwrap_or_default()
        };
        let title: Option<String> = if is_decoration {
            textures
                .iter()
                .find(|texture| texture.image_url == image_url)
                .map(|texture| texture.label.clone())
        } else if let Some(s) = snapshot {
            if s.mode == BackgroundImageMode::Custom {
                Some(if s.title.is_empty() {
                    s.image_path
                        .as_deref()
                        .map(file_name_from_path)
                        .unwrap_or_default()
                } else {
                    s.title.clone()
                })
            } else {
                Some(s.title.clone())
            }
        } else {
            None
        }
        .filter(|title| !title.is_empty());
        let folder_source = mode == "custom"
            && custom.is_some_and(|c| c.kind == BackgroundImageCustomSourceKind::Folder);
        let source_type: String = if is_decoration {
            t("view.background_image.mode.decoration", cx).to_string()
        } else if !is_custom {
            provider_name
        } else if folder_source
            || custom.is_some_and(|c| c.kind == BackgroundImageCustomSourceKind::Folder)
        {
            t("view.background_image.settings.source_type_folder", cx).to_string()
        } else if image_count > 1 {
            t("view.background_image.settings.source_type_files", cx).to_string()
        } else {
            t("view.background_image.settings.source_type_file", cx).to_string()
        };
        let prefs = date_prefs(self.session.read(cx));
        let relative_resolved = snapshot
            .and_then(|s| {
                let now = parse_date(&chrono::Utc::now().to_rfc3339())?;
                Some(format_relative_time(
                    s.resolved_at.as_str(),
                    now,
                    &prefs.locale(),
                    RelativeStyle::Long,
                    MinUnit::Second,
                ))
            })
            .unwrap_or_default();
        let meta_parts: Vec<String> = match snapshot {
            Some(s) if !is_decoration => {
                let parts = if is_custom {
                    vec![
                        if image_count > 1 {
                            t_with(
                                "view.background_image.settings.image_count",
                                &[("count", image_count.to_string())],
                                cx,
                            )
                            .to_string()
                        } else {
                            String::new()
                        },
                        relative_resolved,
                    ]
                } else {
                    vec![
                        s.author.clone(),
                        s.license.clone(),
                        s.source.clone(),
                        relative_resolved,
                    ]
                };
                parts
                    .into_iter()
                    .filter(|part| !part.is_empty() && *part != source_type)
                    .collect()
            }
            _ => Vec::new(),
        };
        let resolved_tooltip = snapshot.map(|s| {
            format!(
                "{}: {}",
                t("view.background_image.settings.resolved_at", cx),
                format_date_filter_or_fallback(
                    s.resolved_at.as_str(),
                    DateFilter::Long,
                    &prefs,
                    "-",
                    &s.resolved_at,
                )
            )
        });

        let thumb = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(96.))
            .overflow_hidden()
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("muted"))
            .child(
                RemoteImage::new(image_url)
                    .size_hint(96.)
                    .rounded(6.)
                    .fallback(icon("image-off", 24., p.alpha("muted-foreground", 70.))),
            );

        let show_actions = enabled && !is_decoration;
        let actions = show_actions.then(|| {
            let mut row = div()
                .flex()
                .flex_none()
                .flex_wrap()
                .gap(px(8.))
                .self_start();
            if folder_source {
                if let Some(path) = snapshot.and_then(|s| s.image_path.clone()) {
                    row = row.child(
                        Button::new(
                            "themes-bg-folder",
                            t("view.background_image.action.show_in_folder", cx),
                        )
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .icon("folder-search")
                        .disabled(self.bg_loading)
                        .on_click(move |_, _, cx| {
                            if vrcx_0_host_desktop::shell_actions::open_folder_and_select_item(
                                &path, false,
                            )
                            .is_err()
                            {
                                toast(
                                    ToastKind::Error,
                                    t("view.background_image.toast.failed_to_open_folder", cx),
                                    cx,
                                );
                            }
                        }),
                    );
                }
            }
            row.child(
                Button::new(
                    "themes-bg-refresh",
                    t(
                        if folder_source {
                            "view.background_image.action.change_image"
                        } else {
                            "view.background_image.action.refresh"
                        },
                        cx,
                    ),
                )
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon(if folder_source {
                    "shuffle"
                } else {
                    "refresh-cw"
                })
                .disabled(self.bg_loading)
                .on_click({
                    let page = page.clone();
                    let quiet = folder_source;
                    move |_, window, cx| {
                        let _ = page.update(cx, |p, cx| {
                            p.run_background(
                                BgOp::Refresh,
                                (!quiet).then_some("view.background_image.toast.refreshed"),
                                "view.background_image.toast.failed",
                                window,
                                cx,
                            )
                        });
                    }
                }),
            )
        });

        let has_details = snapshot.is_some() || is_decoration;
        let meta_line = (!meta_parts.is_empty()).then(|| {
            let line = div()
                .truncate()
                .text_size(px(text::XS))
                .text_color(p.get("muted-foreground"))
                .child(meta_parts.join(" \u{b7} "));
            match resolved_tooltip {
                Some(tip) => Tooltip::new("themes-bg-meta-tip", line, tip).into_any_element(),
                None => line.into_any_element(),
            }
        });
        let path_line = (has_details && is_custom)
            .then_some(local_path)
            .flatten()
            .map(|path| {
                div()
                    .truncate()
                    .text_size(px(text::XS))
                    .text_color(p.get("muted-foreground"))
                    .child(directory_from_path(&path))
            });

        div()
            .flex()
            .gap(px(12.))
            .min_w_0()
            .p(px(10.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.alpha("border", 70.))
            .bg(p.alpha("muted", 20.))
            .child(thumb)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .text_size(px(text::SM))
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .items_start()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(
                                        title.unwrap_or_else(|| {
                                            t("view.background_image.settings.no_image", cx)
                                                .to_string()
                                        }),
                                    ))
                                    .when(!source_type.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .px(px(6.))
                                                .py(px(2.))
                                                .rounded(px(4.))
                                                .bg(p.get("muted"))
                                                .text_size(px(text::XS))
                                                .text_color(p.get("muted-foreground"))
                                                .child(source_type),
                                        )
                                    }),
                            )
                            .children(actions),
                    )
                    .children(if has_details {
                        None
                    } else {
                        Some(
                            div()
                                .text_size(px(text::XS))
                                .text_color(p.get("muted-foreground"))
                                .child(t(
                                    "view.background_image.settings.no_image_description",
                                    cx,
                                )),
                        )
                    })
                    .children(path_line)
                    .children(meta_line),
            )
            .into_any_element()
    }

    /// `BackgroundImageSection`.
    pub(super) fn background_section(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let page = cx.weak_entity();
        let mode = self.background_mode();
        let selected_mode = if mode == "off" { "daily" } else { mode };
        let enabled = self.background_enabled();
        let loading = self.bg_loading;

        let mode_select = Select::new(
            "themes-bg-mode",
            MODES.map(|m| t(&format!("view.background_image.mode.{m}"), cx)),
            MODES.iter().position(|m| *m == selected_mode).unwrap_or(2),
            160.,
        )
        .small()
        .on_change({
            let page = page.clone();
            move |i, window, cx| {
                let _ = page.update(cx, |p, cx| p.set_background_mode(MODES[i], window, cx));
            }
        });
        let decoration_select = (selected_mode == "decoration").then(|| {
            let textures = profile_background_textures();
            let selected = textures
                .iter()
                .position(|texture| texture.image_url == self.decoration_url)
                .unwrap_or(0);
            let labels: Vec<SharedString> =
                textures.iter().map(|t| t.label.clone().into()).collect();
            let page = page.clone();
            Select::new("themes-bg-decoration", labels, selected, 208.)
                .small()
                .on_change(move |i, window, cx| {
                    let url = textures[i].image_url.clone();
                    let _ = page.update(cx, |p, cx| {
                        p.set_decoration(url, window, cx);
                        toast(
                            ToastKind::Success,
                            t("view.background_image.toast.enabled", cx),
                            cx,
                        );
                    });
                })
        });

        let header = div()
            .flex()
            .flex_wrap()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon("image", 16., p.get("foreground")))
                    .child(heading(t("view.background_image.settings.header", cx))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(mode_select)
                    .children(decoration_select),
            );

        let section_border = |el: gpui::Div| {
            el.flex()
                .flex_wrap()
                .min_w_0()
                .items_center()
                .gap(px(8.))
                .pt(px(12.))
                .border_t_1()
                .border_color(p.alpha("border", 70.))
        };

        let custom = (selected_mode == "custom").then(|| {
            let source = self.bg.as_ref().and_then(|b| b.custom_source.as_ref());
            let image_count = self
                .bg
                .as_ref()
                .and_then(|b| b.snapshot.as_ref())
                .filter(|_| enabled)
                .and_then(|s| s.image_count);
            let rotating = source.is_some_and(|source| {
                custom_source_rotating(
                    source.kind == BackgroundImageCustomSourceKind::Folder,
                    source.paths.len(),
                    image_count,
                )
            });
            let rotation = rotating.then(|| {
                let presets: Vec<SharedString> = ROTATION_PRESETS
                    .iter()
                    .map(|m| {
                        SharedString::from(format!(
                            "{m} {}",
                            t("view.background_image.rotation.minutes", cx)
                        ))
                    })
                    .chain([t("view.background_image.rotation.custom", cx)])
                    .collect();
                let selected = if self.rotation_custom {
                    ROTATION_PRESETS.len()
                } else {
                    rotation_preset_index(self.rotation_minutes()).unwrap_or(ROTATION_PRESETS.len())
                };
                let select = Select::new("themes-bg-rotation", presets, selected, 144.)
                    .small()
                    .on_change({
                        let page = page.clone();
                        move |i, window, cx| {
                            let _ = page.update(cx, |p, cx| {
                                if i == ROTATION_PRESETS.len() {
                                    p.rotation_custom = true;
                                    cx.notify();
                                } else {
                                    let minutes = ROTATION_PRESETS[i];
                                    p.rotation_custom = false;
                                    p.rotation.update(cx, |input, cx| {
                                        input.set_value(minutes.to_string(), window, cx)
                                    });
                                    p.set_rotation_minutes(minutes, window, cx);
                                }
                            });
                        }
                    });
                let input = self.rotation_custom.then(|| {
                    div().w(px(128.)).child(
                        TextInput::new(&self.rotation)
                            .disabled(loading)
                            .suffix(addon_text(
                                t("view.background_image.rotation.minutes", cx),
                                cx,
                            )),
                    )
                });
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .ml_auto()
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .child(t("view.background_image.settings.rotation", cx)),
                    )
                    .child(select)
                    .children(input)
            });
            section_border(div())
                .child(
                    Button::new(
                        "themes-bg-files",
                        t("view.background_image.action.select_images", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon("images")
                    .disabled(loading)
                    .on_click({
                        let page = page.clone();
                        move |_, window, cx| {
                            let _ = page.update(cx, |p, cx| p.choose_source(false, window, cx));
                        }
                    }),
                )
                .child(Tipped::new(
                    "themes-bg-folder-tip",
                    Button::new(
                        "themes-bg-folder-pick",
                        t("view.background_image.action.select_folder", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon("folder-open")
                    .disabled(loading)
                    .on_click({
                        let page = page.clone();
                        move |_, window, cx| {
                            let _ = page.update(cx, |p, cx| p.choose_source(true, window, cx));
                        }
                    }),
                    t("view.background_image.settings.folder_recursive_note", cx),
                ))
                .children(rotation)
        });

        let scrim = enabled.then(|| {
            let labels: Vec<SharedString> = SCRIM_LEVELS
                .iter()
                .map(|level| t(&format!("view.background_image.scrim.{level}"), cx))
                .collect();
            let selected = SCRIM_LEVELS.iter().position(|l| *l == self.scrim);
            section_border(div())
                .child(
                    div()
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .child(t("view.background_image.settings.scrim", cx)),
                )
                .child(
                    ToggleGroup::new("themes-bg-scrim", labels)
                        .variant(ToggleGroupVariant::Outline)
                        .separators()
                        .selected(selected)
                        .on_select({
                            let page = page.clone();
                            move |i, _, cx| {
                                let level = SCRIM_LEVELS[i];
                                let _ = page.update(cx, |p, cx| {
                                    if p.scrim != level {
                                        p.update_scrim(level, cx);
                                    }
                                });
                            }
                        }),
                )
        });

        let summary = self.background_summary(cx);
        let content = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(header)
            .child(summary)
            .children(custom)
            .children(scrim);
        // `Card` with `CardContent p-3`.
        card_frame(content, cx)
    }
}

/// `Card` (`rounded-xl py-4 ring-1 ring-foreground/10 bg-card`) around
/// `CardContent className="p-3"`.
fn card_frame(content: impl IntoElement, cx: &mut Context<ThemesPage>) -> AnyElement {
    let p = theme(cx).palette();
    div()
        .flex()
        .flex_col()
        .w_full()
        .py(px(16.))
        .rounded(vrcx_0_native_kit::theme::radius_xl())
        .border_1()
        .border_color(p.get("foreground/10"))
        .bg(p.get("card"))
        .text_color(p.get("card-foreground"))
        .child(div().p(px(12.)).child(content))
        .into_any_element()
}
