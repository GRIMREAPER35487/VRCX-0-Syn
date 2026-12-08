//! `UpdaterDialog.tsx`: the update dialog. The channel switcher (stable or
//! beta, with its description and the backup hint when leaving beta), the
//! release check (`appAppUpdateCheckRun`, or `appAppUpdateReleaseGet` for
//! another channel), the latest version, the download progress and the
//! install and restart. A build with the update check disabled
//! ([`app_update::update_check_disabled`]) only says so.
//!
//! The update state (the download phase and progress, the known release)
//! lives in [`crate::platform::app_update`].

use gpui::{div, prelude::*, relative, App, Context, Entity, FontWeight, SharedString, Window};
use vrcx_0_native_kit::components::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, SelectTrigger,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::scale::{css_size, px};
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::changelog_model::{format_release_display_version, ReleaseChannel};
use super::current_version;
use crate::dialogs::host::{self, DialogSpec};
use crate::dialogs::settings_integration_ui::footer;
use crate::entity::AppSession;
use crate::platform::app_update::{self, Phase, Release};

const DIALOG: &str = "updater";

/// `links.releases`.
const LINK_RELEASES: &str = "https://github.com/Map1en/VRCX-0/releases";

/// `sm:max-w-sm`.
fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    384f32.min(f32::from(viewport.width) - 32.)
}

/// Opens the dialog (`setSystemHostOpen('updaterOpen', true)`).
pub fn open(window: &mut Window, cx: &mut App) {
    if app_update::update_check_disabled() {
        let dialog = cx.new(|_| DisabledDialog);
        host::open(
            DIALOG,
            dialog,
            DialogSpec::popover(dialog_width),
            window,
            cx,
        );
        return;
    }
    let dialog = cx.new(UpdaterDialog::new);
    dialog.update(cx, |d, cx| d.request(cx));
    let footer_dialog = dialog.clone();
    host::open(
        DIALOG,
        dialog,
        DialogSpec::popover(dialog_width).footer(move |_, cx| footer_view(&footer_dialog, cx)),
        window,
        cx,
    );
}

fn channel_key(channel: ReleaseChannel) -> &'static str {
    match channel {
        ReleaseChannel::Stable => "dialog.vrcx_updater.channel.stable",
        ReleaseChannel::Beta => "dialog.vrcx_updater.channel.beta",
    }
}

/// `DialogHeader`: the title and a description.
fn header(description: SharedString, p: &vrcx_0_native_kit::theme::Palette, cx: &App) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(text::BASE))
                .line_height(px(16.))
                .font_weight(FontWeight::MEDIUM)
                .child(t("dialog.system.label.vrcx_0_update", cx)),
        )
        .child(
            div()
                .text_size(px(text::SM))
                .text_color(p.get("muted-foreground"))
                .child(description),
        )
}

/// The bordered box of the dialog (`border-input bg-background rounded-md
/// border px-3 py-2 text-sm`).
fn bordered_box(cx: &App) -> gpui::Div {
    let t_ = theme(cx);
    let p = t_.palette();
    div()
        .flex()
        .w_full()
        .rounded(radius_md())
        .border_1()
        .border_color(p.get("input"))
        .bg(if t_.is_dark() {
            p.alpha("input", 30.)
        } else {
            p.get("background")
        })
        .px(px(12.))
        .py(px(8.))
        .text_size(px(text::SM))
}

// ---------------------------------------------------------------- Disabled

/// The update-check-disabled variant.
struct DisabledDialog;

impl Render for DisabledDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t(
                    "view.settings.general.application.update_check_disabled_build_description",
                    cx,
                ),
                &p,
                cx,
            ))
            .child(
                bordered_box(cx)
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.get("foreground"))
                            .child(t(
                                "view.settings.general.application.check_for_updates_and_update",
                                cx,
                            )),
                    )
                    .child(
                        Badge::new(t(
                            "view.settings.general.application.update_check_disabled",
                            cx,
                        ))
                        .variant(BadgeVariant::Secondary),
                    ),
            )
    }
}

// ---------------------------------------------------------------- Full

