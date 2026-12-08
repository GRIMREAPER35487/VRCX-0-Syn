//! Text pieces: `TimestampText` (a short date with the long one in an
//! intent tooltip) and `TranslatableText` (`useTextTranslation`,
//! `TranslationAction`, `TranslationMeta`).

use std::collections::HashMap;

use gpui::{div, prelude::*, AnyElement, App, Context, ElementId, Entity, SharedString, Window};
use vrcx_0_application::discovery::{TranslationDispatch, TranslationTranslateInput};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{format_date_filter, DateFilter, DatePrefs, DateValue};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::{Side, Tooltip};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use crate::session::Session;

// ------------------------------------------------------------ Timestamp

/// The date preferences (`useDateFormatPreferenceKey`): `dtIsoFormat`,
/// `dtHour12`.
pub fn date_prefs(session: &Session) -> DatePrefs {
    DatePrefs {
        iso: session.pref_bool("dtIsoFormat", false),
        hour12: session.pref_bool("dtHour12", false),
        ..DatePrefs::new("en")
    }
}

/// `TimestampText`: `value` as `format` (short by default), the long date in
/// an intent tooltip. `-` (or `empty_text`) without a tooltip when empty.
#[derive(IntoElement)]
pub struct TimestampText {
    id: ElementId,
    value: TimestampValue,
    format: DateFilter,
    tooltip: bool,
    side: Side,
    empty_text: Option<SharedString>,
}

enum TimestampValue {
    Millis(f64),
    Text(String),
}

fn value(v: &TimestampValue) -> DateValue<'_> {
    match v {
        TimestampValue::Millis(ms) => DateValue::Millis(*ms),
        TimestampValue::Text(s) => DateValue::Text(s.as_str()),
    }
}

impl TimestampText {
    pub fn new(id: impl Into<ElementId>, value: impl Into<String>) -> Self {
        Self::with(id, TimestampValue::Text(value.into()))
    }
    pub fn millis(id: impl Into<ElementId>, ms: f64) -> Self {
        Self::with(id, TimestampValue::Millis(ms))
    }
    fn with(id: impl Into<ElementId>, value: TimestampValue) -> Self {
        Self {
            id: id.into(),
            value,
            format: DateFilter::Short,
            tooltip: true,
            side: Side::Top,
            empty_text: None,
        }
    }
    pub fn format(mut self, format: DateFilter) -> Self {
        self.format = format;
        self
    }
    pub fn tooltip(mut self, tooltip: bool) -> Self {
        self.tooltip = tooltip;
        self
    }
    pub fn tooltip_side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }
    pub fn empty_text(mut self, text: impl Into<SharedString>) -> Self {
        self.empty_text = Some(text.into());
        self
    }
}

impl RenderOnce for TimestampText {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let prefs = cx
            .try_global::<super::AppSession>()
            .map(|s| date_prefs(s.0.read(cx)))
            .unwrap_or_else(|| DatePrefs::new("en"));
        let formatted = format_date_filter(value(&self.value), self.format, &prefs);
        let empty = formatted == "-";
        let shown: SharedString = match (&self.empty_text, empty) {
            (Some(text), true) => text.clone(),
            _ => formatted.into(),
        };
        if !self.tooltip || empty {
            return div().child(shown).into_any_element();
        }
        let long = format_date_filter(value(&self.value), DateFilter::Long, &prefs);
        Tooltip::new(self.id, div().child(shown), long)
            .side(self.side)
            .intent()
            .into_any_element()
    }
}

// ------------------------------------------------------------ Translation

/// `TranslationStatus`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Loading,
    Translated,
    Error,
}

/// `TranslationErrorKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Generic,
    Network,
    Unsupported,
}

impl ErrorKind {
    /// `translationErrorI18nKey`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Network => "translation.error_network",
            Self::Unsupported => "translation.error_unsupported",
            Self::Generic => "translation.error_generic",
        }
    }
}

/// `classifyError`.
pub fn classify_error(message: &str) -> ErrorKind {
    let lower = message.to_lowercase();
    if ["disabled", "unsupported", "missing", "key configured"]
        .iter()
        .any(|w| lower.contains(w))
    {
        ErrorKind::Unsupported
    } else if ["network", "fetch"].iter().any(|w| lower.contains(w)) {
        ErrorKind::Network
    } else {
        ErrorKind::Generic
    }
}

