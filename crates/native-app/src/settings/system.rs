//! The System tab (`SettingsSystemTab.tsx` and `useSettingsSystemTabState`,
//! `TrayShortcutSetting`, `PrivacyLockSetting`, `SoftwareRenderingSetting`,
//! `LinuxRenderingSetting`, and the proxy dialog).
//!
//! Config-backed settings go through [`Prefs`]. The window-storage ones
//! (start minimized, close to tray, system window frame, proxy) are written
//! to the backend storage in `system_storage.rs`, as the TSX does.
//!
//! The tray shortcut (`TrayShortcutSetting`) records and registers through
//! `platform::tray_shortcut` and its recorder dialog.
//!
//! Settings with no native consumer or backend yet: software and Linux
//! rendering (their commands live in `src-tauri`), start minimized / close to tray / background mode / system
//! window frame (there is no tray or window-frame switch in the native
//! shell), auto login delay, relaunch after crash, quit fix, focus on join,
//! auto install and the changelog prompt.

use std::time::{Duration, Instant};

use gpui::{div, prelude::*, AnyView, App, Context, Entity, Render, Window};
use vrcx_0_native_kit::components::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Switch,
};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;

use super::fields::{card, switch_row, switch_row_with, tab_page, Row};
use super::state::{mark_restart_pending, Prefs};
use super::system_storage::{self as storage, flag};
use super::TabEnv;
use crate::dialogs::settings_proxy;
use crate::entity::actions::toast;
use crate::entity::modal::{self, Prompt};
use crate::platform::{tray_shortcut, tray_shortcut_dialog};
use vrcx_0_runtime_host_desktop::tray_shortcut::{
    TrayShortcutBinding, TrayShortcutError, TrayShortcutStatus, TrayShortcutUpdate,
};

pub fn view(env: &TabEnv, _window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| SystemTab::new(env.clone(), cx)).into()
}

struct SystemTab {
    env: TabEnv,
    prefs: Prefs,
    has_password: bool,
    last_privacy_check: Option<Instant>,
    /// `TrayShortcutSetting`'s `pending` and `error`.
    tray_pending: bool,
    tray_error: Option<TrayShortcutError>,
}

impl SystemTab {
    fn new(env: TabEnv, cx: &mut Context<Self>) -> Self {
        env.watch(cx);
        let prefs = env.prefs.clone();
        let mut tab = Self {
            env,
            prefs,
            has_password: false,
            last_privacy_check: None,
            tray_pending: false,
            tray_error: None,
        };
        tab.refresh_privacy(cx);
        tab
    }