struct UpdaterDialog {
    current_channel: ReleaseChannel,
    selected_channel: ReleaseChannel,
    latest_release: Option<Release>,
    has_newer_release: bool,
    loading: bool,
    downloading: bool,
    detail: String,
    /// Bumped by each request: an older answer is dropped (`active`).
    request: u64,
}

impl UpdaterDialog {
    fn new(_cx: &mut Context<Self>) -> Self {
        let current_channel = app_update::current_channel();
        Self {
            current_channel,
            selected_channel: current_channel,
            latest_release: None,
            has_newer_release: false,
            loading: false,
            downloading: false,
            detail: String::new(),
            request: 0,
        }
    }

    fn is_changing_channel(&self) -> bool {
        self.selected_channel != self.current_channel
    }

    fn is_up_to_date(&self) -> bool {
        !self.is_changing_channel() && self.latest_release.is_some() && !self.has_newer_release
    }

    fn latest_version_text(&self) -> String {
        let Some(release) = &self.latest_release else {
            return "-".into();
        };
        let text = if !release.display_version.is_empty() {
            release.display_version.clone()
        } else {
            format_release_display_version(&release.canonical_version)
        };
        if text.is_empty() {
            "-".into()
        } else {
            text
        }
    }

    fn show_download_progress(&self, cx: &App) -> bool {
        let state = app_update::state(cx);
        self.latest_release.as_ref().is_some_and(|r| r.tauri)
            && (self.downloading
                || (state.phase == Phase::Downloading && self.has_matching_download(cx)))
    }

    /// `latestRelease?.canonicalVersion === downloadedVersion`.
    fn has_matching_download(&self, cx: &App) -> bool {
        let state = app_update::state(cx);
        self.latest_release
            .as_ref()
            .is_some_and(|r| state.downloaded_version.as_deref() == Some(&r.canonical_version))
    }

    fn can_install(&self, cx: &App) -> bool {
        self.latest_release.is_some()
            && (self.has_newer_release || self.is_changing_channel())
            && !self.loading
            && !self.show_download_progress(cx)
    }

