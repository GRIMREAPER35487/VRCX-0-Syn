//! `ChatboxComposer`: type a message and send it to the in-game chatbox
//! (`appChatboxSend`), optionally translating it first
//! (`appTranslationTranslate`), with quick phrases, the message options,
//! the typing indicator (`appChatboxTypingSet`) and the Up / Down history.

use gpui::{
    div, prelude::*, AnyElement, Context, Entity, Focusable as _, SharedString, Subscription,
    Window,
};
use gpui_component::input::{InputEvent, MoveDown, MoveUp, TextareaState};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant, Switch};
use vrcx_0_native_kit::i18n::{on_locale_change, t, t_with, LOCALES};
use vrcx_0_native_kit::input::text_area;
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, Popover, Select, Tipped};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::model::{char_count, SendOutcome};
use super::translate::{shorten_prompt, translate, Translated};
use super::ui::{card_content, card_sm, limit_area};
use super::PageHandle;
use crate::entity::actions::toast;
use crate::entity::text::language_name;
use crate::session::Session;

const TARGET_CONFIG_KEY: &str = "chatboxTranslateTarget";
const TRANSLATE_ON_CONFIG_KEY: &str = "chatboxTranslateEnabled";
const DEFAULT_TARGET: &str = "en";
/// `HISTORY_LIMIT`.
const HISTORY_LIMIT: usize = 20;

/// The sent messages recalled with Up and Down (`history` and
/// `historyIndex`).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct History {
    entries: Vec<String>,
    index: Option<usize>,
}

/// `openTranslationSettings`: `TRANSLATION_SETTINGS_PATH`.
fn open_translation_settings(window: &mut gpui::Window, cx: &mut gpui::App) {
    crate::route_params::navigate_with(
        "settings",
        &[
            ("tab", "integrations"),
            ("setting", "integrations.translation.enabled"),
        ],
        window,
        cx,
    );
}

impl History {
    /// `recallHistory`: the text to show one entry back (`-1`) or forward
    /// (`1`), or `None` when there is no history.
    pub fn recall(&mut self, direction: i32) -> Option<String> {
        if self.entries.is_empty() {
            return None;
        }
        let len = self.entries.len() as i64;
        let current = self.index.map_or(len, |index| index as i64);
        let next = (current + i64::from(direction)).clamp(0, len);
        self.index = (next != len).then_some(next as usize);
        Some(self.entries.get(next as usize).cloned().unwrap_or_default())
    }

    /// After a send: `source` last, once, at most [`HISTORY_LIMIT`] kept.
    pub fn push(&mut self, source: &str) {
        self.entries.retain(|entry| entry != source);
        self.entries.push(source.to_string());
        let excess = self.entries.len().saturating_sub(HISTORY_LIMIT);
        self.entries.drain(..excess);
        self.index = None;
    }

    /// Whether Down has an entry to move on from.
    pub fn browsing(&self) -> bool {
        self.index.is_some()
    }
}

/// `canSavePhrase`.
pub fn can_save_phrase(
    text: &str,
    max_chars: u32,
    quick_phrases: &[String],
    max_quick_phrases: u32,
) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty()
        && char_count(trimmed) <= max_chars as usize
        && quick_phrases.len() < max_quick_phrases as usize
        && !quick_phrases.iter().any(|phrase| phrase == trimmed)
}

/// `Translation`: the source, its translation and who made it.
#[derive(Clone)]
struct Translation {
    source: String,
    text: String,
    openai: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    Translate,
    Shorten,
    Send,
}

pub struct Composer {
    page: PageHandle,
    session: Entity<Session>,
    input: Entity<TextareaState>,
    /// `maxLength` of the field, set from the page each frame.
    limit: Option<usize>,
    typing: bool,
    history: History,
    target: String,
    translate_on: bool,
    translation_enabled: bool,
    translation: Option<Translation>,
    /// Counts what makes a reply still on the way out of date: an edit,
    /// another target or the switch.
    request: u64,
    busy: Option<Busy>,
    clear_pending: bool,
    _subs: Vec<Subscription>,
}

