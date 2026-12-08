//! The group dialog's `instance-history` tab. Stub: replaced by its port.

use gpui::{div, prelude::*, px, AnyElement, Context, Entity, Window};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;

use super::GroupDialog;

/// This tab's state, kept on the dialog (`GroupDialog::history`).
#[derive(Default)]
pub(super) struct HistoryState {}

pub(super) fn history_tab(
    _d: &mut GroupDialog,
    _this: &Entity<GroupDialog>,
    _window: &mut Window,
    _cx: &mut Context<GroupDialog>,
) -> AnyElement {
    entity_dialog_tab_content("group-dialog-instance-history")
        .child(div().p(px(16.)).child("instance-history: not ported yet"))
        .into_any_element()
}
