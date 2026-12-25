//! `InviteMessageDialog`: choose one of the invite message templates (and
//! optionally an image) and use it: the caller's `on_use` sends it.
// The send dialog: the user dialog and notifications will open it.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use base64::Engine as _;
use gpui::{div, prelude::*, App, Context, Entity, PathPromptOptions, Task, Window};
use vrcx_0_contracts::vrchat_requests::InviteMessageType;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::forms::field_description;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::list::{error_alert, InviteList, ListProps};
use super::messages::InviteMessages;
use super::model::{
    action_label_key, dialog_title_key, requires_message, InviteMessageRow, InviteMessageUse,
};
use super::templates::{list_max_height, refresh_button};
use crate::dialogs::chrome::band;
use crate::dialogs::host;
use crate::session::Session;

const DIALOG: &str = "invite-message-pick";
/// `MAX_IMAGE_UPLOAD_BYTES`.
const MAX_IMAGE_UPLOAD_BYTES: u64 = 20_000_000;

/// `onUse`: sends the chosen template. `Ok(false)` keeps the dialog open
/// (`result !== false` closes it); an error is shown in it.
pub(crate) type OnUse = Rc<dyn Fn(InviteMessageUse, &mut App) -> Task<Result<bool, String>>>;

/// `InviteMessageDialogProps`.
pub(crate) struct PickOptions {
    pub message_type: InviteMessageType,
    pub target_label: Option<String>,
    pub allow_edit: bool,
    pub allow_image_upload: bool,
    pub on_use: OnUse,
}

use crate::dialogs::chrome::width_lg as width;

/// Why an image is not accepted: the i18n key of the message.
fn image_problem(path: &Path, size: u64) -> Option<&'static str> {
    if size >= MAX_IMAGE_UPLOAD_BYTES {
        return Some("message.image.error.selected_image_is_too_large");
    }
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" => None,
        _ => Some("message.image.success.selected_file_is_not_image"),
    }
}

struct PickDialog {
    options: PickOptions,
    messages: Entity<InviteMessages>,
    list: Entity<InviteList>,
    list_props: Rc<ListProps>,
    selected: Option<InviteMessageRow>,
    image_data: String,
    image_name: String,
    sending: bool,
    error: String,
    _templates: gpui::Subscription,
}

impl PickDialog {
    fn select(&mut self, row: &InviteMessageRow, cx: &mut Context<Self>) {
        self.selected = Some(row.clone());
        cx.notify();
    }

