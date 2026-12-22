//! The group dialog's `instance-history` tab: `DialogInstanceHistoryList`
//! (`variant="group"`) over `previousInstances`
//! (`getPreviousInstancesByGroupId`, loaded by the dialog): the instance
//! history dialog's own list (search, launch / invite, delete, details
//! panel), embedded.

use gpui::{div, prelude::*, AnyElement, Context, Entity, Window};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;

use super::GroupDialog;
use crate::dialogs::instance_history::InstanceHistory;

/// This tab's state, kept on the dialog (`GroupDialog::history`).
#[derive(Default)]
pub(super) struct HistoryState {
    /// The embedded list, made on first draw; rows loaded later are passed
    /// to it.
    pub(super) view: Option<Entity<InstanceHistory>>,
}

/// `GroupDialogTabPanels`' `instance-history` tab.
pub(super) fn history_tab(
    d: &mut GroupDialog,
    _this: &Entity<GroupDialog>,
    window: &mut Window,
    cx: &mut Context<GroupDialog>,
) -> AnyElement {
    let view = match &d.history.view {
        Some(view) => view.clone(),
        None => {
            let view =
                InstanceHistory::embedded_group(d.session.clone(), d.previous.clone(), window, cx);
            d.history.view = Some(view.clone());
            view
        }
    };
    entity_dialog_tab_content("group-dialog-instance-history", window, cx)
        .child(div().w_full().child(view))
        .into_any_element()
}
