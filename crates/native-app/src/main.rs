//! VRCX-0 with a native (GPUI) UI: the desktop runtime from `src-tauri`
//! without the WebView, and the screens rebuilt from `native-kit`.
//!
//! Don't run it beside VRCX-0: both use the same database and login (the
//! shared single-instance mutex stops a second one).

mod activity;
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
use gpui_component::Root;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::{Assets, Mode};

use crate::backend::Backend;
use crate::session::Session;
use crate::shell::Shell;

fn main() {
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
            // Created hidden, so no black frame shows while the pages build;
            // `platform::init` shows it once the first frame is drawn.
            let main_window = cx
                .open_window(
                    WindowOptions {
                        show: false,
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
                        let player_list = cx.new(|cx| {
                            player_list::PlayerListPage::new(session.clone(), window, cx)
                        });
                        let instance_history_page = cx.new(|cx| {
                            instance_history_page::InstanceHistoryPage::new(
                                session.clone(),
                                window,
                                cx,
                            )
                        });
                        let browse_history = cx.new(|cx| {
                            browse_history::BrowseHistoryPage::new(session.clone(), window, cx)
                        });
                        let moderation = cx
                            .new(|cx| moderation::ModerationPage::new(session.clone(), window, cx));
                        let search =
                            cx.new(|cx| search::SearchPage::new(session.clone(), window, cx));
                        let friends_locations = cx.new(|cx| {
                            friends_locations::FriendsLocationsPage::new(
                                session.clone(),
                                window,
                                cx,
                            )
                        });
                        let friend_log = cx
                            .new(|cx| friend_log::FriendLogPage::new(session.clone(), window, cx));
                        let friend_list = cx.new(|cx| {
                            friend_list::FriendListPage::new(session.clone(), window, cx)
                        });
                        let saved_groups = cx.new(|cx| {
                            saved_groups::SavedGroupsPage::new(session.clone(), window, cx)
                        });
                        let my_avatars = cx
                            .new(|cx| my_avatars::MyAvatarsPage::new(session.clone(), window, cx));
                        let activity =
                            cx.new(|cx| activity::ActivityPage::new(session.clone(), window, cx));
                        let mutual_graph = cx.new(|cx| {
                            mutual_graph::MutualGraphPage::new(session.clone(), window, cx)
                        });
                        let my_groups =
                            cx.new(|cx| my_groups::MyGroupsPage::new(session.clone(), window, cx));
                        let group_moderation = cx.new(|cx| {
                            group_moderation_page::GroupModerationPage::new(
                                session.clone(),
                                window,
                                cx,
                            )
                        });
                        let tools_page =
                            cx.new(|cx| tools::ToolsPage::new(session.clone(), window, cx));
                        let gallery =
                            cx.new(|cx| gallery::GalleryPage::new(session.clone(), window, cx));
                        let inventory =
                            cx.new(|cx| inventory::InventoryPage::new(session.clone(), window, cx));
                        let screenshot_metadata = cx.new(|cx| {
                            screenshot_metadata::ScreenshotMetadataPage::new(
                                session.clone(),
                                window,
                                cx,
                            )
                        });
                        let vrchat_log = cx
                            .new(|cx| vrchat_log::VrchatLogPage::new(session.clone(), window, cx));
                        let chatbox =
                            cx.new(|cx| chatbox::ChatboxPage::new(session.clone(), window, cx));
                        let themes =
                            cx.new(|cx| themes::ThemesPage::new(session.clone(), window, cx));
                        let favorites_import = cx.new(|cx| {
                            favorites_import::FavoriteImportPage::new(session.clone(), window, cx)
                        });
                        let dashboard =
                            cx.new(|cx| dashboard::DashboardPage::new(session.clone(), window, cx));
                        let favorite_friends = cx.new(|cx| {
                            favorites::FavoritesPage::new(
                                session.clone(),
                                favorites::Kind::Friend,
                                window,
                                cx,
                            )
                        });
                        let favorite_worlds = cx.new(|cx| {
                            favorites::FavoritesPage::new(
                                session.clone(),
                                favorites::Kind::World,
                                window,
                                cx,
                            )
                        });
                        let favorite_avatars = cx.new(|cx| {
                            favorites::FavoritesPage::new(
                                session.clone(),
                                favorites::Kind::Avatar,
                                window,
                                cx,
                            )
                        });
                        let main: shell::AnyElementFactory =
                            Box::new(move |route, _, cx| match route.as_ref() {
                                "feed" => feed.clone().into_any_element(),
                                "settings" => settings.clone().into_any_element(),
                                "game-log" => game_log.clone().into_any_element(),
                                "player-list" => player_list.clone().into_any_element(),
                                "instance-history" => {
                                    instance_history_page.clone().into_any_element()
                                }
                                "browse-history" => browse_history.clone().into_any_element(),
                                "moderation" => moderation.clone().into_any_element(),
                                "search" => search.clone().into_any_element(),
                                "notification" => notifications.clone().into_any_element(),
                                "friends-locations" => friends_locations.clone().into_any_element(),
                                "friend-log" => friend_log.clone().into_any_element(),
                                "friend-list" => friend_list.clone().into_any_element(),
                                "favorite-friends" => favorite_friends.clone().into_any_element(),
                                "favorite-worlds" => favorite_worlds.clone().into_any_element(),
                                "favorite-avatars" => favorite_avatars.clone().into_any_element(),
                                "favorite-groups" => saved_groups.clone().into_any_element(),
                                "my-avatars" => my_avatars.clone().into_any_element(),
                                "activity" => activity.clone().into_any_element(),
                                "charts" | "charts-mutual" => {
                                    mutual_graph.clone().into_any_element()
                                }
                                "tools" => tools_page.clone().into_any_element(),
                                "tool-my-groups" => my_groups.clone().into_any_element(),
                                "tool-group-moderation" => {
                                    group_moderation.clone().into_any_element()
                                }
                                "tool-gallery" => gallery.clone().into_any_element(),
                                "tool-inventory" => inventory.clone().into_any_element(),
                                "tool-screenshot-metadata" => {
                                    screenshot_metadata.clone().into_any_element()
                                }
                                "tool-vrchat-log" => vrchat_log.clone().into_any_element(),
                                "tool-chatbox" => chatbox.clone().into_any_element(),
                                "themes" | "community-themes" => themes.clone().into_any_element(),
                                r if r.starts_with("favorite-import-") => {
                                    let kind = &r["favorite-import-".len()..];
                                    favorites_import.update(cx, |p, cx| p.set_kind(kind, cx));
                                    favorites_import.clone().into_any_element()
                                }
                                r if r.starts_with("dashboard-") => {
                                    let id = &r["dashboard-".len()..];
                                    dashboard.update(cx, |p, cx| p.set_dashboard(id, cx));
                                    dashboard.clone().into_any_element()
                                }
                                _ => gpui::div()
                                    .p(px(24.))
                                    .child(format!("{route}: not ported yet"))
                                    .into_any_element(),
                            });
                        let panel =
                            cx.new(|cx| sidepanel::SidePanel::new(session.clone(), window, cx));
                        let side: shell::AnyElementFactory =
                            Box::new(move |_, _, _| panel.clone().into_any_element());
                        let session = session.clone();
                        let shell = cx.new(|cx| Shell::new(session.clone(), main, side, cx));
                        // The login screen replaces the shell while signed out.
                        let login = cx.new(|cx| auth::LoginPage::new(session.clone(), window, cx));
                        // `initializeDatabaseUpgradeFlow` (`useAppStartup`): the
                        // preflight, and the upgrade dialog when one is needed.
                        dialogs::system::database_upgrade::initialize(
                            &session,
                            |ready, _| {
                                if !ready {
                                    tracing::warn!(
                                        "database not ready: upgrade dialog is blocking"
                                    );
                                }
                            },
                            window,
                            cx,
                        );
                        let view = cx.new(|cx| auth::AuthGate::new(session, shell, login, cx));
                        cx.new(|cx| Root::new(view, window, cx))
                    },
                )
                .expect("window");
            // Tray, close to tray, start minimized, autostart, deep links.
            platform::init(&session, &backend, main_window.into(), cx);
            // Notification sync, unseen dots, desktop toast clicks, cooldowns.
            notifications::install(&session, cx);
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
