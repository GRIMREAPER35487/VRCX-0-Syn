//! The friend log's cells (`FriendLogViewParts.tsx`, `FriendLogColumns.tsx`):
//! the type indicator, the user cell with its name or trust changes, and
//! the delete action. Shared by the paginated table and the live list.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Entity, FontWeight, Hsla, SharedString, WeakEntity, Window,
};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::logic::{FriendLogRow, FRIEND_LOG_TYPES};
use super::FriendLogPage;
use crate::entity::actions;
use crate::session::Session;

/// State the delete cells read: which row is being deleted, whether the
/// history is loading, and whose history the rows are.
#[derive(Default)]
pub struct Shared {
    pub deleting: RefCell<String>,
    pub running: Cell<bool>,
    pub owner: RefCell<String>,
}

/// `FRIEND_LOG_TYPE_META`: the icon and its colour.
fn type_meta(kind: &str, cx: &App) -> Option<(&'static str, Hsla)> {
    let muted = theme(cx).palette().get("muted-foreground");
    match kind {
        "Friend" => Some(("user-plus", gpui::rgb(0x10b981).into())),
        "Unfriend" => Some(("user-minus", muted)),
        "FriendRequest" => Some(("send", gpui::rgb(0x0ea5e9).into())),
        "CancelFriendRequest" => Some(("x", muted)),
        "DisplayName" => Some(("pencil", muted)),
        "TrustLevel" => Some(("shield-check", muted)),
        _ => None,
    }
}

/// `friendLogTypeLabel`: the translated name of a known type.
pub fn type_label(kind: &str, cx: &App) -> String {
    if FRIEND_LOG_TYPES.contains(&kind) {
        t(&format!("view.friend_log.filters.{kind}"), cx).to_string()
    } else {
        String::new()
    }
}

/// `FriendLogTypeIndicator`: the icon and the label (the raw type when it
/// is not a known one).
pub fn type_indicator(kind: &str, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let label = {
        let label = type_label(kind, cx);
        if label.is_empty() {
            kind.to_string()
        } else {
            label
        }
    };
    div()
        .flex()
        .w_full()
        .min_w(px(0.))
        .items_center()
        .gap(px(6.))
        .children(type_meta(kind, cx).map(|(name, color)| icon(name, 14., color)))
        .child(
            div()
                .min_w(px(0.))
                .truncate()
                .text_size(px(text::SM))
                .text_color(p.get("content-primary").opacity(0.8))
                .child(label),
        )
        .into_any_element()
}

/// The name as a link that opens the user (`openUserDialog`), plain text
/// when the row has no user id.
fn user_label(id: String, row: &FriendLogRow, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let (uid, name) = (row.user_id.clone(), row.shown_name().to_string());
    div()
        .id(SharedString::from(id))
        .min_w(px(0.))
        .text_size(px(text::SM))
        .font_weight(FontWeight::MEDIUM)
        .when(!uid.is_empty(), |el| {
            let (uid, title) = (uid.clone(), name.clone());
            el.cursor_pointer()
                .hover(|s| s.text_color(p.get("content-primary")))
                .on_click(move |_, window, cx| {
                    actions::open_user((uid.clone(), title.clone()), window, cx)
                })
        })
        .child(name)
        .into_any_element()
}

/// `renderUserCell`: a display-name change reads `previous -> name`, a
/// trust change `name previous -> current`.
pub fn user_cell(id: String, row: &FriendLogRow, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let label = user_label(format!("{id}-u"), row, cx);
    match row.kind.as_str() {
        "DisplayName" => div()
            .flex()
            .flex_wrap()
            .min_w(px(0.))
            .items_center()
            .gap(px(4.))
            .text_size(px(text::SM))
            .child(
                div()
                    .text_color(muted)
                    .child(row.previous_display_name.clone()),
            )
            .child(icon("arrow-right", 14., muted))
            .child(label)
            .into_any_element(),
        "TrustLevel" => div()
            .flex()
            .flex_wrap()
            .min_w(px(0.))
            .items_center()
            .gap_x(px(8.))
            .gap_y(px(4.))
            .text_size(px(text::SM))
            .child(label)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_color(muted)
                            .child(row.previous_trust_level.clone()),
                    )
                    .child(icon("arrow-right", 14., muted))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(row.trust_level.clone()),
                    ),
            )
            .into_any_element(),
        _ => label,
    }
}

/// `FriendLogDeleteAction`: a ghost icon button, turned into a "skip the
/// confirmation" cross while Shift is held; disabled while loading, for
/// another user's rows and while this row is being deleted.
pub fn delete_action(
    row: &FriendLogRow,
    shared: &Rc<Shared>,
    session: &Entity<Session>,
    page: &WeakEntity<FriendLogPage>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let owner = shared.owner.borrow().clone();
    let key = row.key(&owner);
    let current = session.read(cx).user_id.trim().to_string();
    let deleting = *shared.deleting.borrow() == key;
    let disabled = current.is_empty() || owner != current || shared.running.get() || deleting;
    let shift = window.modifiers().shift;
    let p = theme(cx).palette().clone();
    let color = if shift {
        p.get("destructive")
    } else {
        p.get("muted-foreground")
    };
    let (page, row) = (page.clone(), row.clone());
    let button = Button::new(format!("fl-del-{key}"), "")
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::IconXsMd)
        .icon(if shift { "x" } else { "trash-2" })
        .text_color(color)
        .loading(deleting)
        .disabled(disabled)
        .on_click(move |_, window, cx| {
            let skip = window.modifiers().shift;
            let row = row.clone();
            let _ = page.update(cx, |p, cx| p.delete_row(row, skip, window, cx));
        });
    div()
        .flex()
        .justify_end()
        .child(hint_tooltip(
            format!("fl-del-tip-{key}"),
            button,
            t("common.actions.delete", cx),
        ))
        .into_any_element()
}