    /// `handleImageChange`.
    fn attach_image(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let path: PathBuf = match receiver.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => path,
                    None => return,
                },
                Ok(Err(error)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.error = error.to_string();
                        cx.notify();
                    });
                    return;
                }
                _ => return,
            };
            let read = {
                let path = path.clone();
                cx.background_spawn(async move {
                    let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
                    if let Some(key) = image_problem(&path, size) {
                        return Ok(Err(key));
                    }
                    std::fs::read(&path).map(Ok).map_err(|e| e.to_string())
                })
                .await
            };
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| !n.is_empty())
                .unwrap_or("image")
                .to_string();
            let _ = this.update(cx, |this, cx| {
                match read {
                    Ok(Ok(bytes)) => {
                        this.image_data = base64::engine::general_purpose::STANDARD.encode(bytes);
                        this.image_name = name;
                        this.error.clear();
                    }
                    Ok(Err(key)) => this.error = t(key, cx).to_string(),
                    Err(message) => {
                        this.error = if message.is_empty() {
                            t("message.image.error.failed_to_read_image", cx).to_string()
                        } else {
                            message
                        };
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `send`.
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.selected.clone() else {
            return;
        };
        if self.sending {
            return;
        }
        let message_type = self.options.message_type;
        if requires_message(message_type) && row.message.trim().is_empty() {
            self.error = t("dialog.invite_message.error.message_required", cx).to_string();
            cx.notify();
            return;
        }
        self.sending = true;
        self.error.clear();
        host::set_busy(DIALOG, true, cx);
        cx.notify();
        let task = (self.options.on_use)(
            InviteMessageUse {
                row,
                image_data: self.image_data.clone(),
            },
            cx,
        );
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.sending = false;
                host::set_busy(DIALOG, false, cx);
                match result {
                    Ok(false) => {}
                    Ok(true) => {
                        let _ = handle.update(cx, |_, window, cx| host::close(DIALOG, window, cx));
                    }
                    Err(message) => {
                        this.error = if message.trim().is_empty() {
                            t(
                                "dialog.edit_invite_messages.error.failed_to_use_template",
                                cx,
                            )
                            .to_string()
                        } else {
                            message
                        };
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for PickDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        self.list_props.disabled.set(self.sending);
        self.list_props
            .selected_slot
            .set(self.selected.as_ref().map(|r| r.slot));
        let description = [
            self.options
                .target_label
                .as_ref()
                .filter(|l| !l.is_empty())
                .map(|label| format!("{} {label}", t("dialog.invite_message.label.target", cx))),
            self.options
                .allow_edit
                .then(|| t("dialog.edit_send_invite_message.description", cx).to_string()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .pr(px(48.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(p.get("foreground"))
                            .child(t(dialog_title_key(self.options.message_type), cx)),
                    )
                    .child(field_description(description, cx)),
            )
            .child(refresh_button(&self.messages, cx))
            .child(
                ScrollArea::new("invite-pick-list")
                    .max_h(px(list_max_height(window, 260.)))
                    .child(self.list.clone()),
            )
            .children((!self.error.is_empty()).then(|| error_alert(self.error.clone(), cx)))
    }
}

/// `DialogFooter` (`sm:justify-between`) on the dialog host's muted band.
fn footer_bar(dialog: &Entity<PickDialog>, cx: &App) -> gpui::AnyElement {
    let d = dialog.read(cx);
    let (sending, selected) = (d.sending, d.selected.clone());
    let action = t(action_label_key(d.options.message_type), cx);
    let allow_image = d.options.allow_image_upload;
    let image_name = d.image_name.clone();

    let attach: Option<gpui::AnyElement> = allow_image.then(|| {
        let owner = dialog.clone();
        if image_name.is_empty() {
            Button::new(
                "invite-pick-attach",
                t("dialog.invite_message.attach_image", cx),
            )
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .icon("image")
            .disabled(sending)
            .on_click(move |_, _, cx| {
                owner.update(cx, |this, cx| this.attach_image(cx));
            })
            .into_any_element()
        } else {
            Button::new("invite-pick-clear-image", image_name)
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("image")
                .icon_end("x")
                .title(t("dialog.invite_message.clear_selected_image", cx))
                .disabled(sending)
                .on_click(move |_, _, cx| {
                    owner.update(cx, |this, cx| {
                        this.image_data.clear();
                        this.image_name.clear();
                        cx.notify();
                    });
                })
                .into_any_element()
        }
    });
    let label = match &selected {
        Some(row) => format!(
            "{action} · {}",
            t_with(
                "dialog.invite_message.slot_value",
                &[("value", row.slot.to_string())],
                cx
            )
        ),
        None => action.to_string(),
    };
    let send_dialog = dialog.clone();
    let send = Button::new("invite-pick-send", label)
        .size(ButtonSize::Default)
        .loading(sending)
        .disabled(selected.is_none() || sending)
        .on_click(move |_, window, cx| {
            send_dialog.update(cx, |this, cx| this.send(window, cx));
        });
    band(cx)
        .justify_between()
        .child(
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(8.))
                .children(attach),
        )
        .child(send)
        .into_any_element()
}

/// Opens `InviteMessageDialog`.
pub(crate) fn open(
    session: &Entity<Session>,
    options: PickOptions,
    window: &mut Window,
    cx: &mut App,
) {
    let messages = {
        let (session, message_type) = (session.clone(), options.message_type);
        cx.new(|cx| InviteMessages::new(&session, message_type, cx))
    };
    let list_slot: Rc<std::cell::RefCell<Option<gpui::WeakEntity<PickDialog>>>> =
        Rc::new(std::cell::RefCell::new(None));
    let mut props = ListProps::new();
    props.allow_edit = options.allow_edit;
    let (select_slot, saved_slot) = (list_slot.clone(), list_slot.clone());
    // `onSelect` / `onSaved` reach the dialog through a slot filled below.
    props.on_select = Some(Rc::new(move |row, _, cx| {
        if let Some(dialog) = select_slot.borrow().as_ref().and_then(|d| d.upgrade()) {
            let row = row.clone();
            dialog.update(cx, |this, cx| {
                this.error.clear();
                this.select(&row, cx);
            });
        }
    }));
    props.on_saved = Some(Rc::new(move |row, cx| {
        if let Some(dialog) = saved_slot.borrow().as_ref().and_then(|d| d.upgrade()) {
            let row = row.clone();
            dialog.update(cx, |this, cx| this.select(&row, cx));
        }
    }));
    let list_props = Rc::new(props);
    let list = {
        let (session, messages, props) = (session.clone(), messages.clone(), list_props.clone());
        cx.new(|cx| InviteList::new(&session, &messages, props, window, cx))
    };
    let dialog = cx.new(|cx| PickDialog {
        // The chosen template follows its edits.
        _templates: cx.observe(&messages, |this: &mut PickDialog, messages, cx| {
            let Some(slot) = this.selected.as_ref().map(|r| r.slot) else {
                return;
            };
            let row = messages
                .read(cx)
                .rows
                .iter()
                .find(|r| r.slot == slot)
                .cloned();
            if row.is_some() {
                this.selected = row;
                cx.notify();
            }
        }),
        options,
        messages,
        list,
        list_props,
        selected: None,
        image_data: String::new(),
        image_name: String::new(),
        sending: false,
        error: String::new(),
    });
    *list_slot.borrow_mut() = Some(dialog.downgrade());
    let footer_dialog = dialog.clone();
    host::open(
        DIALOG,
        dialog,
        host::DialogSpec::popover(width).footer(move |_, cx| footer_bar(&footer_dialog, cx)),
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_small_raster_images_are_accepted() {
        assert_eq!(image_problem(Path::new("a.PNG"), 10), None);
        assert_eq!(image_problem(Path::new("a.gif"), 10), None);
        assert_eq!(
            image_problem(Path::new("a.svg"), 10),
            Some("message.image.success.selected_file_is_not_image")
        );
        assert_eq!(
            image_problem(Path::new("a.png"), MAX_IMAGE_UPLOAD_BYTES),
            Some("message.image.error.selected_image_is_too_large")
        );
    }
}
