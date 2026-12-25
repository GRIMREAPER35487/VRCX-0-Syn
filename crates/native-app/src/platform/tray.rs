//! The tray icon and its menu (`bootstrap/window.rs`'s `refresh_tray_menu`,
//! `app.rs`'s `on_menu_event` / `on_tray_icon_event`).
//!
//! The menu is described by [`build_menu`] from a [`TrayState`] read off the
//! runtime (so it is testable without a tray); the Windows glue turns it
//! into a `tray-icon` menu and rebuilds it when the state changes. Clicks
//! come back through `platform::post` and run in [`handle_menu`] on the UI
//! thread.
//!
//! Left out of the Tauri menu: "Rebuild UI" (Linux only, rebuilds the
//! WebView). "Sidebar mode" toggles `platform::sidebar_mode`.

use gpui::{App, Global};
use vrcx_0_application::profile::CommunityThemeConfigureInput;
use vrcx_0_application_core::{BackendRuntimeMode, BackendRuntimePhase, GuiRuntimeMode};
use vrcx_0_host_desktop::host_capabilities::{is_host_capability_available, HostCapability};
use vrcx_0_i18n::{text, DesktopWidgetKey, ShellKey};
use vrcx_0_runtime_host_desktop::notification::NotificationDoNotDisturbMode;
use vrcx_0_runtime_host_desktop::{DesktopRuntimeHostState, PrivacyLockOutcome};

use super::{window_control, Ctx};

/// The tray's tooltip (`apply_tray_tooltip`).
pub const TOOLTIP: &str = "VRCX-0-Syn";
pub const TOOLTIP_NOTIFY: &str = "VRCX-0-Syn (new notification)";

/// `apply_tray_tooltip`: the base tooltip, with `" — {label}"` appended while
/// the realtime connection is interrupted (`reconnecting` is the localized
/// `tray_realtime_reconnecting_label`).
pub fn tooltip_text(notify: bool, reconnecting: Option<&str>) -> String {
    let base = if notify { TOOLTIP_NOTIFY } else { TOOLTIP };
    match reconnecting {
        Some(label) => format!("{base} — {label}"),
        None => base.to_string(),
    }
}

/// `tray_realtime_reconnecting_for_language`.
pub fn realtime_reconnecting_label(language: &str) -> String {
    text(language, ShellKey::NativeShellTrayRealtimeReconnecting)
}

/// `TrayLabels`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayLabels {
    pub open: String,
    pub background_mode: String,
    pub sidebar_mode: String,
    pub lock: String,
    pub do_not_disturb: String,
    pub do_not_disturb_one_hour: String,
    pub do_not_disturb_three_hours: String,
    pub do_not_disturb_until_stopped: String,
    pub do_not_disturb_turn_off: String,
    pub game_isolation: String,
    pub disable_theme: String,
    pub desktop_widget: String,
    pub desktop_widget_turn_on: String,
    pub desktop_widget_show: String,
    pub desktop_widget_pin: String,
    pub desktop_widget_click_through: String,
    pub desktop_widget_close: String,
    pub exit: String,
}

/// `tray_labels_for_language`.
pub fn labels_for_language(language: &str) -> TrayLabels {
    TrayLabels {
        open: text(language, ShellKey::NativeShellTrayOpen),
        background_mode: text(language, ShellKey::NativeShellTrayBackgroundMode),
        sidebar_mode: text(language, ShellKey::NativeShellTraySidebarMode),
        lock: text(language, ShellKey::NativeShellTrayLock),
        do_not_disturb: text(language, ShellKey::NativeShellTrayDoNotDisturb),
        do_not_disturb_one_hour: text(language, ShellKey::NativeShellTrayDoNotDisturbOneHour),
        do_not_disturb_three_hours: text(language, ShellKey::NativeShellTrayDoNotDisturbThreeHours),
        do_not_disturb_until_stopped: text(
            language,
            ShellKey::NativeShellTrayDoNotDisturbUntilStopped,
        ),
        do_not_disturb_turn_off: text(language, ShellKey::NativeShellTrayDoNotDisturbTurnOff),
        game_isolation: text(language, ShellKey::NativeShellTrayGameIsolation),
        disable_theme: text(language, ShellKey::NativeShellTrayDisableTheme),
        desktop_widget: text(language, DesktopWidgetKey::DesktopWidgetTitle),
        desktop_widget_turn_on: text(language, DesktopWidgetKey::DesktopWidgetTrayTurnOn),
        desktop_widget_show: text(language, DesktopWidgetKey::DesktopWidgetTrayShow),
        desktop_widget_pin: text(language, DesktopWidgetKey::DesktopWidgetMenuPin),
        desktop_widget_click_through: text(
            language,
            DesktopWidgetKey::DesktopWidgetMenuClickThrough,
        ),
        desktop_widget_close: text(language, DesktopWidgetKey::DesktopWidgetMenuClose),
        exit: text(language, ShellKey::NativeShellTrayExit),
    }
}

