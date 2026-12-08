//! The tool dialogs (`components/hosts/tools-dialogs`,
//! `system-dialogs`), and the dispatch of a tool by its key
//! (`toolDefinitions[].action`).

pub mod app_launcher;
pub mod export_lists;
pub mod group_calendar;
pub mod launch_options;
pub mod moderation_reports;
pub mod note_export;
pub mod offline_record;
pub mod presence_automation;
pub mod profile_backup;
pub mod purchase_history;
pub mod registry_backup;
pub mod vrchat_config;

use gpui::{App, Entity, Window};

use crate::session::Session;

/// Opens a tool dialog by its `dialogKey` (or, for the `store-action`
/// tools, the tool key). False for a key with no dialog.
pub fn open_dialog(
    session: &Entity<Session>,
    key: &str,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    match key {
        "profile-backup" => profile_backup::open(session, window, cx),
        "offline-record" => offline_record::open(session, window, cx),
        "llm-endpoints" => super::settings_llm_endpoints::open(session, |_, _| {}, window, cx),
        "app-launcher" => app_launcher::open(session, window, cx),
        "presence-schedule" | "presence-room-rules" | "presence-invite-requests" => {
            presence_automation::open(session, key, window, cx)
        }
        "group-calendar" => group_calendar::open(session, window, cx),
        "export-discord-names" | "export-friends-list" | "export-avatars-list" => {
            export_lists::open(session, key, window, cx)
        }
        "note-export" => note_export::open(session, window, cx),
        "edit-invite-messages" => super::invite_messages::open(session, window, cx),
        "moderation-reports" => moderation_reports::open(session, window, cx),
        "purchase-history" => purchase_history::open(session, window, cx),
        // `store-action` tools.
        "vrchat-config" => vrchat_config::open(session, window, cx),
        "launch-options" => launch_options::open(session, window, cx),
        "registry-backup" => registry_backup::open(session, window, cx),
        _ => return false,
    }
    true
}

/// The `dialogKey` of a tool whose key differs from it.
fn dialog_key(tool_key: &str) -> &str {
    match tool_key {
        "discord-names" => "export-discord-names",
        "export-notes" => "note-export",
        "export-friend-list" => "export-friends-list",
        "export-own-avatars" => "export-avatars-list",
        "edit-invite-message" => "edit-invite-messages",
        other => other,
    }
}

/// Runs a tool that is not a routed page (`tool-<key>` from the nav, or a
/// tool key): its dialog, else the tools page's own action.
pub fn open_tool(session: &Entity<Session>, tool_key: &str, window: &mut Window, cx: &mut App) {
    let key = tool_key.strip_prefix("tool-").unwrap_or(tool_key);
    if !open_dialog(session, dialog_key(key), window, cx) {
        crate::tools::run_app_api(session, key, window, cx);
    }
}
