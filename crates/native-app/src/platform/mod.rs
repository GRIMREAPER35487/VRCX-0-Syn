//! Desktop integration around the window: the tray icon and its menu, close
//! to tray, start minimized, start with the system, `vrcx-0://` links and
//! the single instance (the parts of `src-tauri`'s `app.rs` and
//! `bootstrap/` that are not the WebView).
//!
//! `main` calls [`launch::set`] and [`single_instance::acquire`] before
//! anything starts, creates the window hidden, and calls [`init`] once it is
//! open. Everything after that runs on the UI thread from one event loop:
//! the tray, the second-instance window and the runtime's own wake-ups
//! ([`request_focus`], [`request_tray_notify`], [`request_tray_refresh`])
//! post a [`PlatformEvent`] from any thread.

pub mod app_update;
pub mod auth_failure;
pub mod autostart;

/// The app version: `crates/native-app/app.json`'s `version`, which
/// `scripts/prepare-release-version.ts` sets for every release (the native
/// crate's own `CARGO_PKG_VERSION` is not the app's).
pub fn app_version() -> &'static str {
    static VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    VERSION.get_or_init(|| {
        serde_json::from_str::<serde_json::Value>(include_str!("../../app.json"))
            .ok()
            .and_then(|conf| conf.get("version")?.as_str().map(str::to_string))
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
    })
}

pub mod background_delay;
pub mod background_tasks;
pub mod deep_link;
pub mod desktop_notifier;
pub mod idle_memory;
pub mod launch;
pub mod main_window;
pub mod notification_activation;
pub mod sidebar_mode;
pub mod single_instance;
pub mod taskbar;
pub mod tray;
pub mod tray_shortcut;
pub mod tray_shortcut_dialog;
pub mod updater;
pub mod window_control;
// Kept ready for when the kit sizes in `rems` (see the module docs).
pub mod zoom;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use gpui::{AnyWindowHandle, App, AsyncApp, Entity};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use vrcx_0_application::auth::AuthenticatedRuntimePhaseSnapshot;

use crate::backend::Backend;
use crate::session::Session;
use autostart::StartupWindowAction;
use launch::LaunchArgs;
use tray::TrayState;

/// How often the tray menu and `VRCX_CloseToTray` are re-read.
const POLL: Duration = Duration::from_secs(2);
/// `tauri::async_runtime::spawn` + `sleep(100ms)` before the startup window
/// action.
const STARTUP_ACTION_DELAY: Duration = Duration::from_millis(100);

/// Something the platform layer reacts to on the UI thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlatformEvent {
    /// Show and focus the main window (tray click, a second launch).
    Focus,
    /// A second launch's arguments.
    Forwarded(Vec<String>),
    /// A tray menu entry was chosen.
    TrayMenu(String),
    /// `set_tray_icon_notification`.
    TrayNotify(bool),
    /// `refresh_tray_menu`.
    RefreshTray,
    /// The main window was shown: background mode ends.
    Revealed,
    /// An update's installer did not start after the runtime was stopped for
    /// it: only a restart gets the runtime back.
    InstallFailed,
    /// The window was hidden to the tray by closing it.
    HiddenToTray,
    /// The global tray shortcut was pressed.
    TrayShortcut,
    /// `set_tray_realtime_interrupted`: the authenticated runtime's
    /// `realtime_interrupted()`, for the tray tooltip.
    TrayRealtimeInterrupted(bool),
}

static BUS: OnceLock<UnboundedSender<PlatformEvent>> = OnceLock::new();
/// A second launch or tray click came in before startup finished
/// (`request_startup_foreground`): the startup window action is skipped.
static FOREGROUND_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Queues `event` for the UI thread. Safe from any thread; does nothing
/// before [`init`].
pub fn post(event: PlatformEvent) {
    match BUS.get() {
        Some(bus) => {
            if bus.send(event).is_err() {
                tracing::warn!("platform event dropped: the receiver is gone");
            }
        }
        None => tracing::warn!(?event, "platform event before init"),
    }
}

/// `RuntimeHostActions::focus_main_window`.
pub fn request_focus() {
    post(PlatformEvent::Focus);
}