/// What the menu depends on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayState {
    /// `appLanguage`, lower case.
    pub language: String,
    /// Backend background mode is running.
    pub background_mode: bool,
    /// The window is in sidebar mode (`sidebar_auto_hide::sidebar_mode`).
    pub sidebar_mode: bool,
    /// `config:vrcx_communitythemeenabled`.
    pub community_theme: bool,
    pub dnd: NotificationDoNotDisturbMode,
    pub game_isolation_available: bool,
    pub game_isolation: bool,
    pub widget_supported: bool,
    pub widget_enabled: bool,
    pub widget_pinned: bool,
    pub widget_click_through: bool,
    /// The privacy lock is engaged.
    pub locked: bool,
    /// A user is signed in (`privacy_lock.user_id` is not empty).
    pub has_user: bool,
}

/// The backend runs in background mode.
fn background_running(h: &DesktopRuntimeHostState) -> bool {
    let runtime = h.backend_runtime_snapshot();
    runtime.mode == BackendRuntimeMode::Background && runtime.phase == BackendRuntimePhase::Running
}

impl TrayState {
    /// What `refresh_tray_menu` reads.
    pub fn read(h: &DesktopRuntimeHostState) -> Self {
        let widget = h.desktop_widget().snapshot();
        let lock = h.privacy_lock().snapshot();
        Self {
            language: h.config_string("appLanguage", "en").to_ascii_lowercase(),
            background_mode: background_running(h),
            sidebar_mode: super::sidebar_mode::active(),
            community_theme: h.try_config_bool("config:vrcx_communitythemeenabled", false)
                == Some(true),
            dnd: h.notification_do_not_disturb_snapshot().mode,
            game_isolation_available: is_host_capability_available(
                HostCapability::GameProcessMonitor,
            ),
            game_isolation: h.game_isolation_snapshot().enabled,
            widget_supported: widget.supported,
            widget_enabled: widget.enabled,
            widget_pinned: widget.pinned,
            widget_click_through: widget.click_through,
            locked: lock.locked,
            has_user: !lock.user_id.is_empty(),
        }
    }
}

/// One menu entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Action {
        id: &'static str,
        label: String,
        enabled: bool,
    },
    Check {
        id: &'static str,
        label: String,
        enabled: bool,
        checked: bool,
    },
    Submenu {
        id: &'static str,
        label: String,
        items: Vec<Item>,
    },
}

fn action(id: &'static str, label: &str, enabled: bool) -> Item {
    Item::Action {
        id,
        label: label.to_string(),
        enabled,
    }
}

fn check(id: &'static str, label: &str, checked: bool) -> Item {
    Item::Check {
        id,
        label: label.to_string(),
        enabled: true,
        checked,
    }
}

#[cfg(test)]
impl Item {
    pub fn id(&self) -> &'static str {
        match self {
            Item::Action { id, .. } | Item::Check { id, .. } | Item::Submenu { id, .. } => id,
        }
    }
}

