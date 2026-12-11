//! `YoutubeApiDialog` + `saveYoutubeApiKey` (`useSettingsIntegrations.ts`):
//! the optional YouTube API key. A non-empty key is checked against a known
//! video before it is stored as `youtubeAPIKey`.

use gpui::{div, prelude::*, App, Context, Entity, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{secret_input_state, SecretInput};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;

use super::host;
use super::settings_integration_ui::{field, footer, header, read_config, width_lg};
use crate::entity::actions::toast;
use crate::session::Session;

const DIALOG: &str = "settings-youtube-api";
/// `Guide`.
const GUIDE_URL: &str = "https://smashballoon.com/doc/youtube-api-key/";
/// The `maxLength` of the key field.
const KEY_MAX_LENGTH: usize = 39;

struct YoutubeDialog {
    session: Entity<Session>,
    input: Entity<InputState>,
    busy: bool,
    _subscription: Subscription,
}

/// `openYoutubeApiDialog`: the stored key fills the field.
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let input = secret_input_state(&t("dialog.youtube_api.placeholder", cx), "", window, cx);
    let dialog = cx.new(|cx| {
        // `maxLength={39}`: the field refuses longer text.
        let subscription = cx.subscribe_in(
            &input,
            window,
            |_: &mut YoutubeDialog, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    if text.chars().count() > KEY_MAX_LENGTH {
                        let cut: String = text.chars().take(KEY_MAX_LENGTH).collect();
                        input.update(cx, |i, cx| i.set_value(cut, window, cx));
                    }
                }
            },
        );
        YoutubeDialog {
            session: session.clone(),
            input: input.clone(),
            busy: false,
            _subscription: subscription,
        }
    });
    if let Some(backend) = session.read(cx).backend.clone() {
        let (input, handle) = (input.clone(), window.window_handle());
        cx.spawn(async move |cx| {
            let key = read_config(&backend, "youtubeAPIKey", "").await;
            cx.update(|cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    input.update(cx, |i, cx| i.set_value(key, window, cx));
                });
            });
        })
        .detach();
    }
    let footer_dialog = dialog.clone();
    host::open(
        DIALOG,
        dialog,
        host::DialogSpec::popover(width_lg).footer(move |_, cx| footer_bar(&footer_dialog, cx)),
        window,
        cx,
    );
}

/// `validateYoutubeApiKey`: the key must fetch a known video.
async fn validate(backend: &crate::backend::Backend, key: String) -> Result<(), String> {
    if key.is_empty() {
        return Ok(());
    }
    let response = backend
        .call_async(move |h| async move {
            h.external_api()
                .youtube_video_metadata("dQw4w9WgXcQ".to_string(), key)
                .await
                .map(|r| (r.status, r.data))
                .map_err(|e| e.to_string())
        })
        .await
        .unwrap_or_else(|| Err(String::new()))?;
    let items = serde_json::from_str::<Value>(&response.1)
        .ok()
        .and_then(|v| v.get("items").and_then(Value::as_array).map(Vec::len));
    if response.0 != 200 || items.unwrap_or(0) == 0 {
        return Err(String::new());
    }
    Ok(())
}

/// `saveYoutubeApiKey`.
fn save(dialog: &Entity<YoutubeDialog>, window: &mut Window, cx: &mut App) {
    let (session, key) = {
        let d = dialog.read(cx);
        (
            d.session.clone(),
            d.input.read(cx).value().trim().to_string(),
        )
    };
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    dialog.update(cx, |d, cx| {
        d.busy = true;
        cx.notify();
    });
    let (dialog, handle) = (dialog.clone(), window.window_handle());
    cx.spawn(async move |cx| {
        let result = validate(&backend, key.clone()).await;
        cx.update(|cx| {
            dialog.update(cx, |d, cx| {
                d.busy = false;
                cx.notify();
            });
            match result {
                Ok(()) => {
                    session.update(cx, |s, cx| {
                        s.set_config(vec![("youtubeAPIKey", key.clone())], cx);
                    });
                    toast(
                        ToastKind::Success,
                        t(
                            if key.is_empty() {
                                "dialog.youtube_api.msg_removed"
                            } else {
                                "dialog.youtube_api.msg_settings_saved"
                            },
                            cx,
                        ),
                        cx,
                    );
                    let _ = handle.update(cx, |_, window, cx| host::close(DIALOG, window, cx));
                }
                Err(message) => {
                    let title = if message.is_empty() {
                        t("dialog.youtube_api.msg_test_failed", cx)
                    } else {
                        message.into()
                    };
                    toast(ToastKind::Error, title, cx);
                }
            }
        });
    })
    .detach();
}

fn footer_bar(dialog: &Entity<YoutubeDialog>, cx: &App) -> gpui::AnyElement {
    let busy = dialog.read(cx).busy;
    let dialog = dialog.clone();
    footer(
        vec![
            Button::new("youtube-guide", t("dialog.youtube_api.guide", cx))
                .variant(ButtonVariant::Outline)
                .on_click(|_, _, cx| cx.open_url(GUIDE_URL))
                .into_any_element(),
            Button::new("youtube-save", t("dialog.youtube_api.save", cx))
                .size(ButtonSize::Default)
                .disabled(busy)
                .on_click(move |_, window, cx| save(&dialog, window, cx))
                .into_any_element(),
        ],
        cx,
    )
}

impl Render for YoutubeDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t("dialog.youtube_api.header", cx),
                t("dialog.youtube_api.description", cx),
                cx,
            ))
            .child(field(
                t("dialog.youtube_api.header", cx),
                None,
                SecretInput::new("youtube-key-toggle", &self.input),
                cx,
            ))
    }
}
