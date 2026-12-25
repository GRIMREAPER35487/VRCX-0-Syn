//! The Notifications tab (`SettingsNotificationsTab.tsx`,
//! `SettingsNotificationsInAppCard.tsx`, `NotificationWebhookSettings.tsx`,
//! `WebhookSettingsGroup.tsx`): in-app, do not disturb, desktop, desktop
//! widget (Windows), text to speech, webhook and the test notification.
//!
//! Every setting is stored through [`Prefs`] in the TSX's config keys and
//! formats. The activity-filter buttons open
//! `dialogs::settings_activity_filters`; the webhook payload fields open
//! `dialogs::settings_webhook_fields`. The webhook test, the test
//! notification and the TTS test play go through the runtime host exactly as
//! the TSX's commands do, and only when their buttons are pressed.
//!
//! Consumers: the notification dispatcher, TTS, webhook sinks and the
//! desktop widget read these from the same config rows; the runtime host's
//! notification policy reads `busyStatusDoNotDisturb`, and the nav and
//! notification tracker read `notificationLayout` and the dot settings.

use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, AnyView, App, Context, Entity, SharedString, Subscription, Window,
};
use gpui_component::input::InputState;
use serde_json::Value;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::forms::Slider;
use vrcx_0_native_kit::i18n::{t, t_count, t_with};
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::fields::{
    self, button_row, card, options, reset_to, select_row, switch_row, switch_row_with, tab_page,
    Row,
};
use super::state::Prefs;
use super::TabEnv;
use crate::dialogs::settings_activity_filters::{self as filters, FilterSurface};
use crate::dialogs::settings_webhook_fields;
use crate::entity::actions::toast;
use crate::revisions::Visit;

pub fn view(env: &TabEnv, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| NotificationsTab::new(env.clone(), window, cx))
        .into()
}

const P: &str = "view.settings.notifications.notifications.";

#[derive(Clone, Copy, PartialEq)]
enum Knob {
    WidgetOpacity,
    TtsVolume,
}

/// `speakNotificationTts` (`appHostTtsSpeak`): `voice` is empty for the
/// system default; the volume is the stored one.
fn speak_tts(prefs: &Prefs, message: String, voice: String, cx: &mut App) {
    let volume = prefs.int("notificationTTSVolume", cx).clamp(0, 100) as u8;
    let Some(backend) = prefs.session().read(cx).backend.clone() else {
        return;
    };
    cx.spawn(async move |cx| {
        let result = backend
            .call(move |h| {
                let voice = (!voice.is_empty()).then_some(voice);
                h.tts_engine().speak(&message, voice.as_deref(), volume)
            })
            .await;
        if !matches!(result, Some(Ok(()))) {
            cx.update(|cx| {
                toast(
                    ToastKind::Warning,
                    t(&format!("{P}text_to_speech.tts_test_failed"), cx),
                    cx,
                );
            });
        }
    })
    .detach();
}

/// What `saveNotificationTtsMode` says when the mode changes: the key of the
/// "enabled" sample when it was off, empty (stop speaking) when it goes off.
fn mode_preview(previous: &str, next: &str) -> Option<&'static str> {
    if next == "Never" {
        Some("")
    } else {
        (previous == "Never").then_some("tts_enabled_preview")
    }
}

struct NotificationsTab {
    env: TabEnv,
    prefs: Prefs,
    /// (voice id, "name (language)").
    voices: Vec<(String, String)>,
    tts_test_visible: bool,
    tts_test: Entity<InputState>,
    webhook_url: Entity<InputState>,
    widget_draft: Option<f32>,
    volume_draft: Option<f32>,
    delivery: Option<Value>,
    delivery_loading: bool,
    /// The delivery status and the system's voices change outside the page.
    visit: Visit,
    /// The language the placeholders were set in.
    locale: &'static str,
    _subscriptions: Vec<Subscription>,
}

