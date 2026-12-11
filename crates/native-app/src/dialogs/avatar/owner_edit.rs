//! The avatar dialog's owner editors (`AvatarDialogContent`'s
//! `ownerEditor` and `beginAvatarImageUpload`): each opens an editor for
//! the avatar on show, and the dialog takes the avatar the editor saved
//! (`applyCurrentAvatarUpdate`).

use std::rc::Rc;

use gpui::{App, Entity, Window};
use serde_json::Value;
use vrcx_0_native_kit::i18n::t;

use super::image_upload::{self, ImageChange};
use super::{content_tags, details, AvatarDialog, Saved};

/// What the editors call with the saved avatar.
fn saved(this: &Entity<AvatarDialog>) -> Saved {
    let weak = this.downgrade();
    Rc::new(move |avatar: Value, cx: &mut App| {
        let _ = weak.update(cx, |d, cx| {
            d.apply_update(avatar);
            cx.notify();
        });
    })
}

/// The avatar on show, when the signed-in user owns it.
fn owned(this: &Entity<AvatarDialog>, cx: &App) -> Option<Value> {
    let d = this.read(cx);
    if d.can_manage(cx) {
        d.avatar.clone()
    } else {
        None
    }
}

/// `editAvatarDetails`.
pub(super) fn edit_details(this: &Entity<AvatarDialog>, window: &mut Window, cx: &mut App) {
    if let Some(avatar) = owned(this, cx) {
        details::open(avatar, saved(this), window, cx);
    }
}

/// `changeAvatarContentTags`.
pub(super) fn change_content_tags(this: &Entity<AvatarDialog>, window: &mut Window, cx: &mut App) {
    if let Some(avatar) = owned(this, cx) {
        content_tags::open(avatar, saved(this), window, cx);
    }
}

/// `beginAvatarImageUpload`.
pub(super) fn change_image(this: &Entity<AvatarDialog>, window: &mut Window, cx: &mut App) {
    if this.read(cx).busy() {
        return;
    }
    let Some(avatar) = owned(this, cx) else {
        return;
    };
    let (start, finish, detail) = (this.downgrade(), this.downgrade(), this.downgrade());
    image_upload::begin(
        ImageChange {
            avatar,
            crop_title: t("dialog.avatar.action.change_avatar_image", cx),
            keys: image_upload::DIALOG_KEYS,
            on_start: Rc::new(move |cx| {
                let _ = start.update(cx, |d, cx| {
                    d.action_status = "image-upload".into();
                    cx.notify();
                });
            }),
            on_finish: Rc::new(move |cx| {
                let _ = finish.update(cx, |d, cx| {
                    if d.action_status == "image-upload" {
                        d.action_status = "idle".into();
                    }
                    cx.notify();
                });
            }),
            on_saved: saved(this),
            on_detail: Rc::new(move |message, cx| {
                let _ = detail.update(cx, |d, cx| {
                    d.detail = message;
                    cx.notify();
                });
            }),
        },
        window,
        cx,
    );
}
