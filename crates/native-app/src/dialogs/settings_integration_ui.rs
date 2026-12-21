//! Shared pieces of the Integrations tab's dialogs (`DialogHeader`,
//! `DialogFooter`, `FieldGroup` fields, config reads).

use gpui::{div, prelude::*, AnyElement, App, SharedString, Window};
use vrcx_0_native_kit::forms::{field_description, label};
use vrcx_0_native_kit::scale::px;

use crate::backend::Backend;
use crate::entity::AppSession;

// The dialog widths, `DialogHeader` and `DialogFooter` live in `chrome`.
pub use super::chrome::{footer, header, width_2xl, width_lg};

/// `setSystemHostOpen('profileBackupOpen', true)`: the profile backup tool.
/// Only opens it; no backup starts.
pub(super) fn open_backup_tool(window: &mut Window, cx: &mut App) {
    if let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) {
        super::tools::profile_backup::open(&session, window, cx);
    }
}

/// A dialog `Field`: a label, an optional description and the control
/// beneath.
pub fn field(
    label_text: impl Into<SharedString>,
    description: Option<SharedString>,
    control: impl IntoElement,
    cx: &App,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(label(label_text, cx))
        .children(description.map(|d| field_description(d, cx)))
        .child(control)
        .into_any_element()
}

/// The config value `key` (a `configRepository` key without `VRCX_`) as text.
pub async fn read_config(backend: &Backend, key: &'static str, fallback: &'static str) -> String {
    backend
        .call(move |h| h.config_string(key, fallback))
        .await
        .unwrap_or_else(|| fallback.to_string())
}
