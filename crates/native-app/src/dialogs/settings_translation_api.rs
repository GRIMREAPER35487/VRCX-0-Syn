//! `TranslationApiDialog` + `saveTranslationApiConfig` /
//! `testTranslationApiConfig` (`useSettingsIntegrations.ts`): the target
//! language, the provider (Google, an LLM endpoint or DeepL), the LLM model
//! and prompt, and the API key. Saved through the preferences
//! (`bioLanguage`, `translationAPIType`, `translationEndpointId`,
//! `translationAPIModel`, `translationAPIPrompt`,
//! `translationAPIReasoningEffort`) and the secret `translationAPIKey`.

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Window};
use gpui_component::input::{InputState, TextareaState};
use serde_json::{json, Value};
use vrcx_0_native_kit::components::{Button, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{secret_input_state, text_area, SecretInput};
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::host;
use super::settings_integration_ui::{field, footer, header, read_config, width_2xl};
use super::settings_llm_endpoints::{self, assistant_call};
use crate::entity::actions::toast;
use crate::session::Session;
use crate::settings::state::Prefs;
use vrcx_0_assistant::LlmTranslateInput;
use vrcx_0_contracts::llm::LlmModelReasoning;

const DIALOG: &str = "settings-translation-api";
const OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api/v1";
const GOOGLE_GUIDE: &str =
    "https://translatepress.com/docs/automatic-translation/generate-google-api-key/";
const DEEPL_GUIDE: &str = "https://www.deepl.com/pro-api";

/// `languageCodes` with each language's own name (`getLanguageName`).
const LANGUAGES: [(&str, &str); 11] = [
    ("cs", "Čeština"),
    ("de", "Deutsch"),
    ("en", "English"),
    ("es", "Español"),
    ("fr", "Français"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("pt", "Português"),
    ("ru", "Русский"),
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
];

/// `translationProviderOptions`: value and label key.
const PROVIDERS: [(&str, &str); 3] = [
    ("google", "dialog.translation_api.mode_google"),
    ("openai", "dialog.translation_api.mode_llm"),
    ("deepl", "dialog.translation_api.mode_deepl"),
];

/// `normalizeTranslationApiType`.
fn normalize_type(value: &str) -> &'static str {
    match value {
        "openai" => "openai",
        "deepl" => "deepl",
        _ => "google",
    }
}

/// An LLM endpoint of the `llm.endpoints` config (`LlmEndpointDto`).
#[derive(Clone)]
struct Endpoint {
    id: String,
    name: String,
    base_url: String,
    models: Vec<String>,
    /// `modelReasoning`: the efforts each model offers.
    model_reasoning: Vec<LlmModelReasoning>,
}

impl Endpoint {
    /// `getModelReasoning`.
    fn reasoning(&self, model: &str) -> Option<&LlmModelReasoning> {
        (!model.is_empty())
            .then(|| self.model_reasoning.iter().find(|r| r.model_id == model))
            .flatten()
    }
}

/// `getValidReasoningEfforts`: a mandatory model cannot turn reasoning off.
fn valid_reasoning_efforts(reasoning: Option<&LlmModelReasoning>) -> Vec<String> {
    let Some(reasoning) = reasoning else {
        return Vec::new();
    };
    let efforts = reasoning.supported_efforts.iter().filter(|e| !e.is_empty());
    if reasoning.mandatory {
        efforts.filter(|e| e.as_str() != "none").cloned().collect()
    } else {
        efforts.cloned().collect()
    }
}

/// `getEffectiveReasoningEffort`: the saved effort when the model offers it.
fn effective_reasoning_effort(
    saved: &str,
    reasoning: Option<&LlmModelReasoning>,
) -> Option<String> {
    reasoning?;
    if saved.is_empty() {
        return None;
    }
    valid_reasoning_efforts(reasoning)
        .into_iter()
        .find(|effort| effort == saved)
}

struct TranslationDialog {
    session: Entity<Session>,
    bio_language: String,
    api_type: &'static str,
    key: Entity<InputState>,
    prompt: Entity<TextareaState>,
    endpoint_id: String,
    model: String,
    effort: String,
    endpoints: Vec<Endpoint>,
    /// `translationDefaultModel`: `None` while loading, `Some(None)` when
    /// the assistant has no selection.
    default_model: Option<Option<(String, String)>>,
    busy: bool,
}

/// `openTranslationApiDialog`.
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let prefs = Prefs::new(session.clone());
    let bio = prefs.string("bioLanguage", cx);
    let api_type = normalize_type(&prefs.string("translationApiType", cx));
    let prompt_text = prefs.string("translationApiPrompt", cx);
    let endpoint_id = prefs.string("translationEndpointId", cx).trim().to_string();
    let model = prefs.string("translationApiModel", cx).trim().to_string();
    let assigned = !endpoint_id.is_empty() && !model.is_empty();
    let placeholder = if api_type == "deepl" {
        "xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx:fx"
    } else {
        "AIzaSy..."
    };
    let key = secret_input_state(placeholder, "", window, cx);
    let prompt = cx.new(|cx| {
        TextareaState::new(window, cx)
            .default_value(prompt_text)
            .auto_grow(3, 12)
    });
    let effort = prefs.string("translationApiReasoningEffort", cx);
    let dialog = cx.new(|_| TranslationDialog {
        session: session.clone(),
        bio_language: if bio.is_empty() { "en".into() } else { bio },
        api_type,
        key: key.clone(),
        prompt,
        endpoint_id: if assigned { endpoint_id } else { String::new() },
        model: if assigned { model } else { String::new() },
        effort,
        endpoints: Vec::new(),
        default_model: None,
        busy: false,
    });
    if let Some(backend) = session.read(cx).backend.clone() {
        let (dialog, key, handle) = (dialog.clone(), key, window.window_handle());
        cx.spawn(async move |cx| {
            let stored_key = read_config(&backend, "translationAPIKey", "").await;
            let endpoints = read_config(&backend, "llm.endpoints", "[]").await;
            let selection = read_config(&backend, "assistant.lastSelection", "{}").await;
            cx.update(|cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    key.update(cx, |i, cx| i.set_value(stored_key, window, cx));
                });
                dialog.update(cx, |d, cx| {
                    d.endpoints = parse_endpoints(&endpoints);
                    d.default_model = Some(parse_selection(&selection));
                    cx.notify();
                });
            });
        })
        .detach();
    }
    let footer_dialog = dialog.clone();
    host::open(
        DIALOG,
        dialog,
        host::DialogSpec::popover(width_2xl).footer(move |_, cx| footer_bar(&footer_dialog, cx)),
        window,
        cx,
    );
}

