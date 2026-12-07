//! The `notifications` settings tab (not ported yet). See the contract at the top of
//! [`super`]: this file provides `view` and nothing else needs editing.
//! Manifest cards: `notifications.*` in `manifest_data.rs`.

use gpui::{AnyView, App, Window};

use super::TabEnv;

pub fn view(_env: &TabEnv, _window: &mut Window, cx: &mut App) -> AnyView {
    super::placeholder_view("notifications", cx)
}