/// The menu, in `refresh_tray_menu`'s order. While the privacy lock is
/// engaged only Open, Background mode and Exit are offered.
pub fn build_menu(state: &TrayState, labels: &TrayLabels) -> Vec<Item> {
    let mut menu = vec![
        action("tray-open", &labels.open, true),
        check(
            "tray-toggle-background-mode",
            &labels.background_mode,
            state.background_mode,
        ),
    ];
    if !state.locked {
        if state.has_user {
            menu.push(action("tray-privacy-lock", &labels.lock, true));
        }
        // Disabled while background mode runs (`!background_mode_active`).
        menu.push(Item::Check {
            id: "tray-toggle-sidebar-mode",
            label: labels.sidebar_mode.clone(),
            enabled: !state.background_mode,
            checked: state.sidebar_mode,
        });
        menu.push(Item::Submenu {
            id: "tray-dnd",
            label: labels.do_not_disturb.clone(),
            items: vec![
                check(
                    "tray-dnd-one-hour",
                    &labels.do_not_disturb_one_hour,
                    state.dnd == NotificationDoNotDisturbMode::OneHour,
                ),
                check(
                    "tray-dnd-three-hours",
                    &labels.do_not_disturb_three_hours,
                    state.dnd == NotificationDoNotDisturbMode::ThreeHours,
                ),
                check(
                    "tray-dnd-until-stopped",
                    &labels.do_not_disturb_until_stopped,
                    state.dnd == NotificationDoNotDisturbMode::UntilStopped,
                ),
                action(
                    "tray-dnd-turn-off",
                    &labels.do_not_disturb_turn_off,
                    state.dnd != NotificationDoNotDisturbMode::Off,
                ),
            ],
        });
        if state.game_isolation_available {
            menu.push(check(
                "tray-game-isolation",
                &labels.game_isolation,
                state.game_isolation,
            ));
        }
        if state.widget_supported {
            let items = if state.widget_enabled {
                vec![
                    action(
                        "tray-desktop-widget-show",
                        &labels.desktop_widget_show,
                        true,
                    ),
                    check(
                        "tray-desktop-widget-pin",
                        &labels.desktop_widget_pin,
                        state.widget_pinned,
                    ),
                    check(
                        "tray-desktop-widget-click-through",
                        &labels.desktop_widget_click_through,
                        state.widget_click_through,
                    ),
                    action(
                        "tray-desktop-widget-close",
                        &labels.desktop_widget_close,
                        true,
                    ),
                ]
            } else {
                vec![action(
                    "tray-desktop-widget-on",
                    &labels.desktop_widget_turn_on,
                    true,
                )]
            };
            menu.push(Item::Submenu {
                id: "tray-desktop-widget",
                label: labels.desktop_widget.clone(),
                items,
            });
        }
        if state.community_theme {
            menu.push(action("tray-disable-theme", &labels.disable_theme, true));
        }
    }
    menu.push(action("tray-exit", &labels.exit, true));
    menu
}

// ---- Menu actions -------------------------------------------------------

/// Runs `work` on the runtime, then `done` on the UI thread with its result.
pub(super) fn call_then<T, F, D>(ctx: &Ctx, cx: &mut App, work: F, done: D)
where
    T: Send + 'static,
    F: FnOnce(&DesktopRuntimeHostState) -> T + Send + 'static,
    D: FnOnce(T, &mut App) + 'static,
{
    let task = ctx.backend.call(work);
    cx.spawn(async move |cx| {
        if let Some(value) = task.await {
            cx.update(|cx| done(value, cx));
        }
    })
    .detach();
}

/// `start_background_mode_for_current_session`: the backend's background
/// mode, then the window hides (Tauri destroys it).
pub fn start_background(ctx: &Ctx, cx: &mut App) {
    start_background_then(ctx, cx, |_, _| {});
}

/// [`start_background`] that also reports the outcome: `Err` carries the
/// runtime's message (empty when it has none), for the toast of
/// `runStartBackgroundMode`.
pub fn start_background_then(
    ctx: &Ctx,
    cx: &mut App,
    done: impl FnOnce(Result<(), String>, &mut App) + 'static,
) {
    start_background_reporting(ctx, cx, move |result, cx| done(result.map(|_| ()), cx));
}

/// [`start_background_then`] whose `Ok` says whether background mode is now
/// running (the backend start succeeded but may not have taken).
pub(super) fn start_background_reporting(
    ctx: &Ctx,
    cx: &mut App,
    done: impl FnOnce(Result<bool, String>, &mut App) + 'static,
) {
    // `cancel_background_delay`.
    super::background_delay::cancel();
    let task = ctx.backend.call_async(|h| async move {
        match h
            .start_gui_backend_runtime(GuiRuntimeMode::Background)
            .await
        {
            Ok(_) => {
                let running = background_running(&h);
                if running {
                    h.set_frontend_tray_notification(false);
                }
                Ok(running)
            }
            Err(error) => {
                tracing::warn!(%error, "failed to start background mode");
                // `show_auth_failure_notification_after_backend_start_error`.
                if vrcx_0_runtime_host_desktop::auth_failure::should_show_backend_start_auth_notification(
                    &h.backend_runtime_snapshot(),
                    &error,
                ) {
                    super::auth_failure::notify(&h);
                }
                Err(error.to_string())
            }
        }
    });
    let ctx = ctx.clone();
    cx.spawn(async move |cx| {
        let result = task.await.unwrap_or_else(|| Err(String::new()));
        tracing::info!(?result, "background mode start returned");
        cx.update(|cx| {
            // Tauri destroys the window here (it rebuilds on the next show).
            if matches!(result, Ok(true)) {
                super::main_window::destroy_for_background(cx);
            }
            super::refresh_tray(&ctx, cx);
            done(result, cx);
        });
    })
    .detach();
}

