//! The group dialog's `events` tab. Stub: replaced by its port.

use gpui::{div, prelude::*, px, AnyElement, Context, Entity, Window};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;

use super::GroupDialog;

/// This tab's state, kept on the dialog (`GroupDialog::events`).
#[derive(Default)]
pub(super) struct EventsState {}

pub(super) fn events_tab(
    _d: &mut GroupDialog,
    _this: &Entity<GroupDialog>,
    _window: &mut Window,
    _cx: &mut Context<GroupDialog>,
) -> AnyElement {
    entity_dialog_tab_content("group-dialog-events")
        .child(div().p(px(16.)).child("events: not ported yet"))
        .into_any_element()
}
