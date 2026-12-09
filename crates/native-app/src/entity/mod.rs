//! Shared entity display pieces (`Location`, `UserHoverCard`, status dots,
//! decorations) and the actions they trigger. Pages are ported onto these,
//! so some builder options have no caller until their page lands.

pub mod actions;
pub mod bio_link;
pub mod compare;
pub mod decorations;
pub mod favorite_menu;
pub mod format;
pub mod friend_actions;
pub mod group_event;
pub mod hover_card;
pub mod instance;
pub mod json;
pub mod location;
pub mod memo;
pub mod modal;
pub mod name_colour;
pub mod recent_action;
pub mod table_prefs;
pub mod text;
pub mod user;

pub use hover_card::{AppSession, UserHoverCard};