/// `restore_foreground_window_from_background_mode`, for the window that was
/// just shown: the backend leaves background mode.
pub(super) fn leave_background(ctx: &Ctx, cx: &mut App) {
    let after = ctx.clone();
    call_then(
        ctx,
        cx,
        |h| {
            let background = h.backend_runtime_snapshot().mode == BackendRuntimeMode::Background;
            if background {
                h.set_gui_backend_runtime_mode(GuiRuntimeMode::Foreground);
            }
            background
        },
        move |changed, cx| {
            if changed {
                super::refresh_tray(&after, cx);
            }
        },
    );
}

/// `tray-toggle-background-mode`: stops background mode when it is running
/// with the window hidden, else starts it.
fn toggle_background(ctx: &Ctx, cx: &mut App) {
    let next = ctx.clone();
    call_then(ctx, cx, background_running, move |running, cx| {
        if running && !window_control::is_visible() {
            let after = next.clone();
            call_then(
                &next,
                cx,
                |h| {
                    h.set_gui_backend_runtime_mode(GuiRuntimeMode::Foreground);
                },
                move |_, cx| {
                    window_control::reveal(cx);
                    super::refresh_tray(&after, cx);
                },
            );
        } else {
            start_background(&next, cx);
        }
    });
}

fn set_do_not_disturb(ctx: &Ctx, cx: &mut App, mode: NotificationDoNotDisturbMode) {
    let after = ctx.clone();
    call_then(
        ctx,
        cx,
        move |h| {
            if let Err(error) = h.set_notification_do_not_disturb_mode(mode) {
                tracing::warn!(%error, "failed to update do not disturb mode from tray");
            }
        },
        move |_, cx| super::refresh_tray(&after, cx),
    );
}

fn desktop_widget(
    ctx: &Ctx,
    cx: &mut App,
    update: impl FnOnce(&vrcx_0_runtime_host_desktop::desktop_widget::DesktopWidget) + Send + 'static,
) {
    let after = ctx.clone();
    call_then(
        ctx,
        cx,
        move |h| update(&h.desktop_widget()),
        move |_, cx| super::refresh_tray(&after, cx),
    );
}

fn toggle_game_isolation(ctx: &Ctx, cx: &mut App) {
    let next = ctx.clone();
    call_then(
        ctx,
        cx,
        |h| {
            if h.game_isolation_snapshot().enabled {
                if let Err(error) = h.set_game_isolation_enabled(false) {
                    tracing::warn!(%error, "failed to turn off game isolation from tray");
                }
                return false;
            }
            true
        },
        move |ask, cx| {
            if ask {
                // `gameIsolationConfirmRequested`: the confirm lives in the
                // status bar's game isolation card.
                window_control::reveal(cx);
                if let Some(window) = super::main_window::current(cx) {
                    super::hooks::game_isolation_confirm(window, cx);
                }
            }
            super::refresh_tray(&next, cx);
        },
    );
}

fn engage_privacy_lock(ctx: &Ctx, cx: &mut App) {
    let next = ctx.clone();
    call_then(
        ctx,
        cx,
        |h| {
            let lock = h.privacy_lock();
            if lock.snapshot().has_password {
                match lock.engage() {
                    Ok(PrivacyLockOutcome::Ok { .. }) => true,
                    Ok(_) => false,
                    Err(error) => {
                        tracing::warn!(%error, "failed to engage privacy lock from tray");
                        false
                    }
                }
            } else {
                // The native lock overlay polls `take_setup_request` and
                // opens its password dialog.
                lock.request_setup();
                false
            }
        },
        move |engaged, cx| {
            if engaged {
                super::deep_link::clear(cx);
            } else {
                window_control::reveal(cx);
            }
            super::refresh_tray(&next, cx);
        },
    );
}