/// Reads the endpoint list and the assistant's selection again.
fn reload_endpoints(dialog: &Entity<TranslationDialog>, cx: &mut App) {
    let Some(backend) = dialog.read(cx).session.read(cx).backend.clone() else {
        return;
    };
    let dialog = dialog.clone();
    cx.spawn(async move |cx| {
        let endpoints = read_config(&backend, "llm.endpoints", "[]").await;
        let selection = read_config(&backend, "assistant.lastSelection", "{}").await;
        cx.update(|cx| {
            dialog.update(cx, |d, cx| {
                d.endpoints = parse_endpoints(&endpoints);
                d.default_model = Some(parse_selection(&selection));
                cx.notify();
            });
        });
    })
    .detach();
}

fn parse_endpoints(raw: &str) -> Vec<Endpoint> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let text = |key: &str| item.get(key).and_then(Value::as_str).map(str::to_string);
            Some(Endpoint {
                id: text("id")?,
                name: text("name").unwrap_or_default(),
                base_url: text("baseUrl").unwrap_or_default(),
                models: item
                    .get("models")
                    .and_then(Value::as_array)
                    .map(|m| {
                        m.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
                model_reasoning: item
                    .get("modelReasoning")
                    .and_then(|r| serde_json::from_value(r.clone()).ok())
                    .unwrap_or_default(),
            })
        })
        .collect()
}