/// `computeCanTranslate`: two characters or more, one a letter or digit.
pub fn can_translate(source: &str) -> bool {
    let trimmed = source.trim();
    trimmed.chars().count() >= 2 && trimmed.chars().any(char::is_alphanumeric)
}

/// `getLanguageName`: the language's own name without the `(code)`.
pub fn language_name(code: &str) -> String {
    match code {
        "cs" => "Čeština",
        "de" => "Deutsch",
        "en" => "English",
        "es" => "Español",
        "fr" => "Français",
        "ja" => "日本語",
        "ko" => "한국어",
        "pt" => "Português Brasileiro",
        "ru" => "Русский",
        "zh-CN" => "中文（简体）",
        "zh-TW" => "中文（繁體）",
        other => return other.to_string(),
    }
    .to_string()
}

/// A translation (`TranslatedEntry`).
#[derive(Clone, Debug, PartialEq)]
pub struct Translated {
    pub text: String,
    pub detected: Option<String>,
}

/// `useTextTranslation`'s state for one entity.
pub struct Translation {
    entity_id: String,
    source: String,
    showing_translation: bool,
    status: Status,
    error: Option<ErrorKind>,
    target_lang: String,
    cache: HashMap<String, Translated>,
}

impl Translation {
    fn new(entity_id: &str, source: &str, target_lang: String) -> Self {
        Self {
            entity_id: entity_id.to_string(),
            source: source.to_string(),
            showing_translation: false,
            status: Status::Idle,
            error: None,
            target_lang,
            cache: HashMap::new(),
        }
    }

    /// A new source or entity resets to the original (and a new entity
    /// drops the cache).
    fn sync(&mut self, entity_id: &str, source: &str) {
        if self.entity_id != entity_id {
            self.cache.clear();
            self.entity_id = entity_id.to_string();
        } else if self.source == source {
            return;
        }
        self.source = source.to_string();
        self.showing_translation = false;
        self.status = Status::Idle;
        self.error = None;
    }

    fn cached(&self) -> Option<&Translated> {
        self.cache.get(&self.source)
    }

    pub fn is_translated(&self) -> bool {
        self.showing_translation && self.cached().is_some()
    }