fn disable_community_theme(ctx: &Ctx, cx: &mut App) {
    let task = ctx.backend.call_async(|h| async move {
        h.configure_community_theme(CommunityThemeConfigureInput::Disable)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    });
    let ctx = ctx.clone();
    cx.spawn(async move |cx| {
        if let Some(Err(error)) = task.await {
            tracing::warn!(%error, "failed to disable community theme from tray");
        }
        cx.update(|cx| super::refresh_tray(&ctx, cx));
    })
    .detach();
}

/// `on_menu_event`.
pub fn handle_menu(id: &str, ctx: &Ctx, cx: &mut App) {
    // The click already flipped a check mark; it shows the state again until
    // (and unless) the action changes it.
    restore_menu(cx);
    match id {
        "tray-open" => window_control::reveal(cx),
        "tray-toggle-background-mode" | "tray-stop-background-mode" => toggle_background(ctx, cx),
        // `toggle_sidebar_mode_from_tray` (`sidebarModeToggleRequested`).
        "tray-toggle-sidebar-mode" => super::sidebar_mode::toggle(cx),
        "tray-privacy-lock" => engage_privacy_lock(ctx, cx),
        "tray-disable-theme" => disable_community_theme(ctx, cx),
        "tray-dnd-one-hour" => set_do_not_disturb(ctx, cx, NotificationDoNotDisturbMode::OneHour),
        "tray-dnd-three-hours" => {
            set_do_not_disturb(ctx, cx, NotificationDoNotDisturbMode::ThreeHours)
        }
        "tray-dnd-until-stopped" => {
            set_do_not_disturb(ctx, cx, NotificationDoNotDisturbMode::UntilStopped)
        }
        "tray-dnd-turn-off" => set_do_not_disturb(ctx, cx, NotificationDoNotDisturbMode::Off),
        "tray-game-isolation" => toggle_game_isolation(ctx, cx),
        "tray-desktop-widget-on" => desktop_widget(ctx, cx, |w| {
            let _ = w.set_enabled(true);
        }),
        "tray-desktop-widget-show" => desktop_widget(ctx, cx, |w| w.bring_to_front()),
        "tray-desktop-widget-pin" => desktop_widget(ctx, cx, |w| {
            let _ = w.toggle_pinned();
        }),
        "tray-desktop-widget-click-through" => desktop_widget(ctx, cx, |w| {
            let _ = w.toggle_click_through();
        }),
        "tray-desktop-widget-close" => desktop_widget(ctx, cx, |w| {
            let _ = w.set_enabled(false);
        }),
        "tray-exit" => quit(cx),
        _ => {}
    }
}

/// `request_application_exit`: hides the tray icon, then quits (the app's
/// quit hook stops the runtime).
pub fn quit(cx: &mut App) {
    window_control::mark_quitting();
    set_visible(false, cx);
    cx.quit();
}

// ---- The icon -----------------------------------------------------------

/// `TRAY_ICONS_BY_SIZE`: (size, default, notify).
const ICONS: [(i32, &[u8], &[u8]); 4] = [
    (
        16,
        include_bytes!("../../assets/icons/tray/tray-16.png"),
        include_bytes!("../../assets/icons/tray/tray-notify-16.png"),
    ),
    (
        20,
        include_bytes!("../../assets/icons/tray/tray-20.png"),
        include_bytes!("../../assets/icons/tray/tray-notify-20.png"),
    ),
    (
        24,
        include_bytes!("../../assets/icons/tray/tray-24.png"),
        include_bytes!("../../assets/icons/tray/tray-notify-24.png"),
    ),
    (
        28,
        include_bytes!("../../assets/icons/tray/tray-28.png"),
        include_bytes!("../../assets/icons/tray/tray-notify-28.png"),
    ),
];

/// `tray_icon_for_size`: the smallest icon at least `target` pixels, else
/// the largest.
fn icon_bytes(target: i32, notify: bool) -> &'static [u8] {
    let (_, default, notify_icon) = ICONS
        .iter()
        .find(|(size, ..)| *size >= target)
        .unwrap_or(&ICONS[ICONS.len() - 1]);
    if notify {
        notify_icon
    } else {
        default
    }
}

