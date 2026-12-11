//! The main window's content: every page, the side panel, the shell, the
//! login page and the auth gate (shared by `main` and the harness).

use gpui::{prelude::*, App, Entity, Window};
use gpui_component::Root;
use vrcx_0_native_kit::scale::px;

use crate::session::Session;
use crate::shell::{self, Shell};
use crate::*;

/// Every route the main area draws (the `main` factory's arms; prefix arms
/// are listed with one example).
#[cfg_attr(not(feature = "harness"), allow(dead_code))]
pub const ROUTES: &[&str] = &[
    "feed",
    "settings",
    "game-log",
    "player-list",
    "instance-history",
    "browse-history",
    "moderation",
    "search",
    "notification",
    "friends-locations",
    "friend-log",
    "friend-list",
    "favorite-friends",
    "favorite-worlds",
    "favorite-avatars",
    "favorite-groups",
    "my-avatars",
    "activity",
    "charts",
    "tools",
    "tool-my-groups",
    "tool-group-moderation",
    "tool-gallery",
    "tool-inventory",
    "tool-screenshot-metadata",
    "tool-vrchat-log",
    "tool-chatbox",
    "themes",
    "favorite-import-friend",
];

/// Builds the window's root view for `session`.
pub fn build(session: &Entity<Session>, window: &mut Window, cx: &mut App) -> Entity<Root> {
    let session = session.clone();
    let feed = cx.new(|cx| feed::FeedPage::new(session.clone(), window, cx));
    let notifications =
        cx.new(|cx| notifications::NotificationsPage::new(session.clone(), window, cx));
    let settings = cx.new(|cx| settings::SettingsPage::new(session.clone(), window, cx));
    let game_log = cx.new(|cx| game_log::GameLogPage::new(session.clone(), window, cx));
    let player_list = cx.new(|cx| player_list::PlayerListPage::new(session.clone(), window, cx));
    let instance_history_page =
        cx.new(|cx| instance_history_page::InstanceHistoryPage::new(session.clone(), window, cx));
    let browse_history =
        cx.new(|cx| browse_history::BrowseHistoryPage::new(session.clone(), window, cx));
    let moderation = cx.new(|cx| moderation::ModerationPage::new(session.clone(), window, cx));
    let search = cx.new(|cx| search::SearchPage::new(session.clone(), window, cx));
    let friends_locations =
        cx.new(|cx| friends_locations::FriendsLocationsPage::new(session.clone(), window, cx));
    let friend_log = cx.new(|cx| friend_log::FriendLogPage::new(session.clone(), window, cx));
    let friend_list = cx.new(|cx| friend_list::FriendListPage::new(session.clone(), window, cx));
    let saved_groups = cx.new(|cx| saved_groups::SavedGroupsPage::new(session.clone(), window, cx));
    let my_avatars = cx.new(|cx| my_avatars::MyAvatarsPage::new(session.clone(), window, cx));
    let activity = cx.new(|cx| activity::ActivityPage::new(session.clone(), window, cx));
    let mutual_graph = cx.new(|cx| mutual_graph::MutualGraphPage::new(session.clone(), window, cx));
    let my_groups = cx.new(|cx| my_groups::MyGroupsPage::new(session.clone(), window, cx));
    let group_moderation =
        cx.new(|cx| group_moderation_page::GroupModerationPage::new(session.clone(), window, cx));
    let tools_page = cx.new(|cx| tools::ToolsPage::new(session.clone(), window, cx));
    let gallery = cx.new(|cx| gallery::GalleryPage::new(session.clone(), window, cx));
    let inventory = cx.new(|cx| inventory::InventoryPage::new(session.clone(), window, cx));
    let screenshot_metadata =
        cx.new(|cx| screenshot_metadata::ScreenshotMetadataPage::new(session.clone(), window, cx));
    let vrchat_log = cx.new(|cx| vrchat_log::VrchatLogPage::new(session.clone(), window, cx));
    let chatbox = cx.new(|cx| chatbox::ChatboxPage::new(session.clone(), window, cx));
    let themes = cx.new(|cx| themes::ThemesPage::new(session.clone(), window, cx));
    let favorites_import =
        cx.new(|cx| favorites_import::FavoriteImportPage::new(session.clone(), window, cx));
    let dashboard = cx.new(|cx| dashboard::DashboardPage::new(session.clone(), window, cx));
    let favorite_friends = cx.new(|cx| {
        favorites::FavoritesPage::new(session.clone(), favorites::Kind::Friend, window, cx)
    });
    let favorite_worlds = cx.new(|cx| {
        favorites::FavoritesPage::new(session.clone(), favorites::Kind::World, window, cx)
    });
    let favorite_avatars = cx.new(|cx| {
        favorites::FavoritesPage::new(session.clone(), favorites::Kind::Avatar, window, cx)
    });
    let main: shell::AnyElementFactory = Box::new(move |route, _, cx| match route.as_ref() {
        "feed" => feed.clone().into_any_element(),
        "settings" => settings.clone().into_any_element(),
        "game-log" => game_log.clone().into_any_element(),
        "player-list" => player_list.clone().into_any_element(),
        "instance-history" => instance_history_page.clone().into_any_element(),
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
        "charts" | "charts-mutual" => mutual_graph.clone().into_any_element(),
        "tools" => tools_page.clone().into_any_element(),
        "tool-my-groups" => my_groups.clone().into_any_element(),
        "tool-group-moderation" => group_moderation.clone().into_any_element(),
        "tool-gallery" => gallery.clone().into_any_element(),
        "tool-inventory" => inventory.clone().into_any_element(),
        "tool-screenshot-metadata" => screenshot_metadata.clone().into_any_element(),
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
    let panel = cx.new(|cx| sidepanel::SidePanel::new(session.clone(), window, cx));
    let side: shell::AnyElementFactory = Box::new(move |_, _, _| panel.clone().into_any_element());
    let shell = cx.new(|cx| Shell::new(session.clone(), main, side, cx));
    // The login screen replaces the shell while signed out.
    let login = cx.new(|cx| auth::LoginPage::new(session.clone(), window, cx));
    // `initializeDatabaseUpgradeFlow` (`useAppStartup`): the
    // preflight, and the upgrade dialog when one is needed.
    dialogs::system::database_upgrade::initialize(
        &session,
        |ready, _| {
            if !ready {
                tracing::warn!("database not ready: upgrade dialog is blocking");
            }
        },
        window,
        cx,
    );
    let view = cx.new(|cx| auth::AuthGate::new(session, shell, login, cx));
    cx.new(|cx| Root::new(view, window, cx))
}
