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
    /// An unsaved draft, saved as the field goes away.
    fn save_on_release(&mut self, cx: &mut App) {
        let draft = self.input.read(cx).value().to_string();
        let Some(on_save) = self.on_save.clone() else {
            return;
        };
        if self.saving || draft == self.value {
            return;
        }
        let task = on_save(draft, cx);
        cx.spawn(async move |cx| {
            if let Err(error) = task.await {
                cx.update(|cx| save_failed(&error, cx));
            }
        })
        .detach();
    }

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
                    save_failed(&error, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

fn save_failed(error: &str, cx: &mut App) {
    let fallback = t("common.error.failed_to_save_memo", cx);
    toast(ToastKind::Error, user_facing_error(error, &fallback), cx);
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
        // The dialog or tab can go with the memo still focused; no `Blur`
        // reaches this field then.
        cx.on_release(|field: &mut MemoField, cx| field.save_on_release(cx))
            .detach();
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
            // A draft not saved yet stays when the memo changes elsewhere.
            if f.input.read(cx).value().as_ref() == f.value.as_str() {
                f.input
                    .update(cx, |input, cx| input.set_value(value.clone(), window, cx));
            }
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

/// A memo in an app dialog, typed in and closed each way, in a test window.
#[cfg(test)]
mod close_tests {
    use std::cell::RefCell;

    use gpui::{point, px as gpx, Context, Modifiers, Render, TestAppContext, VisualTestContext};

    use super::*;
    use crate::dialogs::host;

    type Saved = Rc<RefCell<Vec<String>>>;

    struct Body(Saved);
    impl Render for Body {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let saved = self.0.clone();
            let save: SaveMemo = Rc::new(move |text, _| {
                saved.borrow_mut().push(text);
                Task::ready(Ok(()))
            });
            div()
                .size_full()
                .child(
                    div()
                        .debug_selector(|| "memo".into())
                        .child(entity_memo_textarea(
                            "memo",
                            "Memo",
                            "",
                            "hint",
                            Some(save),
                            window,
                            cx,
                        )),
                )
                .child(div().debug_selector(|| "other".into()).size(gpx(40.)))
        }
    }

    /// A view with its own field that saves on `Blur`, as many dialogs have.
    struct OwnField {
        input: Entity<TextareaState>,
        _blur: Subscription,
    }

    impl OwnField {
        fn new(saved: Saved, window: &mut Window, cx: &mut Context<Self>) -> Self {
            let input = quiet_textarea_state("hint", "", window, cx);
            let blur = cx.subscribe(&input, move |_, input, event, cx| {
                if matches!(event, InputEvent::Blur) {
                    saved.borrow_mut().push(input.read(cx).value().to_string());
                }
            });
            Self { input, _blur: blur }
        }
    }

    impl Render for OwnField {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .debug_selector(|| "memo".into())
                .child(quiet_text_area(&self.input, false, window, cx))
        }
    }

    struct Page;
    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().children(host::host(window, cx))
        }
    }

    fn frame(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        }
    }

    /// Types into the memo, then does `leave`; what was saved.
    fn typed_then(cx: &mut TestAppContext, leave: fn(&mut VisualTestContext)) -> Vec<String> {
        typed_in(false, cx, leave)
    }

    fn typed_in(
        own_field: bool,
        cx: &mut TestAppContext,
        leave: fn(&mut VisualTestContext),
    ) -> Vec<String> {
        cx.update(|cx| vrcx_0_native_kit::init(theme::Mode::Dark, cx));
        let saved: Saved = Rc::default();
        let (page, cx) = cx.add_window_view(|_, _| Page);
        let body = saved.clone();
        cx.update(|window, cx| {
            window.activate_window();
            let view: gpui::AnyView = if own_field {
                cx.new(|cx| OwnField::new(body, window, cx)).into()
            } else {
                cx.new(|_| Body(body)).into()
            };
            let spec = host::DialogSpec::panel(|_| 500., |_| 300.);
            host::open("test-dialog", view, spec, window, cx);
            page.update(cx, |_, cx| cx.notify());
        });
        frame(cx);
        let memo = cx.debug_bounds("memo").expect("memo drawn");
        let at = point(memo.center().x, memo.bottom() - gpx(16.));
        cx.simulate_click(at, Modifiers::default());
        frame(cx);
        cx.simulate_input("hello");
        frame(cx);
        leave(cx);
        frame(cx);
        let saved = saved.borrow().clone();
        saved
    }

    #[gpui::test]
    fn a_click_elsewhere_in_the_dialog_saves(cx: &mut TestAppContext) {
        let saved = typed_then(cx, |cx| cx.update(|window, cx| window.blur(cx)));
        assert_eq!(saved, ["hello"]);
    }

    #[gpui::test]
    fn closing_by_the_backdrop_saves(cx: &mut TestAppContext) {
        let saved = typed_then(cx, |cx| {
            cx.simulate_click(point(gpx(6.), gpx(60.)), Modifiers::default());
            assert!(cx.update(|_, cx| !host::is_open("test-dialog", cx)));
        });
        assert_eq!(saved, ["hello"]);
    }

    #[gpui::test]
    fn closing_by_escape_saves(cx: &mut TestAppContext) {
        let saved = typed_then(cx, |cx| cx.simulate_keystrokes("escape"));
        assert_eq!(saved, ["hello"]);
    }

    #[gpui::test]
    fn closing_saves_a_field_the_view_holds(cx: &mut TestAppContext) {
        let saved = typed_in(true, cx, |cx| cx.simulate_keystrokes("escape"));
        assert_eq!(saved, ["hello"]);
    }
}