/// `RuntimeHostActions::set_tray_icon_notification`.
pub fn request_tray_notify(notify: bool) {
    post(PlatformEvent::TrayNotify(notify));
}

/// `RuntimeHostActions::refresh_tray_menu`.
pub fn request_tray_refresh() {
    post(PlatformEvent::RefreshTray);
}

/// What the event handlers need. The main window is looked up when needed
/// ([`main_window::current`]): background mode can destroy and rebuild it.
#[derive(Clone)]
pub struct Ctx {
    pub backend: Backend,
}

/// Hooks into UI that lives in the shell.
pub mod hooks {
    use std::rc::Rc;

    use gpui::{AnyWindowHandle, App, Global};

    type Hook = Rc<dyn Fn(AnyWindowHandle, &mut App)>;

    #[derive(Default)]
    struct Hooks {
        game_isolation_confirm: Option<Hook>,
    }

    impl Global for Hooks {}

    /// What the tray's Game isolation item does when it is off
    /// (`gameIsolationConfirmRequested`): open the status bar's game
    /// isolation card. Without a hook the item only shows the window.
    pub fn set_game_isolation_confirm(
        hook: impl Fn(AnyWindowHandle, &mut App) + 'static,
        cx: &mut App,
    ) {
        cx.default_global::<Hooks>().game_isolation_confirm = Some(Rc::new(hook));
    }

    pub(super) fn game_isolation_confirm(window: AnyWindowHandle, cx: &mut App) {
        let hook = cx
            .try_global::<Hooks>()
            .and_then(|hooks| hooks.game_isolation_confirm.clone());
        if let Some(hook) = hook {
            hook(window, cx);
        }
    }
}

#[derive(Default)]
struct StartupConfig {
    start_minimized: bool,
    close_to_tray: bool,
    background_mode: bool,
}

/// Reads the tray state and `VRCX_CloseToTray` and applies them.
async fn poll_once(ctx: &Ctx, cx: &mut AsyncApp) {
    let read = ctx
        .backend
        .call(|h| {
            (
                h.storage_get("VRCX_CloseToTray").as_deref() == Some("true"),
                TrayState::read(h),
            )
        })
        .await;
    if let Some((close_to_tray, state)) = read {
        cx.update(|cx| {
            window_control::set_close_to_tray(close_to_tray);
            tray::apply_state(&state, cx);
        });
    }
}

/// `refresh_tray_menu`: re-reads the runtime and rebuilds the menu now.
pub(crate) fn refresh_tray(ctx: &Ctx, cx: &mut App) {
    let ctx = ctx.clone();
    cx.spawn(async move |cx| poll_once(&ctx, cx).await).detach();
}

fn handle_event(event: PlatformEvent, ctx: &Ctx, cx: &mut App) {
    match event {
        PlatformEvent::Focus => {
            FOREGROUND_REQUESTED.store(true, Ordering::Release);
            window_control::reveal(cx);
        }
        PlatformEvent::Forwarded(args) => {
            FOREGROUND_REQUESTED.store(true, Ordering::Release);
            for url in LaunchArgs::parse(args).urls {
                deep_link::queue(&url, cx);
            }
            window_control::reveal(cx);
        }
        PlatformEvent::TrayMenu(id) => tray::handle_menu(&id, ctx, cx),
        PlatformEvent::TrayNotify(notify) => tray::set_notify(notify, cx),
        PlatformEvent::RefreshTray => refresh_tray(ctx, cx),
        PlatformEvent::Revealed => tray::leave_background(ctx, cx),
        PlatformEvent::InstallFailed => app_update::restart_after_failed_install(cx),
        PlatformEvent::TrayShortcut => tray_shortcut::toggle_window(cx),
        PlatformEvent::TrayRealtimeInterrupted(interrupted) => {
            tray::set_realtime_interrupted(interrupted, cx)
        }
        // `hide_to_tray_with_background_policy`: arm the delay, or start
        // background mode now, or just refresh the tray.
        PlatformEvent::HiddenToTray => background_delay::apply_hide_policy(ctx, cx, true),
    }
}

