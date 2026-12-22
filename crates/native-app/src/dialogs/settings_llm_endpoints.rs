//! `LlmEndpointsDialog` (`src/components/hosts/tools-dialogs/`) with its
//! provider presets (`llmEndpointPresets.ts`) and the `llmEndpointsService`
//! calls: the endpoint list, and an edit view with the preset, name, base
//! URL, API key (a masked field), the detected / manual model list and the
//! detect, save and delete actions.
//!
//! Also the shared access to the assistant runtime ([`assistant_call`]):
//! one `AssistantController` per process, built on first use like
//! `AppState::assistant`, which the AI settings tab uses too.

use std::future::Future;
use std::sync::Arc;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription,
    Window,
};
use gpui_component::input::{InputEvent, InputState};
use tokio::sync::OnceCell;
use vrcx_0_assistant::{
    AssistantController, LlmEndpointDetectModelsInput, LlmEndpointDto, LlmEndpointUpsertInput,
    LlmModelReasoning,
};
use vrcx_0_native_kit::components::{
    icon, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Checkbox,
};
use vrcx_0_native_kit::forms::{field_description, field_error, label};
use vrcx_0_native_kit::i18n::{t, t_count};
use vrcx_0_native_kit::input::{secret_input_state, SecretInput, TextInput};
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::chrome::width;
use super::host;
use crate::backend::Backend;
use crate::entity::actions::toast;
use crate::revisions::{self, Topic};
use crate::session::Session;

const DIALOG: &str = "settings-llm-endpoints";

// ------------------------------------------------------ Assistant runtime

static ASSISTANT: OnceCell<Arc<AssistantController>> = OnceCell::const_new();

/// Runs `f` with the process's assistant controller on the backend runtime
/// (the `state.assistant().await?` of the `app__llm_endpoint_*` and
/// `app__assistant_*` commands).
pub async fn assistant_call<T, F, Fut>(backend: Option<Backend>, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(Arc<AssistantController>) -> Fut + Send + 'static,
    Fut: Future<Output = Result<T, String>> + Send + 'static,
{
    let Some(backend) = backend else {
        return Err("not signed in".into());
    };
    backend
        .call_async(move |host| async move {
            let controller = ASSISTANT
                .get_or_try_init(|| async {
                    AssistantController::new(host.assistant_controller_deps())
                        .await
                        .map(Arc::new)
                        .map_err(|e| e.to_string())
                })
                .await?
                .clone();
            f(controller).await
        })
        .await
        .unwrap_or_else(|| Err("runtime stopped".into()))
}

// ------------------------------------------------------------- Presets

const CUSTOM: &str = "custom";
const DEFAULT_PROVIDER: &str = "openai";

/// `LLM_ENDPOINT_PROVIDER_PRESETS`: id, name, label key (or the plain
/// label) and base URL.
const PRESETS: [(&str, &str, Option<&str>, &str, &str); 6] = [
    (
        "openai",
        "OpenAI",
        None,
        "OpenAI",
        "https://api.openai.com/v1",
    ),
    (
        "openrouter",
        "OpenRouter",
        None,
        "OpenRouter",
        "https://openrouter.ai/api/v1",
    ),
    (
        "gemini",
        "Google Gemini",
        None,
        "Google Gemini",
        "https://generativelanguage.googleapis.com/v1beta/openai",
    ),
    (
        "deepseek",
        "DeepSeek",
        None,
        "DeepSeek",
        "https://api.deepseek.com",
    ),
    ("xai", "xAI", None, "xAI (Grok)", "https://api.x.ai/v1"),
    (
        "siliconflow",
        "SiliconFlow",
        Some("view.tools.llm_endpoints.presets.siliconflow"),
        "SiliconFlow",
        "https://api.siliconflow.cn/v1",
    ),
];

/// `normalizeLlmEndpointPresetBaseUrl`.
fn normalize_base_url(raw: &str) -> String {
    let mut value = raw.trim().trim_end_matches('/').to_string();
    const SUFFIX: &str = "/chat/completions";
    if value.len() >= SUFFIX.len()
        && value.is_char_boundary(value.len() - SUFFIX.len())
        && value[value.len() - SUFFIX.len()..].eq_ignore_ascii_case(SUFFIX)
    {
        value.truncate(value.len() - SUFFIX.len());
    }
    value.trim_end_matches('/').to_string()
}

/// `findLlmEndpointProviderId`.
fn find_provider(base_url: &str, name: &str) -> &'static str {
    let base = normalize_base_url(base_url);
    PRESETS
        .iter()
        .find(|p| p.1 == name.trim() && normalize_base_url(p.4) == base)
        .map(|p| p.0)
        .unwrap_or(CUSTOM)
}

