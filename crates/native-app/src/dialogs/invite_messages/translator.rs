//! `InviteMessageTranslator`: translates the draft being edited into
//! another language (the translation API of the settings), shows the result
//! with its length and applies it to the draft.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{div, prelude::*, App, Context, Entity, SharedString, Window};
use gpui_component::input::TextareaState;
use vrcx_0_application::discovery::{
    TranslationDispatch, TranslationOverrides, TranslationTranslateInput,
};
use vrcx_0_assistant::LlmTranslateInput;
use vrcx_0_contracts::TranslationProvider;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::model::{
    js_length, resolve_target, shorten_prompt, Translation, DEFAULT_TARGET, LANGUAGE_CODES,
    TARGET_CONFIG_KEY,
};
use crate::backend::Backend;
use crate::dialogs::settings_llm_endpoints::assistant_call;
use crate::entity::actions::toast;
use crate::session::Session;

/// `getLanguageName`'s own-language names, in `languageCodes` order.
const LANGUAGE_NAMES: [&str; 11] = [
    "Čeština",
    "Deutsch",
    "English",
    "Español",
    "Français",
    "日本語",
    "한국어",
    "Português Brasileiro",
    "Русский",
    "中文（简体）",
    "中文（繁體）",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Busy {
    Translate,
    Shorten,
}

/// Props the list changes while the translator is shown.
#[derive(Default)]
pub(crate) struct TranslatorProps {
    /// `disabled`: the draft is being saved.
    pub disabled: Cell<bool>,
}

pub(crate) struct Translator {
    session: Entity<Session>,
    draft: Entity<TextareaState>,
    max_length: usize,
    props: Rc<TranslatorProps>,
    enabled: bool,
    target: String,
    translation: Option<Translation>,
    busy: Option<Busy>,
}

impl Translator {
    /// `getTranslationConfig().enabled` and the stored target load as the
    /// component mounts.
    pub fn new(
        session: &Entity<Session>,
        draft: &Entity<TextareaState>,
        max_length: usize,
        props: Rc<TranslatorProps>,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = Self {
            session: session.clone(),
            draft: draft.clone(),
            max_length,
            props,
            enabled: false,
            target: DEFAULT_TARGET.to_string(),
            translation: None,
            busy: None,
        };
        if let Some(backend) = session.read(cx).backend.clone() {
            cx.spawn(async move |this, cx| {
                let loaded = backend
                    .call(|h| {
                        (
                            h.config_bool("translationAPI", false),
                            h.config_string(TARGET_CONFIG_KEY, DEFAULT_TARGET),
                        )
                    })
                    .await;
                if let Some((enabled, stored)) = loaded {
                    let _ = this.update(cx, |this, cx| {
                        this.enabled = enabled;
                        this.target = resolve_target(&stored);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        this
    }

    fn source(&self, cx: &App) -> String {
        self.draft.read(cx).value().trim().to_string()
    }

    fn change_target(&mut self, code: &str, cx: &mut Context<Self>) {
        self.target = code.to_string();
        self.session.update(cx, |s, cx| {
            s.set_config(vec![(TARGET_CONFIG_KEY, code.to_string())], cx)
        });
        cx.notify();
    }

    /// `run`: one translate or shorten call.
    fn run(&mut self, mode: Busy, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let source = self.source(cx);
        let target = self.target.clone();
        let max_length = self.max_length;
        self.busy = Some(mode);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let input = TranslationTranslateInput {
                text: source.clone(),
                target_language: Some(target.clone()),
                overrides: (mode == Busy::Shorten).then(|| TranslationOverrides {
                    prompt: Some(shorten_prompt(max_length)),
                    ..Default::default()
                }),
            };
            let result = translate(backend, input).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                match result {
                    Ok((text, llm)) => {
                        this.translation = Some(Translation {
                            source,
                            target,
                            text: text.trim().to_string(),
                            llm,
                        });
                    }
                    Err(_) => toast(
                        ToastKind::Error,
                        t("dialog.invite_message.translate.failed", cx),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// `appTranslationTranslate`: the standard providers answer directly; the
/// LLM provider runs through the assistant runtime with the assistant's
/// last model when none is set (`TauriOpenAiTranslationPort`). Returns the
/// text and whether the LLM made it.
async fn translate(
    backend: Backend,
    input: TranslationTranslateInput,
) -> Result<(String, bool), String> {
    let dispatch = backend
        .call_async(
            move |h| async move { h.translate_dispatch(input).await.map_err(|e| e.to_string()) },
        )
        .await
        .unwrap_or_else(|| Err(String::new()))?;
    let request = match dispatch {
        TranslationDispatch::Completed(result) => {
            return Ok((result.text, result.provider == TranslationProvider::OpenAi));
        }
        TranslationDispatch::OpenAi(request) => request,
    };
    let text = assistant_call(Some(backend), move |a| async move {
        let (mut endpoint_id, mut model) = (request.endpoint_id, request.model);
        if endpoint_id.is_empty() || model.is_empty() {
            let selection = a
                .runtime_status()
                .map_err(|e| e.to_string())?
                .last_selection;
            match selection
                .endpoint_id
                .zip(selection.model)
                .filter(|(e, m)| !e.trim().is_empty() && !m.trim().is_empty())
            {
                Some((e, m)) => (endpoint_id, model) = (e, m),
                None => return Err("Translation endpoint/model missing.".to_string()),
            }
        }
        a.translate(LlmTranslateInput {
            endpoint_id,
            model,
            prompt: request.prompt,
            target_lang: request.target_language,
            text: request.text,
            reasoning_effort: request.reasoning_effort,
        })
        .await
        .map_err(|e| e.to_string())
    })
    .await?;
    Ok((text, true))
}

impl Render for Translator {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.enabled {
            return div().into_any_element();
        }
        let p = theme(cx).palette().clone();
        let disabled = self.props.disabled.get();
        let source = self.source(cx);
        let current =
            Translation::current(self.translation.as_ref(), &source, &self.target).cloned();
        let busy = self.busy;
        let entity = cx.entity();
        let selected = LANGUAGE_CODES
            .iter()
            .position(|c| *c == self.target)
            .unwrap_or(0);
        let label = t("dialog.invite_message.translate.to", cx);

        let picker = {
            let entity = entity.clone();
            Select::new(
                "invite-translate-target",
                LANGUAGE_NAMES
                    .iter()
                    .map(|n| SharedString::from(*n))
                    .collect::<Vec<_>>(),
                selected,
                144.,
            )
            .small()
            .on_change(move |index, _, cx| {
                if let Some(code) = LANGUAGE_CODES.get(index) {
                    entity.update(cx, |this, cx| this.change_target(code, cx));
                }
            })
        };
        let translate_button = {
            let entity = entity.clone();
            Button::new(
                "invite-translate-run",
                t("dialog.invite_message.translate.translate", cx),
            )
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .loading(busy == Some(Busy::Translate))
            .disabled(disabled || busy.is_some() || source.is_empty())
            .on_click(move |_, _, cx| {
                entity.update(cx, |this, cx| this.run(Busy::Translate, cx));
            })
        };
        let top = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(icon("languages", 16., p.get("muted-foreground")))
            .child(
                div()
                    .whitespace_nowrap()
                    .text_size(px(text::XS))
                    .text_color(p.get("muted-foreground"))
                    .child(label),
            )
            .child(picker)
            .child(translate_button);

        let result = current.map(|result| {
            let too_long = result.too_long(self.max_length);
            let count = format!("{}/{}", js_length(&result.text), self.max_length);
            let mut hint = None;
            if too_long {
                let mut line = t_with(
                    "dialog.invite_message.translate.too_long",
                    &[("max", self.max_length.to_string())],
                    cx,
                )
                .to_string();
                if !result.llm {
                    line.push(' ');
                    line.push_str(&t("dialog.invite_message.translate.shorten_needs_llm", cx));
                }
                hint = Some(line);
            }
            let mut actions = div().flex().items_center().justify_end().gap(px(8.));
            if too_long && result.llm {
                let entity = entity.clone();
                actions = actions.child(
                    Button::new(
                        "invite-translate-shorten",
                        t("dialog.invite_message.translate.shorten", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .loading(busy == Some(Busy::Shorten))
                    .disabled(disabled || busy.is_some())
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |this, cx| this.run(Busy::Shorten, cx));
                    }),
                );
            }
            let clear = entity.clone();
            let apply = entity.clone();
            let applied = result.text.clone();
            actions = actions
                .child(
                    Button::new("invite-translate-cancel", t("common.actions.cancel", cx))
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .disabled(disabled)
                        .on_click(move |_, _, cx| {
                            clear.update(cx, |this, cx| {
                                this.translation = None;
                                cx.notify();
                            });
                        }),
                )
                .child(
                    Button::new(
                        "invite-translate-use",
                        t("dialog.invite_message.translate.use", cx),
                    )
                    .size(ButtonSize::Sm)
                    .disabled(disabled || busy.is_some() || too_long)
                    .on_click(move |_, window, cx| {
                        let text = applied.clone();
                        apply.update(cx, |this, cx| {
                            this.draft
                                .update(cx, |draft, cx| draft.set_value(text, window, cx));
                            this.translation = None;
                            cx.notify();
                        });
                    }),
                );
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(10.))
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.alpha("background", 60.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .child(
                            div()
                                .flex_1()
                                .child(t("dialog.invite_message.translate.result", cx)),
                        )
                        .child(
                            div()
                                .text_color(if too_long {
                                    p.get("destructive")
                                } else {
                                    p.get("muted-foreground")
                                })
                                .child(count),
                        ),
                )
                .child(
                    div()
                        .text_size(px(text::SM))
                        .whitespace_normal()
                        .child(result.text.clone()),
                )
                .children(hint.map(|hint| {
                    div()
                        .text_size(px(text::XS))
                        .text_color(p.get("destructive"))
                        .child(hint)
                }))
                .child(actions)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(top)
            .children(result)
            .into_any_element()
    }
}
