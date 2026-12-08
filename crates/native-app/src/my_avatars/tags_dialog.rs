//! `ManageAvatarTagsDialog.tsx`: the avatar's local tags, each with a
//! colour, added by name and saved to the local database.

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, Pixels, Size, Subscription, WeakEntity,
    Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::model::{
    normalize_tag_entries, set_tag_color, tag_color_index, Avatar, Tag, TAG_COLORS,
};
use super::parts::{css_colour, tag_badge};
use super::MyAvatarsPage;
use crate::dialogs::host;
use crate::dialogs::settings_integration_ui::{field, footer, header};

const DIALOG: &str = "my-avatars-manage-tags";

/// `sm:max-w-xl`.
fn width(viewport: Size<Pixels>) -> f32 {
    576f32.min(f32::from(viewport.width) - 32.)
}

struct TagsDialog {
    page: WeakEntity<MyAvatarsPage>,
    avatar_id: String,
    avatar_name: String,
    entries: Vec<Tag>,
    input: Entity<InputState>,
    _subscription: Subscription,
}

/// Opens the dialog for `avatar` (`setManageTagsAvatar`).
pub(super) fn open(
    page: WeakEntity<MyAvatarsPage>,
    avatar: &Avatar,
    window: &mut Window,
    cx: &mut App,
) {
    let input = input_state(&t("view.my_avatars.label.tag_name", cx), "", window, cx);
    let avatar_id = avatar.id.trim().to_string();
    let avatar_name = if !avatar.name.is_empty() {
        avatar.name.clone()
    } else if !avatar_id.is_empty() {
        avatar_id.clone()
    } else {
        "Avatar".to_string()
    };
    let entries = normalize_tag_entries(&avatar.tags);
    let dialog = cx.new(|cx| {
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this: &mut TagsDialog, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.add_tag(window, cx);
                }
            },
        );
        TagsDialog {
            page,
            avatar_id,
            avatar_name,
            entries,
            input: input.clone(),
            _subscription: subscription,
        }
    });
    let footer_dialog = dialog.clone();
    host::open(
        DIALOG,
        dialog,
        host::DialogSpec::popover(width).footer(move |_, cx| footer_bar(&footer_dialog, cx)),
        window,
        cx,
    );
}

pub(super) fn close(window: &mut Window, cx: &mut App) {
    host::close(DIALOG, window, cx);
}

impl TagsDialog {
    fn saving(&self, cx: &App) -> bool {
        self.page
            .upgrade()
            .map(|p| !p.read(cx).busy.borrow().saving_tags.is_empty())
            .unwrap_or(false)
    }

    /// `addTag`.
    fn add_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tag = self.input.read(cx).value().trim().to_string();
        if !tag.is_empty() && !self.entries.iter().any(|e| e.tag == tag) {
            self.entries.push(Tag { tag, color: None });
        }
        self.input.update(cx, |i, cx| i.set_value("", window, cx));
        cx.notify();
    }
}

fn footer_bar(dialog: &Entity<TagsDialog>, cx: &App) -> AnyElement {
    let d = dialog.read(cx);
    let saving = d.saving(cx);
    let can_save = !saving && !d.avatar_id.is_empty();
    let (page, id, tags) = (d.page.clone(), d.avatar_id.clone(), d.entries.clone());
    footer(
        vec![
            Button::new("my-avatars-tags-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Outline)
                .disabled(saving)
                .on_click(|_, window, cx| close(window, cx))
                .into_any_element(),
            Button::new("my-avatars-tags-save", t("common.actions.save", cx))
                .icon("save")
                .disabled(!can_save)
                .on_click(move |_, window, cx| {
                    let (id, tags) = (id.clone(), tags.clone());
                    let _ = page.update(cx, |p, cx| p.save_tags(id, tags, window, cx));
                })
                .into_any_element(),
        ],
        cx,
    )
}

impl Render for TagsDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let saving = self.saving(cx);
        let add = Button::new("my-avatars-tag-add", t("view.my_avatars.action.add", cx))
            .variant(ButtonVariant::Outline)
            .icon("plus")
            .disabled(saving)
            .on_click(cx.listener(|this, _, window, cx| this.add_tag(window, cx)));
        let add_row = div()
            .flex()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(TextInput::new(&self.input).disabled(saving)),
            )
            .child(add);

        let cards: Vec<AnyElement> = self
            .entries
            .iter()
            .enumerate()
            .map(|(row, entry)| {
                let tag = entry.tag.clone();
                let remove_tag = tag.clone();
                let remove = Button::new(
                    format!("my-avatars-tag-remove-{row}"),
                    t("common.actions.remove", cx),
                )
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("x")
                .disabled(saving)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.entries.retain(|e| e.tag != remove_tag);
                    cx.notify();
                }));
                let swatches = TAG_COLORS
                    .iter()
                    .enumerate()
                    .map(|(index, (_, label, bg, _))| {
                        let selected = match &entry.color {
                            Some(color) => color == bg,
                            None => tag_color_index(&entry.tag) == index,
                        };
                        let tag = tag.clone();
                        let swatch = div()
                            .id(("my-avatars-tag-color", row * 100 + index))
                            .size(px(24.))
                            .flex_none()
                            .rounded(px(6.))
                            .border_2()
                            .border_color(if selected {
                                p.get("ring")
                            } else {
                                p.get("border")
                            })
                            .when(!saving, |el| el.cursor_pointer())
                            .when(saving, |el| el.opacity(0.5))
                            .bg(css_colour(&bg.replace("/ 0.2)", "/ 1)"))
                                .unwrap_or_else(gpui::transparent_black))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.saving(cx) {
                                    return;
                                }
                                set_tag_color(&mut this.entries, &tag, index);
                                cx.notify();
                            }));
                        hint_tooltip(
                            format!("my-avatars-tag-color-tip-{row}-{index}"),
                            swatch,
                            *label,
                        )
                    });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .p(px(12.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.get("border"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().child(tag_badge(entry, Some(text::SM), false, None, cx)))
                            .child(remove),
                    )
                    .child(div().flex().flex_wrap().gap(px(8.)).children(swatches))
                    .into_any_element()
            })
            .collect();

        let body: AnyElement = if cards.is_empty() {
            div()
                .p(px(16.))
                .rounded(px(12.))
                .border_1()
                .border_dashed()
                .border_color(p.get("border"))
                .bg(p.alpha("muted", 20.))
                .text_size(px(text::SM))
                .text_color(p.get("muted-foreground"))
                .child(t(
                    "view.my_avatars.empty.this_avatar_has_no_local_tags_yet",
                    cx,
                ))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .children(cards)
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t("view.my_avatars.label.manage_avatar_tags", cx),
                self.avatar_name.clone().into(),
                cx,
            ))
            .child(field(
                t("view.my_avatars.action.add_local_tag", cx),
                None,
                add_row,
                cx,
            ))
            .child(body)
    }
}