/// `isValidBaseUrl`: an http(s) address with a host.
fn is_valid_base_url(value: &str) -> bool {
    let value = value.trim();
    let lower = value.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"));
    rest.is_some_and(|r| {
        !r.is_empty() && !r.starts_with('/') && !r.chars().any(char::is_whitespace)
    })
}

/// `mergeModels`: trimmed, non-empty, sorted, unique.
fn merge_models(lists: &[&[String]]) -> Vec<String> {
    let mut models: Vec<String> = lists
        .iter()
        .flat_map(|l| l.iter())
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .collect();
    models.sort();
    models.dedup();
    models
}

/// `parseModelIds`.
fn parse_model_ids(value: &str) -> Vec<String> {
    let parts: Vec<String> = value.split([',', '\n']).map(|s| s.to_string()).collect();
    merge_models(&[&parts])
}

/// `formatModelSummary`.
fn model_summary(models: &[String]) -> String {
    if models.len() <= 3 {
        models.join(", ")
    } else {
        format!("{} +{}", models[..3].join(", "), models.len() - 3)
    }
}

fn non_empty(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

// -------------------------------------------------------------- Dialog

/// What the edit view is editing besides its text fields.
#[derive(Default)]
struct Draft {
    id: Option<String>,
    saved_base_url: Option<String>,
    clear_key: bool,
    models: Vec<String>,
    reasoning: Option<Vec<LlmModelReasoning>>,
}

/// `sameDetectionTarget`'s fields.
#[derive(Clone, PartialEq)]
struct Target {
    id: Option<String>,
    base_url: String,
    api_key: String,
    clear_key: bool,
}

pub struct EndpointsDialog {
    session: Entity<Session>,
    endpoints: Vec<LlmEndpointDto>,
    /// Pending backend operations (the store's `loading`).
    pending: u32,
    editing: bool,
    draft: Draft,
    name: Entity<InputState>,
    base_url: Entity<InputState>,
    api_key: Entity<InputState>,
    search: Entity<InputState>,
    manual: Entity<InputState>,
    /// The base URL as of the last edit, to tell a changed target.
    seen_base_url: String,
    /// `catalog`: the models detected or added for a target.
    catalog: Option<(Target, Vec<String>)>,
    saving: bool,
    /// `detectionRevision`.
    revision: u64,
    _subscriptions: Vec<Subscription>,
}

fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    width(640., viewport)
}

/// Opens the manager (`openLlmEndpointsManager`). `on_close` runs when it
/// closes, after the endpoints may have changed.
pub fn open(
    session: &Entity<Session>,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let dialog = cx.new(|cx| EndpointsDialog::new(session.clone(), window, cx));
    dialog.update(cx, |d, cx| d.load(window, cx));
    let mut spec = host::DialogSpec::popover(dialog_width);
    spec.on_close = Some(Box::new(on_close));
    host::open(DIALOG, dialog, spec, window, cx);
}

fn error_text(error: String, fallback: SharedString) -> SharedString {
    if error.trim().is_empty() {
        fallback
    } else {
        error.into()
    }
}

/// Re-renders the dialog when `input` changes.
fn notify_on_change(
    input: &Entity<InputState>,
    window: &mut Window,
    cx: &mut Context<EndpointsDialog>,
) -> Subscription {
    cx.subscribe_in(input, window, |_, _, event: &InputEvent, _, cx| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    })
}