/// The `view.settings.notifications.notifications.conditions.*` labels.
fn condition(value: &str) -> &'static str {
    match value {
        "Never" => "view.settings.notifications.notifications.conditions.never",
        "Desktop Mode" => "view.settings.notifications.notifications.conditions.desktop",
        "Inside VR" => "view.settings.notifications.notifications.conditions.inside_vr",
        "Outside VR" => "view.settings.notifications.notifications.conditions.outside_vr",
        "Game Running" => "view.settings.notifications.notifications.conditions.inside_vrchat",
        "Game Closed" => "view.settings.notifications.notifications.conditions.outside_vrchat",
        _ => "view.settings.notifications.notifications.conditions.always",
    }
}

fn condition_options(values: &[&str], cx: &App) -> Vec<(String, SharedString)> {
    values
        .iter()
        .map(|v| (v.to_string(), t(condition(v), cx)))
        .collect()
}

impl NotificationsTab {
    fn new(env: TabEnv, window: &mut Window, cx: &mut Context<Self>) -> Self {
        env.watch(cx);
        let prefs = env.prefs.clone();
        let url = prefs.string("webhookUrl", cx);
        let webhook_url = fields::text_state(
            &t(&format!("{P}webhook.url_placeholder"), cx),
            &url,
            window,
            cx,
        );
        let tts_test = fields::text_state(
            &t(&format!("{P}text_to_speech.tts_test_placeholder"), cx),
            "",
            window,
            cx,
        );
        let subscriptions = vec![fields::on_commit(
            &webhook_url,
            window,
            cx,
            |this, text, _, cx| {
                this.prefs.set_string("webhookUrl", &text, cx);
            },
        )];
        let mut tab = Self {
            env,
            prefs,
            voices: Vec::new(),
            tts_test_visible: false,
            tts_test,
            webhook_url,
            widget_draft: None,
            volume_draft: None,
            delivery: None,
            delivery_loading: true,
            visit: Visit::new(Duration::from_secs(60)),
            locale: vrcx_0_native_kit::i18n::current_locale(cx),
            _subscriptions: subscriptions,
        };
        tab.load_voices(cx);
        tab.refresh_delivery(cx);
        tab
    }

    /// `ttsVoices` (`appHostTtsVoices`).
    fn load_voices(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.env.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let voices = backend
                .call(|h| {
                    h.tts_engine()
                        .voices()
                        .into_iter()
                        .map(|v| {
                            let label = if v.language.is_empty() {
                                v.name
                            } else {
                                format!("{} ({})", v.name, v.language)
                            };
                            (v.id, label)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.voices = voices.unwrap_or_default();
                cx.notify();
            });
        })
        .detach();
    }

