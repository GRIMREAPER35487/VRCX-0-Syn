//! The group dialog's `photos` tab. Stub: replaced by its port.

use gpui::{div, prelude::*, px, AnyElement, Context, Entity, Window};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;

use super::GroupDialog;

/// This tab's state, kept on the dialog (`GroupDialog::photos`).
#[derive(Default)]
pub(super) struct PhotosState {}

pub(super) fn photos_tab(
    _d: &mut GroupDialog,
    _this: &Entity<GroupDialog>,
    _window: &mut Window,
    _cx: &mut Context<GroupDialog>,
) -> AnyElement {
    entity_dialog_tab_content("group-dialog-photos")
        .child(div().p(px(16.)).child("photos: not ported yet"))
        .into_any_element()
}
