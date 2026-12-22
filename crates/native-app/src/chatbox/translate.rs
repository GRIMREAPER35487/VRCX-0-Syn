//! `appTranslationTranslate` as the composer calls it: the standard
//! providers through the runtime, an LLM endpoint through the assistant
//! (`AppState::translate` / `complete_translation`).

use serde_json::{json, Value};
use vrcx_0_application::discovery::{OpenAiTranslationRequest, TranslationDispatch};
use vrcx_0_assistant::LlmTranslateInput;
use vrcx_0_contracts::TranslationProvider;

use crate::backend::Backend;
use crate::dialogs::settings_llm_endpoints::assistant_call;

/// `TranslationResult`: the text, whether an LLM produced it and the source
/// language a standard provider detected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Translated {
    pub text: String,
    pub openai: bool,
    pub detected: Option<String>,
}

/// What the runtime's first step answers: a finished translation, or the
/// request for the assistant.
enum Step {
    Done(Translated),
    OpenAi(OpenAiTranslationRequest),
}

/// The `{maxChars}` shorten prompt (`SHORTEN_PROMPT`), `{targetLang}`
/// left for the translator to fill in.
pub fn shorten_prompt(max_chars: u32) -> String {
    "You are a translation assistant for a VRChat chatbox. Translate the user message into {targetLang} in at most {maxChars} characters, shortening the wording while keeping the meaning. Only return the translated text."
        .replace("{maxChars}", &max_chars.to_string())
}

/// `commands.appTranslationTranslate({ text, targetLanguage, overrides })`;
/// `prompt` is the override's only field the composer sets.
pub async fn translate(
    backend: Backend,
    text: String,
    target_language: String,
    prompt: Option<String>,
) -> Result<Translated, String> {
    let overrides = prompt.map_or(Value::Null, |prompt| json!({ "prompt": prompt }));
    let input = json!({
        "text": text,
        "targetLanguage": target_language,
        "overrides": overrides,
    });
    let step = backend
        .call_async(move |h| async move {
            let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
            match h
                .translate_dispatch(input)
                .await
                .map_err(|e| e.to_string())?
            {
                TranslationDispatch::Completed(result) => Ok(Step::Done(Translated {
                    text: result.text,
                    openai: result.provider == TranslationProvider::OpenAi,
                    detected: result.detected_source_language,
                })),
                TranslationDispatch::OpenAi(request) => Ok(Step::OpenAi(request)),
            }
        })
        .await
        .unwrap_or_else(|| Err("runtime stopped".to_string()))?;
    let request = match step {
        Step::Done(done) => return Ok(done),
        Step::OpenAi(request) => request,
    };
    let text = assistant_call(Some(backend), move |assistant| async move {
        let (mut endpoint_id, mut model) = (request.endpoint_id, request.model);
        if endpoint_id.is_empty() || model.is_empty() {
            let selection = assistant
                .runtime_status()
                .map_err(|e| e.to_string())?
                .last_selection;
            let chosen = selection
                .endpoint_id
                .zip(selection.model)
                .filter(|(e, m)| !e.trim().is_empty() && !m.trim().is_empty());
            let Some((e, m)) = chosen else {
                return Err("Translation endpoint/model missing.".to_string());
            };
            (endpoint_id, model) = (e, m);
        }
        assistant
            .translate(LlmTranslateInput {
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
    Ok(Translated {
        text,
        openai: true,
        detected: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shorten_prompt_carries_the_limit() {
        let prompt = shorten_prompt(144);
        assert!(prompt.contains("at most 144 characters"));
        assert!(prompt.contains("{targetLang}"));
        assert!(!prompt.contains("{maxChars}"));
    }
}