/// `defaultModelFromStatus`: the assistant's last selection.
fn parse_selection(raw: &str) -> Option<(String, String)> {
    let value = serde_json::from_str::<Value>(raw).ok()?;
    let part = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    Some((part("endpointId")?, part("model")?))
}

impl TranslationDialog {
    fn assignment(&self) -> Option<(String, String)> {
        let (endpoint, model) = (self.endpoint_id.trim(), self.model.trim());
        (!endpoint.is_empty() && !model.is_empty())
            .then(|| (endpoint.to_string(), model.to_string()))
    }

    fn endpoint(&self, id: &str) -> Option<&Endpoint> {
        self.endpoints.iter().find(|e| e.id == id)
    }

    /// `resolveTranslationModel`: the assignment, or for an LLM provider the
    /// assistant's default model (`Err` when there is none).
    fn resolve_model(&self) -> Result<Option<(String, String)>, ()> {
        let assignment = self.assignment();
        if self.api_type != "openai" || assignment.is_some() {
            return Ok(assignment);
        }
        match &self.default_model {
            Some(Some(model)) => Ok(Some(model.clone())),
            _ => Err(()),
        }
    }

    /// `normalizeTranslationReasoningEffort`: kept only for an OpenRouter
    /// endpoint; the field is cleared when the model changes.
    fn reasoning_effort(&self, resolved: Option<&(String, String)>) -> String {
        let Some((endpoint_id, _)) = resolved else {
            return String::new();
        };
        let openrouter = self
            .endpoint(endpoint_id)
            .is_some_and(|e| e.base_url.trim().trim_end_matches('/') == OPENROUTER_BASE_URL);
        if self.api_type == "openai" && openrouter {
            self.effort.clone()
        } else {
            String::new()
        }
    }

    /// The endpoint and model translation will use (`selectedEndpoint`,
    /// `selectedModel`): the assignment, else the assistant's default.
    fn selected_model(&self) -> Option<(&Endpoint, String)> {
        let (endpoint_id, model) = self.resolve_model().ok().flatten()?;
        Some((self.endpoint(&endpoint_id)?, model))
    }

    /// `shouldShowReasoningEffortSelector` with the options
    /// (`getValidReasoningEfforts`): OpenRouter models that offer any.
    fn reasoning_options(&self) -> Vec<String> {
        match self.selected_model() {
            Some((endpoint, model))
                if !model.is_empty()
                    && endpoint.base_url.trim().trim_end_matches('/') == OPENROUTER_BASE_URL =>
            {
                valid_reasoning_efforts(endpoint.reasoning(&model))
            }
            _ => Vec::new(),
        }
    }

    /// `normalizeReasoningEffortForModel`: a saved effort the new model
    /// does not offer is cleared.
    fn normalize_effort(&mut self, endpoint_id: &str, model: &str) {
        if self.effort.trim().is_empty() {
            return;
        }
        let reasoning = self.endpoint(endpoint_id).and_then(|e| e.reasoning(model));
        if effective_reasoning_effort(&self.effort, reasoning).is_none() {
            self.effort.clear();
        }
    }

    fn api_key(&self, cx: &App) -> String {
        self.key.read(cx).value().trim().to_string()
    }
}