/// The PNG as RGBA pixels and its size.
fn decode_icon(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = image.dimensions();
    Some((image.into_raw(), width, height))
}

#[cfg(windows)]
fn small_icon_size() -> i32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
    unsafe { GetSystemMetrics(SM_CXSMICON) }
}

// ---- Windows glue -------------------------------------------------------

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::sync::Arc;

    use tray_icon::menu::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, Submenu};
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    };

    use super::{
        build_menu, decode_icon, icon_bytes, labels_for_language, realtime_reconnecting_label,
        small_icon_size, tooltip_text, Item, TrayState, TOOLTIP,
    };
    use crate::platform::{post, PlatformEvent};

    pub struct Tray {
        icon: TrayIcon,
        notify: bool,
        /// `TrayTooltipState::realtime_interrupted`.
        interrupted: bool,
        /// `appLanguage`, for the tooltip's reconnecting label.
        language: String,
        last: Vec<Item>,
    }

    fn icon(notify: bool) -> Option<Icon> {
        let (rgba, width, height) = decode_icon(icon_bytes(small_icon_size(), notify))?;
        Icon::from_rgba(rgba, width, height).ok()
    }

    fn menu_item(item: &Item) -> Box<dyn IsMenuItem> {
        match item {
            Item::Action { id, label, enabled } => {
                Box::new(MenuItem::with_id(*id, label, *enabled, None))
            }
            Item::Check {
                id,
                label,
                enabled,
                checked,
            } => Box::new(CheckMenuItem::with_id(*id, label, *enabled, *checked, None)),
            Item::Submenu { id, label, items } => {
                let submenu = Submenu::with_id(*id, label, true);
                for child in items {
                    let _ = submenu.append(menu_item(child).as_ref());
                }
                Box::new(submenu)
            }
        }
    }

    fn menu(items: &[Item]) -> Menu {
        let menu = Menu::new();
        for item in items {
            let _ = menu.append(menu_item(item).as_ref());
        }
        menu
    }

    impl Tray {
        pub fn new() -> Result<Self, String> {
            let items = build_menu(&TrayState::default(), &labels_for_language("en"));
            let mut builder = TrayIconBuilder::new()
                .with_id("main")
                .with_tooltip(TOOLTIP)
                .with_menu(Box::new(menu(&items)))
                .with_menu_on_left_click(false);
            if let Some(icon) = icon(false) {
                builder = builder.with_icon(icon);
            }
            // The handlers run in the window procedure on this thread; they
            // only queue an event for the UI task.
            TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| match event {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
                | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => post(PlatformEvent::Focus),
                _ => {}
            }));
            let _ = MenuEvent::set_event_handler(Some(Arc::new(|event: MenuEvent| {
                post(PlatformEvent::TrayMenu(event.id.0))
            })));
            let icon = builder.build().map_err(|error| error.to_string())?;
            Ok(Self {
                icon,
                notify: false,
                interrupted: false,
                language: "en".into(),
                last: items,
            })
        }

        pub fn apply(&mut self, items: Vec<Item>) {
            if items == self.last {
                return;
            }
            self.icon.set_menu(Some(Box::new(menu(&items))));
            self.last = items;
        }

        /// Rebuilds the menu as it was last applied.
        pub fn restore(&self) {
            self.icon.set_menu(Some(Box::new(menu(&self.last))));
        }

        pub fn set_notify(&mut self, notify: bool) {
            if notify == self.notify {
                return;
            }
            self.notify = notify;
            if let Some(icon) = icon(notify) {
                let _ = self.icon.set_icon(Some(icon));
            }
            self.refresh_tooltip();
        }

        /// `set_tray_realtime_interrupted`: only a change re-applies.
        pub fn set_interrupted(&mut self, interrupted: bool) {
            if interrupted == self.interrupted {
                return;
            }
            self.interrupted = interrupted;
            self.refresh_tooltip();
        }

        /// The menu language also words the tooltip's label.
        pub fn set_language(&mut self, language: &str) {
            if language == self.language {
                return;
            }
            self.language = language.to_string();
            if self.interrupted {
                self.refresh_tooltip();
            }
        }

        /// `apply_tray_tooltip`.
        fn refresh_tooltip(&self) {
            let label = self
                .interrupted
                .then(|| realtime_reconnecting_label(&self.language));
            let _ = self
                .icon
                .set_tooltip(Some(tooltip_text(self.notify, label.as_deref())));
        }

        pub fn set_visible(&self, visible: bool) {
            let _ = self.icon.set_visible(visible);
        }
    }

    pub struct TrayGlobal(pub RefCell<Tray>);
}

