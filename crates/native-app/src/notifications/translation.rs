//! `NotificationText.tsx`: a broadcast's headline and message offer one
//! translate button (`TranslationAction`), which translates both
//! (`useTextTranslation` for each part). The translations are kept for the
//! session in one cache shared by all rows (`notificationTranslationCache`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString};
use vrcx_0_application::discovery::{TranslationDispatch, TranslationTranslateInput};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::Tooltip;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::NotificationsPage;
use crate::entity::text::{
    can_translate, classify_error, language_name, ErrorKind, Status, Translated,
};
use crate::session::Session;

thread_local! {
    /// `notificationTranslationCache`, by `JSON.stringify([entityId, source])`.
    static CACHE: RefCell<HashMap<String, Translated>> = RefCell::default();
}

/// The cache key of a part.
fn cache_key(entity_id: &str, source: &str) -> String {
    serde_json::json!([entity_id, source]).to_string()
}

fn cached(key: &str) -> Option<Translated> {
    CACHE.with(|c| c.borrow().get(key).cloned())
}

/// `useTextTranslation`'s state for one text.
#[derive(Default)]
struct Part {
    entity_id: String,
    source: String,
    /// `mode === 'translation'`.
    showing: bool,
    status: Status,
    error: Option<ErrorKind>,
    target: String,
}

impl Part {
    /// A new source or entity goes back to the original.
    fn sync(&mut self, entity_id: &str, source: &str) {
        if self.entity_id == entity_id && self.source == source {
            return;
        }
        self.entity_id = entity_id.to_string();
        self.source = source.to_string();
        self.showing = false;
        self.status = Status::Idle;
        self.error = None;
    }

    fn key(&self) -> String {
        cache_key(&self.entity_id, &self.source)
    }

    fn can_translate(&self) -> bool {
        can_translate(&self.source)
    }

    fn entry(&self) -> Option<Translated> {
        cached(&self.key())
    }

    fn is_translated(&self) -> bool {
        self.showing && self.entry().is_some()
    }

    fn visible(&self) -> String {
        match (self.is_translated(), self.entry()) {
            (true, Some(entry)) => entry.text,
            _ => self.source.clone(),
        }
    }
}

/// The translation state of one row's headline and message.
pub(super) struct RowTranslation {
    parts: [Part; 2],
}

impl RowTranslation {
    fn new() -> Self {
        Self {
            parts: [Part::default(), Part::default()],
        }
    }

