// Release builds are a GUI program: no console window beside the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// The app targets Windows: off it, the Win32-only helpers go unused.
#![cfg_attr(not(windows), allow(dead_code, unused_imports))]
//! VRCX-0 with a native (GPUI) UI: the desktop runtime from `src-tauri`
//! without the WebView, and the screens rebuilt from `native-kit`.
//!
//! Don't run it beside VRCX-0: both use the same database and login (the
//! shared single-instance mutex stops a second one).

mod activity;
mod app_window;
mod auth;
mod backend;
mod browse_history;
mod chatbox;
mod confusables;
mod dashboard;
mod dialogs;
mod entity;
mod favorites;
mod favorites_import;
mod feed;
mod friend_list;
mod friend_log;
mod friends_locations;
mod gallery;
mod game_log;
mod group_moderation_page;
#[cfg(feature = "harness")]
mod harness;
mod instance_history_page;
mod inventory;
mod moderation;
mod mutual_graph;
mod my_avatars;
mod my_groups;
mod names;
mod nav;
mod notifications;
#[cfg(test)]
mod palette_names;
mod platform;
mod player_list;
mod privacy_lock;
mod revisions;
mod roster;
mod route_params;
mod saved_groups;
mod screenshot_metadata;
mod search;
mod session;
mod settings;
mod shell;
mod sidepanel;
mod sidepanel_groups;
mod sidepanel_self;
mod sidepanel_tabs;
mod themes;

mod tools;
mod vrchat_log;

use gpui::{point, prelude::*, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::{Assets, Mode};

use crate::backend::Backend;
use crate::session::Session;

/// `native.log` in the data folder: warnings and errors from everything,
/// plus this app's info lines (`RUST_LOG` overrides). Started over past
/// 5 MB.
fn init_log() {
    use tracing_subscriber::EnvFilter;
    let Some(dir) = vrcx_0_platform::error_log::default_app_data_dir() else {
        return;
    };
    let path = dir.join("native.log");
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > 5 << 20) {
        let _ = std::fs::remove_file(&path);
    }
    // A panic (a release build aborts right after) leaves its message and
    // place in the log.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(%info, "panic");
        default_hook(info);
    }));
    let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    else {
        return;
    };
    let _ = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(std::sync::Mutex::new(file))
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("warn,vrcx_0_native=info")),
        )
        .try_init();
}

fn main() {
    #[cfg(feature = "harness")]
    if let Some(code) = harness::main_if_requested() {
        std::process::exit(code);
    }
    // A build without the harness must never start the real app (and the
    // user's profile) when asked for a harness run.
    #[cfg(not(feature = "harness"))]
    if std::env::args().any(|arg| arg == "--harness") {
        eprintln!("--harness needs a build with `--features harness`");
        std::process::exit(2);
    }
    init_log();
    // The launch arguments (`--autostart`, `vrcx-0://` links) and the single
    // instance: a second launch hands its arguments to the running copy.
    platform::launch::set(platform::launch::LaunchArgs::from_env());
    if platform::single_instance::acquire().is_none() {
        eprintln!("VRCX-0 is already running; it was asked to show its window.");
        std::process::exit(0);
    }
    let (backend, events) = match Backend::boot() {
        Ok(booted) => booted,
        Err(error) => {
            dialogs::system::startup_failure::show(&error);
            std::process::exit(1);
        }
    };

    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            // Quitting is ours (`on_window_closed` below): background mode
            // closes the last window without quitting.
            cx.set_quit_mode(gpui::QuitMode::Explicit);
            vrcx_0_native_kit::init(Mode::Dark, cx);
            vrcx_0_native_kit::images::RemoteImages::default()
                .with_fetch(std::sync::Arc::new(backend.clone()))
                .with_disk_cache(backend.image_cache_dir.clone())
                .install(cx);
            themes::wallpaper::start_trim(cx);
            vrcx_0_native_kit::idle::install(cx);
            platform::idle_memory::install(cx);
            let session = cx.new(|_| Session::default());
            Session::start(&session, backend.clone(), events, cx);
            let bounds = Bounds {
                origin: point(px(100.), px(60.)),
                size: size(px(1550.), px(910.)),
            };
            // Created hidden, so no black frame shows while the pages build;
            // `platform::init` shows it once the first frame is drawn. Built
            // again, where it was, after background mode destroyed it.
            let build_session = session.clone();
            let build: platform::main_window::Builder =
                std::rc::Rc::new(move |restore: Option<WindowBounds>, cx: &mut App| {
                    let session = build_session.clone();
                    cx.open_window(
                        WindowOptions {
                            show: false,
                            window_bounds: Some(restore.unwrap_or(WindowBounds::Windowed(bounds))),
                            titlebar: Some(TitlebarOptions {
                                title: Some("VRCX-0-Syn".into()),
                                appears_transparent: true,
                                ..Default::default()
                            }),
                            // Scrolling works in an unfocused window too, and
                            // the default holds that at 30 fps. The session
                            // paces what draws there on its own.
                            inactive_frame_interval: None,
                            ..Default::default()
                        },
                        |window, cx| app_window::build(&session, window, cx),
                    )
                    .map_err(|error| tracing::warn!(%error, "failed to open the main window"))
                    .ok()
                    .map(Into::into)
                });
            let main_window = build(None, cx).expect("window");
            platform::main_window::install(main_window, build, cx);
            // Tray, close to tray, start minimized, autostart, deep links.
            platform::init(&session, &backend, main_window, cx);
            // Notification sync, unseen dots, desktop toast clicks, cooldowns.
            notifications::install(&session, cx);
            cx.on_window_closed(|cx, _| {
                // Background mode destroys the window without quitting.
                if cx.windows().is_empty() && !platform::main_window::is_destroyed() {
                    cx.quit();
                }
            })
            .detach();
            let quitting = backend.clone();
            cx.on_app_quit(move |_| {
                quitting.shutdown();
                async {}
            })
            .detach();
            cx.activate(true);
        });
}