    /// `useRuntimeStore.privacyLock.hasPassword`.
    fn refresh_privacy(&mut self, cx: &mut Context<Self>) {
        if self
            .last_privacy_check
            .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        self.last_privacy_check = Some(Instant::now());
        let Some(backend) = self.env.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let has = backend
                .call(|h| h.privacy_lock().snapshot().has_password)
                .await;
            if let Some(has) = has {
                let _ = this.update(cx, |tab, cx| {
                    if tab.has_password != has {
                        tab.has_password = has;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// `TrayShortcutSetting`: the shortcut button (opens the recorder), Clear,
    /// Retry (the shortcut failed to register) and the status text.
    fn tray_shortcut_row(&self, p: &Prefs, cx: &mut Context<Self>) -> Row {
        let snapshot = tray_shortcut::snapshot();
        let unavailable = snapshot
            .as_ref()
            .is_some_and(|s| s.status == TrayShortcutStatus::Unavailable);
        let unsupported = snapshot
            .as_ref()
            .is_some_and(|s| s.status == TrayShortcutStatus::Unsupported);
        let binding = snapshot.as_ref().and_then(|s| s.binding.clone());
        let pending = self.tray_pending;
        let label = match (&snapshot, &binding) {
            (_, Some(binding)) => tray_shortcut::format_shortcut(binding).into(),
            (Some(_), None) => t("shortcuts.tray.unset", cx),
            (None, None) => t("common.loading", cx),
        };
        let this = cx.entity();
        let session = self.env.session.clone();
        let open = {
            let (this, session, binding) = (this.clone(), session, binding.clone());
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                this.update(cx, |tab, cx| {
                    tab.tray_error = None;
                    cx.notify();
                });
                let done = this.clone();
                tray_shortcut_dialog::open(
                    &session,
                    binding.clone(),
                    move |cx| done.update(cx, |_, cx| cx.notify()),
                    window,
                    cx,
                );
            }
        };
        let mut controls = control_group();
        controls = controls.child(
            Button::new("system-tray-shortcut", label)
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .disabled(pending || snapshot.is_none() || unsupported)
                .on_click(open),
        );
        if binding.is_some() {
            let this = this.clone();
            controls = controls.child(
                Button::new("system-tray-shortcut-clear", t("common.actions.clear", cx))
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .disabled(pending)
                    .on_click(move |_, _, cx| Self::tray_save(&this, None, cx)),
            );
        }
        if unavailable {
            let retry = binding;
            controls = controls.child(
                Button::new("system-tray-shortcut-retry", t("common.action.retry", cx))
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .disabled(pending)
                    .on_click(move |_, _, cx| Self::tray_save(&this, retry.clone(), cx)),
            );
        }
        if unavailable || unsupported {
            controls = controls.child(muted_hint(
                t(
                    if unsupported {
                        "shortcuts.tray.unsupported"
                    } else {
                        "shortcuts.tray.inactive"
                    },
                    cx,
                ),
                cx,
            ));
        }
        let mut row = Row::new(
            p,
            Some("system.window.tray-shortcut"),
            t("shortcuts.tray.title", cx),
        )
        .description(format!(
            "{}\n{}",
            t("shortcuts.tray.description", cx),
            t("shortcuts.tray.background_hint", cx)
        ))
        .control(controls);
        if let Some(error) = self.tray_error {
            row = row.error(t(tray_shortcut_dialog::error_key(error), cx));
        }
        row
    }

    /// `save(binding)`: registers the shortcut (or clears it with `None`).
    fn tray_save(this: &Entity<Self>, binding: Option<TrayShortcutBinding>, cx: &mut App) {
        let Some(backend) = this.read(cx).env.session.read(cx).backend.clone() else {
            return;
        };
        this.update(cx, |tab, cx| {
            tab.tray_pending = true;
            tab.tray_error = None;
            cx.notify();
        });
        let this = this.clone();
        cx.spawn(async move |cx| {
            let update = cx
                .background_executor()
                .spawn(async move { tray_shortcut::configure(binding, &backend) })
                .await;
            cx.update(|cx| {
                this.update(cx, |tab, cx| {
                    tab.tray_pending = false;
                    if let TrayShortcutUpdate::Failed { error, .. } = update {
                        tab.tray_error = Some(error);
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    /// A switch row for a window-storage flag.
    fn storage_row(
        &self,
        setting_id: &'static str,
        label: impl Into<gpui::SharedString>,
        key: (&'static str, &'static str),
        restart: bool,
        saved_toast: Option<&'static str>,
        cx: &App,
    ) -> Row {
        let session = self.env.session.clone();
        switch_row_with(
            &self.prefs,
            setting_id,
            label,
            self.prefs.bool(key.0, cx),
            move |value, _, cx| {
                storage::save(&session, vec![flag(key, value)], cx).detach();
                if restart {
                    mark_restart_pending(cx);
                }
                if let Some(title) = saved_toast {
                    toast(ToastKind::Success, t(title, cx), cx);
                }
            },
        )
    }

    /// A badge with the value and a Configure button that prompts for it.
    fn prompt_row(
        &self,
        setting_id: &'static str,
        label: gpui::SharedString,
        value: String,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Row {
        Row::new(&self.prefs, Some(setting_id), label.clone()).control(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(Badge::new(value).variant(BadgeVariant::Outline))
                .child(
                    Button::new(format!("{setting_id}-configure"), label)
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_click(move |_, window, cx| on_click(window, cx)),
                ),
        )
    }
}

/// A right-aligned, wrapping row of controls.
fn control_group() -> gpui::Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(8.))
}

/// Small muted status text beside a row's controls.
fn muted_hint(text: impl Into<gpui::SharedString>, cx: &App) -> gpui::Div {
    div()
        .text_size(px(vrcx_0_native_kit::theme::text::XS))
        .text_color(
            vrcx_0_native_kit::theme::theme(cx)
                .palette()
                .get("muted-foreground"),
        )
        .child(text.into())
}

/// `promptAutoLoginDelaySeconds` / `promptBackgroundModeDelayMinutes`.
#[allow(clippy::too_many_arguments)]
fn prompt_number(
    prefs: &Prefs,
    key: &'static str,
    title: &'static str,
    description: &'static str,
    error: &'static str,
    current: i64,
    parse: fn(&str) -> Option<i64>,
    window: &mut Window,
    cx: &mut App,
) {
    let prefs = prefs.clone();
    modal::prompt(
        Prompt {
            title: t(title, cx).to_string(),
            description: t(description, cx).to_string(),
            input_value: current.to_string(),
            confirm_text: t("common.actions.save", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
        },
        move |value, _, cx| {
            let Some(value) = value else {
                return;
            };
            match parse(value.trim()) {
                Some(n) => prefs.set_int(key, n, cx),
                None => toast(ToastKind::Error, t(error, cx), cx),
            }
        },
        window,
        cx,
    );
}

/// `/^(10|[0-9])$/`: 0 to 10.
fn parse_login_delay(text: &str) -> Option<i64> {
    text.parse::<i64>()
        .ok()
        .filter(|v| (0..=10).contains(v) && text.chars().all(|c| c.is_ascii_digit()))
}

/// `/^\d+$/` then `normalizeBackgroundModeDelayMinutes`: 10 to 600, else 60.
fn parse_background_minutes(text: &str) -> Option<i64> {
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(text.parse::<i64>().map_or(60, |v| v.clamp(10, 600)))
}

impl Render for SystemTab {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_privacy(cx);
        let p = self.prefs.clone();
        let session = self.env.session.clone();
        let windows = cfg!(target_os = "windows");

        // ---- Startup
        let startup_label = if windows {
            t("view.settings.general.application.startup", cx)
        } else {
            t("view.settings.general.application.startup_system", cx)
        };
        // `app__set_startup`: writes the OS startup entry and stores the flag.
        let startup_backend = self.env.session.read(cx).backend.clone();
        let startup_prefs = p.clone();
        let mut start_row = switch_row_with(
            &p,
            "system.startup.start-at-login",
            startup_label,
            p.bool("isStartAtWindowsStartup", cx),
            move |value, _, cx| {
                startup_prefs.set_bool("isStartAtWindowsStartup", value, cx);
                let Some(backend) = startup_backend.clone() else {
                    return;
                };
                let prefs = startup_prefs.clone();
                let task = crate::platform::autostart::set_startup(&backend, value);
                cx.spawn(async move |cx| {
                    if let Err(error) = task.await {
                        tracing::warn!(%error, "failed to set startup entry");
                        cx.update(|cx| {
                            prefs.set_bool("isStartAtWindowsStartup", !value, cx);
                            toast(ToastKind::Error, error, cx);
                        });
                    }
                })
                .detach();
            },
        );
        if !windows {
            start_row = start_row.description(t(
                "view.settings.general.application.startup_system_description",
                cx,
            ));
        }
        let startup = card(
            "system.startup",
            t("view.settings.general.application.startup_header", cx),
            cx,
        )
        .row(start_row)
        .row(self.storage_row(
            "system.startup.start-minimized",
            t("view.settings.general.application.minimized", cx),
            storage::START_MINIMIZED,
            false,
            None,
            cx,
        ));

        // ---- Window
        let delay_enabled = p.bool("backgroundModeDelayEnabled", cx);
        let minutes = p.int("backgroundModeDelayMinutes", cx);
        let privacy_status = if self.has_password {
            "privacy_lock.settings.status_set"
        } else {
            "privacy_lock.settings.status_unset"
        };
        let privacy_action = if self.has_password {
            "privacy_lock.action.change"
        } else {
            "privacy_lock.action.set"
        };
        let privacy_session = session.clone();
        let privacy = Row::new(
            &p,
            Some("system.window.privacy-lock"),
            t("privacy_lock.settings.label", cx),
        )
        .description(t("privacy_lock.settings.description", cx))
        .control(
            control_group()
                .child(muted_hint(t(privacy_status, cx), cx))
                .child(
                    Button::new("system-privacy-lock", t(privacy_action, cx))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_click(move |_, _, cx| {
                            // `openPrivacyLockDialog`: the shell shows the
                            // setup dialog on this request.
                            let backend = privacy_session.read(cx).backend.clone();
                            if let Some(backend) = backend {
                                cx.background_spawn(async move {
                                    backend.call(|h| h.privacy_lock().request_setup()).await;
                                })
                                .detach();
                            }
                        }),
                ),
        );

        let mut window_card = card(
            "system.window",
            t("view.settings.general.application.window_header", cx),
            cx,
        )
        .row(
            self.storage_row(
                "system.window.close-to-tray",
                t("view.settings.general.application.tray", cx),
                storage::CLOSE_TO_TRAY,
                false,
                None,
                cx,
            )
            .description(t("view.settings.general.application.tray_description", cx)),
        );
        if windows {
            window_card = window_card.row(self.tray_shortcut_row(&p, cx));
        }
        window_card = window_card.row(privacy);
        if cfg!(target_os = "linux") {
            window_card = window_card.row(
                Row::new(
                    &p,
                    Some("system.window.linux-rendering"),
                    t("linux_rendering.title", cx),
                )
                .description(t("linux_rendering.description", cx))
                .control(Switch::new("system-linux-rendering", false).disabled(true)),
            );
        }
        if windows {
            window_card = window_card.row(
                Row::new(
                    &p,
                    Some("system.window.software-rendering"),
                    t("software_rendering.title", cx),
                )
                .description(t("software_rendering.description", cx))
                .control(Switch::new("system-software-rendering", false).disabled(true)),
            );
        }
        window_card = window_card
            .row(
                switch_row(
                    &p,
                    "system.window.background-mode",
                    t("view.settings.general.application.background_mode", cx),
                    "backgroundModeEnabled",
                    cx,
                )
                .description(t(
                    "view.settings.general.application.background_mode_description",
                    cx,
                )),
            )
            .row(
                switch_row(
                    &p,
                    "system.window.background-mode-delay",
                    t(
                        "view.settings.general.application.background_mode_delay",
                        cx,
                    ),
                    "backgroundModeDelayEnabled",
                    cx,
                )
                .description(t(
                    "view.settings.general.application.background_mode_delay_description",
                    cx,
                )),
            );
        if delay_enabled {
            let prefs = p.clone();
            window_card = window_card.row(self.prompt_row(
                "system.window.background-mode-delay-minutes",
                t(
                    "view.settings.general.application.background_mode_delay_button",
                    cx,
                ),
                format!("{minutes}{}", t("common.time_units.m", cx)),
                move |window, cx| {
                    let current = prefs.int("backgroundModeDelayMinutes", cx).clamp(10, 600);
                    prompt_number(
                        &prefs,
                        "backgroundModeDelayMinutes",
                        "prompt.background_mode_delay.header",
                        "prompt.background_mode_delay.description",
                        "prompt.background_mode_delay.input_error",
                        current,
                        parse_background_minutes,
                        window,
                        cx,
                    );
                },
            ));
        }
        if windows {
            window_card = window_card.row(
                self.storage_row(
                    "system.window.system-window-frame",
                    t("view.settings.general.application.system_window_frame", cx),
                    storage::WINDOW_FRAME,
                    true,
                    Some("view.settings.general.application.system_window_frame_saved"),
                    cx,
                )
                .description(t(
                    "view.settings.general.application.system_window_frame_description",
                    cx,
                )),
            );
        }

        // ---- VRChat
        let mut vrchat = card(
            "system.vrchat",
            t("view.settings.advanced.advanced_ui.behavior.header", cx),
            cx,
        )
        .row(
            switch_row(
                &p,
                "system.vrchat.relaunch-after-crash",
                t("view.settings.advanced.advanced.relaunch_vrchat.header", cx),
                "relaunchVrchatAfterCrash",
                cx,
            )
            .description(t(
                "view.settings.advanced.advanced.relaunch_vrchat.description",
                cx,
            )),
        )
        .row(
            switch_row(
                &p,
                "system.vrchat.quit-fix",
                t(
                    "view.settings.advanced.advanced_ui.behavior.quit_header",
                    cx,
                ),
                "vrcQuitFix",
                cx,
            )
            .description(t(
                "view.settings.advanced.advanced_ui.behavior.quit_description",
                cx,
            )),
        );
        if windows {
            vrchat = vrchat.row(
                switch_row(
                    &p,
                    "system.vrchat.focus-on-join",
                    t(
                        "view.settings.advanced.advanced_ui.behavior.focus_on_join_header",
                        cx,
                    ),
                    "focusVrchatOnJoin",
                    cx,
                )
                .description(t(
                    "view.settings.advanced.advanced_ui.behavior.focus_on_join_description",
                    cx,
                )),
            );
        }

        // ---- Updates: the updater (a check button and auto-install on
        // startup), or, on a build made with update checks disabled
        // (`VRCX_0_DISABLE_UPDATE_CHECK=1`), the note that says so.
        let updates = card(
            "system.updates",
            t("view.settings.general.application.updates_header", cx),
            cx,
        );
        let updates = if crate::platform::app_update::update_check_disabled() {
            updates.row(
                Row::new(
                    &p,
                    Some("system.updates.update-check-disabled"),
                    t(
                        "view.settings.general.application.check_for_updates_and_update",
                        cx,
                    ),
                )
                .description(t(
                    "view.settings.general.application.update_check_disabled_build_description",
                    cx,
                ))
                .control(
                    Badge::new(t(
                        "view.settings.general.application.update_check_disabled",
                        cx,
                    ))
                    .variant(BadgeVariant::Secondary),
                ),
            )
        } else {
            updates
                .row(
                    Row::new(
                        &p,
                        None,
                        t(
                            "view.settings.general.application.check_for_updates_and_update",
                            cx,
                        ),
                    )
                    .control(
                        Button::new("system-updates-check", t("app_menu.check_updates", cx))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .on_click(|_, window, cx| {
                                crate::dialogs::system::open_updater(window, cx)
                            }),
                    ),
                )
                .row(
                    switch_row(
                        &p,
                        "system.updates.auto-install",
                        t(
                            "view.settings.general.application.auto_install_updates_on_startup",
                            cx,
                        ),
                        "autoInstallUpdatesOnStartup",
                        cx,
                    )
                    .description(t(
                        "view.settings.general.application.auto_install_updates_on_startup_description",
                        cx,
                    )),
                )
        };
        let updates = updates
        .row(
            switch_row(
                &p,
                "system.updates.changelog-prompt",
                t(
                    "view.settings.notifications.notifications.post_update_changelog_prompt",
                    cx,
                ),
                "showPostUpdateChangelogToast",
                cx,
            )
            .description(t(
                "view.settings.notifications.notifications.post_update_changelog_prompt_description",
                cx,
            )),
        );

        // ---- Network
        let login_delay = p.bool("autoLoginDelayEnabled", cx);
        let seconds = p.int("autoLoginDelaySeconds", cx);
        let proxy_set = !p.string("proxyServer", cx).is_empty()
            || !session.read(cx).pref_str("proxyServer").is_empty();
        let proxy_session = session.clone();
        let proxy_toggle_session = session;
        let mut network = card(
            "system.network",
            t("view.settings.general.application.network_header", cx),
            cx,
        )
        .row(switch_row(
            &p,
            "system.network.auto-login-delay",
            t("view.settings.general.logging.auto_login_delay", cx),
            "autoLoginDelayEnabled",
            cx,
        ));
        if login_delay {
            let prefs = p.clone();
            network = network.row(self.prompt_row(
                "system.network.auto-login-delay-seconds",
                t("view.settings.general.logging.auto_login_delay_button", cx),
                format!("{seconds}{}", t("common.time_units.s", cx)),
                move |window, cx| {
                    let current = prefs.int("autoLoginDelaySeconds", cx);
                    prompt_number(
                        &prefs,
                        "autoLoginDelaySeconds",
                        "prompt.auto_login_delay.header",
                        "prompt.auto_login_delay.description",
                        "prompt.auto_login_delay.input_error",
                        current,
                        parse_login_delay,
                        window,
                        cx,
                    );
                },
            ));
        }
        let proxy_enabled = p.bool(storage::PROXY_ENABLED.0, cx);
        network = network.row(
            Row::new(
                &p,
                Some("system.network.proxy"),
                t("view.settings.general.application.proxy", cx),
            )
            .control(
                control_group()
                    .child(
                        Switch::new("system-proxy-enabled", proxy_enabled).on_change(
                            move |value, _, cx| {
                                storage::save(
                                    &proxy_toggle_session,
                                    vec![flag(storage::PROXY_ENABLED, value)],
                                    cx,
                                )
                                .detach();
                                mark_restart_pending(cx);
                                toast(
                                    ToastKind::Success,
                                    t("prompt.proxy_settings.saved_restart_required", cx),
                                    cx,
                                );
                            },
                        ),
                    )
                    .child(
                        Button::new(
                            "system-proxy-configure",
                            if proxy_set {
                                t("prompt.proxy_settings.configure", cx)
                            } else {
                                t("prompt.proxy_settings.configure_empty", cx)
                            },
                        )
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_click(move |_, window, cx| {
                            settings_proxy::open(&proxy_session, window, cx)
                        }),
                    ),
            ),
        );

        tab_page(
            "settings-system",
            [
                startup.into_any_element(),
                window_card.into_any_element(),
                vrchat.into_any_element(),
                updates.into_any_element(),
                network.into_any_element(),
            ],
        )
    }
}
