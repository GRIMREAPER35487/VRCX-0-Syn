//! VRCX-0 with a native (GPUI) UI: the desktop runtime from `src-tauri`
//! without the WebView, and the screens rebuilt from `native-kit`.
//!
//! Don't run it beside VRCX-0: both use the same database and login (the
//! shared single-instance mutex stops a second one).

mod auth;
mod backend;
mod browse_history;
mod dialogs;
mod entity;
mod feed;
mod game_log;
mod instance_history_page;
mod moderation;
mod names;
mod nav;
mod notifications;
mod player_list;
mod roster;
mod search;
mod session;
mod settings;
mod shell;
mod sidepanel;
mod sidepanel_groups;
mod sidepanel_self;
mod sidepanel_tabs;

use gpui::{
    point, prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions,
};
use gpui_component::Root;
use vrcx_0_native_kit::{Assets, Mode};

use crate::backend::Backend;
use crate::session::Session;
use crate::shell::Shell;

fn main() {
    let Some(_instance) = backend::single_instance() else {
        eprintln!("VRCX-0 is already running; close it first.");
        std::process::exit(1);
    };
    let (backend, events) = match Backend::boot() {
        Ok(booted) => booted,
        Err(error) => {
            eprintln!("VRCX-0 native could not start: {error}");
            std::process::exit(1);
        }
    };

    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            vrcx_0_native_kit::init(Mode::Dark, cx);
            vrcx_0_native_kit::images::RemoteImages::default()
                .with_fetch(std::sync::Arc::new(backend.clone()))
                .with_disk_cache(backend.image_cache_dir.clone())
                .install(cx);
            let session = cx.new(|_| Session::default());
            Session::start(&session, backend.clone(), events, cx);
            let bounds = Bounds {
                origin: point(px(100.), px(60.)),
                size: size(px(1550.), px(910.)),
            };
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("VRCX-0".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    let feed = cx.new(|cx| feed::FeedPage::new(session.clone(), window, cx));
                    let notifications = cx.new(|cx| {
                        notifications::NotificationsPage::new(session.clone(), window, cx)
                    });
                    let settings =
                        cx.new(|cx| settings::SettingsPage::new(session.clone(), window, cx));
                    let game_log =
                        cx.new(|cx| game_log::GameLogPage::new(session.clone(), window, cx));
                    let player_list =
                        cx.new(|cx| player_list::PlayerListPage::new(session.clone(), window, cx));
                    let instance_history_page = cx.new(|cx| {
                        instance_history_page::InstanceHistoryPage::new(session.clone(), window, cx)
                    });
                    let browse_history = cx.new(|cx| {
                        browse_history::BrowseHistoryPage::new(session.clone(), window, cx)
                    });
                    let moderation =
                        cx.new(|cx| moderation::ModerationPage::new(session.clone(), window, cx));
                    let search = cx.new(|cx| search::SearchPage::new(session.clone(), window, cx));
                    let main: shell::AnyElementFactory =
                        Box::new(move |route, _, _| match route.as_ref() {
                            "feed" => feed.clone().into_any_element(),
                            "settings" => settings.clone().into_any_element(),
                            "game-log" => game_log.clone().into_any_element(),
                            "player-list" => player_list.clone().into_any_element(),
                            "instance-history" => instance_history_page.clone().into_any_element(),
                            "browse-history" => browse_history.clone().into_any_element(),
                            "moderation" => moderation.clone().into_any_element(),
                            "search" => search.clone().into_any_element(),
                            "notification" => notifications.clone().into_any_element(),
                            _ => gpui::div()
                                .p(px(24.))
                                .child(format!("{route}: not ported yet"))
                                .into_any_element(),
                        });
                    let panel = cx.new(|cx| sidepanel::SidePanel::new(session.clone(), window, cx));
                    let side: shell::AnyElementFactory =
                        Box::new(move |_, _, _| panel.clone().into_any_element());
                    let session = session.clone();
                    let shell = cx.new(|cx| Shell::new(session.clone(), main, side, cx));
                    // The login screen replaces the shell while signed out.
                    let login = cx.new(|cx| auth::LoginPage::new(session.clone(), window, cx));
                    let view = cx.new(|cx| auth::AuthGate::new(session, shell, login, cx));
                    cx.new(|cx| Root::new(view, window, cx))
                },
            )
            .expect("window");
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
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
