//! The app's dialogs (`src/components/dialogs/`). Each dialog lives in its
//! own file and plugs into the `EntityActions` hook that opens it, so
//! callers keep using `entity::actions::open_user`, `boop` and the rest.
//! Every dialog opens on the shared stack in [`host`], which the shell
//! draws under the app's confirms and prompts (`entity::modal`).

pub mod assistant;
pub(crate) mod avatar;
mod boop;
pub(crate) mod calendar_link;
pub mod custom_nav;
mod direct_access;
pub(crate) mod group;
/// `pub` for the shell: it renders [`host::host`] once per frame.
pub mod host;
pub(crate) mod image_viewer;
pub(crate) mod instance_history;
pub mod instance_invite;
pub mod invite_messages;
pub mod launch;
/// `pub` for the shell: the title bar and Ctrl+K / Ctrl+D open it.
pub mod quick_search;
pub mod screenshot_share;
pub mod settings_activity_filters;
pub mod settings_avatar_provider;
pub mod settings_data_dir_migration;
pub mod settings_gamelog_import;
pub mod settings_integration_info;
pub mod settings_integration_ui;
pub mod settings_llm_endpoints;
pub mod settings_mcp_connect;
pub mod settings_proxy;
pub mod settings_purge;
pub mod settings_translation_api;
pub mod settings_webhook_fields;
pub mod settings_youtube_api;
pub mod shortcuts;
pub mod side_panel_group_order;
pub mod side_panel_tabs;
/// `pub` for the side panel's self header, which opens it and shares `save_user`.
pub mod social_status;
pub mod system;
pub mod tools;
pub(crate) mod user;
pub(crate) mod world;

use crate::entity::actions::EntityActions;

/// Sets each dialog's `EntityActions` hook. `Shell::new` calls this once,
/// before it installs the global. A new dialog adds its `mod` line above
/// and one assignment here, such as
/// `actions.open_user = Some(Rc::new(user::open));`.
pub fn register(actions: &mut EntityActions) {
    let _ = actions;
    actions.boop = Some(std::rc::Rc::new(boop::open));
    actions.previous_instances = Some(std::rc::Rc::new(instance_history::open));
    actions.open_user = Some(std::rc::Rc::new(user::open));
    actions.open_avatar = Some(std::rc::Rc::new(avatar::open));
    actions.open_world = Some(std::rc::Rc::new(world::open));
    actions.open_group = Some(std::rc::Rc::new(group::open));
    actions.launch = Some(std::rc::Rc::new(launch::quick_launch));
    actions.launch_dialog = Some(std::rc::Rc::new(launch::open_target));
    actions.image_preview = Some(std::rc::Rc::new(image_viewer::open));
    actions.calendar_link = Some(std::rc::Rc::new(calendar_link::open));
    actions.direct_access = Some(std::rc::Rc::new(direct_access::open));
}