    /// `translate`: the cached translation, or a new one.
    fn translate_part(&mut self, ix: usize, session: &Entity<Session>, cx: &mut Context<Self>) {
        let part = &mut self.parts[ix];
        if !part.can_translate() || part.status == Status::Loading {
            return;
        }
        if part.entry().is_some() {
            part.showing = true;
            part.status = Status::Translated;
            part.error = None;
            cx.notify();
            return;
        }
        let Some(backend) = session.read(cx).backend.clone() else {
            part.status = Status::Error;
            part.error = Some(ErrorKind::Generic);
            cx.notify();
            return;
        };
        let target = session.read(cx).pref_str("bioLanguage").to_string();
        let target = if target.is_empty() {
            "en".to_string()
        } else {
            target
        };
        part.target = target.clone();
        part.status = Status::Loading;
        part.error = None;
        let (source, key) = (part.source.clone(), part.key());
        cx.notify();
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
                let part = &mut state.parts[ix];
                if part.key() != key {
                    return;
                }
                match result {
                    Ok(entry) if !entry.text.is_empty() => {
                        CACHE.with(|c| c.borrow_mut().insert(key, entry));
                        part.showing = true;
                        part.status = Status::Translated;
                    }
                    Ok(_) => {
                        part.error = Some(classify_error("No translation returned."));
                        part.status = Status::Error;
                    }
                    Err(message) => {
                        part.error = Some(classify_error(&message));
                        part.status = Status::Error;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `translations.map((part) => part.translate())`.
    fn translate(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        for ix in 0..self.parts.len() {
            self.translate_part(ix, session, cx);
        }
    }

    /// `translations.forEach((part) => part.showOriginal())`.
    fn show_original(&mut self, cx: &mut Context<Self>) {
        for part in &mut self.parts {
            part.showing = false;
        }
        cx.notify();
    }
}

/// What `NotificationText` gives the row to draw.
pub(super) struct Content {
    /// The headline to show (translated when it is).
    pub headline: String,
    pub message: String,
    /// `TranslationMeta`, shown above the text while translated.
    pub meta: Option<AnyElement>,
    /// The translation error line.
    pub error: Option<AnyElement>,
    /// `TranslationAction` (icon density), in its hover-reveal wrapper.
    pub action: Option<AnyElement>,
    pub is_translated: bool,
}

impl NotificationsPage {
    /// The row's translation state, made on first use.
    fn row_translation(&self, row_id: &str, cx: &mut Context<Self>) -> Entity<RowTranslation> {
        if let Some(state) = self.translations.borrow().get(row_id) {
            return state.clone();
        }
        let state = cx.new(|_| RowTranslation::new());
        self.translations
            .borrow_mut()
            .insert(row_id.to_string(), state.clone());
        state
    }

    /// `NotificationText`: the headline and message, with the translate
    /// button when `translatable` (a broadcast) and the translation API is
    /// on. `group` is the row's hover group, which reveals the button.
    pub(super) fn notification_text(
        &self,
        row_id: &str,
        translatable: bool,
        headline: &str,
        message: &str,
        group: &SharedString,
        cx: &mut Context<Self>,
    ) -> Content {
        let plain = Content {
            headline: headline.to_string(),
            message: message.to_string(),
            meta: None,
            error: None,
            action: None,
            is_translated: false,
        };
        let enabled = translatable && self.session.read(cx).pref_bool("translationAPI", false);
        if !enabled {
            return plain;
        }
        let session = self.session.clone();
        let target = session.read(cx).pref_str("bioLanguage").to_string();
        let prefix = format!("notification:{target}:{row_id}");
        let state = self.row_translation(row_id, cx);
        state.update(cx, |s, _| {
            s.parts[0].sync(&format!("{prefix}:headline"), headline);
            let body = if message != headline { message } else { "" };
            s.parts[1].sync(&format!("{prefix}:message"), body);
        });
        let s = state.read(cx);
        let [title, body] = &s.parts;
        let can = title.can_translate() || body.can_translate();
        let is_translated = can
            && [title, body]
                .iter()
                .all(|p| !p.can_translate() || p.is_translated());
        let loading = [title, body].iter().any(|p| p.status == Status::Loading);
        let error = title.error.or(body.error);
        let meta_part = if title.is_translated() { title } else { body };
        let shown_headline = if is_translated {
            title.visible()
        } else {
            headline.to_string()
        };
        let shown_message = if is_translated {
            body.visible()
        } else {
            message.to_string()
        };
        let detected = meta_part
            .entry()
            .and_then(|e| e.detected)
            .filter(|d| !d.is_empty());
        let target_lang = meta_part.target.clone();

        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let meta = is_translated.then(|| {
            let target_label = if target_lang.is_empty() {
                String::new()
            } else {
                language_name(&target_lang)
            };
            let language: SharedString = match detected {
                Some(source) => t_with(
                    "translation.source_to_target",
                    &[("source", language_name(&source)), ("target", target_label)],
                    cx,
                ),
                None => target_label.into(),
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
        let error_line = error.map(|kind| {
            div()
                .mt(px(4.))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .text_color(p.get("destructive"))
                .child(t(kind.key(), cx))
                .into_any_element()
        });

        let action = can.then(|| {
            let label = if is_translated {
                t("translation.show_original", cx)
            } else {
                t("translation.translate", cx)
            };
            let on_click = {
                let (state, session) = (state.clone(), session.clone());
                move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut App| {
                    state.update(cx, |s, cx| {
                        if loading {
                            return;
                        }
                        if is_translated {
                            s.show_original(cx)
                        } else {
                            s.translate(&session, cx)
                        }
                    })
                }
            };
            let id = SharedString::from(format!("nrow-translate-{row_id}"));
            let button = Tooltip::new(
                SharedString::from(format!("nrow-translate-tip-{row_id}")),
                Button::new(id, "")
                    .icon("languages")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconXsMd)
                    .loading(loading)
                    .on_click(on_click),
                label,
            )
            .intent();
            // `opacity-0 group-hover:opacity-100` until it has something to say.
            let reveal = !is_translated && !loading && error.is_none();
            div()
                .flex_none()
                .when(reveal, |el| {
                    el.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
                })
                .child(button)
                .into_any_element()
        });

        Content {
            headline: shown_headline,
            message: shown_message,
            meta,
            error: error_line,
            action,
            is_translated,
        }
    }
}

/// The per-row translation states a page keeps.
pub(super) type Translations = Rc<RefCell<HashMap<String, Entity<RowTranslation>>>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_resets_when_its_text_changes() {
        let mut part = Part::default();
        part.sync("a", "hello");
        part.showing = true;
        part.status = Status::Translated;
        part.sync("a", "hello");
        assert!(part.showing);
        part.sync("a", "bye");
        assert!(!part.showing);
        assert_eq!(part.status, Status::Idle);
    }

    #[test]
    fn cache_keys_hold_the_entity_and_the_source() {
        assert_eq!(cache_key("n:1", "hi"), r#"["n:1","hi"]"#);
        assert_ne!(cache_key("n:1", "hi"), cache_key("n:2", "hi"));
    }

    #[test]
    fn a_shown_translation_needs_a_cached_entry() {
        let mut part = Part::default();
        part.sync("notification:en:test-unique-1:message", "hello world");
        part.showing = true;
        assert!(!part.is_translated());
        CACHE.with(|c| {
            c.borrow_mut().insert(
                part.key(),
                Translated {
                    text: "hallo welt".into(),
                    detected: None,
                },
            )
        });
        assert!(part.is_translated());
        assert_eq!(part.visible(), "hallo welt");
    }
}