/// The window state a startup launch asks for (`apply_autostart_window_state_if_needed`),
/// the autostart entry sync and the first show.
async fn startup(ctx: Ctx, launch: LaunchArgs, tray_available: bool, cx: &mut AsyncApp) {
    let config = ctx
        .backend
        .call(|h| StartupConfig {
            start_minimized: h.storage_get("VRCX_StartAsMinimizedState").as_deref() == Some("true"),
            close_to_tray: h.storage_get("VRCX_CloseToTray").as_deref() == Some("true"),
            background_mode: h.config_bool("backgroundModeEnabled", false),
        })
        .await
        .unwrap_or_default();
    // Without a tray icon there would be no way back from a hidden window.
    let close_to_tray = config.close_to_tray && tray_available;
    window_control::set_close_to_tray(close_to_tray);
    let action = autostart::startup_window_action(
        launch.autostart,
        config.start_minimized,
        close_to_tray,
        config.background_mode,
        FOREGROUND_REQUESTED.load(Ordering::Acquire),
    );
    cx.update(|cx| match action {
        StartupWindowAction::None | StartupWindowAction::Minimize => window_control::reveal(cx),
        StartupWindowAction::HideToTray { start_background } => {
            // `arm_background_delay`, else `start_background_mode_for_current_session`.
            if start_background {
                background_delay::apply_hide_policy(&ctx, cx, false);
            }
        }
    });
    if action == StartupWindowAction::Minimize {
        cx.background_executor().timer(STARTUP_ACTION_DELAY).await;
        window_control::minimize();
    }
    // Dev builds leave the system startup entry alone (it belongs to the
    // installed app); release builds keep it pointing at this exe.
    if !cfg!(debug_assertions) {
        autostart::sync_from_db(&ctx.backend).await;
    }
}

/// Starts the platform layer for the open main window (created with
/// `show: false`: the first reveal shows it).
pub fn init(session: &Entity<Session>, backend: &Backend, window: AnyWindowHandle, cx: &mut App) {
    let launch = launch::get();
    let (sender, mut events) = unbounded_channel();
    let _ = BUS.set(sender);
    let ctx = Ctx {
        backend: backend.clone(),
    };

    let tray_available = tray::install(cx);
    window_control::register(window, tray_available, cx);
    single_instance::start_receiver();
    for url in &launch.urls {
        deep_link::queue(url, cx);
    }
    deep_link::start_pump(session, backend, cx);
    sidebar_mode::init(session, backend, window, cx);
    tray_shortcut::init(session, backend, cx);
    background_tasks::start(session, backend, cx);
    crate::dialogs::settings_mcp_connect::start_mcp_server_if_enabled(backend);

    // `observe_tray_realtime_phase`.
    backend.fire(|h| {
        h.add_authenticated_runtime_phase_observer(std::sync::Arc::new(
            |snapshot: &AuthenticatedRuntimePhaseSnapshot| {
                post(PlatformEvent::TrayRealtimeInterrupted(
                    snapshot.realtime_interrupted(),
                ));
            },
        ));
    });

    let event_ctx = ctx.clone();
    cx.spawn(async move |cx| {
        while let Some(event) = events.recv().await {
            cx.update(|cx| handle_event(event, &event_ctx, cx));
        }
    })
    .detach();

    let startup_ctx = ctx.clone();
    cx.spawn(async move |cx| startup(startup_ctx, launch, tray_available, cx).await)
        .detach();

    cx.spawn(async move |cx| loop {
        poll_once(&ctx, cx).await;
        cx.background_executor().timer(POLL).await;
    })
    .detach();

    cx.on_app_quit(|cx| {
        tray::hide(cx);
        async {}
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posting_before_init_is_a_no_op() {
        // No bus yet in a test process that never calls `init`.
        post(PlatformEvent::Focus);
    }

    #[test]
    fn forwarded_arguments_keep_only_the_links() {
        let args = vec![
            "--autostart".to_string(),
            "vrcx-0://world/open?id=wrld_1".to_string(),
        ];
        assert_eq!(
            LaunchArgs::parse(args).urls,
            vec!["vrcx-0://world/open?id=wrld_1".to_string()]
        );
    }
}