impl EndpointsDialog {
    fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = vrcx_0_native_kit::input::input_state("", "", window, cx);
        let base_url =
            vrcx_0_native_kit::input::input_state("https://api.openai.com/v1", "", window, cx);
        let api_key = secret_input_state("sk-...", "", window, cx);
        let search = vrcx_0_native_kit::input::input_state("", "", window, cx);
        let manual = vrcx_0_native_kit::input::input_state("", "", window, cx);
        let subscriptions = vec![
            // `applyLlmEndpointBaseUrl`: a changed target drops the key and
            // the detected reasoning.
            cx.subscribe_in(
                &base_url,
                window,
                |this, input, event: &InputEvent, window, cx| {
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }
                    let new = input.read(cx).value().to_string();
                    if normalize_base_url(&this.seen_base_url) != normalize_base_url(&new) {
                        this.api_key.update(cx, |i, cx| i.set_value("", window, cx));
                        this.draft.clear_key = false;
                    }
                    this.draft.reasoning = None;
                    this.seen_base_url = new;
                    cx.notify();
                },
            ),
            notify_on_change(&name, window, cx),
            notify_on_change(&api_key, window, cx),
            notify_on_change(&search, window, cx),
            // The manual field: Enter adds the typed ids.
            cx.subscribe_in(
                &manual,
                window,
                |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } if !input.read(cx).is_composing() => {
                        this.add_manual_models(window, cx)
                    }
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            ),
        ];
        Self {
            session,
            endpoints: Vec::new(),
            pending: 0,
            editing: false,
            draft: Draft::default(),
            name,
            base_url,
            api_key,
            search,
            manual,
            seen_base_url: String::new(),
            catalog: None,
            saving: false,
            revision: 0,
            _subscriptions: subscriptions,
        }
    }

    fn backend(&self, cx: &App) -> Option<Backend> {
        self.session.read(cx).backend.clone()
    }

    fn target(&self, cx: &App) -> Target {
        Target {
            id: self.draft.id.clone(),
            base_url: self.base_url.read(cx).value().trim().to_string(),
            api_key: self.api_key.read(cx).value().trim().to_string(),
            clear_key: self.draft.clear_key,
        }
    }

    /// `loadLlmEndpoints`.
    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending += 1;
        let backend = self.backend(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = assistant_call(backend, |a| async move {
                a.endpoint_list().map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.pending = this.pending.saturating_sub(1);
                match result {
                    Ok(list) => this.endpoints = list,
                    Err(error) => {
                        let message =
                            error_text(error, t("view.tools.llm_endpoints.load_failed", cx));
                        toast(ToastKind::Error, message, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_text(
        input: &Entity<InputState>,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        input.update(cx, |i, cx| i.set_value(value.to_string(), window, cx));
    }

    fn reset_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Self::set_text(&self.search, "", window, cx);
        Self::set_text(&self.manual, "", window, cx);
    }

    /// `applyLlmEndpointProviderPreset`.
    fn apply_preset(&mut self, provider: &str, window: &mut Window, cx: &mut Context<Self>) {
        match PRESETS.iter().find(|p| p.0 == provider) {
            None => {
                self.seen_base_url = String::new();
                Self::set_text(&self.name, "", window, cx);
                Self::set_text(&self.base_url, "", window, cx);
                Self::set_text(&self.api_key, "", window, cx);
                self.draft.clear_key = false;
            }
            Some(preset) => {
                let changed = normalize_base_url(&self.base_url.read(cx).value())
                    != normalize_base_url(preset.4);
                self.seen_base_url = preset.4.to_string();
                Self::set_text(&self.name, preset.1, window, cx);
                Self::set_text(&self.base_url, preset.4, window, cx);
                if changed {
                    Self::set_text(&self.api_key, "", window, cx);
                    self.draft.clear_key = false;
                }
            }
        }
        self.draft.models.clear();
        self.draft.reasoning = None;
        self.catalog = None;
        self.reset_search(window, cx);
        cx.notify();
    }

    /// `openAddView`.
    fn open_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.revision += 1;
        self.draft = Draft::default();
        Self::set_text(&self.base_url, "", window, cx);
        self.seen_base_url = String::new();
        self.apply_preset(DEFAULT_PROVIDER, window, cx);
        self.editing = true;
        cx.notify();
    }

    /// `openEditView`.
    fn open_edit(
        &mut self,
        endpoint: &LlmEndpointDto,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.revision += 1;
        self.draft = Draft {
            id: Some(endpoint.id.clone()),
            saved_base_url: Some(endpoint.base_url.clone()),
            clear_key: false,
            models: endpoint.models.clone(),
            reasoning: None,
        };
        self.seen_base_url = endpoint.base_url.clone();
        Self::set_text(&self.name, &endpoint.name, window, cx);
        Self::set_text(&self.base_url, &endpoint.base_url, window, cx);
        Self::set_text(&self.api_key, &endpoint.api_key, window, cx);
        self.reset_search(window, cx);
        self.editing = true;
        cx.notify();
        self.catalog = Some((self.target(cx), endpoint.models.clone()));
    }

    /// `closeEditView`.
    fn close_edit(&mut self, cx: &mut Context<Self>) {
        self.revision += 1;
        self.editing = false;
        cx.notify();
    }

    /// `modelOptions`: the catalog for the current target plus the selection.
    fn model_options(&self, cx: &App) -> Vec<String> {
        let target = self.target(cx);
        let catalog: &[String] = match &self.catalog {
            Some((t, models)) if *t == target => models,
            _ => &[],
        };
        merge_models(&[catalog, &self.draft.models])
    }

    fn visible_models(&self, cx: &App) -> Vec<String> {
        let q = self.search.read(cx).value().trim().to_lowercase();
        self.model_options(cx)
            .into_iter()
            .filter(|m| m.to_lowercase().contains(&q))
            .collect()
    }

    /// Pins the catalog to the current target (`setCatalog({ target: draft,
    /// models: modelOptions })`).
    fn pin_catalog(&mut self, models: Vec<String>, cx: &App) {
        self.catalog = Some((self.target(cx), models));
    }

    fn set_model(&mut self, model: &str, checked: bool, cx: &mut Context<Self>) {
        let options = self.model_options(cx);
        self.pin_catalog(options, cx);
        if checked {
            self.draft.models = merge_models(&[&self.draft.models, &[model.to_string()]]);
        } else {
            self.draft.models.retain(|m| m != model);
        }
        cx.notify();
    }

    fn remove_model(&mut self, model: &str, cx: &mut Context<Self>) {
        let options: Vec<String> = self
            .model_options(cx)
            .into_iter()
            .filter(|m| m != model)
            .collect();
        self.pin_catalog(options, cx);
        self.draft.models.retain(|m| m != model);
        cx.notify();
    }

    /// `addManualModels`.
    fn add_manual_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let models = parse_model_ids(&self.manual.read(cx).value());
        if models.is_empty() {
            return;
        }
        let options = merge_models(&[&self.model_options(cx), &models]);
        self.pin_catalog(options, cx);
        self.draft.models = merge_models(&[&self.draft.models, &models]);
        Self::set_text(&self.manual, "", window, cx);
        Self::set_text(&self.search, "", window, cx);
        cx.notify();
    }

    /// `shouldUseSavedLlmEndpointForDetect`.
    fn use_saved_for_detect(&self, target: &Target) -> bool {
        let Some(saved) = &self.draft.saved_base_url else {
            return false;
        };
        self.draft.id.is_some()
            && !saved.is_empty()
            && target.api_key.is_empty()
            && !target.clear_key
            && normalize_base_url(&target.base_url) == normalize_base_url(saved)
    }

    /// `detectForDraft`.
    fn detect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.revision += 1;
        let revision = self.revision;
        let target = self.target(cx);
        let saved = self.use_saved_for_detect(&target);
        let input = LlmEndpointDetectModelsInput {
            id: if saved { target.id.clone() } else { None },
            base_url: if saved {
                None
            } else {
                non_empty(&target.base_url)
            },
            api_key: if saved {
                None
            } else {
                non_empty(&target.api_key)
            },
            persist: Some(false),
        };
        self.pending += 1;
        let backend = self.backend(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = assistant_call(backend, move |a| async move {
                a.endpoint_detect_models(input)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.pending = this.pending.saturating_sub(1);
                cx.notify();
                if revision != this.revision || this.target(cx) != target {
                    return;
                }
                match result {
                    Ok(found) => {
                        let models = merge_models(&[&found.models, &this.draft.models]);
                        this.catalog = Some((target, models));
                        this.draft.reasoning = Some(found.model_reasoning);
                        let count = found.models.len();
                        let title = if count > 0 {
                            t_count(
                                "view.tools.llm_endpoints.models_detected",
                                count as i64,
                                &[("count", count.to_string())],
                                cx,
                            )
                        } else {
                            t("view.tools.llm_endpoints.no_models_detected", cx)
                        };
                        toast(ToastKind::Success, title, cx);
                    }
                    Err(error) => {
                        let message =
                            error_text(error, t("view.tools.llm_endpoints.detect_failed", cx));
                        toast(ToastKind::Error, message, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// `saveDraft`.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let models = merge_models(&[
            &self.draft.models,
            &parse_model_ids(&self.manual.read(cx).value()),
        ]);
        let api_key = self.api_key.read(cx).value().trim().to_string();
        // `endpointApiKeyInput`.
        let api_key = if self.draft.id.is_none() {
            Some(api_key)
        } else if self.draft.clear_key {
            Some(String::new())
        } else {
            non_empty(&api_key)
        };
        let input = LlmEndpointUpsertInput {
            id: self.draft.id.clone(),
            name: self.name.read(cx).value().trim().to_string(),
            base_url: self.base_url.read(cx).value().trim().to_string(),
            api_key,
            models: models.clone(),
            model_reasoning: self.draft.reasoning.clone(),
        };
        self.saving = true;
        self.pending += 1;
        let backend = self.backend(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = assistant_call(backend, move |a| async move {
                a.endpoint_upsert(input).map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.pending = this.pending.saturating_sub(1);
                this.saving = false;
                match result {
                    Ok(saved) => {
                        match this.endpoints.iter_mut().find(|e| e.id == saved.id) {
                            Some(slot) => *slot = saved,
                            None => this.endpoints.push(saved),
                        }
                        let usable = !models.is_empty();
                        revisions::bump(Topic::LlmEndpoints, cx);
                        revisions::bump(Topic::ToolsStatus, cx);
                        toast(
                            if usable {
                                ToastKind::Success
                            } else {
                                ToastKind::Warning
                            },
                            t(
                                if usable {
                                    "view.tools.llm_endpoints.saved"
                                } else {
                                    "view.tools.llm_endpoints.saved_unusable"
                                },
                                cx,
                            ),
                            cx,
                        );
                        this.close_edit(cx);
                    }
                    Err(error) => {
                        let message =
                            error_text(error, t("view.tools.llm_endpoints.save_failed", cx));
                        toast(ToastKind::Error, message, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `deleteEndpointWithFeedback`.
    fn delete(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.pending += 1;
        let backend = self.backend(cx);
        let target = id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = assistant_call(backend, move |a| async move {
                a.endpoint_delete(&target).map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.pending = this.pending.saturating_sub(1);
                match result {
                    Ok(()) => {
                        this.endpoints.retain(|e| e.id != id);
                        revisions::bump(Topic::LlmEndpoints, cx);
                        revisions::bump(Topic::ToolsStatus, cx);
                        toast(
                            ToastKind::Success,
                            t("view.tools.llm_endpoints.deleted", cx),
                            cx,
                        );
                    }
                    Err(error) => {
                        let message =
                            error_text(error, t("view.tools.llm_endpoints.delete_failed", cx));
                        toast(ToastKind::Error, message, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Views

    fn list_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity().downgrade();
        let loading = self.pending > 0;
        let add_label = t("view.tools.llm_endpoints.add", cx);
        let add_button = |id: &'static str, primary: bool, this: gpui::WeakEntity<Self>| {
            Button::new(id, add_label.clone())
                .size(ButtonSize::Sm)
                .variant(if primary {
                    ButtonVariant::Default
                } else {
                    ButtonVariant::Outline
                })
                .icon("plus")
                .on_click(move |_, window, cx| {
                    let _ = this.update(cx, |d, cx| d.open_add(window, cx));
                })
        };
        if self.endpoints.is_empty() {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .py(px(32.))
                .rounded(radius_md())
                .border_1()
                .border_dashed()
                .border_color(p.get("border"))
                .child(
                    div()
                        .text_size(px(text::SM))
                        .text_color(p.get("muted-foreground"))
                        .child(t("view.tools.llm_endpoints.empty_description", cx)),
                )
                .child(add_button("llm-ep-add-empty", true, this))
                .into_any_element();
        }
        let rows =
            self.endpoints.iter().enumerate().map(|(ix, endpoint)| {
                let unusable = endpoint.models.is_empty();
                let (edit, detect, delete) = (this.clone(), this.clone(), this.clone());
                let (edit_target, detect_target, delete_id) =
                    (endpoint.clone(), endpoint.clone(), endpoint.id.clone());
                let detect_again = this.clone();
                let detect_again_target = endpoint.clone();
                let action = |id: &'static str, name: &'static str, key: &str, cx: &App| {
                    Button::new((id, ix), "")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::IconXsMd)
                        .icon(name)
                        .title(t(key, cx))
                        .disabled(loading)
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(radius_md())
                    .border_1()
                    .border_color(if unusable {
                        p.alpha("destructive", 40.)
                    } else {
                        p.get("border")
                    })
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .truncate()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_size(px(text::SM))
                                                    .child(endpoint.name.clone()),
                                            )
                                            .child(
                                                Badge::new(t(
                                                    if endpoint.has_key {
                                                        "view.tools.llm_endpoints.key_saved"
                                                    } else {
                                                        "view.tools.llm_endpoints.key_empty"
                                                    },
                                                    cx,
                                                ))
                                                .variant(if endpoint.has_key {
                                                    BadgeVariant::Secondary
                                                } else {
                                                    BadgeVariant::Outline
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(text::XS))
                                            .text_color(p.get("muted-foreground"))
                                            .child(endpoint.base_url.clone()),
                                    )
                                    .children((!unusable).then(|| {
                                        div()
                                            .truncate()
                                            .text_size(px(text::XS))
                                            .text_color(p.get("muted-foreground"))
                                            .child(model_summary(&endpoint.models))
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .gap(px(4.))
                                    .child(
                                        action(
                                            "llm-ep-detect",
                                            "refresh-cw",
                                            "view.tools.llm_endpoints.detect_models",
                                            cx,
                                        )
                                        .on_click(
                                            move |_, window, cx| {
                                                let endpoint = detect_target.clone();
                                                let _ = detect.update(cx, |d, cx| {
                                                    d.open_edit(&endpoint, window, cx);
                                                    d.detect(window, cx);
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        action(
                                            "llm-ep-edit",
                                            "square-pen",
                                            "view.tools.llm_endpoints.edit",
                                            cx,
                                        )
                                        .on_click(
                                            move |_, window, cx| {
                                                let endpoint = edit_target.clone();
                                                let _ = edit.update(cx, |d, cx| {
                                                    d.open_edit(&endpoint, window, cx)
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        action(
                                            "llm-ep-delete",
                                            "trash-2",
                                            "view.tools.llm_endpoints.delete",
                                            cx,
                                        )
                                        .on_click(
                                            move |_, window, cx| {
                                                let id = delete_id.clone();
                                                let _ = delete
                                                    .update(cx, |d, cx| d.delete(id, window, cx));
                                            },
                                        ),
                                    ),
                            ),
                    )
                    .children(unusable.then(|| {
                        let destructive = p.get("destructive");
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(text::XS))
                            .text_color(destructive)
                            .child(icon("triangle-alert", 14., destructive))
                            .child(t("view.tools.llm_endpoints.unusable", cx))
                            .child(
                                Button::new(
                                    ("llm-ep-detect-inline", ix),
                                    t("view.tools.llm_endpoints.detect_models", cx),
                                )
                                .variant(ButtonVariant::Outline)
                                .size(ButtonSize::Xs)
                                .disabled(loading)
                                .on_click(move |_, window, cx| {
                                    let endpoint = detect_again_target.clone();
                                    let _ = detect_again.update(cx, |d, cx| {
                                        d.open_edit(&endpoint, window, cx);
                                        d.detect(window, cx);
                                    });
                                }),
                            )
                    }))
            });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(rows)
            .child(div().flex().child(add_button("llm-ep-add", false, this)))
            .into_any_element()
    }

    fn edit_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity().downgrade();
        let loading = self.pending > 0;
        let base_url = self.base_url.read(cx).value().to_string();
        let name = self.name.read(cx).value().to_string();
        let base_valid = is_valid_base_url(&base_url);
        let provider = find_provider(&base_url, &name);

        // Preset select: custom first, then the presets.
        let mut ids = vec![CUSTOM];
        let mut labels: Vec<SharedString> = vec![t("view.tools.llm_endpoints.preset_custom", cx)];
        for preset in PRESETS {
            ids.push(preset.0);
            labels.push(match preset.2 {
                Some(key) => t(key, cx),
                None => preset.3.into(),
            });
        }
        let selected = ids.iter().position(|i| *i == provider).unwrap_or(0);
        let preset_select = {
            let this = this.clone();
            Select::new("llm-endpoint-preset", labels, selected, 608.).on_change(
                move |index, window, cx| {
                    if let Some(id) = ids.get(index).copied() {
                        let _ = this.update(cx, |d, cx| d.apply_preset(id, window, cx));
                    }
                },
            )
        };

        let field = |title: SharedString, body: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(label(title, cx))
                .child(body)
        };

        // Models.
        let options = self.model_options(cx);
        let visible = self.visible_models(cx);
        let model_rows = visible.iter().enumerate().map(|(ix, model)| {
            let checked = self.draft.models.contains(model);
            let (toggle, remove) = (this.clone(), this.clone());
            let (toggle_model, remove_model) = (model.clone(), model.clone());
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .pr(px(4.))
                .rounded(px(4.))
                .hover(|s| s.bg(p.alpha("muted", 50.)))
                .child(
                    div()
                        .id(("llm-model-row", ix))
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(12.))
                        .min_h(px(36.))
                        .px(px(8.))
                        .cursor_pointer()
                        .text_size(px(text::SM))
                        .on_click(move |_, _, cx| {
                            let model = toggle_model.clone();
                            let _ = toggle.update(cx, |d, cx| {
                                let now = d.draft.models.contains(&model);
                                d.set_model(&model, !now, cx);
                            });
                        })
                        .child(Checkbox::new(("llm-model-check", ix), checked))
                        .child(div().min_w_0().child(model.clone())),
                )
                .child(
                    Button::new(("llm-model-remove", ix), "")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::IconXsMd)
                        .icon("trash-2")
                        .on_click(move |_, _, cx| {
                            let model = remove_model.clone();
                            let _ = remove.update(cx, |d, cx| d.remove_model(&model, cx));
                        }),
                )
        });
        let list_body: AnyElement = if visible.is_empty() {
            div()
                .px(px(8.))
                .py(px(20.))
                .text_size(px(text::SM))
                .text_color(p.get("muted-foreground"))
                .flex()
                .justify_center()
                .child(t(
                    if options.is_empty() {
                        "view.tools.llm_endpoints.models_empty"
                    } else {
                        "view.tools.llm_endpoints.models_no_matches"
                    },
                    cx,
                ))
                .into_any_element()
        } else {
            ScrollArea::new("llm-endpoint-models")
                .max_h(px(224.))
                .children(model_rows)
                .into_any_element()
        };
        let manual_ids = parse_model_ids(&self.manual.read(cx).value());
        let selected_count = self.draft.models.len();

        let (clear_this, detect_this, select_visible, clear_all, add_manual, cancel, save) = (
            this.clone(),
            this.clone(),
            this.clone(),
            this.clone(),
            this.clone(),
            this.clone(),
            this.clone(),
        );
        let visible_for_select = visible.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(field(
                t("view.tools.llm_endpoints.preset", cx),
                preset_select.into_any_element(),
            ))
            .child(field(
                t("view.tools.llm_endpoints.name", cx),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(TextInput::new(&self.name))
                    .child(field_description(
                        t("view.tools.llm_endpoints.name_description", cx),
                        cx,
                    ))
                    .into_any_element(),
            ))
            .child(field(
                t("view.tools.llm_endpoints.base_url", cx),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        TextInput::new(&self.base_url)
                            .invalid(!base_url.trim().is_empty() && !base_valid),
                    )
                    .children((!base_url.is_empty() && !base_valid).then(|| {
                        field_error(t("view.tools.llm_endpoints.base_url_invalid", cx), cx)
                    }))
                    .into_any_element(),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(label(t("view.tools.llm_endpoints.api_key", cx), cx))
                            .children(self.draft.id.is_some().then(|| {
                                Button::new(
                                    "llm-endpoint-clear-key",
                                    t("view.tools.llm_endpoints.clear_key", cx),
                                )
                                .size(ButtonSize::Sm)
                                .variant(if self.draft.clear_key {
                                    ButtonVariant::Secondary
                                } else {
                                    ButtonVariant::Outline
                                })
                                .on_click(move |_, _, cx| {
                                    let _ = clear_this.update(cx, |d, cx| {
                                        d.draft.clear_key = !d.draft.clear_key;
                                        cx.notify();
                                    });
                                })
                            })),
                    )
                    .child(
                        SecretInput::new("llm-endpoint-api-key", &self.api_key)
                            .disabled(self.draft.clear_key),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(text::SM))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(t("view.tools.llm_endpoints.models", cx)),
                            )
                            .child(
                                Button::new(
                                    "llm-endpoint-detect",
                                    t("view.tools.llm_endpoints.detect_models", cx),
                                )
                                .variant(ButtonVariant::Outline)
                                .size(ButtonSize::Sm)
                                .icon("refresh-cw")
                                .disabled(loading || !base_valid)
                                .on_click(move |_, window, cx| {
                                    let _ = detect_this.update(cx, |d, cx| d.detect(window, cx));
                                }),
                            ),
                    )
                    .child(field_description(
                        t("view.tools.llm_endpoints.models_description", cx),
                        cx,
                    ))
                    .child(label(t("view.tools.llm_endpoints.models_search", cx), cx))
                    .child(TextInput::new(&self.search))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .text_size(px(text::XS))
                            .child(div().text_color(p.get("muted-foreground")).child(t_count(
                                "view.tools.llm_endpoints.models_selected",
                                selected_count as i64,
                                &[("count", selected_count.to_string())],
                                cx,
                            )))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(4.))
                                    .child(
                                        Button::new(
                                            "llm-models-select-visible",
                                            t("view.tools.llm_endpoints.models_select_visible", cx),
                                        )
                                        .variant(ButtonVariant::Ghost)
                                        .size(ButtonSize::Sm)
                                        .disabled(visible.is_empty())
                                        .on_click(
                                            move |_, _, cx| {
                                                let visible = visible_for_select.clone();
                                                let _ = select_visible.update(cx, |d, cx| {
                                                    d.draft.models =
                                                        merge_models(&[&d.draft.models, &visible]);
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        Button::new(
                                            "llm-models-clear",
                                            t("view.tools.llm_endpoints.models_clear", cx),
                                        )
                                        .variant(ButtonVariant::Ghost)
                                        .size(ButtonSize::Sm)
                                        .disabled(self.draft.models.is_empty())
                                        .on_click(
                                            move |_, _, cx| {
                                                let _ = clear_all.update(cx, |d, cx| {
                                                    let options = d.model_options(cx);
                                                    d.pin_catalog(options, cx);
                                                    d.draft.models.clear();
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .min_h(px(96.))
                            .p(px(4.))
                            .rounded(radius_md())
                            .border_1()
                            .border_color(p.get("border"))
                            .child(list_body),
                    )
                    .child(label(t("view.tools.llm_endpoints.models_manual", cx), cx))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(div().flex_1().child(TextInput::new(&self.manual)))
                            .child(
                                Button::new(
                                    "llm-models-add",
                                    t("view.tools.llm_endpoints.models_add", cx),
                                )
                                .variant(ButtonVariant::Outline)
                                .icon("plus")
                                .disabled(manual_ids.is_empty())
                                .on_click(move |_, window, cx| {
                                    let _ = add_manual
                                        .update(cx, |d, cx| d.add_manual_models(window, cx));
                                }),
                            ),
                    )
                    .child(field_description(
                        t("view.tools.llm_endpoints.models_manual_hint", cx),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("llm-endpoint-cancel", t("common.actions.cancel", cx))
                            .variant(ButtonVariant::Outline)
                            .on_click(move |_, _, cx| {
                                let _ = cancel.update(cx, |d, cx| d.close_edit(cx));
                            }),
                    )
                    .child(
                        Button::new("llm-endpoint-save", t("common.actions.save", cx))
                            .disabled(loading || self.saving || !base_valid)
                            .on_click(move |_, window, cx| {
                                let _ = save.update(cx, |d, cx| d.save(window, cx));
                            }),
                    ),
            )
            .into_any_element()
    }
}

impl Render for EndpointsDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = if !self.editing {
            t("view.tools.llm_endpoints.title", cx)
        } else if self.draft.id.is_some() {
            t("view.tools.llm_endpoints.edit", cx)
        } else {
            t("view.tools.llm_endpoints.add", cx)
        };
        let body = if self.editing {
            self.edit_view(cx)
        } else {
            self.list_view(cx)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .children((!self.editing).then(|| {
                        field_description(t("view.tools.llm_endpoints.description", cx), cx)
                    })),
            )
            .child(body)
    }
}