/// `saveTranslationApiConfig`.
fn save(dialog: &Entity<TranslationDialog>, window: &mut Window, cx: &mut App) {
    let draft = dialog.update(cx, |d, cx| {
        let resolved = match d.resolve_model() {
            Ok(resolved) => resolved,
            Err(()) => {
                toast(
                    ToastKind::Warning,
                    t("dialog.translation_api.msg_no_default_model", cx),
                    cx,
                );
                return None;
            }
        };
        let bio = if LANGUAGES.iter().any(|(c, _)| *c == d.bio_language) {
            d.bio_language.clone()
        } else {
            "en".to_string()
        };
        Some((
            d.session.clone(),
            d.reasoning_effort(resolved.as_ref()),
            d.api_key(cx),
            d.prompt.read(cx).value().to_string(),
            bio,
            d.api_type,
            d.assignment().unwrap_or_default(),
        ))
    });
    let Some((session, effort, key, prompt, bio, api_type, (endpoint_id, model))) = draft else {
        return;
    };
    Prefs::new(session.clone()).set_many_or(
        vec![
            ("bioLanguage", json!(bio), bio.clone()),
            ("translationApiType", json!(api_type), api_type.to_string()),
            (
                "translationEndpointId",
                json!(endpoint_id),
                endpoint_id.clone(),
            ),
            ("translationApiModel", json!(model), model.clone()),
            ("translationApiPrompt", json!(prompt), prompt.clone()),
            (
                "translationApiReasoningEffort",
                json!(effort),
                effort.clone(),
            ),
        ],
        "view.settings.toast.failed_to_save_translation_settings",
        cx,
    );
    session.update(cx, |s, cx| {
        s.set_config_or(
            vec![("translationAPIKey", key)],
            "view.settings.toast.failed_to_save_translation_settings",
            cx,
        );
    });
    toast(
        ToastKind::Success,
        t("dialog.translation_api.msg_settings_saved", cx),
        cx,
    );
    host::close(DIALOG, window, cx);
}

/// `testTranslationApiConfig`: translates "Hello world" with the draft.
fn test(dialog: &Entity<TranslationDialog>, cx: &mut App) {
    let draft = dialog.update(cx, |d, cx| {
        let provider = d.api_type;
        let key = d.api_key(cx);
        let missing = match provider {
            "google" if key.is_empty() => Some("dialog.translation_api.description"),
            "deepl" if key.is_empty() => Some("dialog.translation_api.deepl.api_key"),
            _ => None,
        };
        if let Some(message) = missing {
            toast(ToastKind::Warning, t(message, cx), cx);
            return None;
        }
        let Ok(resolved) = d.resolve_model() else {
            toast(
                ToastKind::Warning,
                t("dialog.translation_api.msg_no_default_model", cx),
                cx,
            );
            return None;
        };
        let prompt = d.prompt.read(cx).value().to_string();
        let effort = d.reasoning_effort(resolved.as_ref());
        let (endpoint_id, model) = d.assignment().unwrap_or_default();
        let input = json!({
            "text": "Hello world",
            "targetLanguage": if d.bio_language.is_empty() { "en" } else { d.bio_language.as_str() },
            "overrides": {
                "enabled": true,
                "apiType": provider,
                "key": key,
                "endpointId": endpoint_id,
                "model": model,
                "prompt": if prompt.is_empty() { Value::Null } else { json!(prompt) },
                "reasoningEffort": if effort.is_empty() { Value::Null } else { json!(effort) },
            }
        });
        // An LLM endpoint translates through the assistant runtime.
        let llm = (provider == "openai")
            .then(|| {
                let (endpoint_id, model) = resolved.clone()?;
                Some(LlmTranslateInput {
                    endpoint_id,
                    model,
                    text: "Hello world".to_string(),
                    target_lang: if d.bio_language.is_empty() {
                        "en".to_string()
                    } else {
                        d.bio_language.clone()
                    },
                    prompt: (!prompt.is_empty()).then(|| prompt.clone()),
                    reasoning_effort: (!effort.is_empty()).then(|| effort.clone()),
                })
            })
            .flatten();
        Some((d.session.clone(), input, llm))
    });
    let Some((session, input, llm)) = draft else {
        return;
    };
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    dialog.update(cx, |d, cx| {
        d.busy = true;
        cx.notify();
    });
    let dialog = dialog.clone();
    cx.spawn(async move |cx| {
        let result: Result<String, String> = if let Some(llm) = llm {
            assistant_call(Some(backend), move |a| async move {
                a.translate(llm).await.map_err(|e| e.to_string())
            })
            .await
        } else {
            backend
                .call_async(move |h| async move {
                    let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                    match h.translate_dispatch(input).await {
                        Ok(vrcx_0_application::discovery::TranslationDispatch::Completed(r)) => {
                            Ok(r.text)
                        }
                        Ok(_) => Err(String::new()),
                        Err(e) => Err(e.to_string()),
                    }
                })
                .await
                .unwrap_or_else(|| Err(String::new()))
        };
        cx.update(|cx| {
            dialog.update(cx, |d, cx| {
                d.busy = false;
                cx.notify();
            });
            match result {
                Ok(text) if !text.trim().is_empty() => toast(
                    ToastKind::Success,
                    t("dialog.translation_api.msg_test_success", cx),
                    cx,
                ),
                Ok(_) => toast(
                    ToastKind::Error,
                    t("dialog.translation_api.msg_test_failed", cx),
                    cx,
                ),
                Err(message) => toast(
                    ToastKind::Error,
                    if message.is_empty() {
                        t("dialog.translation_api.msg_test_failed", cx)
                    } else {
                        message.into()
                    },
                    cx,
                ),
            }
        });
    })
    .detach();
}