#[cfg(windows)]
impl Global for imp::TrayGlobal {}

/// Creates the tray icon. Returns whether there is one (then closing the
/// window can hide it to the tray).
#[cfg(windows)]
pub fn install(cx: &mut App) -> bool {
    match imp::Tray::new() {
        Ok(tray) => {
            cx.set_global(imp::TrayGlobal(std::cell::RefCell::new(tray)));
            true
        }
        Err(error) => {
            tracing::warn!(%error, "system tray disabled: failed to create the tray icon");
            false
        }
    }
}

#[cfg(not(windows))]
pub fn install(_: &mut App) -> bool {
    false
}

/// Rebuilds the menu for `state` when it changed.
pub fn apply_state(state: &TrayState, cx: &mut App) {
    #[cfg(windows)]
    if let Some(global) = cx.try_global::<imp::TrayGlobal>() {
        let items = build_menu(state, &labels_for_language(&state.language));
        let mut tray = global.0.borrow_mut();
        tray.apply(items);
        tray.set_language(&state.language);
    }
    #[cfg(not(windows))]
    let _ = (state, cx);
}

/// Puts the menu's check marks back to the last applied state.
fn restore_menu(cx: &mut App) {
    #[cfg(windows)]
    if let Some(global) = cx.try_global::<imp::TrayGlobal>() {
        global.0.borrow().restore();
    }
    #[cfg(not(windows))]
    let _ = cx;
}

/// `set_tray_icon_notification`: the notification icon and tooltip.
pub fn set_notify(notify: bool, cx: &mut App) {
    #[cfg(windows)]
    if let Some(global) = cx.try_global::<imp::TrayGlobal>() {
        global.0.borrow_mut().set_notify(notify);
    }
    #[cfg(not(windows))]
    let _ = (notify, cx);
}

/// `set_tray_realtime_interrupted`: the tooltip's reconnecting suffix.
pub fn set_realtime_interrupted(interrupted: bool, cx: &mut App) {
    #[cfg(windows)]
    if let Some(global) = cx.try_global::<imp::TrayGlobal>() {
        global.0.borrow_mut().set_interrupted(interrupted);
    }
    #[cfg(not(windows))]
    let _ = (interrupted, cx);
}

fn set_visible(visible: bool, cx: &mut App) {
    #[cfg(windows)]
    if let Some(global) = cx.try_global::<imp::TrayGlobal>() {
        global.0.borrow().set_visible(visible);
    }
    #[cfg(not(windows))]
    let _ = (visible, cx);
}