    /// `translate`: the cached translation, or a new one.
    fn translate(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        if !can_translate(&self.source) || self.status == Status::Loading {
            return;
        }
        if self.cached().is_some() {
            self.showing_translation = true;
            self.status = Status::Translated;
            self.error = None;
            cx.notify();
            return;
        }
        let Some(backend) = session.read(cx).backend.clone() else {
            self.status = Status::Error;
            self.error = Some(ErrorKind::Generic);
            cx.notify();
            return;
        };
        let target = session.read(cx).pref_str("bioLanguage").to_string();
        let target = if target.is_empty() {
            "en".to_string()
        } else {
            target
        };
        self.target_lang = target.clone();
        self.status = Status::Loading;
        self.error = None;
        cx.notify();
        let source = self.source.clone();
        cx.spawn(async move |this, cx| {
            let text = source.clone();
            let result = backend
                .call_async(move |h| async move {
                    let dispatch = h
                        .translate_dispatch(TranslationTranslateInput {
                            text,
                            target_language: Some(target),
                            overrides: None,
                        })
                        .await
                        .map_err(|e| e.to_string())?;
                    match dispatch {
                        TranslationDispatch::Completed(result) => Ok(Translated {
                            text: result.text,
                            detected: result.detected_source_language,
                        }),
                        // The OpenAI provider runs through the assistant
                        // runtime, which the native app does not host yet.
                        TranslationDispatch::OpenAi(_) => {
                            Err("translation provider unsupported".to_string())
                        }
                    }
                })
                .await
                .unwrap_or_else(|| Err("network unavailable".to_string()));
            let _ = this.update(cx, |state, cx| {
                if state.source != source {
                    return;
                }
                match result {
                    Ok(entry) if !entry.text.is_empty() => {
                        state.cache.insert(source, entry);
                        state.showing_translation = true;
                        state.status = Status::Translated;
                    }
                    Ok(_) => {
                        state.error = Some(classify_error("No translation returned."));
                        state.status = Status::Error;
                    }
                    Err(message) => {
                        state.error = Some(classify_error(&message));
                        state.status = Status::Error;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show_original(&mut self, cx: &mut Context<Self>) {
        self.showing_translation = false;
        cx.notify();
    }
}

/// `TranslationAction`'s `density`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    /// A ghost `icon-xs` button with a tooltip.
    Icon,
    /// A ghost `xs` button with the label.
    Button,
}

/// What `TranslatableText` hands its children: the text to show (the
/// translation when shown), the action button, the language line and the
/// error line.
pub struct TranslatableParts {
    pub text: String,
    pub is_translated: bool,
    pub action: Option<AnyElement>,
    pub meta: Option<AnyElement>,
    pub error: Option<AnyElement>,
}

/// `TranslatableText`: translation state for `source` of `entity_id`, kept
/// under `id`.
pub fn translatable_text(
    id: impl Into<ElementId>,
    source: &str,
    entity_id: &str,
    density: Density,
    window: &mut Window,
    cx: &mut App,
) -> TranslatableParts {
    let id: ElementId = id.into();
    let Some(session) = cx.try_global::<super::AppSession>().map(|s| s.0.clone()) else {
        return TranslatableParts {
            text: source.to_string(),
            is_translated: false,
            action: None,
            meta: None,
            error: None,
        };
    };
    let target = session.read(cx).pref_str("bioLanguage").to_string();
    let state = window.use_keyed_state(id.clone(), cx, {
        let (entity_id, source) = (entity_id.to_string(), source.to_string());
        move |_, _| Translation::new(&entity_id, &source, target)
    });
    state.update(cx, |s, _| s.sync(entity_id, source));
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let s = state.read(cx);
    let is_translated = s.is_translated();
    let text = if is_translated {
        s.cached().map(|c| c.text.clone()).unwrap_or_default()
    } else {
        source.to_string()
    };
    let target_label = if s.target_lang.is_empty() {
        String::new()
    } else {
        language_name(&s.target_lang)
    };

    // `TranslationAction`.
    let action = can_translate(source).then(|| {
        let loading = s.status == Status::Loading;
        let label = if is_translated {
            t("translation.show_original", cx)
        } else {
            t("translation.translate", cx)
        };
        let on_click = {
            let (state, session) = (state.clone(), session.clone());
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                state.update(cx, |s, cx| {
                    if s.is_translated() {
                        s.show_original(cx)
                    } else {
                        s.translate(&session, cx)
                    }
                })
            }
        };
        let button_id = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "action".into());
        match density {
            Density::Icon => Tooltip::new(
                ElementId::NamedChild(std::sync::Arc::new(id.clone()), "action-tip".into()),
                Button::new(button_id, "")
                    .icon("languages")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconXsMd)
                    .loading(loading)
                    .on_click(on_click),
                label,
            )
            .intent()
            .into_any_element(),
            Density::Button => Button::new(button_id, label)
                .icon("languages")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Xs)
                .text_color(muted)
                .loading(loading)
                .on_click(on_click)
                .into_any_element(),
        }
    });

    // `TranslationMeta` (`mb-1.5`).
    let meta = is_translated.then(|| {
        let detected = s
            .cached()
            .and_then(|c| c.detected.clone())
            .filter(|d| !d.is_empty());
        let language: SharedString = match detected {
            Some(source) => t_with(
                "translation.source_to_target",
                &[
                    ("source", language_name(&source)),
                    ("target", target_label.clone()),
                ],
                cx,
            ),
            None => target_label.clone().into(),
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .mb(px(6.))
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .text_color(muted)
            .child(icon("languages", 12., muted))
            .child(language)
            .into_any_element()
    });

    let error = (s.status == Status::Error)
        .then_some(s.error)
        .flatten()
        .map(|kind| {
            div()
                .mt(px(4.))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .text_color(p.get("destructive"))
                .child(t(kind.key(), cx))
                .into_any_element()
        });

    TranslatableParts {
        text,
        is_translated,
        action,
        meta,
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translatable_needs_two_chars_and_a_letter() {
        assert!(!can_translate(" a "));
        assert!(!can_translate("!!!"));
        assert!(can_translate("hi"));
        assert!(can_translate("日本"));
    }

    #[test]
    fn errors_classify_like_the_web() {
        assert_eq!(
            classify_error("Translation API disabled"),
            ErrorKind::Unsupported
        );
        assert_eq!(classify_error("Failed to fetch"), ErrorKind::Network);
        assert_eq!(classify_error("boom"), ErrorKind::Generic);
    }

    #[test]
    fn language_names_drop_the_code() {
        assert_eq!(language_name("pt"), "Português Brasileiro");
        assert_eq!(language_name("xx"), "xx");
    }
}
