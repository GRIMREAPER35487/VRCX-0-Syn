//! `WebhookPayloadFieldsDialog` of `WebhookSettingsGroup.tsx`: the generic
//! payload's field checkboxes (stored as the `webhookFields` JSON array),
//! the two payload examples and the delivery notes.

use gpui::{div, prelude::*, App, Context, SharedString, Window};
use serde_json::json;
use vrcx_0_application_activity::notification::{default_webhook_fields, parse_webhook_fields};
use vrcx_0_native_kit::code::CodeBlock;
use vrcx_0_native_kit::components::Checkbox;
use vrcx_0_native_kit::forms::field_description;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::host;
use super::settings_activity_filters::write_raw;
use crate::settings::state::Prefs;

const DIALOG: &str = "settings-webhook-fields";

const GENERIC_EXAMPLE: &str = r#"{
  "version": 1,
  "event": "Online",
  "category": "favoriteMovement",
  "title": "Pizza",
  "message": "Pizza is now online",
  "user": {
    "id": "usr_xxx",
    "displayName": "Pizza"
  },
  "location": "The Black Cat public",
  "locationId": "wrld_xxx:123",
  "worldId": "wrld_xxx",
  "worldName": "The Black Cat",
  "timestamp": "2026-06-18T08:30:00Z",
  "localTime": "2026-06-18 17:30:00"
}"#;

const DISCORD_EXAMPLE: &str = r#"{
  "content": null,
  "embeds": [
    {
      "title": "Pizza is now online",
      "description": "The Black Cat",
      "thumbnail": {
        "url": "https://api.vrchat.cloud/api/1/file/file_xxx/1/file"
      },
      "timestamp": "2026-06-18T08:30:00Z"
    }
  ]
}"#;

/// `WEBHOOK_FIELD_LABEL_KEYS`.
fn label_key(field: &str) -> &'static str {
    match field {
        "version" => "field_option_version",
        "event" => "field_option_event",
        "category" => "field_option_category",
        "title" => "field_option_title",
        "message" => "field_option_message",
        "user" => "field_option_user",
        "location" => "field_option_location",
        "locationId" => "field_option_location_id",
        "worldId" => "field_option_world_id",
        "worldName" => "field_option_world_name",
        "timestamp" => "field_option_timestamp",
        _ => "field_option_local_time",
    }
}

const NOTE_KEYS: [&str; 7] = [
    "comments_note",
    "field_event",
    "field_title_message",
    "field_user",
    "field_location",
    "field_timestamp",
    "field_discord",
];
const CONTRACT_KEYS: [&str; 4] = [
    "delivery_contract_http",
    "delivery_contract_auth",
    "delivery_contract_queue",
    "delivery_contract_secret",
];

const PREFIX: &str = "view.settings.notifications.notifications.webhook.";

struct WebhookFieldsDialog {
    prefs: Prefs,
}

impl WebhookFieldsDialog {
    /// `handleFieldCheckedChange`: ordered like the generic list, never empty.
    fn set_field(&self, field: &str, checked: bool, cx: &mut App) {
        let all = default_webhook_fields();
        let mut current = parse_webhook_fields(&self.prefs.string("webhookFields", cx));
        if checked {
            current.push(field.to_string());
        } else {
            current.retain(|f| f != field);
        }
        let mut ordered: Vec<String> = all
            .iter()
            .filter(|f| current.contains(f))
            .cloned()
            .collect();
        if ordered.is_empty() {
            ordered = all;
        }
        let text = json!(ordered).to_string();
        write_raw(
            &self.prefs,
            "webhookFields",
            "webhookFields",
            json!(text),
            text.clone(),
            cx,
        );
    }
}

fn bullets(keys: &[&str], cx: &App) -> gpui::Div {
    let muted = theme(cx).palette().get("muted-foreground");
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .pl(px(8.))
        .text_size(px(text::SM))
        .text_color(muted)
        .children(
            keys.iter()
                .map(|k| div().child(format!("\u{2022} {}", t(&format!("{PREFIX}{k}"), cx)))),
        )
}

impl Render for WebhookFieldsDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let enabled = self.prefs.bool("webhookEnabled", cx);
        let generic = self.prefs.string("webhookFormat", cx) != "discord";
        let disabled = !enabled || !generic;
        let selected = parse_webhook_fields(&self.prefs.string("webhookFields", cx));
        let dialog = cx.entity().downgrade();

        let checks = default_webhook_fields()
            .into_iter()
            .enumerate()
            .map(|(ix, field)| {
                let checked = selected.contains(&field);
                let label: SharedString = t(&format!("{PREFIX}{}", label_key(&field)), cx);
                let dialog = dialog.clone();
                let name = field.clone();
                div()
                    .id(("webhook-field", ix))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(px(36.))
                    .w(px(220.))
                    .text_size(px(text::SM))
                    .when(!disabled, |d| d.cursor_pointer())
                    .when(disabled, |d| d.text_color(p.get("muted-foreground")))
                    .on_click(move |_, _, cx| {
                        if disabled {
                            return;
                        }
                        let name = name.clone();
                        let _ = dialog.update(cx, |d, cx| {
                            let now = parse_webhook_fields(&d.prefs.string("webhookFields", cx))
                                .contains(&name);
                            d.set_field(&name, !now, cx);
                        });
                    })
                    .child(Checkbox::new(("webhook-field-check", ix), checked).disabled(disabled))
                    .child(label)
            });

        let section = |title: SharedString, code: &'static str, id: &'static str| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(text::SM))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(title),
                )
                .child(CodeBlock::new(id, code, "json").small().max_height(320.))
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
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(t(&format!("{PREFIX}examples_title"), cx)),
                    )
                    .child(field_description(
                        t(&format!("{PREFIX}examples_description"), cx),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .p(px(12.))
                    .rounded(radius_md())
                    .border_1()
                    .border_color(p.get("border"))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(t(&format!("{PREFIX}fields"), cx)),
                    )
                    .child(field_description(
                        t(&format!("{PREFIX}fields_dialog_note"), cx),
                        cx,
                    ))
                    .children(disabled.then(|| {
                        field_description(t(&format!("{PREFIX}fields_disabled_note"), cx), cx)
                    }))
                    .child(div().flex().flex_wrap().children(checks)),
            )
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(section(
                        t(&format!("{PREFIX}generic_example"), cx),
                        GENERIC_EXAMPLE,
                        "webhook-generic-example",
                    ))
                    .child(section(
                        t(&format!("{PREFIX}discord_example"), cx),
                        DISCORD_EXAMPLE,
                        "webhook-discord-example",
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(t(&format!("{PREFIX}fields_title"), cx)),
                    )
                    .child(bullets(&NOTE_KEYS, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(t(&format!("{PREFIX}delivery_contract_title"), cx)),
                    )
                    .child(bullets(&CONTRACT_KEYS, cx)),
            )
    }
}

fn width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    768f32.min(f32::from(viewport.width) - 32.)
}

/// Opens the dialog (the "Configure" button of the fields row).
pub fn open(prefs: &Prefs, window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|_| WebhookFieldsDialog {
        prefs: prefs.clone(),
    });
    host::open(DIALOG, dialog, host::DialogSpec::popover(width), window, cx);
}