fn footer_bar(dialog: &Entity<TranslationDialog>, cx: &App) -> AnyElement {
    let (busy, api_type) = {
        let d = dialog.read(cx);
        (d.busy, d.api_type)
    };
    let mut buttons: Vec<AnyElement> = Vec::new();
    if api_type == "openai" {
        // `openLlmEndpointsManager`: the endpoints and the assistant's
        // selection are read again when it closes.
        let manage_dialog = dialog.clone();
        buttons.push(
            Button::new(
                "translation-manage-endpoints",
                t("assistant.runtime.manage_endpoints", cx),
            )
            .variant(ButtonVariant::Outline)
            .on_click(move |_, window, cx| {
                let (session, reload) = (
                    manage_dialog.read(cx).session.clone(),
                    manage_dialog.clone(),
                );
                settings_llm_endpoints::open(
                    &session,
                    move |_, cx| reload_endpoints(&reload, cx),
                    window,
                    cx,
                );
            })
            .into_any_element(),
        );
    }
    if api_type == "google" || api_type == "deepl" {
        let url = if api_type == "google" {
            GOOGLE_GUIDE
        } else {
            DEEPL_GUIDE
        };
        buttons.push(
            Button::new("translation-guide", t("dialog.translation_api.guide", cx))
                .variant(ButtonVariant::Outline)
                .on_click(move |_, _, cx| cx.open_url(url))
                .into_any_element(),
        );
    }
    if api_type == "openai" || api_type == "deepl" {
        let test_dialog = dialog.clone();
        buttons.push(
            Button::new("translation-test", t("dialog.translation_api.test", cx))
                .variant(ButtonVariant::Outline)
                .disabled(busy)
                .on_click(move |_, _, cx| test(&test_dialog, cx))
                .into_any_element(),
        );
    }
    let save_dialog = dialog.clone();
    buttons.push(
        Button::new("translation-save", t("dialog.translation_api.save", cx))
            .disabled(busy)
            .on_click(move |_, window, cx| save(&save_dialog, window, cx))
            .into_any_element(),
    );
    footer(buttons, cx)
}

