//! `EntityMemoTextarea` (`EntityDialogScaffold.tsx`): a labelled memo that
//! saves when it loses focus, if it changed, and says so in a toast when
//! saving fails.

use std::rc::Rc;

use gpui::{div, prelude::*, App, ElementId, Entity, SharedString, Subscription, Task, Window};
use gpui_component::input::{InputEvent, TextareaState};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{quiet_text_area, quiet_textarea_state};
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme;

use super::actions::toast;

/// Saves a memo's text; an `Err` is shown as the toast's text.
pub type SaveMemo = Rc<dyn Fn(String, &mut App) -> Task<Result<(), String>>>;

/// The field's state: its draft, the value last given (a new one replaces
/// the draft), and whether a save is running (the field is disabled then).
pub struct MemoField {
    input: Entity<TextareaState>,
    value: String,
    saving: bool,
    on_save: Option<SaveMemo>,
    _blur: Subscription,
}

impl MemoField {
    fn save(&mut self, cx: &mut gpui::Context<Self>) {
        let draft = self.input.read(cx).value().to_string();
        let Some(on_save) = self.on_save.clone() else {
            return;
        };
        if self.saving || draft == self.value {
            return;
        }
        self.saving = true;
        cx.notify();
        let task = on_save(draft, cx);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |field, cx| {
                field.saving = false;
                if let Err(error) = result {
                    let fallback = t("common.error.failed_to_save_memo", cx);
                    toast(ToastKind::Error, user_facing_error(&error, &fallback), cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// `EntityMemoTextarea`: `label` in small muted text over the memo. Give
/// the grid cell `GridSpan::Full` (`col-span-full`).
pub fn entity_memo_textarea(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    value: &str,
    placeholder: &str,
    on_save: Option<SaveMemo>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let (initial, hint) = (value.to_string(), placeholder.to_string());
    let field = window.use_keyed_state(id, cx, move |window, cx| {
        let input = quiet_textarea_state(&hint, &initial, window, cx);
        let blur = cx.subscribe_in(&input, window, |field: &mut MemoField, _, event, _, cx| {
            if matches!(event, InputEvent::Blur) {
                field.save(cx);
            }
        });
        MemoField {
            input,
            value: initial,
            saving: false,
            on_save: None,
            _blur: blur,
        }
    });
    // `useEffect(() => setDraft(value), [value])`.
    let value = value.to_string();
    field.update(cx, |f, cx| {
        f.on_save = on_save;
        if f.value != value {
            f.input
                .update(cx, |input, cx| input.set_value(value.clone(), window, cx));
            f.value = value;
        }
    });
    let (input, saving) = {
        let f = field.read(cx);
        (f.input.clone(), f.saving)
    };
    let muted = theme(cx).palette().get("muted-foreground");
    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(px(2.))
        .py(px(6.))
        .text_size(px(14.))
        .child(
            div()
                .truncate()
                .text_size(px(13.))
                .line_height(px(13. * 1.375))
                .text_color(muted)
                .child(label.into()),
        )
        .child(quiet_text_area(&input, saving, window, cx))
}