impl Composer {
    pub fn new(
        page: PageHandle,
        session: Entity<Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = t("view.tools.chatbox.composer.placeholder", cx);
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(placeholder)
                .auto_grow(4, 4)
                .submit_on_enter(true)
        });
        let subs = vec![
            limit_area(&input, |composer: &Composer| composer.limit, window, cx),
            cx.subscribe_in(
                &input,
                window,
                |this, input, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => this.after_edit(cx),
                    // An Enter that ends an IME composition is not a send.
                    InputEvent::PressEnter { shift: false, .. }
                        if !input.read(cx).is_composing() =>
                    {
                        this.submit(cx)
                    }
                    _ => {}
                },
            ),
        ];
        on_locale_change(window, cx, |this: &mut Self, window, cx| {
            let placeholder = t("view.tools.chatbox.composer.placeholder", cx);
            this.input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx)
            });
        });
        Self {
            page,
            session,
            input,
            limit: None,
            typing: false,
            history: History::default(),
            target: DEFAULT_TARGET.to_string(),
            translate_on: false,
            translation_enabled: false,
            translation: None,
            request: 0,
            busy: None,
            clear_pending: false,
            _subs: subs,
        }
    }

    fn text(&self, cx: &gpui::App) -> String {
        self.input.read(cx).value().to_string()
    }

    fn translating(&self) -> bool {
        self.translation_enabled && self.translate_on
    }

    /// The page was shown: `getTranslationConfig` and the stored target.
    pub fn on_show(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let loaded = backend
                .call(|h| {
                    (
                        h.config_bool("translationAPI", false),
                        h.config_string(TARGET_CONFIG_KEY, DEFAULT_TARGET),
                        h.config_bool(TRANSLATE_ON_CONFIG_KEY, false),
                    )
                })
                .await;
            if let Some((enabled, target, on)) = loaded {
                let _ = this.update(cx, |this, cx| {
                    this.translation_enabled = enabled;
                    let target = if LOCALES.contains(&target.as_str()) {
                        target
                    } else {
                        DEFAULT_TARGET.to_string()
                    };
                    if this.target != target || this.translate_on != on {
                        this.request += 1;
                    }
                    this.target = target;
                    this.translate_on = on;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The page was left: the typing indicator goes off.
    pub fn on_hide(&mut self, cx: &mut Context<Self>) {
        self.set_typing(false, cx);
    }

    /// `setTyping`.
    fn set_typing(&mut self, next: bool, cx: &mut Context<Self>) {
        if self.typing == next {
            return;
        }
        self.typing = next;
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.background_spawn(async move {
            let _ = backend.call(move |h| h.chatbox().set_typing(next)).await;
        })
        .detach();
    }

    /// What `changeText` does after the field's text changed.
    fn after_edit(&mut self, cx: &mut Context<Self>) {
        let typing = !self.text(cx).trim().is_empty();
        self.set_typing(typing, cx);
        self.drop_translation();
        cx.notify();
    }

    /// The shown translation and any reply still on the way no longer fit.
    fn drop_translation(&mut self) {
        self.translation = None;
        self.request += 1;
    }

    fn set_text(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |input, cx| input.set_value(value, window, cx));
        self.after_edit(cx);
    }

    fn recall_history(
        &mut self,
        direction: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.history.recall(direction) {
            Some(entry) => {
                self.set_text(entry, window, cx);
                true
            }
            None => false,
        }
    }

    /// Up at the start of the text and Down at its end walk the history.
    /// Elsewhere the field moves the caret; on its first or last row, where
    /// it would stay put, the caret goes to the start or end as in a browser.
    fn on_arrow(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (focused, len, range) = {
            let input = self.input.read(cx);
            (
                input.focus_handle(cx).is_focused(window),
                input.value().len(),
                input.selected_range(),
            )
        };
        if !focused {
            return;
        }
        let handled = if down {
            range.start == len && self.history.browsing() && self.recall_history(1, window, cx)
        } else {
            range.start == 0 && range.end == 0 && self.recall_history(-1, window, cx)
        };
        if handled {
            cx.stop_propagation();
            return;
        }
        if !range.is_empty() {
            return;
        }
        cx.defer_in(window, move |this, _, cx| {
            this.input.update(cx, |input, cx| {
                if input.cursor() == range.start {
                    let edge = if down { input.value().len() } else { 0 };
                    input.set_selected_range(edge..edge, cx);
                }
            });
        });
    }

    fn save_phrase(&mut self, cx: &mut Context<Self>) {
        let phrase = self.text(cx).trim().to_string();
        let _ = self.page.update(cx, |page, cx| {
            page.update_config(|config| config.messages.quick_phrases.push(phrase), cx)
        });
    }

    fn remove_phrase(&mut self, index: usize, cx: &mut Context<Self>) {
        let _ = self.page.update(cx, |page, cx| {
            page.update_config(
                |config| {
                    if index < config.messages.quick_phrases.len() {
                        config.messages.quick_phrases.remove(index);
                    }
                },
                cx,
            )
        });
    }

    fn change_target(&mut self, target: &str, cx: &mut Context<Self>) {
        self.target = target.to_string();
        self.drop_translation();
        self.session.update(cx, |s, cx| {
            s.set_config(vec![(TARGET_CONFIG_KEY, target.to_string())], cx)
        });
        cx.notify();
    }

    fn change_translate_on(&mut self, on: bool, cx: &mut Context<Self>) {
        self.translate_on = on;
        self.drop_translation();
        self.session.update(cx, |s, cx| {
            s.set_config(vec![(TRANSLATE_ON_CONFIG_KEY, on.to_string())], cx)
        });
        cx.notify();
    }

    fn translation_failed(&self, cx: &mut Context<Self>) {
        toast(
            ToastKind::Error,
            t("view.tools.chatbox.composer.translation_failed", cx),
            cx,
        );
    }

    /// `send`: `appChatboxSend`; a sent message is remembered and clears
    /// the field.
    fn send(&mut self, message: String, source: String, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.busy = Some(Busy::Send);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = backend
                .call(move |h| {
                    let outcome = h
                        .chatbox()
                        .send_manual(&message)
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(outcome).map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".to_string()))
                .and_then(|value| {
                    serde_json::from_value::<SendOutcome>(value).map_err(|e| e.to_string())
                });
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                match outcome {
                    Ok(SendOutcome::Sent { .. }) => {
                        this.history.push(&source);
                        this.translation = None;
                        // Emptied when next drawn (it needs the window).
                        this.clear_pending = true;
                        this.set_typing(false, cx);
                    }
                    Ok(SendOutcome::Paused { reason }) => {
                        toast(ToastKind::Error, t(reason.hint_key(), cx), cx)
                    }
                    Ok(SendOutcome::Empty) => {}
                    Err(_) => toast(
                        ToastKind::Error,
                        t("view.tools.chatbox.composer.send_failed", cx),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `translate`.
    fn translate_now(&mut self, cx: &mut Context<Self>) {
        let source = self.text(cx).trim().to_string();
        if source.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.busy = Some(Busy::Translate);
        cx.notify();
        let target = self.target.clone();
        let request = self.request;
        cx.spawn(async move |this, cx| {
            let result = translate(backend, source.clone(), target, None).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                match result {
                    Ok(Translated { text, openai, .. }) => {
                        if this.request == request {
                            this.translation = Some(Translation {
                                source,
                                text,
                                openai,
                            });
                        }
                    }
                    Err(_) => this.translation_failed(cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `shorten`: the translation again, asked to fit the limit.
    fn shorten(&mut self, max_chars: u32, cx: &mut Context<Self>) {
        let Some(current) = self.translation.clone() else {
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.busy = Some(Busy::Shorten);
        cx.notify();
        let target = self.target.clone();
        let request = self.request;
        cx.spawn(async move |this, cx| {
            let result = translate(
                backend,
                current.source.clone(),
                target,
                Some(shorten_prompt(max_chars)),
            )
            .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                match result {
                    Ok(done) => {
                        if this.request == request {
                            this.translation = Some(Translation {
                                text: done.text,
                                ..current
                            });
                        }
                    }
                    Err(_) => this.translation_failed(cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `submit`: Enter or the button.
    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        if self.translating() {
            self.translate_now(cx);
        } else {
            let text = self.text(cx);
            if !text.trim().is_empty() {
                self.send(text.clone(), text, cx);
            }
        }
    }
}

/// `OptionSwitch`: a label and a switch.
fn option_switch(
    id: &'static str,
    label: SharedString,
    checked: bool,
    on_change: impl Fn(bool, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .text_size(px(text::SM))
        .line_height(px(text::SM_LINE))
        .child(div().flex_1().child(label))
        .child(Switch::new(id, checked).on_change(on_change))
        .into_any_element()
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.clear_pending {
            self.clear_pending = false;
            self.input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        let Some(page) = self.page.upgrade() else {
            return div().into_any_element();
        };
        let (messages, max_chars, max_phrases, pause) = {
            let page = page.read(cx);
            let (Some(config), Some(meta)) = (page.config(), page.meta()) else {
                return div().into_any_element();
            };
            (
                config.messages.clone(),
                meta.limits.max_chars,
                meta.limits.max_quick_phrases,
                page.status().and_then(|status| status.pause_reason),
            )
        };
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let this = cx.entity();
        let translating = self.translating();
        self.limit = (!translating).then_some(max_chars as usize);
        let current = self.text(cx);
        let trimmed_empty = current.trim().is_empty();
        let busy = self.busy;
        let translation_enabled = self.translation_enabled;

        // The header: title, translation controls and the options popover.
        // The controls wrap under the title in a narrow panel.
        let mut header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .child(
                div()
                    .flex_1()
                    .whitespace_nowrap()
                    .text_size(px(text::SM))
                    .line_height(px(19.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(t("view.tools.chatbox.composer.title", cx)),
            );
        if translation_enabled {
            let toggle = {
                let this = this.clone();
                Switch::new("chatbox-translate-on", self.translate_on).on_change(
                    move |on, _, cx| {
                        this.update(cx, |this, cx| this.change_translate_on(on, cx));
                    },
                )
            };
            let selected = LOCALES
                .iter()
                .position(|code| *code == self.target)
                .unwrap_or(2);
            let picker = {
                let this = this.clone();
                Select::new(
                    "chatbox-translate-target",
                    LOCALES
                        .iter()
                        .map(|code| SharedString::from(language_name(code)))
                        .collect::<Vec<_>>(),
                    selected,
                    160.,
                )
                .small()
                .on_change(move |index, _, cx| {
                    if let Some(code) = LOCALES.get(index) {
                        this.update(cx, |this, cx| this.change_target(code, cx));
                    }
                })
            };
            header = header
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .whitespace_nowrap()
                        .text_size(px(text::SM))
                        .child(icon("languages", 16., muted))
                        .child(t("view.tools.chatbox.composer.translate_to", cx))
                        .child(toggle),
                )
                .child(picker);
        } else {
            header = header.child(
                Button::new(
                    "chatbox-set-up-translation",
                    t("view.tools.chatbox.composer.set_up_translation", cx),
                )
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("languages")
                .on_click(|_, window, cx| open_translation_settings(window, cx)),
            );
        }
        let options = {
            let page_weak = self.page.clone();
            let typing_label = t("view.tools.chatbox.settings.typing_indicator", cx);
            let sound_label = t("view.tools.chatbox.settings.notify_sound", cx);
            let title = t("view.tools.chatbox.composer.options", cx);
            let settings_label = t("view.tools.chatbox.composer.translation_settings", cx);
            let (typing, sound) = (messages.typing_indicator, messages.notify_sound);
            Popover::new(
                "chatbox-options",
                Tipped::new(
                    "chatbox-options-tip",
                    Button::new("chatbox-options-button", "")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::IconSm)
                        .icon("sliders-horizontal"),
                    title.clone(),
                )
                .intent(),
            )
            .align(Align::End)
            .width(320.)
            .content(move |_, _, _| {
                let typing_page = page_weak.clone();
                let sound_page = page_weak.clone();
                let mut body = div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(title.clone()),
                    )
                    .child(option_switch(
                        "chatbox-option-typing",
                        typing_label.clone(),
                        typing,
                        move |next, _, cx| {
                            let _ = typing_page.update(cx, |page, cx| {
                                page.update_config(
                                    |config| config.messages.typing_indicator = next,
                                    cx,
                                )
                            });
                        },
                    ))
                    .child(option_switch(
                        "chatbox-option-sound",
                        sound_label.clone(),
                        sound,
                        move |next, _, cx| {
                            let _ = sound_page.update(cx, |page, cx| {
                                page.update_config(|config| config.messages.notify_sound = next, cx)
                            });
                        },
                    ));
                if translation_enabled {
                    body = body.child(
                        div().flex().child(
                            Button::new("chatbox-option-translation-settings", settings_label)
                                .variant(ButtonVariant::Outline)
                                .size(ButtonSize::Sm)
                                .icon("languages")
                                .on_click(|_, window, cx| open_translation_settings(window, cx)),
                        ),
                    );
                }
                body
            })
        };
        header = header.child(div().ml_auto().child(options));

        // The field, its hint, the count and the send button.
        let hint = match pause {
            Some(reason) => t(reason.hint_key(), cx),
            None => t(
                if translating {
                    "view.tools.chatbox.composer.hint_translate"
                } else {
                    "view.tools.chatbox.composer.hint_direct"
                },
                cx,
            ),
        };
        let send_button = {
            let this = this.clone();
            Button::new(
                "chatbox-send",
                t(
                    if translating {
                        "view.tools.chatbox.composer.translate"
                    } else {
                        "view.tools.chatbox.composer.send"
                    },
                    cx,
                ),
            )
            .size(ButtonSize::Sm)
            .icon(if translating {
                "languages"
            } else {
                "send-horizontal"
            })
            .loading(busy == Some(Busy::Send))
            .disabled((!translating && pause.is_some()) || busy.is_some() || trimmed_empty)
            .on_click(move |_, _, cx| this.update(cx, |this, cx| this.submit(cx)))
        };
        let status_row =
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .text_color(muted)
                .child(div().flex_1().child(hint))
                .children((!translating).then(|| {
                    SharedString::from(format!("{} / {}", char_count(&current), max_chars))
                }))
                .children(self.translation.is_none().then_some(send_button));

        // Quick phrases.
        let can_save = can_save_phrase(&current, max_chars, &messages.quick_phrases, max_phrases);
        let phrases = (!messages.quick_phrases.is_empty() || can_save).then(|| {
            let mut row = div().flex().flex_wrap().items_center().gap(px(4.));
            for (index, phrase) in messages.quick_phrases.iter().enumerate() {
                let group = SharedString::from(format!("chatbox-phrase-{index}"));
                let (send_this, remove_this, sent) = (this.clone(), this.clone(), phrase.clone());
                let remove = div()
                    .id(SharedString::from(format!("chatbox-phrase-remove-{index}")))
                    .flex()
                    .items_center()
                    .pr(px(6.))
                    .cursor_pointer()
                    .opacity(0.)
                    .group_hover(group.clone(), |s| s.opacity(1.))
                    .text_color(muted)
                    .hover(|s| s.text_color(p.get("foreground")))
                    .on_click(move |_, _, cx| {
                        remove_this.update(cx, |this, cx| this.remove_phrase(index, cx))
                    })
                    .child(icon("x", 12., muted));
                row = row.child(
                    div()
                        .group(group)
                        .flex()
                        .items_center()
                        .max_w_full()
                        .rounded(radius_md())
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .bg(p.alpha("muted", 60.))
                        .hover(|s| s.bg(p.get("muted")))
                        .child(
                            div()
                                .id(SharedString::from(format!("chatbox-phrase-send-{index}")))
                                .min_w_0()
                                .px(px(8.))
                                .py(px(4.))
                                .cursor_pointer()
                                .truncate()
                                .on_click(move |_, _, cx| {
                                    let phrase = sent.clone();
                                    send_this.update(cx, |this, cx| {
                                        this.send(phrase.clone(), phrase, cx)
                                    })
                                })
                                .child(phrase.clone()),
                        )
                        .child(hint_tooltip(
                            SharedString::from(format!("chatbox-phrase-remove-tip-{index}")),
                            remove,
                            t("view.tools.chatbox.composer.remove_phrase", cx),
                        )),
                );
            }
            if can_save {
                let this = this.clone();
                row = row.child(
                    Button::new(
                        "chatbox-save-phrase",
                        t("view.tools.chatbox.composer.save_phrase", cx),
                    )
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Xs)
                    .icon("bookmark-plus")
                    .on_click(move |_, _, cx| this.update(cx, |this, cx| this.save_phrase(cx))),
                );
            }
            row
        });

        // The translating line and the translation to check.
        let translating_line = (busy == Some(Busy::Translate)).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(text::SM))
                .text_color(muted)
                .child(vrcx_0_native_kit::components::spinner_sized(
                    "chatbox-translating",
                    16.,
                    muted,
                ))
                .child(t("view.tools.chatbox.composer.translating", cx))
        });
        let translation = self.translation.clone().map(|translation| {
            let count = char_count(&translation.text);
            let too_long = count > max_chars as usize;
            let destructive = p.get("destructive");
            let mut hint = None;
            if too_long {
                let mut line = t_with(
                    "view.tools.chatbox.composer.too_long",
                    &[("max", max_chars.to_string())],
                    cx,
                )
                .to_string();
                if !translation.openai {
                    line.push(' ');
                    line.push_str(&t("view.tools.chatbox.composer.shorten_needs_llm", cx));
                }
                hint = Some(line);
            }
            let mut actions = div().flex().items_center().justify_end().gap(px(8.));
            if too_long && translation.openai {
                let this = this.clone();
                actions = actions.child(
                    Button::new(
                        "chatbox-shorten",
                        t("view.tools.chatbox.composer.shorten", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .loading(busy == Some(Busy::Shorten))
                    .disabled(busy.is_some())
                    .on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| this.shorten(max_chars, cx))
                    }),
                );
            }
            if too_long && !translation.openai {
                actions = actions.child(
                    Button::new(
                        "chatbox-translation-settings",
                        t("view.tools.chatbox.composer.translation_settings", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(|_, window, cx| open_translation_settings(window, cx)),
                );
            }
            let (cancel_this, send_this) = (this.clone(), this.clone());
            let (send_text, send_source) = (translation.text.clone(), translation.source.clone());
            actions = actions
                .child(
                    Button::new(
                        "chatbox-translation-cancel",
                        t("view.tools.chatbox.composer.cancel", cx),
                    )
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, _, cx| {
                        cancel_this.update(cx, |this, cx| {
                            this.drop_translation();
                            cx.notify();
                        })
                    }),
                )
                .child(
                    Button::new(
                        "chatbox-translation-send",
                        t("view.tools.chatbox.composer.send", cx),
                    )
                    .size(ButtonSize::Sm)
                    .loading(busy == Some(Busy::Send))
                    .disabled(busy.is_some())
                    .on_click(move |_, _, cx| {
                        let (text, source) = (send_text.clone(), send_source.clone());
                        send_this.update(cx, |this, cx| this.send(text, source, cx))
                    }),
                );
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .rounded(radius_md())
                .p(px(12.))
                .bg(p.alpha("muted", 50.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .text_color(muted)
                        .child(
                            div()
                                .flex_1()
                                .child(t("view.tools.chatbox.composer.translated", cx)),
                        )
                        .child(
                            div()
                                .when(too_long, |el| el.text_color(destructive))
                                .child(format!("{count} / {max_chars}")),
                        ),
                )
                .child(
                    div()
                        .text_size(px(text::SM))
                        .line_height(px(text::SM_LINE))
                        .child(translation.text),
                )
                .children(hint.map(|hint| {
                    div()
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .text_color(destructive)
                        .child(hint)
                }))
                .child(actions)
        });

        let field = text_area(&self.input, window, cx);
        let up_this = this.clone();
        let down_this = this;
        card_sm(cx)
            // The field consumes these actions before any key listener.
            .capture_action(move |_: &MoveUp, window, cx| {
                up_this.update(cx, |this, cx| this.on_arrow(false, window, cx));
            })
            .capture_action(move |_: &MoveDown, window, cx| {
                down_this.update(cx, |this, cx| this.on_arrow(true, window, cx));
            })
            .child(header)
            .child(
                card_content()
                    .flex_1()
                    .gap(px(8.))
                    .child(div().flex_1().child(field))
                    .child(status_row)
                    .children(phrases)
                    .children(translating_line)
                    .children(translation),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_walks_back_and_forward_and_leaves_an_empty_draft() {
        let mut history = History::default();
        assert_eq!(history.recall(-1), None);
        history.push("one");
        history.push("two");
        assert_eq!(history.recall(-1).as_deref(), Some("two"));
        assert!(history.browsing());
        assert_eq!(history.recall(-1).as_deref(), Some("one"));
        assert_eq!(history.recall(-1).as_deref(), Some("one"));
        assert_eq!(history.recall(1).as_deref(), Some("two"));
        assert_eq!(history.recall(1).as_deref(), Some(""));
        assert!(!history.browsing());
    }

    #[test]
    fn history_keeps_each_message_once_and_the_last_twenty() {
        let mut history = History::default();
        history.push("a");
        history.push("b");
        history.push("a");
        assert_eq!(history.entries, ["b", "a"]);
        for i in 0..25 {
            history.push(&i.to_string());
        }
        assert_eq!(history.entries.len(), HISTORY_LIMIT);
        assert_eq!(history.entries.last().map(String::as_str), Some("24"));
    }

    #[test]
    fn a_phrase_can_be_saved_once_within_the_limits() {
        let saved = vec!["hi".to_string()];
        assert!(can_save_phrase(" hello ", 144, &saved, 12));
        assert!(!can_save_phrase("  ", 144, &saved, 12));
        assert!(!can_save_phrase("hi", 144, &saved, 12));
        assert!(!can_save_phrase("abcdef", 5, &saved, 12));
        assert!(!can_save_phrase("hello", 144, &saved, 1));
    }
}