    /// `refreshWebhookDeliveryStatus` (`appWebhookDeliverySnapshotGet`).
    fn refresh_delivery(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.env.session.read(cx).backend.clone() else {
            self.delivery_loading = false;
            return;
        };
        self.delivery_loading = true;
        cx.spawn(async move |this, cx| {
            let snapshot = backend
                .call(|h| serde_json::to_value(h.webhook_delivery_snapshot()).ok())
                .await
                .flatten();
            let _ = this.update(cx, |this, cx| {
                if snapshot.is_some() {
                    this.delivery = snapshot;
                }
                this.delivery_loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// `onValueChange`: the slider shows the draft.
    fn knob_changed(&mut self, knob: Knob, value: f32, cx: &mut Context<Self>) {
        let value = value.round().clamp(0., 100.);
        match knob {
            Knob::WidgetOpacity => self.widget_draft = Some(value),
            Knob::TtsVolume => self.volume_draft = Some(value),
        }
        cx.notify();
    }

    /// `onValueCommitted`: `setIntConfigPreference` with min 0, max 100.
    fn knob_committed(&mut self, knob: Knob, value: f32, cx: &mut Context<Self>) {
        let value = value.round().clamp(0., 100.) as i64;
        match knob {
            Knob::WidgetOpacity => {
                self.widget_draft = None;
                self.prefs.set_int("desktopWidgetOpacity", value, cx);
            }
            Knob::TtsVolume => {
                self.volume_draft = None;
                self.prefs.set_int("notificationTTSVolume", value, cx);
            }
        }
        cx.notify();
    }

    /// The TTS test's Play button.
    fn speak(&mut self, cx: &mut Context<Self>) {
        let mut message = self.tts_test.read(cx).value().to_string();
        if message.is_empty() {
            message = t(&format!("{P}text_to_speech.tts_test_placeholder"), cx).to_string();
        }
        let voice = self.prefs.string("notificationTTSVoiceNative", cx);
        speak_tts(&self.prefs, message, voice, cx);
    }

    /// `sendTestWebhook` (`appWebhookSendTest`).
    fn send_test_webhook(&mut self, cx: &mut Context<Self>) {
        use vrcx_0_application_activity::notification::{
            filter_generic_webhook_payload, parse_webhook_fields, webhook_local_time_string,
            NotificationWebhookFormat,
        };
        let url = self.prefs.string("webhookUrl", cx).trim().to_string();
        if url.is_empty() {
            toast(ToastKind::Error, "Webhook URL is required.", cx);
            return;
        }
        let format = if self.prefs.string("webhookFormat", cx) == "discord" {
            NotificationWebhookFormat::Discord
        } else {
            NotificationWebhookFormat::Generic
        };
        let fields = self.prefs.string("webhookFields", cx);
        let timestamp = chrono::Utc::now().to_rfc3339();
        let payload = if format == NotificationWebhookFormat::Discord {
            serde_json::json!({
                "content": null,
                "embeds": [{
                    "title": "VRCX-0 webhook test",
                    "description": "Webhook delivery is configured.",
                    "timestamp": &timestamp,
                }]
            })
        } else {
            let payload = serde_json::json!({
                "version": 1,
                "event": "test",
                "category": "systemSafety",
                "title": "VRCX-0 webhook test",
                "message": "Webhook delivery is configured.",
                "user": { "id": "", "displayName": "VRCX-0" },
                "location": "VRCX-0 test world public",
                "locationId": "wrld_00000000-0000-0000-0000-000000000000:12345",
                "worldId": "wrld_00000000-0000-0000-0000-000000000000",
                "worldName": "VRCX-0 test world",
                "timestamp": &timestamp,
                "localTime": webhook_local_time_string(&timestamp),
            });
            filter_generic_webhook_payload(payload, &parse_webhook_fields(&fields))
        };
        let Some(backend) = self.env.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    h.send_test_webhook(url, format, payload)
                        .await
                        .map(|outcome| outcome.status)
                        .map_err(|e| e.to_string())
                })
                .await;
            cx.update(|cx| match result {
                Some(Ok(status)) => toast(
                    ToastKind::Success,
                    t_with(
                        &format!("{P}webhook.test_sent"),
                        &[("status", status.to_string())],
                        cx,
                    ),
                    cx,
                ),
                Some(Err(message)) => toast(ToastKind::Error, message, cx),
                None => {}
            });
            let _ = this.update(cx, |this, cx| this.refresh_delivery(cx));
        })
        .detach();
    }

    /// `onSendTestNotification` (`appNotificationTestSend`).
    fn send_test_notification(&self, cx: &mut Context<Self>) {
        let message = t(&format!("{P}test_notification.message"), cx).to_string();
        let Some(backend) = self.env.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |_, _| {
            let _ = backend
                .call(move |h| h.send_test_notification(&message))
                .await;
        })
        .detach();
    }

