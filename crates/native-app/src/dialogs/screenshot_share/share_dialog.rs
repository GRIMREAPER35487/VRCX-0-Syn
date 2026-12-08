//! `ScreenshotShareDialog.tsx`: pick a webhook, adjust what the message
//! carries (starting from that webhook's defaults), preview the messages
//! and send.

use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, ScrollHandle, SharedString,
    Subscription, Window,
};
use vrcx_0_core::screenshots::{
    ScreenshotShareFacts, ScreenshotShareFields, ScreenshotShareMessage, ScreenshotShareTarget,
    ScreenshotShareTargetInput,
};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{format_compact_date_time, DatePrefs};
use vrcx_0_native_kit::forms::label;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::messages::build_messages;
use super::options::share_options;
use super::service::{self, share_text};
use super::state::{self, ShareStore};
use super::ui::{check_row, content_width, dialog_title, footer_band, scroll_area, width_lg};
use crate::dialogs::host;
use crate::entity::actions::toast;
use crate::entity::text::date_prefs;
use crate::session::Session;

const DIALOG: &str = "screenshot-share";

struct ShareDialog {
    session: Entity<Session>,
    store: Entity<ShareStore>,
    paths: Vec<String>,
    target_id: Option<String>,
    fields: Option<ScreenshotShareFields>,
    remember: bool,
    facts: Option<Vec<ScreenshotShareFacts>>,
    preview_scroll: ScrollHandle,
    _store_subscription: Subscription,
}

/// Opens the dialog (`ScreenshotShareDialog`) for `paths`, with `target_id`
/// (or the first usable webhook) selected.
pub fn open(
    session: &Entity<Session>,
    paths: Vec<String>,
    target_id: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let store = state::store(cx);
    let first = store.read(cx).valid_targets();
    let initial = target_id
        .as_ref()
        .and_then(|id| first.iter().find(|target| &target.id == id))
        .or(first.first())
        .map(|target| target.fields);
    let dialog = cx.new(|cx| {
        let subscription = cx.observe(&store, |_, _, cx| cx.notify());
        let load = service::load_facts(session, paths.clone(), cx);
        cx.spawn(async move |this, cx| {
            let result = load.await;
            let _ = this.update(cx, |dialog: &mut ShareDialog, cx| {
                match result {
                    Ok(facts) => dialog.facts = Some(facts),
                    Err(error) => toast(ToastKind::Error, error, cx),
                }
                cx.notify();
            });
        })
        .detach();
        ShareDialog {
            session: session.clone(),
            store: store.clone(),
            paths,
            target_id,
            fields: initial,
            remember: false,
            facts: None,
            preview_scroll: ScrollHandle::new(),
            _store_subscription: subscription,
        }
    });
    let footer_dialog = dialog.clone();
    host::open(
        DIALOG,
        dialog,
        host::DialogSpec::popover(width_lg).footer(move |_, cx| footer(&footer_dialog, cx)),
        window,
        cx,
    );
}

impl ShareDialog {
    /// The selected usable target: the chosen one, else the first.
    fn target(&self, cx: &App) -> Option<ScreenshotShareTarget> {
        let valid = self.store.read(cx).valid_targets();
        valid
            .iter()
            .find(|target| Some(&target.id) == self.target_id.as_ref())
            .or(valid.first())
            .cloned()
    }

    fn effective_fields(&self, cx: &App) -> Option<ScreenshotShareFields> {
        self.fields.or_else(|| self.target(cx).map(|t| t.fields))
    }

    fn messages(&self, cx: &App) -> Vec<ScreenshotShareMessage> {
        match (&self.facts, self.effective_fields(cx)) {
            (Some(facts), Some(fields)) => build_messages(facts, &fields, &share_text(cx)),
            _ => Vec::new(),
        }
    }
}

/// `send`: closes, saves the fields on the webhook when asked, shares.
fn send(dialog: &Entity<ShareDialog>, window: &mut Window, cx: &mut App) {
    let (session, paths, target, fields, remember) = {
        let d = dialog.read(cx);
        (
            d.session.clone(),
            d.paths.clone(),
            d.target(cx),
            d.effective_fields(cx),
            d.remember,
        )
    };
    let (Some(target), Some(fields)) = (target, fields) else {
        return;
    };
    host::close(DIALOG, window, cx);
    cx.spawn(async move |cx| {
        if remember {
            let input = ScreenshotShareTargetInput {
                id: Some(target.id.clone()),
                name: target.name.clone(),
                url: None,
                fields,
                quick: target.quick,
            };
            let saving = cx.update(|cx| service::save_target(&session, input, cx));
            if let Err(error) = saving.await {
                cx.update(|cx| toast(ToastKind::Error, error, cx));
            }
        }
        cx.update(|cx| service::share_screenshots(&session, paths, vec![target], Some(fields), cx));
    })
    .detach();
}