impl Render for TranslationDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        // Target language.
        let bio_selected = LANGUAGES
            .iter()
            .position(|(c, _)| *c == self.bio_language)
            .unwrap_or(2);
        let bio = {
            let this = this.clone();
            Select::new(
                "translation-bio-language",
                LANGUAGES
                    .iter()
                    .map(|(_, name)| SharedString::from(*name))
                    .collect::<Vec<_>>(),
                bio_selected,
                224.,
            )
            .on_change(move |index, _, cx| {
                if let Some((code, _)) = LANGUAGES.get(index) {
                    this.update(cx, |d, cx| {
                        d.bio_language = (*code).to_string();
                        cx.notify();
                    });
                }
            })
        };

        // Provider.
        let provider_selected = PROVIDERS
            .iter()
            .position(|(v, _)| *v == self.api_type)
            .unwrap_or(0);
        let provider = {
            let this = this.clone();
            Select::new(
                "translation-mode",
                PROVIDERS
                    .iter()
                    .map(|(_, key)| t(key, cx))
                    .collect::<Vec<_>>(),
                provider_selected,
                224.,
            )
            .on_change(move |index, _, cx| {
                if let Some((value, _)) = PROVIDERS.get(index) {
                    this.update(cx, |d, cx| {
                        d.api_type = normalize_type(value);
                        cx.notify();
                    });
                }
            })
        };

        let mut fields: Vec<AnyElement> = vec![
            field(
                t("view.settings.appearance.appearance.bio_language", cx),
                None,
                div().flex().child(bio),
                cx,
            ),
            field(
                t("dialog.translation_api.mode", cx),
                None,
                div().flex().child(provider),
                cx,
            ),
        ];

        if self.api_type == "openai" {
            fields.push(self.model_field(&this, cx));
            fields.extend(self.effort_field(&this, cx));
            fields.push(field(
                t("dialog.translation_api.openai.prompt_optional", cx),
                Some(t(
                    "dialog.translation_api.openai.prompt_optional_description",
                    cx,
                )),
                text_area(&self.prompt, window, cx),
                cx,
            ));
        } else {
            let label = if self.api_type == "deepl" {
                t("dialog.translation_api.deepl.api_key", cx)
            } else {
                t("dialog.translation_api.description", cx)
            };
            fields.push(field(
                label,
                None,
                SecretInput::new("translation-key-toggle", &self.key).width(384.),
                cx,
            ));
        }

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t("dialog.translation_api.header", cx),
                t("dialog.translation_api.description", cx),
                cx,
            ))
            .children(fields)
    }
}

impl TranslationDialog {
    /// The reasoning effort field (`settings-translation-reasoning-effort`):
    /// "provider default" and the model's efforts.
    fn effort_field(&self, this: &Entity<TranslationDialog>, cx: &App) -> Option<AnyElement> {
        let options = self.reasoning_options();
        if options.is_empty() {
            return None;
        }
        let effective = self
            .selected_model()
            .and_then(|(endpoint, model)| {
                effective_reasoning_effort(&self.effort, endpoint.reasoning(&model))
            })
            .unwrap_or_default();
        let selected = options
            .iter()
            .position(|e| *e == effective)
            .map_or(0, |ix| ix + 1);
        let mut labels: Vec<SharedString> = vec![t(
            "dialog.translation_api.openai.reasoning_effort_provider_default",
            cx,
        )];
        labels.extend(options.iter().map(|e| SharedString::from(e.clone())));
        let this = this.clone();
        let select = Select::new("translation-reasoning-effort", labels, selected, 384.).on_change(
            move |index, _, cx| {
                this.update(cx, |d, cx| {
                    d.effort = index
                        .checked_sub(1)
                        .and_then(|ix| options.get(ix))
                        .cloned()
                        .unwrap_or_default();
                    cx.notify();
                });
            },
        );
        Some(field(
            t("dialog.translation_api.openai.reasoning_effort", cx),
            None,
            div().flex().child(select),
            cx,
        ))
    }