    fn percent_row(
        &self,
        setting_id: &'static str,
        label: SharedString,
        value: f32,
        knob: Knob,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Row {
        let this = cx.entity().downgrade();
        let muted = theme(cx).palette().get("muted-foreground");
        Row::new(&self.prefs, Some(setting_id), label)
            .control_width(width)
            .control(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .w_full()
                    .child(
                        div().flex_1().child(
                            Slider::new(setting_id, vec![value])
                                .range(0., 100.)
                                .on_change({
                                    let this = this.clone();
                                    move |values, _, cx| {
                                        if let Some(v) = values.first().copied() {
                                            let _ = this
                                                .update(cx, |t, cx| t.knob_changed(knob, v, cx));
                                        }
                                    }
                                })
                                .on_commit(move |values, _, cx| {
                                    if let Some(v) = values.first().copied() {
                                        let _ =
                                            this.update(cx, |t, cx| t.knob_committed(knob, v, cx));
                                    }
                                }),
                        ),
                    )
                    .child(
                        div()
                            .w(px(40.))
                            .text_right()
                            .text_size(px(text::SM))
                            .text_color(muted)
                            .child(format!("{}%", value.round() as i64)),
                    ),
            )
    }

    // ---- Cards

    fn in_app_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.prefs;
        let layout = select_row(
            p,
            "notifications.in-app.layout",
            t(&format!("{P}layout"), cx),
            options(
                &[
                    (
                        "notification-center",
                        "view.settings.notifications.notifications.layout_notification_center",
                    ),
                    (
                        "table",
                        "view.settings.notifications.notifications.layout_table",
                    ),
                ],
                cx,
            ),
            &p.string("notificationLayout", cx),
            {
                let p = p.clone();
                move |value, _, cx| {
                    if value == "notification-center" || value == "table" {
                        p.set_string("notificationLayout", value, cx);
                    }
                }
            },
        )
        .on_reset(reset_to(p, "notificationLayout"));
        card(
            "notifications.in-app",
            t(&format!("{P}in_app.header"), cx),
            cx,
        )
        .row(layout)
        .row(switch_row(
            p,
            "notifications.in-app.icon-dot",
            t(
                "view.settings.appearance.appearance.show_notification_icon_dot",
                cx,
            ),
            "notificationIconDot",
            cx,
        ))
        .row_if(cfg!(windows), || {
            switch_row(
                p,
                "notifications.in-app.taskbar-dot",
                t(
                    "view.settings.appearance.appearance.show_taskbar_icon_dot",
                    cx,
                ),
                "taskbarIconDot",
                cx,
            )
            .description(t(
                "view.settings.appearance.appearance.show_taskbar_icon_dot_description",
                cx,
            ))
        })
        .row(switch_row(
            p,
            "notifications.in-app.friend-log-dot",
            t(
                "view.settings.appearance.friend_log.show_notification_dot",
                cx,
            ),
            "friendLogNotificationDot",
            cx,
        ))
        .into_any_element()
    }