/// Hides the icon (the app is quitting).
pub fn hide(cx: &mut App) {
    set_visible(false, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels() -> TrayLabels {
        labels_for_language("en")
    }

    fn ids(menu: &[Item]) -> Vec<&'static str> {
        menu.iter().map(Item::id).collect()
    }

    fn signed_in() -> TrayState {
        TrayState {
            language: "en".into(),
            has_user: true,
            ..Default::default()
        }
    }

    #[test]
    fn tooltip_appends_the_reconnecting_label() {
        assert_eq!(tooltip_text(false, None), "VRCX-0-Syn");
        assert_eq!(tooltip_text(true, None), "VRCX-0-Syn (new notification)");
        assert_eq!(
            tooltip_text(false, Some("Reconnecting")),
            "VRCX-0-Syn — Reconnecting"
        );
        assert_eq!(
            tooltip_text(true, Some("Reconnecting")),
            "VRCX-0-Syn (new notification) — Reconnecting"
        );
        assert!(!realtime_reconnecting_label("en").is_empty());
    }

    #[test]
    fn labels_are_translated() {
        let l = labels();
        assert!(!l.open.is_empty() && !l.exit.is_empty() && !l.desktop_widget.is_empty());
        assert_ne!(l.open, labels_for_language("zh-cn").open);
    }

    #[test]
    fn signed_in_menu_follows_the_tauri_order() {
        let state = TrayState {
            community_theme: true,
            game_isolation_available: true,
            widget_supported: true,
            ..signed_in()
        };
        assert_eq!(
            ids(&build_menu(&state, &labels())),
            vec![
                "tray-open",
                "tray-toggle-background-mode",
                "tray-privacy-lock",
                "tray-toggle-sidebar-mode",
                "tray-dnd",
                "tray-game-isolation",
                "tray-desktop-widget",
                "tray-disable-theme",
                "tray-exit",
            ]
        );
    }

    #[test]
    fn optional_entries_are_left_out() {
        assert_eq!(
            ids(&build_menu(&TrayState::default(), &labels())),
            vec![
                "tray-open",
                "tray-toggle-background-mode",
                "tray-toggle-sidebar-mode",
                "tray-dnd",
                "tray-exit"
            ]
        );
    }

    #[test]
    fn a_locked_menu_offers_only_open_background_and_exit() {
        let state = TrayState {
            locked: true,
            community_theme: true,
            widget_supported: true,
            ..signed_in()
        };
        assert_eq!(
            ids(&build_menu(&state, &labels())),
            vec!["tray-open", "tray-toggle-background-mode", "tray-exit"]
        );
    }

    #[test]
    fn sidebar_mode_is_checked_and_off_while_background_mode_runs() {
        let on = TrayState {
            sidebar_mode: true,
            ..signed_in()
        };
        let find = |state: &TrayState| {
            build_menu(state, &labels())
                .into_iter()
                .find(|i| i.id() == "tray-toggle-sidebar-mode")
        };
        assert!(matches!(
            find(&on),
            Some(Item::Check {
                checked: true,
                enabled: true,
                ..
            })
        ));
        let background = TrayState {
            background_mode: true,
            ..on
        };
        assert!(matches!(
            find(&background),
            Some(Item::Check { enabled: false, .. })
        ));
    }

    #[test]
    fn do_not_disturb_marks_the_active_mode_and_enables_turn_off() {
        let state = TrayState {
            dnd: NotificationDoNotDisturbMode::ThreeHours,
            ..signed_in()
        };
        let menu = build_menu(&state, &labels());
        let Some(Item::Submenu { items, .. }) = menu.iter().find(|i| i.id() == "tray-dnd") else {
            panic!("no do not disturb submenu");
        };
        let checked: Vec<_> = items
            .iter()
            .filter_map(|item| match item {
                Item::Check {
                    id, checked: true, ..
                } => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(checked, vec!["tray-dnd-three-hours"]);
        assert!(matches!(
            items.last(),
            Some(Item::Action {
                id: "tray-dnd-turn-off",
                enabled: true,
                ..
            })
        ));
        let off = build_menu(&signed_in(), &labels());
        let Some(Item::Submenu { items, .. }) = off.iter().find(|i| i.id() == "tray-dnd") else {
            panic!("no do not disturb submenu");
        };
        assert!(matches!(
            items.last(),
            Some(Item::Action { enabled: false, .. })
        ));
    }

    #[test]
    fn the_activity_window_submenu_follows_its_state() {
        let off = TrayState {
            widget_supported: true,
            ..signed_in()
        };
        let on = TrayState {
            widget_enabled: true,
            widget_pinned: true,
            ..off.clone()
        };
        let sub_ids = |state: &TrayState| {
            let menu = build_menu(state, &labels());
            match menu.into_iter().find(|i| i.id() == "tray-desktop-widget") {
                Some(Item::Submenu { items, .. }) => items.iter().map(Item::id).collect::<Vec<_>>(),
                _ => panic!("no activity window submenu"),
            }
        };
        assert_eq!(sub_ids(&off), vec!["tray-desktop-widget-on"]);
        assert_eq!(
            sub_ids(&on),
            vec![
                "tray-desktop-widget-show",
                "tray-desktop-widget-pin",
                "tray-desktop-widget-click-through",
                "tray-desktop-widget-close"
            ]
        );
    }

    #[test]
    fn icons_decode_and_pick_the_size_like_tauri() {
        for (size, default, notify) in ICONS {
            for bytes in [default, notify] {
                let (rgba, width, height) = decode_icon(bytes).expect("png");
                assert_eq!((width, height), (size as u32, size as u32));
                assert_eq!(rgba.len(), (width * height * 4) as usize);
            }
        }
        assert_eq!(icon_bytes(16, false), ICONS[0].1);
        assert_eq!(icon_bytes(17, false), ICONS[1].1);
        assert_eq!(icon_bytes(32, true), ICONS[3].2);
    }
}
