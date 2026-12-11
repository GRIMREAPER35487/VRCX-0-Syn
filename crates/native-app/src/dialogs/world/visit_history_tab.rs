//! The Visit history tab: `DialogInstanceHistoryList` (`variant="world"`)
//! over `previousInstances` (`getPreviousInstancesByWorldId`): the
//! instance history dialog's own list (search, launch / invite, delete,
//! details panel), embedded.

use gpui::{div, prelude::*, AnyElement, Context, Window};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;

use super::WorldDialog;
use crate::dialogs::instance_history::InstanceHistory;

/// `WorldDialogTabPanels`' `visit-history` tab.
pub(super) fn visit_history_tab(
    d: &mut WorldDialog,
    window: &mut Window,
    cx: &mut Context<WorldDialog>,
) -> AnyElement {
    let view = match &d.visit_view {
        Some(view) => view.clone(),
        None => {
            let view = InstanceHistory::embedded(d.session.clone(), d.previous.clone(), window, cx);
            d.visit_view = Some(view.clone());
            view
        }
    };
    entity_dialog_tab_content("world-dialog-visit-history", window, cx)
        .child(div().w_full().child(view))
        .into_any_element()
}
