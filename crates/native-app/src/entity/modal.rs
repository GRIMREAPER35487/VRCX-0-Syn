//! `modalStore`'s `confirm` and `prompt`, drawn by the shell (`ModalHost`):
//! one alert dialog and one prompt dialog at a time. A newer request
//! replaces the open one, which resolves as not ok.

use gpui::{
    div, prelude::*, px, AnyElement, App, Entity, Global, SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::overlay::{Dialog, DialogHandle};
use vrcx_0_native_kit::panels::Collapsible;
use vrcx_0_native_kit::theme::theme;

type ConfirmDone = Box<dyn FnOnce(ConfirmChoice, &mut Window, &mut App)>;
type PromptDone = Box<dyn FnOnce(Option<String>, &mut Window, &mut App)>;

/// `AlertDialogOptions` for `confirm`.
#[derive(Clone, Debug, Default)]
pub struct Confirm {
    pub title: String,
    pub description: String,
    /// `details`: technical text under a collapsed "Details" toggle.
    pub details: String,
    pub confirm_text: String,
    pub cancel_text: String,
    pub destructive: bool,
}

/// What a confirm resolved as: the web's `{ ok, reason }` (`ok` for
/// `Ok` and `Alternative`, which carries `reason: 'alternative'`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmChoice {
    /// `reason: 'ok'`.
    Ok,
    /// `reason: 'alternative'`: the extra middle button.
    Alternative,
    /// `reason: 'cancel'`, `'dismiss'` or `'replaced'`.
    Cancel,
}

impl ConfirmChoice {
    /// `result.ok`.
    pub fn ok(self) -> bool {
        self != ConfirmChoice::Cancel
    }
}

/// `PromptDialogOptions`.
#[derive(Clone, Debug, Default)]
pub struct Prompt {
    pub title: String,
    pub description: String,
    pub input_value: String,
    pub confirm_text: String,
    pub cancel_text: String,
}

struct ConfirmRequest {
    options: Confirm,
    /// `alternativeText`: an extra outline button between cancel and ok.
    alternative: Option<SharedString>,
    handle: DialogHandle,
    done: Option<ConfirmDone>,
    /// Whether the details block is expanded.
    details_open: bool,
}

struct PromptRequest {
    options: Prompt,
    /// `pattern: /\S+/` with this `errorMessage`: a blank value cannot be
    /// confirmed. The TS never shows the message.
    required: Option<SharedString>,
    handle: DialogHandle,
    input: Option<Entity<InputState>>,
    /// Enter in the field, heard while the request is open.
    _enter: Option<Subscription>,
    done: Option<PromptDone>,
}

#[derive(Default)]
pub struct Modals {
    confirm: Option<ConfirmRequest>,
    prompt: Option<PromptRequest>,
}

/// The app's modal state.
pub struct ModalHost(pub Entity<Modals>);
impl Global for ModalHost {}