fn footer(dialog: &Entity<ShareDialog>, cx: &App) -> AnyElement {
    let sending = dialog.read(cx).store.read(cx).sending;
    let can_send = {
        let d = dialog.read(cx);
        d.target(cx).is_some() && d.effective_fields(cx).is_some()
    };
    let send_dialog = dialog.clone();
    footer_band(
        vec![
            Button::new("screenshot-share-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .on_click(|_, window, cx| host::close(DIALOG, window, cx))
                .into_any_element(),
            Button::new(
                "screenshot-share-send",
                t("view.tools.screenshot_share.dialog.send", cx),
            )
            .size(ButtonSize::Sm)
            .disabled(!can_send || sending)
            .on_click(move |_, window, cx| send(&send_dialog, window, cx))
            .into_any_element(),
        ],
        cx,
    )
}

/// `MessagePreview`: `bg-muted/40 rounded-md border-l-4 border-l-indigo-400
/// px-3 py-2 text-xs`.
fn message_preview(message: &ScreenshotShareMessage, prefs: &DatePrefs, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let embed = message.embed.as_ref();
    let mut images = t_with(
        "view.tools.screenshot_share.preview.images",
        &[("count", message.paths.len().to_string())],
        cx,
    )
    .to_string();
    if message.spoiler {
        images.push_str(" \u{b7} ");
        images.push_str(&t("view.tools.screenshot_share.spoiler", cx));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .px(px(12.))
        .py(px(8.))
        .rounded(radius_md())
        .border_l_4()
        .border_color(gpui::rgb(0x818cf8))
        .bg(p.alpha("muted", 40.))
        .text_size(px(text::XS))
        .children(embed.and_then(|e| e.title.clone()).map(|title| {
            div()
                .text_size(px(text::SM))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title)
        }))
        .children(
            embed
                .into_iter()
                .flat_map(|e| e.fields.iter())
                .map(|field| {
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(4.))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .child(field.name.clone()),
                        )
                        .child(div().text_color(muted).child(field.value.clone()))
                }),
        )
        .children(embed.and_then(|e| e.timestamp.clone()).map(|timestamp| {
            div()
                .text_color(muted)
                .child(format_compact_date_time(timestamp.as_str(), prefs))
        }))
        .child(div().text_color(muted).child(images))
        .into_any_element()
}

impl Render for ShareDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let valid = self.store.read(cx).valid_targets();
        let target = self.target(cx);
        let fields = self.effective_fields(cx);
        let width = content_width(window, 512.);

        let labels: Vec<SharedString> = valid.iter().map(|t| t.name.clone().into()).collect();
        let selected = target
            .as_ref()
            .and_then(|target| valid.iter().position(|item| item.id == target.id))
            .unwrap_or(0);
        let select = {
            let this = this.clone();
            let valid = valid.clone();
            Select::new("screenshot-share-target", labels, selected, width).on_change(
                move |index, _, cx| {
                    if let Some(next) = valid.get(index) {
                        let next = next.clone();
                        this.update(cx, |d, cx| {
                            d.target_id = Some(next.id.clone());
                            d.fields = Some(next.fields);
                            cx.notify();
                        });
                    }
                },
            )
        };
        let target_field = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(label(
                t("view.tools.screenshot_share.dialog.target", cx),
                cx,
            ))
            .child(select);

        let options = fields.map(|fields| {
            let this = this.clone();
            share_options(
                "screenshot-share-dialog",
                fields,
                false,
                width,
                Rc::new(move |next, _, cx| {
                    this.update(cx, |d, cx| {
                        d.fields = Some(next);
                        cx.notify();
                    })
                }),
                cx,
            )
        });

        let messages = self.messages(cx);
        let prefs = date_prefs(self.session.read(cx));
        let preview = (!messages.is_empty()).then(|| {
            let cards = div().flex().flex_col().gap(px(8.)).children(
                messages
                    .iter()
                    .map(|message| message_preview(message, &prefs, cx)),
            );
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .child(t_with(
                            "view.tools.screenshot_share.preview.title",
                            &[("count", messages.len().to_string())],
                            cx,
                        )),
                )
                .child(scroll_area(
                    "screenshot-share-preview",
                    &self.preview_scroll,
                    224.,
                    cards,
                    window,
                    cx,
                ))
        });

        let remember = {
            let this = this.clone();
            check_row(
                "screenshot-share-remember",
                self.remember,
                false,
                t("view.tools.screenshot_share.dialog.remember", cx),
                Rc::new(move |value, _, cx| {
                    this.update(cx, |d, cx| {
                        d.remember = value;
                        cx.notify();
                    })
                }),
            )
        };

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(dialog_title(t_with(
                "view.tools.screenshot_share.dialog.title",
                &[("count", self.paths.len().to_string())],
                cx,
            )))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(target_field)
                    .children(options)
                    .children(preview)
                    .child(remember),
            )
    }
}