    /// `RuntimeModelSelect` with a "follow the default model" entry, and the
    /// notice for an assignment whose endpoint or model is gone.
    fn model_field(&self, this: &Entity<TranslationDialog>, cx: &App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let assignment = self.assignment();
        let follow_label: SharedString = match &self.default_model {
            Some(Some((_, model))) => t_with(
                "dialog.translation_api.openai.model_follow_default",
                &[("model", model.clone())],
                cx,
            ),
            Some(None) => t(
                "dialog.translation_api.openai.model_follow_default_unset",
                cx,
            ),
            None => t(
                "dialog.translation_api.openai.model_follow_default_pending",
                cx,
            ),
        };
        // Index 0 follows the default; the rest are the endpoints' models.
        let mut labels = vec![follow_label];
        let mut refs: Vec<(String, String)> = Vec::new();
        for endpoint in &self.endpoints {
            for model in &endpoint.models {
                labels.push(format!("{} / {}", endpoint.name, model).into());
                refs.push((endpoint.id.clone(), model.clone()));
            }
        }
        let selected = assignment
            .as_ref()
            .and_then(|a| refs.iter().position(|r| r == a))
            .map_or(0, |ix| ix + 1);
        let notice =
            assignment
                .as_ref()
                .and_then(|(endpoint_id, model)| match self.endpoint(endpoint_id) {
                    None => Some((
                        true,
                        t("dialog.translation_api.openai.model_endpoint_removed", cx),
                    )),
                    Some(endpoint) if !endpoint.models.contains(model) => Some((
                        false,
                        t_with(
                            "dialog.translation_api.openai.model_not_selected",
                            &[
                                ("model", model.clone()),
                                ("endpoint", endpoint.name.clone()),
                            ],
                            cx,
                        ),
                    )),
                    Some(_) => None,
                });
        let select = {
            let this = this.clone();
            Select::new("translation-model", labels, selected, 384.).on_change(
                move |index, _, cx| {
                    this.update(cx, |d, cx| {
                        match index.checked_sub(1).and_then(|ix| refs.get(ix)) {
                            Some((endpoint, model)) => {
                                d.endpoint_id = endpoint.clone();
                                d.model = model.clone();
                                d.normalize_effort(endpoint, model);
                            }
                            None => {
                                d.endpoint_id.clear();
                                d.model.clear();
                                if let Some(Some((endpoint, model))) = d.default_model.clone() {
                                    d.normalize_effort(&endpoint, &model);
                                }
                            }
                        }
                        cx.notify();
                    });
                },
            )
        };
        field(
            t("dialog.translation_api.openai.model", cx),
            Some(t("dialog.translation_api.openai.model_description", cx)),
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().flex().child(select))
                .children(notice.map(|(failing, message)| {
                    div()
                        .text_size(px(text::XS))
                        .text_color(if failing {
                            p.get("destructive")
                        } else {
                            p.get("muted-foreground")
                        })
                        .child(message)
                })),
            cx,
        )
    }
}

#[cfg(test)]
mod reasoning_tests {
    use super::*;

    fn reasoning(efforts: &[&str], mandatory: bool) -> LlmModelReasoning {
        LlmModelReasoning {
            model_id: "m".into(),
            supported_efforts: efforts.iter().map(|e| e.to_string()).collect(),
            mandatory,
        }
    }

    #[test]
    fn a_mandatory_model_cannot_turn_reasoning_off() {
        let r = reasoning(&["none", "low", "high"], true);
        assert_eq!(valid_reasoning_efforts(Some(&r)), vec!["low", "high"]);
        let r = reasoning(&["none", "low"], false);
        assert_eq!(valid_reasoning_efforts(Some(&r)), vec!["none", "low"]);
        assert!(valid_reasoning_efforts(None).is_empty());
    }

    #[test]
    fn the_saved_effort_counts_only_when_the_model_offers_it() {
        let r = reasoning(&["low", "high"], false);
        assert_eq!(
            effective_reasoning_effort("low", Some(&r)).as_deref(),
            Some("low")
        );
        assert_eq!(effective_reasoning_effort("medium", Some(&r)), None);
        assert_eq!(effective_reasoning_effort("", Some(&r)), None);
        assert_eq!(effective_reasoning_effort("low", None), None);
    }

    #[test]
    fn parses_the_model_reasoning_of_an_endpoint() {
        let raw = r#"[{"id":"e","name":"OR","baseUrl":"https://openrouter.ai/api/v1/","models":["m"],
            "modelReasoning":[{"modelId":"m","supportedEfforts":["low"],"mandatory":false}]}]"#;
        let endpoints = parse_endpoints(raw);
        assert_eq!(
            endpoints[0].reasoning("m").unwrap().supported_efforts,
            ["low"]
        );
        assert!(endpoints[0].reasoning("other").is_none());
    }
}