/// `confirm(options)`: `done(true)` on the confirm button, `done(false)` on
/// cancel, dismissal or a newer request.
pub fn confirm(
    options: Confirm,
    done: impl FnOnce(bool, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    confirm_with_alternative(
        options,
        None,
        move |choice, window, cx| done(choice.ok(), window, cx),
        window,
        cx,
    );
}

/// `confirm({ ..., alternativeText })`: a third, outline button between
/// cancel and confirm. `done` gets which one was pressed.
pub fn confirm_with_alternative(
    options: Confirm,
    alternative_text: Option<String>,
    done: impl FnOnce(ConfirmChoice, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(host) = cx.try_global::<ModalHost>().map(|h| h.0.clone()) else {
        return done(ConfirmChoice::Cancel, window, cx);
    };
    let alternative = alternative_text
        .filter(|text| !text.is_empty())
        .map(SharedString::from);
    vrcx_0_native_kit::overlay::dismiss_hover_cards();
    let replaced = host.update(cx, |m, cx| {
        cx.notify();
        m.confirm
            .replace(ConfirmRequest {
                options,
                alternative,
                handle: DialogHandle::new(true),
                done: Some(Box::new(done)),
                details_open: false,
            })
            .and_then(|mut old| old.done.take())
    });
    if let Some(old) = replaced {
        old(ConfirmChoice::Cancel, window, cx);
    }
}

/// `prompt(options)`: `done(Some(value))` on confirm, `None` otherwise.
pub fn prompt(
    options: Prompt,
    done: impl FnOnce(Option<String>, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    prompt_checked(options, None, done, window, cx);
}

/// `prompt({ pattern: /\S+/, errorMessage })`: the confirm button refuses a
/// blank value and shows `error_message` under the field instead.
pub fn prompt_required(
    options: Prompt,
    error_message: impl Into<SharedString>,
    done: impl FnOnce(Option<String>, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    prompt_checked(options, Some(error_message.into()), done, window, cx);
}

fn prompt_checked(
    options: Prompt,
    required: Option<SharedString>,
    done: impl FnOnce(Option<String>, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(host) = cx.try_global::<ModalHost>().map(|h| h.0.clone()) else {
        return done(None, window, cx);
    };
    vrcx_0_native_kit::overlay::dismiss_hover_cards();
    let replaced = host.update(cx, |m, cx| {
        cx.notify();
        m.prompt
            .replace(PromptRequest {
                options,
                required,
                handle: DialogHandle::new(true),
                input: None,
                _enter: None,
                done: Some(Box::new(done)),
            })
            .and_then(|mut old| old.done.take())
    });
    if let Some(old) = replaced {
        old(None, window, cx);
    }
}

fn finish_confirm(host: &Entity<Modals>, choice: ConfirmChoice, window: &mut Window, cx: &mut App) {
    let done = host.update(cx, |m, cx| {
        cx.notify();
        m.confirm.take().and_then(|mut r| r.done.take())
    });
    if let Some(done) = done {
        done(choice, window, cx);
    }
}

fn finish_prompt(host: &Entity<Modals>, ok: bool, window: &mut Window, cx: &mut App) {
    if ok {
        // `handlePromptOk` ignores an invalid value (Enter on a blank field).
        let blank = host.read(cx).prompt.as_ref().is_some_and(|r| {
            r.required.is_some()
                && r.input
                    .as_ref()
                    .is_some_and(|i| i.read(cx).value().trim().is_empty())
        });
        if blank {
            return;
        }
    }
    let (done, value) = host.update(cx, |m, cx| {
        cx.notify();
        let request = m.prompt.take();
        let value = request
            .as_ref()
            .and_then(|r| r.input.as_ref())
            .map(|i| i.read(cx).value().to_string())
            .unwrap_or_default();
        (request.and_then(|mut r| r.done.take()), value)
    });
    if let Some(done) = done {
        done(ok.then_some(value), window, cx);
    }
}

/// Resolves the open confirm and prompt as cancelled (signing out).
pub fn dismiss_all(window: &mut Window, cx: &mut App) {
    let Some(host) = cx.try_global::<ModalHost>().map(|h| h.0.clone()) else {
        return;
    };
    finish_confirm(&host, ConfirmChoice::Cancel, window, cx);
    finish_prompt(&host, false, window, cx);
}

/// A caller's button text, or the dialog's default translation.
fn button_text(custom: &str, key: &str, cx: &App) -> SharedString {
    if custom.is_empty() {
        t(key, cx)
    } else {
        custom.to_string().into()
    }
}

/// `ModalHost`: the open alert and prompt dialogs.
pub fn modal_host(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let host = cx.try_global::<ModalHost>()?.0.clone();
    // A dialog closed by Escape, the backdrop or its close button resolves
    // as dismissed.
    let (confirm_closed, prompt_closed) = {
        let m = host.read(cx);
        (
            m.confirm.as_ref().is_some_and(|r| !r.handle.is_open()),
            m.prompt.as_ref().is_some_and(|r| !r.handle.is_open()),
        )
    };
    if confirm_closed {
        finish_confirm(&host, ConfirmChoice::Cancel, window, cx);
    }
    if prompt_closed {
        finish_prompt(&host, false, window, cx);
    }
    // The prompt's field, made once per request.
    let needs_input = host
        .read(cx)
        .prompt
        .as_ref()
        .filter(|r| r.input.is_none())
        .map(|r| r.options.input_value.clone());
    if let Some(value) = needs_input {
        let placeholder = t("dialog.tools.label.prompt_value", cx).to_string();
        let input = input_state(&placeholder, &value, window, cx);
        // Enter is the Confirm button: a blank required value stays open.
        let enter_host = host.clone();
        let enter = window.subscribe(&input, cx, move |input, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && !input.read(cx).is_composing() {
                finish_prompt(&enter_host, true, window, cx);
            }
        });
        host.update(cx, |m, _| {
            if let Some(r) = m.prompt.as_mut() {
                r.input = Some(input);
                r._enter = Some(enter);
            }
        });
    }

    let m = host.read(cx);
    let mut children: Vec<AnyElement> = Vec::new();
    if let Some(r) = &m.confirm {
        let o = &r.options;
        let (cancel_host, ok_host, alt_host) = (host.clone(), host.clone(), host.clone());
        let cancel = button_text(&o.cancel_text, "dialog.alertdialog.cancel", cx);
        let ok = button_text(&o.confirm_text, "dialog.alertdialog.confirm", cx);
        let alternative = r.alternative.clone().map(|text| {
            Button::new("modal-confirm-alternative", text)
                .variant(ButtonVariant::Outline)
                .on_click(move |_, w, cx| {
                    finish_confirm(&alt_host, ConfirmChoice::Alternative, w, cx)
                })
        });
        let mut dialog = Dialog::new(&r.handle, o.title.clone()).description(o.description.clone());
        if !o.details.is_empty() {
            dialog = dialog.body(details_block(&host, &o.details, r.details_open, cx));
        }
        dialog = dialog.footer(
            Button::new("modal-confirm-cancel", cancel)
                .variant(ButtonVariant::Outline)
                .on_click(move |_, w, cx| {
                    finish_confirm(&cancel_host, ConfirmChoice::Cancel, w, cx)
                }),
        );
        if let Some(alternative) = alternative {
            dialog = dialog.footer(alternative);
        }
        children.push(
            dialog
                .footer(
                    Button::new("modal-confirm-ok", ok)
                        .variant(if o.destructive {
                            ButtonVariant::Destructive
                        } else {
                            ButtonVariant::Default
                        })
                        .on_click(move |_, w, cx| {
                            finish_confirm(&ok_host, ConfirmChoice::Ok, w, cx)
                        }),
                )
                .into_any_element(),
        );
    }
    if let Some(r) = &m.prompt {
        let o = &r.options;
        let (cancel_host, ok_host) = (host.clone(), host.clone());
        let cancel = button_text(&o.cancel_text, "dialog.alertdialog.cancel", cx);
        let ok = button_text(&o.confirm_text, "dialog.alertdialog.confirm", cx);
        let mut dialog = Dialog::new(&r.handle, o.title.clone()).description(o.description.clone());
        // `disabled={!promptValueIsValid}`: a required prompt cannot be
        // confirmed blank (the TS shows no message for it).
        let blank = r.required.is_some()
            && r.input
                .as_ref()
                .is_some_and(|i| i.read(cx).value().trim().is_empty());
        if let Some(input) = &r.input {
            dialog = dialog.body(div().w_full().child(TextInput::new(input)));
        }
        children.push(
            dialog
                .footer(
                    Button::new("modal-prompt-cancel", cancel)
                        .variant(ButtonVariant::Outline)
                        .on_click(move |_, w, cx| finish_prompt(&cancel_host, false, w, cx)),
                )
                .footer(
                    Button::new("modal-prompt-ok", ok)
                        .disabled(blank)
                        .on_click(move |_, w, cx| finish_prompt(&ok_host, true, w, cx)),
                )
                .into_any_element(),
        );
    }
    (!children.is_empty()).then(|| div().children(children).into_any_element())
}

/// ModalHost's `details` block: a ghost "Details" toggle over a scrolling,
/// selectable `<pre>` (`max-h-40`, muted, `text-xs`).
fn details_block(host: &Entity<Modals>, details: &str, open: bool, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let toggle_host = host.clone();
    let trigger = div().flex().ml(px(-8.)).child(
        Button::new("modal-confirm-details", t("dialog.alertdialog.details", cx))
            .icon(if open {
                "chevron-down"
            } else {
                "chevron-right"
            })
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .text_color(p.get("muted-foreground"))
            .on_click(move |_, _, cx| {
                toggle_host.update(cx, |m, cx| {
                    if let Some(r) = m.confirm.as_mut() {
                        r.details_open = !r.details_open;
                    }
                    cx.notify();
                });
            }),
    );
    let content = div()
        .id("modal-confirm-details-text")
        .mt(px(8.))
        .max_h(px(160.))
        .overflow_y_scroll()
        .rounded(px(6.))
        .p(px(8.))
        .bg(p.get("muted"))
        .text_color(p.get("muted-foreground"))
        .text_xs()
        .child(details.to_string());
    Collapsible::new("modal-confirm-details-panel", open)
        .trigger(trigger)
        .content(content)
        .into_any_element()
}
