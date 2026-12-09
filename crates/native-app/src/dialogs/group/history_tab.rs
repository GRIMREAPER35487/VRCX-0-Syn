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
    /// The embedded list, and how many rows it was built from (the rows
    /// load after the dialog opens).
    view: Option<(usize, Entity<InstanceHistory>)>,
}

/// `GroupDialogTabPanels`' `instance-history` tab.
pub(super) fn history_tab(
    d: &mut GroupDialog,
    _this: &Entity<GroupDialog>,
    window: &mut Window,
    cx: &mut Context<GroupDialog>,
) -> AnyElement {
    let count = d.previous.len();
    let view = match &d.history.view {
        Some((built, view)) if *built == count => view.clone(),
        _ => {
            let view =
                InstanceHistory::embedded_group(d.session.clone(), d.previous.clone(), window, cx);
            d.history.view = Some((count, view.clone()));
            view
        }
    };
    entity_dialog_tab_content("group-dialog-instance-history", window, cx)
        .child(div().w_full().child(view))
        .into_any_element()
}