    fn dnd_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.prefs;
        let dnd = format!("{P}do_not_disturb.");
        card("notifications.dnd", t(&format!("{dnd}header"), cx), cx)
            .description(t(&format!("{dnd}description"), cx))
            .row(
                switch_row(
                    p,
                    "notifications.dnd.end-on-game-start",
                    t(&format!("{dnd}end_on_game_start"), cx),
                    "notificationDoNotDisturbEndOnGameStart",
                    cx,
                )
                .description(t(&format!("{dnd}end_on_game_start_description"), cx)),
            )
            .row(
                switch_row(
                    p,
                    "notifications.dnd.busy-status",
                    t(&format!("{dnd}busy_status"), cx),
                    "busyStatusDoNotDisturb",
                    cx,
                )
                .description(t(&format!("{dnd}busy_status_description"), cx)),
            )
            .row(
                switch_row(
                    p,
                    "notifications.dnd.hide-video-errors",
                    t(&format!("{dnd}hide_video_errors"), cx),
                    "hideVideoErrorNotifications",
                    cx,
                )
                .description(t(&format!("{dnd}hide_video_errors_description"), cx)),
            )
            .into_any_element()
    }

    fn desktop_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.prefs;
        let d = format!("{P}desktop_notifications.");
        let toast_select = select_row(
            p,
            "notifications.desktop.when-to-display",
            t(&format!("{d}when_to_display"), cx),
            condition_options(
                &[
                    "Never",
                    "Desktop Mode",
                    "Inside VR",
                    "Outside VR",
                    "Game Running",
                    "Game Closed",
                    "Always",
                ],
                cx,
            ),
            &p.string("desktopToast", cx),
            {
                let p = p.clone();
                move |value, _, cx| p.set_string("desktopToast", value, cx)
            },
        )
        .on_reset(reset_to(p, "desktopToast"));
        let prefs = p.clone();
        card("notifications.desktop", t(&format!("{d}header"), cx), cx)
            .row(toast_select)
            .row(button_row(
                p,
                Some("notifications.desktop.filters"),
                t(&format!("{d}notification_filters"), cx),
                t("common.actions.configure", cx),
                move |window, cx| filters::open(FilterSurface::Desktop, &prefs, window, cx),
            ))
            .row(switch_row(
                p,
                "notifications.desktop.while-afk",
                t(&format!("{d}desktop_notification_while_afk"), cx),
                "afkDesktopToast",
                cx,
            ))
            .row(switch_row(
                p,
                "notifications.desktop.sound",
                t(&format!("{d}notification_sound"), cx),
                "desktopNotificationSound",
                cx,
            ))
            .row(
                switch_row(
                    p,
                    "notifications.desktop.queue-ready-sound",
                    t(
                        &format!("{d}queue_ready_sound_follows_notification_sound"),
                        cx,
                    ),
                    "queueReadySoundFollowsNotificationSound",
                    cx,
                )
                .description(t(
                    &format!("{d}queue_ready_sound_follows_notification_sound_description"),
                    cx,
                )),
            )
            .row(switch_row(
                p,
                "notifications.desktop.friend-icons",
                t(&format!("{d}friend_icons"), cx),
                "desktopNotificationAvatars",
                cx,
            ))
            .into_any_element()
    }

    fn widget_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.prefs;
        let w = format!("{P}desktop_widget.");
        let stored = p.int("desktopWidgetOpacity", cx).clamp(0, 100) as f32;
        let opacity = self.widget_draft.unwrap_or(stored);
        let opacity_row = self
            .percent_row(
                "notifications.desktop_widget.opacity",
                t(&format!("{w}background_opacity"), cx),
                opacity,
                Knob::WidgetOpacity,
                240.,
                cx,
            )
            .on_reset(reset_to(p, "desktopWidgetOpacity"));
        let order = select_row(
            p,
            "notifications.desktop_widget.order",
            t(&format!("{w}order"), cx),
            options(
                &[
                    (
                        "top",
                        "view.settings.notifications.notifications.desktop_widget.order_newest_top",
                    ),
                    (
                        "bottom",
                        "view.settings.notifications.notifications.desktop_widget.order_newest_bottom",
                    ),
                ],
                cx,
            ),
            if p.bool("desktopWidgetNewestOnTop", cx) {
                "top"
            } else {
                "bottom"
            },
            {
                let p = p.clone();
                move |value, _, cx| p.set_bool("desktopWidgetNewestOnTop", value != "bottom", cx)
            },
        );
        let prefs = p.clone();
        card(
            "notifications.desktop_widget",
            t(&format!("{w}header"), cx),
            cx,
        )
        .description(t(&format!("{w}description"), cx))
        .child(fields::description(t(&format!("{w}usage_hint"), cx), cx))
        .row(opacity_row)
        .row(order)
        .row(button_row(
            p,
            Some("notifications.desktop_widget.filters"),
            t(&format!("{w}activity_filters"), cx),
            t("common.actions.configure", cx),
            move |window, cx| filters::open(FilterSurface::Widget, &prefs, window, cx),
        ))
        .into_any_element()
    }

    fn tts_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.prefs;
        let s = format!("{P}text_to_speech.");
        let mode = p.string("notificationTTS", cx);
        let never = mode == "Never";

        let when = select_row(
            p,
            "notifications.tts.when-to-play",
            t(&format!("{s}when_to_play"), cx),
            condition_options(
                &[
                    "Never",
                    "Inside VR",
                    "Game Running",
                    "Game Closed",
                    "Always",
                ],
                cx,
            ),
            &mode,
            {
                let p = p.clone();
                move |value, _, cx| {
                    let previous = p.string("notificationTTS", cx);
                    if let Some(key) = mode_preview(&previous, value) {
                        // Turning TTS off says nothing, which stops the voice.
                        let message = if key.is_empty() {
                            String::new()
                        } else {
                            t(&format!("{P}text_to_speech.{key}"), cx).to_string()
                        };
                        let voice = p.string("notificationTTSVoiceNative", cx);
                        speak_tts(&p, message, voice, cx);
                    }
                    p.set_string("notificationTTS", value, cx);
                }
            },
        )
        .on_reset(reset_to(p, "notificationTTS"));

        // Voice: the system default and each installed voice.
        let current_voice = p.string("notificationTTSVoiceNative", cx);
        let mut voice_ids = vec![String::new()];
        let mut voice_labels: Vec<SharedString> = vec![t(&format!("{s}system_default_voice"), cx)];
        for (id, label) in &self.voices {
            voice_ids.push(id.clone());
            voice_labels.push(label.clone().into());
        }
        let selected_voice = voice_ids
            .iter()
            .position(|id| *id == current_voice)
            .unwrap_or(0);
        let voice = Row::new(
            p,
            Some("notifications.tts.voice"),
            t(&format!("{s}tts_voice"), cx),
        )
        .control_width(300.)
        .disabled(never)
        .control(
            Select::new(
                "notifications-tts-voice",
                voice_labels,
                selected_voice,
                288.,
            )
            .on_change({
                let p = p.clone();
                move |index, _, cx| {
                    if let Some(id) = voice_ids.get(index) {
                        p.set_string("notificationTTSVoiceNative", id, cx);
                        let message =
                            t(&format!("{P}text_to_speech.tts_voice_preview"), cx).to_string();
                        speak_tts(&p, message, id.clone(), cx);
                    }
                }
            }),
        );

        let stored = p.int("notificationTTSVolume", cx).clamp(0, 100) as f32;
        let volume = self
            .percent_row(
                "notifications.tts.volume",
                t(&format!("{s}tts_volume"), cx),
                self.volume_draft.unwrap_or(stored),
                Knob::TtsVolume,
                300.,
                cx,
            )
            .on_reset(reset_to(p, "notificationTTSVolume"));

        let prefs = p.clone();
        let filters_row = button_row(
            p,
            Some("notifications.tts.filters"),
            t(&format!("{s}notification_filters"), cx),
            t("common.actions.configure", cx),
            move |window, cx| filters::open(FilterSurface::Tts, &prefs, window, cx),
        );

        // `normalizeNotificationTtsNameMode`.
        let name_mode = match p.string("notificationTTSNameMode", cx).as_str() {
            "note" => "note",
            "usernameAndNote" => "usernameAndNote",
            _ => "username",
        };
        let name_row = Row::new(
            p,
            Some("notifications.tts.name-mode"),
            t(&format!("{s}name_mode"), cx),
        )
        .control_width(300.)
        .disabled(never)
        .control({
            let values = ["username", "note", "usernameAndNote"];
            let labels: Vec<SharedString> = [
                "name_mode_username",
                "name_mode_note",
                "name_mode_username_and_note",
            ]
            .iter()
            .map(|k| t(&format!("{s}{k}"), cx))
            .collect();
            let p = p.clone();
            Select::new(
                "notifications-tts-name-mode",
                labels,
                values.iter().position(|v| *v == name_mode).unwrap_or(0),
                288.,
            )
            .on_change(move |index, _, cx| {
                if let Some(v) = values.get(index) {
                    p.set_string("notificationTTSNameMode", v, cx);
                }
            })
        })
        .on_reset(reset_to(p, "notificationTTSNameMode"));

        let this = cx.entity().downgrade();
        let test_toggle = switch_row_with(
            p,
            "notifications.tts.test",
            t(&format!("{s}tts_test_placeholder"), cx),
            self.tts_test_visible,
            move |checked, _, cx| {
                let _ = this.update(cx, |t, cx| {
                    t.tts_test_visible = checked;
                    cx.notify();
                });
            },
        );

        let play = {
            let this = cx.entity().downgrade();
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .w_full()
                .max_w(px(448.))
                .py(px(8.))
                .child(TextInput::new(&self.tts_test).width(300.))
                .child(
                    Button::new("notifications-tts-play", t(&format!("{s}play"), cx))
                        .variant(ButtonVariant::Outline)
                        .on_click(move |_, _, cx| {
                            let _ = this.update(cx, |t, cx| t.speak(cx));
                        }),
                )
        };

        let mut tts = card("notifications.tts", t(&format!("{s}header"), cx), cx)
            .row(when)
            .row(voice)
            .row(volume)
            .row(filters_row)
            .row(name_row)
            .row(test_toggle);
        if self.tts_test_visible {
            tts = tts.child(play);
        }
        tts.into_any_element()
    }

    fn webhook_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.prefs;
        let w = format!("{P}webhook.");
        let enabled = p.bool("webhookEnabled", cx);
        let controls = enabled || p.bool("webhookAuthEventsEnabled", cx);
        // The field's text, so the test is available before Enter or blur.
        let url_set = !self.webhook_url.read(cx).value().trim().is_empty();

        let url_row = Row::new(
            p,
            Some("notifications.webhook.url"),
            t(&format!("{w}url"), cx),
        )
        .control_width(380.)
        .disabled(!controls)
        .control(TextInput::new(&self.webhook_url).width(380.));

        let format_row = select_row(
            p,
            "notifications.webhook.format",
            t(&format!("{w}format"), cx),
            vec![
                ("generic".into(), t(&format!("{w}format_generic"), cx)),
                ("discord".into(), "Discord".into()),
            ],
            if p.string("webhookFormat", cx) == "discord" {
                "discord"
            } else {
                "generic"
            },
            {
                let p = p.clone();
                move |value, _, cx| p.set_string("webhookFormat", value, cx)
            },
        )
        .disabled(!controls)
        .on_reset(reset_to(p, "webhookFormat"));

        let fields_row = {
            let prefs = p.clone();
            button_row(
                p,
                Some("notifications.webhook.fields"),
                t(&format!("{w}fields"), cx),
                t("common.actions.configure", cx),
                move |window, cx| settings_webhook_fields::open(&prefs, window, cx),
            )
            .description(t(&format!("{w}fields_description"), cx))
        };

        let filters_row = {
            let prefs = p.clone();
            button_row(
                p,
                Some("notifications.webhook.filters"),
                t(&format!("{w}notification_filters"), cx),
                t("common.actions.configure", cx),
                move |window, cx| filters::open(FilterSurface::Webhook, &prefs, window, cx),
            )
        };

        let test_row = {
            let this = cx.entity().downgrade();
            Row::new(
                p,
                Some("notifications.webhook.send-test"),
                t(&format!("{w}send_test"), cx),
            )
            .control(
                Button::new(
                    "notifications-webhook-test",
                    t(&format!("{w}send_test"), cx),
                )
                .variant(ButtonVariant::Outline)
                .disabled(!controls || !url_set)
                .on_click(move |_, _, cx| {
                    let _ = this.update(cx, |t, cx| {
                        let url = t.webhook_url.read(cx).value().to_string();
                        t.prefs.set_string("webhookUrl", &url, cx);
                        t.send_test_webhook(cx)
                    });
                }),
            )
        };

        let status_row = {
            let this = cx.entity().downgrade();
            let delivery = self.delivery.clone();
            let block = |label: SharedString, key: &str, cx: &App| {
                channel_status(label, delivery.as_ref().and_then(|d| d.get(key)), cx)
            };
            Row::new(
                p,
                Some("notifications.webhook.delivery-status"),
                t(&format!("{w}delivery_status"), cx),
            )
            .control_width(380.)
            .control(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .w_full()
                    .child(block(
                        t(&format!("{w}delivery_activity"), cx),
                        "notification",
                        cx,
                    ))
                    .child(block(t(&format!("{w}delivery_auth"), cx), "auth", cx))
                    .child(
                        Button::new(
                            "notifications-webhook-refresh",
                            t("common.actions.refresh", cx),
                        )
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .disabled(self.delivery_loading)
                        .on_click(move |_, _, cx| {
                            let _ = this.update(cx, |t, cx| t.refresh_delivery(cx));
                        }),
                    ),
            )
        };

        card("notifications.webhook", t(&format!("{w}header"), cx), cx)
            .row(switch_row(
                p,
                "notifications.webhook.enabled",
                t(&format!("{w}enabled"), cx),
                "webhookEnabled",
                cx,
            ))
            .row(
                switch_row(
                    p,
                    "notifications.webhook.pause-with-do-not-disturb",
                    t(&format!("{w}pause_with_do_not_disturb"), cx),
                    "webhookPauseWithDoNotDisturb",
                    cx,
                )
                .description(t(&format!("{w}pause_with_do_not_disturb_description"), cx))
                .disabled(!enabled),
            )
            .row(
                switch_row(
                    p,
                    "notifications.webhook.auth-events",
                    t(&format!("{w}auth_events_enabled"), cx),
                    "webhookAuthEventsEnabled",
                    cx,
                )
                .description(t(&format!("{w}auth_events_description"), cx)),
            )
            .row(url_row)
            .row(format_row)
            .row(fields_row)
            .row(filters_row)
            .row(test_row)
            .row(status_row)
            .into_any_element()
    }

    fn test_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let n = format!("{P}test_notification.");
        card("notifications.test", t(&format!("{n}header"), cx), cx)
            .description(t(&format!("{n}description"), cx))
            .row(button_row(
                &self.prefs,
                Some("notifications.test.send"),
                t(&format!("{n}send"), cx),
                t(&format!("{n}button"), cx),
                move |_, cx| {
                    let _ = this.update(cx, |t, cx| t.send_test_notification(cx));
                },
            ))
            .into_any_element()
    }
}

