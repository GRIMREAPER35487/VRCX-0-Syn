//! `ChatboxAfkCard`: go AFK by hand (`appChatboxAfkSet`), the text shown
//! while away, whether to show how long, and the headset-removed switch
//! (only while SteamVR runs, `status.vrMode`).

use std::rc::Rc;

use gpui::{div, prelude::*, Context, Entity, Subscription, Window};
use vrcx_0_native_kit::components::Switch;
use vrcx_0_native_kit::i18n::{on_locale_change, t};
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::page::on_search_commit;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::ui::{limit_input, settings_card, SettingsCardSpec, Synced};
use super::PageHandle;
use crate::session::Session;

pub struct AfkCard {
    page: PageHandle,
    session: Entity<Session>,
    text: Synced,
    /// The card's own open state; `None` until it is clicked
    /// (`defaultOpen={false}`).
    open: Option<bool>,
    _subs: Vec<Subscription>,
}

impl AfkCard {
    pub fn new(
        page: PageHandle,
        session: Entity<Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = t("view.tools.chatbox.afk.text_placeholder", cx);
        let text = Synced::new(&placeholder, "", window, cx);
        // The card is built inside `ChatboxPage::new`, so the page can't be
        // read yet (and its meta isn't loaded then anyway): the default
        // `maxAfkTextChars`.
        let max = 64;
        let subs = vec![
            limit_input(&text.input, max, window, cx),
            // `onBlur`: the trimmed text is saved when it differs.
            on_search_commit(&text.input, true, window, cx, |this, value, window, cx| {
                this.commit_text(value, window, cx)
            }),
        ];
        on_locale_change(window, cx, |this: &mut Self, window, cx| {
            let placeholder = t("view.tools.chatbox.afk.text_placeholder", cx);
            this.text.input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx)
            });
        });
        Self {
            page,
            session,
            text,
            open: None,
            _subs: subs,
        }
    }

    fn commit_text(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let current = self
            .page
            .read_with(cx, |page, _| page.config().map(|c| c.afk.text.clone()))
            .ok()
            .flatten();
        let Some(current) = current else {
            return;
        };
        if value != current {
            let saved = value.clone();
            let _ = self.page.update(cx, |page, cx| {
                page.update_config(|config| config.afk.text = saved, cx)
            });
        }
        // The draft shows what was kept (trimmed).
        self.text.set(&value, window, cx);
    }

    /// `onManualAfkChange`: `appChatboxAfkSet(afk)`.
    fn set_afk(&self, afk: bool, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.background_spawn(async move {
            let _ = backend.call(move |h| h.chatbox().set_manual_afk(afk)).await;
        })
        .detach();
    }
}

impl Render for AfkCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(page) = self.page.upgrade() else {
            return div().into_any_element();
        };
        let (config, status) = {
            let page = page.read(cx);
            let Some(config) = page.config() else {
                return div().into_any_element();
            };
            (config.clone(), page.status().cloned())
        };
        self.text.sync(&config.afk.text, window, cx);
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let manual_afk = status.as_ref().is_some_and(|s| s.manual_afk);
        let vr_mode = status.as_ref().is_some_and(|s| s.vr_mode);
        let this = cx.entity();

        let toggle = {
            let this = this.clone();
            Switch::new("chatbox-afk-switch", manual_afk).on_change(move |afk, _, cx| {
                this.update(cx, |this, cx| this.set_afk(afk, cx));
            })
        };
        let (show_page, headset_page) = (self.page.clone(), self.page.clone());
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .line_height(px(text::XS_LINE))
                            .text_color(muted)
                            .child(t("view.tools.chatbox.afk.text", cx)),
                    )
                    .child(TextInput::new(&self.text.input)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .child(
                        div()
                            .flex_1()
                            .child(t("view.tools.chatbox.afk.show_duration", cx)),
                    )
                    .child(
                        Switch::new("chatbox-afk-duration", config.afk.show_duration).on_change(
                            move |show_duration, _, cx| {
                                let _ = show_page.update(cx, |page, cx| {
                                    page.update_config(
                                        |config| config.afk.show_duration = show_duration,
                                        cx,
                                    )
                                });
                            },
                        ),
                    ),
            );
        if vr_mode {
            body = body.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .gap(px(2.))
                            .child(t("view.tools.chatbox.afk.auto_headset", cx))
                            .child(
                                div()
                                    .text_size(px(text::XS))
                                    .line_height(px(text::XS_LINE))
                                    .text_color(muted)
                                    .child(t("view.tools.chatbox.afk.auto_headset_hint", cx)),
                            ),
                    )
                    .child(
                        Switch::new("chatbox-afk-headset", config.afk.auto_when_headset_removed)
                            .on_change(move |auto, _, cx| {
                                let _ = headset_page.update(cx, |page, cx| {
                                    page.update_config(
                                        |config| config.afk.auto_when_headset_removed = auto,
                                        cx,
                                    )
                                });
                            }),
                    ),
            );
        }

        let open = self.open.unwrap_or(false);
        let toggle_card = this;
        settings_card(
            SettingsCardSpec {
                id: "chatbox-afk",
                open,
                title: t("view.tools.chatbox.afk.title", cx),
                description: t(
                    if manual_afk {
                        "view.tools.chatbox.afk.active"
                    } else {
                        "view.tools.chatbox.module_off"
                    },
                    cx,
                ),
                action: Some(toggle.into_any_element()),
                on_toggle: Rc::new(move |open, _, cx| {
                    toggle_card.update(cx, |this, cx| {
                        this.open = Some(open);
                        cx.notify();
                    })
                }),
            },
            body,
            cx,
        )
    }
}