    /// The effect on `[open, selectedChannel, isChangingChannel]`: the known
    /// release first, then the check (or the channel's latest release).
    fn request(&mut self, cx: &mut Context<Self>) {
        self.request += 1;
        let request = self.request;
        let changing = self.is_changing_channel();
        let state = app_update::state(cx);
        let known = if !changing && state.has_available_update {
            state.latest_release.clone()
        } else {
            None
        };
        self.latest_release = known.clone();
        self.has_newer_release = known.is_some();
        self.loading = known.is_none();
        self.detail = if known.is_some() {
            String::new()
        } else {
            t("message.vrcx_updater.checking_update_state", cx).to_string()
        };
        cx.notify();
        let backend = cx
            .try_global::<AppSession>()
            .and_then(|s| s.0.read(cx).backend.clone());
        let Some(backend) = backend else {
            self.loading = false;
            return;
        };
        let channel = self.selected_channel;
        cx.spawn(async move |this, cx| {
            // `{ error, release, hasAvailableUpdate }`.
            let result = if changing {
                app_update::release_for_channel(&backend, channel)
                    .await
                    .map(|release| (None, release, false))
            } else {
                app_update::check_now(&backend)
                    .await
                    .map(|c| (c.error, c.release, c.has_available_update))
            };
            let _ = this.update(cx, |d, cx| {
                if d.request != request {
                    return;
                }
                d.loading = false;
                let failed = || t("message.vrcx_updater.failed_to_load_update_releases", cx);
                match result {
                    Ok((Some(error), _, _)) => {
                        if known.is_none() {
                            d.detail = user_facing_error(&error, &failed());
                        }
                    }
                    Ok((None, release, has_update)) => {
                        d.has_newer_release = if changing { false } else { has_update };
                        d.detail = if release.is_some() {
                            String::new()
                        } else if changing {
                            t("dialog.vrcx_updater.channel.no_release", cx).to_string()
                        } else if !app_update::preview_stable_release_update_mode() {
                            t("message.vrcx_updater.no_downloadable_releases_found", cx).to_string()
                        } else {
                            t("message.vrcx_updater.no_releases_found", cx).to_string()
                        };
                        d.latest_release = release;
                    }
                    Err(error) => {
                        if known.is_none() {
                            d.detail = user_facing_error(&error, &failed());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select_channel(&mut self, channel: ReleaseChannel, cx: &mut Context<Self>) {
        if self.selected_channel == channel {
            return;
        }
        self.selected_channel = channel;
        self.request(cx);
    }

    /// `handleInstallUpdate`.
    fn install(&mut self, cx: &mut Context<Self>) {
        let Some(release) = self.latest_release.clone() else {
            return;
        };
        if !release.tauri || !self.can_install(cx) {
            return;
        }
        let backend = cx
            .try_global::<AppSession>()
            .and_then(|s| s.0.read(cx).backend.clone());
        let Some(backend) = backend else {
            return;
        };
        self.downloading = true;
        self.detail = t_with(
            "host.system_dialogs.dynamic.downloading_value",
            &[("value", self.latest_version_text())],
            cx,
        )
        .to_string();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = app_update::confirm_install(&backend, release.canonical_version).await;
            let _ = this.update(cx, |d, cx| {
                match result {
                    // `restartApplication`.
                    Ok(()) => app_update::restart(cx),
                    Err(error) => {
                        d.detail = user_facing_error(
                            &error,
                            &t("message.vrcx_updater.failed_install", cx),
                        );
                    }
                }
                d.downloading = false;
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for UpdaterDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let state = app_update::state(cx);
        let preview = app_update::preview_stable_release_update_mode();
        let this = cx.entity();
        let changing = self.is_changing_channel();
        let up_to_date = self.is_up_to_date();
        let current_text = {
            let text = format_release_display_version(&current_version());
            if text.is_empty() {
                "-".to_string()
            } else {
                text
            }
        };
        let latest_text = self.latest_version_text();
        let show_progress = self.show_download_progress(cx);
        let progress = if self.has_matching_download(cx) {
            state.download_progress.min(100)
        } else {
            0
        };

        let description = if changing {
            t_with(
                "dialog.vrcx_updater.channel.switch_description",
                &[(
                    "channel",
                    t(channel_key(self.selected_channel), cx).to_string(),
                )],
                cx,
            )
        } else if up_to_date {
            t("dialog.vrcx_updater.latest_version", cx)
        } else {
            t_with(
                "dialog.system.dynamic.version_summary",
                &[
                    ("current", current_text.clone()),
                    ("latest", latest_text.clone()),
                ],
                cx,
            )
        };

        let mut body = div().flex().flex_col().gap(px(16.));
        if !preview {
            body = body.child(self.channel_field(&this, window, &state.phase, &p, cx));
        }
        body = body.child(
            bordered_box(cx)
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .text_color(p.get("muted-foreground"))
                        .child(if up_to_date {
                            t("message.vrcx_updater.current_version", cx)
                        } else {
                            t("dialog.system.action.update_path", cx)
                        }),
                )
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.get("foreground"))
                        .child(if up_to_date {
                            current_text
                        } else {
                            format!("{current_text} -> {latest_text}")
                        }),
                ),
        );
        if show_progress {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .h(px(8.))
                            .w_full()
                            .rounded_full()
                            .overflow_hidden()
                            .bg(p.get("muted"))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(progress as f32 / 100.))
                                    .bg(p.get("primary")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .line_height(px(text::XS_LINE))
                            .text_color(p.get("muted-foreground"))
                            .child(
                                if matches!(state.phase, Phase::Downloaded | Phase::Installing) {
                                    t("message.vrcx_updater.installing_update", cx).to_string()
                                } else {
                                    format!("{progress}%")
                                },
                            ),
                    ),
            );
        }
        if !self.detail.is_empty() {
            body = body.child(
                div()
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .child(user_facing_error(
                        &self.detail,
                        &t("message.vrcx_updater.failed_install", cx),
                    )),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(description, &p, cx))
            .child(body)
    }
}

impl UpdaterDialog {
    /// The channel `Field`: label, select, description and, when leaving
    /// beta for stable, the backup hint with its button.
    fn channel_field(
        &self,
        this: &Entity<Self>,
        window: &Window,
        phase: &Phase,
        p: &vrcx_0_native_kit::theme::Palette,
        cx: &App,
    ) -> gpui::AnyElement {
        let width = dialog_width(css_size(window.viewport_size())) - 32.;
        let disabled = self.downloading || *phase == Phase::Installing;
        let labels = [
            t(channel_key(ReleaseChannel::Stable), cx),
            t(channel_key(ReleaseChannel::Beta), cx),
        ];
        let selected = match self.selected_channel {
            ReleaseChannel::Stable => 0,
            ReleaseChannel::Beta => 1,
        };
        let select = if disabled {
            // `disabled:opacity-50`: the trigger without its menu.
            div()
                .opacity(0.5)
                .cursor_not_allowed()
                .child(SelectTrigger::new(
                    "updater-channel",
                    labels[selected].clone(),
                    width,
                ))
                .into_any_element()
        } else {
            let this = this.clone();
            Select::new("updater-channel", labels, selected, width)
                .on_change(move |index, _, cx| {
                    let channel = if index == 1 {
                        ReleaseChannel::Beta
                    } else {
                        ReleaseChannel::Stable
                    };
                    this.update(cx, |d, cx| d.select_channel(channel, cx));
                })
                .into_any_element()
        };
        let hint = (self.current_channel == ReleaseChannel::Beta
            && self.selected_channel == ReleaseChannel::Stable)
            .then(|| {
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .line_height(px(text::XS * 1.625))
                            .text_color(p.get("muted-foreground"))
                            .child(t("dialog.vrcx_updater.channel.stable_backup_hint", cx)),
                    )
                    .child(
                        // `-ml-2`.
                        div().ml(px(-8.)).child(
                            Button::new(
                                "updater-open-backup",
                                t("dialog.vrcx_updater.channel.open_backup_tool", cx),
                            )
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .text_color(p.get("muted-foreground"))
                            .on_click(|_, window, cx| {
                                // `onOpenChange(false)` then
                                // `setSystemHostOpen('profileBackupOpen', true)`.
                                host::close(DIALOG, window, cx);
                                if let Some(session) =
                                    cx.try_global::<AppSession>().map(|s| s.0.clone())
                                {
                                    crate::dialogs::tools::profile_backup::open(
                                        &session, window, cx,
                                    );
                                }
                            }),
                        ),
                    )
            });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(vrcx_0_native_kit::forms::label(
                t("dialog.vrcx_updater.channel.label", cx),
                cx,
            ))
            .child(select)
            .child(vrcx_0_native_kit::forms::field_description(
                t("dialog.vrcx_updater.channel.description", cx),
                cx,
            ))
            .children(hint)
            .into_any_element()
    }
}

/// `DialogFooter`: install and restart, or the release page.
fn footer_view(dialog: &Entity<UpdaterDialog>, cx: &App) -> gpui::AnyElement {
    let d = dialog.read(cx);
    let preview = app_update::preview_stable_release_update_mode();
    let can_install_type = d.latest_release.as_ref().is_some_and(|r| r.tauri);
    let button = if can_install_type && !preview {
        let install = dialog.clone();
        Button::new(
            "updater-install",
            t("dialog.system.action.install_and_restart", cx),
        )
        .disabled(!d.can_install(cx))
        .on_click(move |_, _, cx| install.update(cx, |d, cx| d.install(cx)))
    } else {
        let url = d
            .latest_release
            .as_ref()
            .map(|r| r.html_url.clone())
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| LINK_RELEASES.to_string());
        Button::new(
            "updater-release-page",
            t(
                if d.is_changing_channel() {
                    match d.selected_channel {
                        ReleaseChannel::Stable => "dialog.vrcx_updater.channel.download_stable",
                        ReleaseChannel::Beta => "dialog.vrcx_updater.channel.download_beta",
                    }
                } else {
                    "nav_menu.update"
                },
                cx,
            ),
        )
        .disabled(d.loading || d.latest_release.is_none())
        .on_click(move |_, _, cx| cx.open_url(&url))
    };
    footer(vec![button.into_any_element()], cx)
}