/// `WebhookDeliveryChannelStatus`.
fn channel_status(label: SharedString, snapshot: Option<&Value>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let w = format!("{P}webhook.");
    let record = |title_key: &str, record: Option<&Value>| -> AnyElement {
        let title = t(&format!("{w}{title_key}"), cx);
        let body: String = match record.filter(|r| !r.is_null()) {
            None => t(&format!("{w}delivery_never"), cx).to_string(),
            Some(r) => {
                let event = r.get("event").and_then(Value::as_str).unwrap_or("");
                let status = match r.get("status").and_then(Value::as_i64) {
                    Some(code) => format!("HTTP {code}"),
                    None => t(&format!("{w}delivery_no_status"), cx).to_string(),
                };
                let attempts = r.get("attempts").and_then(Value::as_i64).unwrap_or(0);
                let time = r
                    .get("observedAt")
                    .and_then(Value::as_str)
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .map(|d| {
                        d.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M:%S")
                            .to_string()
                    })
                    .unwrap_or_default();
                t_with(
                    &format!("{w}delivery_record"),
                    &[
                        ("event", event.to_string()),
                        ("status", status),
                        ("attempts", attempts.to_string()),
                        ("time", time),
                    ],
                    cx,
                )
                .to_string()
            }
        };
        div()
            .text_size(px(text::XS))
            .text_color(p.get("muted-foreground"))
            .child(format!("{title}: {body}"))
            .into_any_element()
    };
    let dropped = snapshot
        .and_then(|s| s.get("droppedCount"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .p(px(8.))
        .rounded(radius_md())
        .border_1()
        .border_color(p.get("border"))
        .child(
            div()
                .text_size(px(text::XS))
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(label),
        )
        .child(record(
            "delivery_last_success",
            snapshot.and_then(|s| s.get("lastSuccess")),
        ))
        .child(record(
            "delivery_last_failure",
            snapshot.and_then(|s| s.get("lastFailure")),
        ))
        .child(
            div()
                .text_size(px(text::XS))
                .text_color(p.get("muted-foreground"))
                .child(t_count(
                    &format!("{w}delivery_dropped"),
                    dropped,
                    &[("count", dropped.to_string())],
                    cx,
                )),
        )
        .into_any_element()
}

impl Render for NotificationsTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.visit.reopened() {
            if !self.delivery_loading {
                self.refresh_delivery(cx);
            }
            self.load_voices(cx);
        }
        if crate::settings::fields::locale_changed(&mut self.locale, cx) {
            for (input, key) in [
                (&self.webhook_url, "webhook.url_placeholder"),
                (&self.tts_test, "text_to_speech.tts_test_placeholder"),
            ] {
                let text = t(&format!("{P}{key}"), cx);
                input.update(cx, |s, cx| s.set_placeholder(text, window, cx));
            }
        }
        let mut cards = vec![
            self.in_app_card(cx),
            self.dnd_card(cx),
            self.desktop_card(cx),
        ];
        if cfg!(windows) {
            cards.push(self.widget_card(cx));
        }
        cards.push(self.tts_card(cx));
        cards.push(self.webhook_card(cx));
        cards.push(self.test_card(cx));
        tab_page("settings-notifications", cards)
    }
}

#[cfg(test)]
mod tests {
    use super::mode_preview;

    #[test]
    fn tts_mode_preview() {
        assert_eq!(mode_preview("Never", "Always"), Some("tts_enabled_preview"));
        assert_eq!(mode_preview("Always", "Never"), Some(""));
        assert_eq!(mode_preview("Always", "Inside VR"), None);
    }
}
