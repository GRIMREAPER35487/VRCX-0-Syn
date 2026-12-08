//! The `tool-chatbox` page (`ChatboxPage.tsx`): the OSC chatbox composer.
//!
//! The header has the Send to VRChat switch with the status badge and the
//! OSC connection popover. The body is two columns from `lg` up: the
//! in-game preview and the composer on the left, the status pages, the AFK
//! card and the heart rate card on the right.
//!
//! `useChatboxController` lives here: the editor state and status load on
//! show (`appChatboxEditorStateGet`, `appChatboxStatusGet`), every edit is
//! an `appChatboxConfigSet` whose answer replaces the config only when it
//! is the newest save, the runtime's `chatboxConfig` / `chatboxState`
//! events arrive through the session (`useChatboxStore`), and the page
//! tells the runtime it is being previewed (`appChatboxPreviewingSet`)
//! while it is shown. The native shell only draws the active page, so the
//! page counts a second without a frame as hidden.
//!
//! The runtime's `heartRateState` event is not forwarded by the session,
//! so the heart rate status is read once a second while the page is shown.

mod afk;
mod composer;
mod connection;
mod heart_rate;
mod line_editor;
pub mod model;
mod pages;
pub mod presets;
mod preview;
mod translate;
mod ui;

use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, relative, AnyElement, Context, Entity, Subscription, WeakEntity, Window,
};
use serde_json::Value;
use vrcx_0_native_kit::components::{
    spinner, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Switch, SwitchSize,
};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::{Empty, ScrollArea};
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::page::{
    at_least, page_back_button, page_body, page_header, page_scaffold, page_title, page_toolbar,
    page_toolbar_row,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;

use self::afk::AfkCard;
use self::composer::Composer;
use self::connection::ConnectionMenu;
use self::heart_rate::HeartRateCard;
use self::model::{
    seconds_until_next_page, status_label_key, Config, EditorState, HeartRateStatus, Meta, Status,
};
use self::pages::PagesCard;
use self::preview::preview_card;
use crate::entity::actions::{navigate, toast};
use crate::session::Session;

/// `lg`: the width from which the page lays out in two columns.
const LG: f32 = 1024.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    /// Not asked yet (no backend, or not shown).
    Idle,
    Loading,
    Ready,
    Failed,
}

pub struct ChatboxPage {
    session: Entity<Session>,
    load: Load,
    /// What the page shows (`config`) and the newest edit (`latestConfig`).
    config: Option<Config>,
    latest: Option<Config>,
    meta: Option<Meta>,
    /// `saveSequence` and `pendingSaves`.
    save_sequence: u64,
    pending_saves: u32,
    load_attempt: u64,
    status: Option<Status>,
    /// When `status` arrived (`receivedAt`).
    received_at: Instant,
    heart_rate: Option<HeartRateStatus>,
    /// The session's `chatboxState` / `chatboxConfig` last handled.
    status_raw: Option<Value>,
    saved_raw: Option<Value>,
    /// Shown now / `appChatboxPreviewingSet(true)` sent / drawn since the
    /// last tick.
    previewing: bool,
    preview_sent: bool,
    rendered: bool,
    composer: Entity<Composer>,
    pages: Entity<PagesCard>,
    afk: Entity<AfkCard>,
    heart: Entity<HeartRateCard>,
    connection: Entity<ConnectionMenu>,
    _subs: Vec<Subscription>,
}

impl ChatboxPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page = cx.weak_entity();
        let composer = cx.new(|cx| Composer::new(page.clone(), session.clone(), window, cx));
        let pages = cx.new(|cx| PagesCard::new(page.clone(), session.clone(), window, cx));
        let afk = cx.new(|cx| AfkCard::new(page.clone(), session.clone(), window, cx));
        let heart = cx.new(|_| HeartRateCard::new(page.clone(), session.clone()));
        let connection = cx.new(|cx| ConnectionMenu::new(page.clone(), window, cx));
        let subs = vec![cx.observe(&session, |page, _, cx| page.on_session(cx))];
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            if this.update(cx, |page, cx| page.tick(cx)).is_err() {
                break;
            }
        })
        .detach();
        Self {
            session,
            load: Load::Idle,
            config: None,
            latest: None,
            meta: None,
            save_sequence: 0,
            pending_saves: 0,
            load_attempt: 0,
            status: None,
            received_at: Instant::now(),
            heart_rate: None,
            status_raw: None,
            saved_raw: None,
            previewing: false,
            preview_sent: false,
            rendered: false,
            composer,
            pages,
            afk,
            heart,
            connection,
            _subs: subs,
        }
    }

    // ------------------------------------------------- Shared with the cards

    pub(crate) fn config(&self) -> Option<&Config> {
        self.config.as_ref()
    }

    pub(crate) fn meta(&self) -> Option<&Meta> {
        self.meta.as_ref()
    }

    pub(crate) fn status(&self) -> Option<&Status> {
        self.status.as_ref()
    }

    pub(crate) fn heart_rate(&self) -> Option<&HeartRateStatus> {
        self.heart_rate.as_ref()
    }

    pub(crate) fn set_heart_rate(&mut self, status: HeartRateStatus, cx: &mut Context<Self>) {
        self.heart_rate = Some(status);
        cx.notify();
    }

    /// `updateConfig`: applies `update` to the newest config, shows it and
    /// saves it. Only the newest save's answer replaces the config.
    pub(crate) fn update_config(
        &mut self,
        update: impl FnOnce(&mut Config),
        cx: &mut Context<Self>,
    ) {
        let Some(mut next) = self.latest.clone() else {
            return;
        };
        update(&mut next);
        self.latest = Some(next.clone());
        self.config = Some(next.clone());
        cx.notify();
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.save_sequence += 1;
        let sequence = self.save_sequence;
        self.pending_saves += 1;
        let Ok(payload) = serde_json::to_value(&next) else {
            self.pending_saves -= 1;
            return;
        };
        cx.spawn(async move |this, cx| {
            let saved = backend
                .call(move |h| {
                    let config = serde_json::from_value(payload).map_err(|e| e.to_string())?;
                    let saved = h.chatbox().set_config(config).map_err(|e| e.to_string())?;
                    serde_json::to_value(saved).map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".to_string()));
            let _ = this.update(cx, |page, cx| {
                page.pending_saves = page.pending_saves.saturating_sub(1);
                match saved {
                    Ok(saved) => {
                        if sequence == page.save_sequence {
                            if let Ok(config) = serde_json::from_value::<Config>(saved) {
                                page.latest = Some(config.clone());
                                page.config = Some(config);
                            }
                        }
                    }
                    Err(_) => toast(
                        ToastKind::Error,
                        t("view.tools.chatbox.save_failed", cx),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Loading

    /// `appChatboxEditorStateGet` and `appChatboxStatusGet`. A load that
    /// finds the page already showing keeps what it shows if it fails.
    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        if self.load != Load::Ready {
            self.load = Load::Loading;
        }
        self.load_attempt += 1;
        let attempt = self.load_attempt;
        cx.spawn(async move |this, cx| {
            let loaded = backend
                .call(|h| {
                    let chatbox = h.chatbox();
                    let editor = serde_json::to_value(chatbox.editor_state()).ok()?;
                    let status = chatbox
                        .status()
                        .and_then(|status| serde_json::to_value(status).ok());
                    Some((editor, status))
                })
                .await
                .flatten();
            let _ = this.update(cx, |page, cx| {
                if attempt != page.load_attempt {
                    return;
                }
                page.apply_loaded(loaded, cx);
            });
        })
        .detach();
    }

    fn apply_loaded(&mut self, loaded: Option<(Value, Option<Value>)>, cx: &mut Context<Self>) {
        let editor = loaded
            .as_ref()
            .and_then(|(editor, _)| serde_json::from_value::<EditorState>(editor.clone()).ok());
        match editor {
            Some(editor) => {
                if self.pending_saves == 0 || self.config.is_none() {
                    self.latest = Some(editor.config.clone());
                    self.config = Some(editor.config);
                }
                self.meta = Some(editor.meta);
                self.load = Load::Ready;
                if let Some(status) = loaded
                    .and_then(|(_, status)| status)
                    .and_then(|status| serde_json::from_value::<Status>(status).ok())
                {
                    self.set_status(status);
                }
            }
            None => {
                if self.load != Load::Ready {
                    self.load = Load::Failed;
                }
            }
        }
        cx.notify();
    }

    fn set_status(&mut self, status: Status) {
        self.status = Some(status);
        self.received_at = Instant::now();
    }

    /// `reload`.
    fn retry(&mut self, cx: &mut Context<Self>) {
        self.load = Load::Idle;
        self.load(cx);
        cx.notify();
    }

    /// The runtime events the session keeps: `chatboxState` is the status,
    /// `chatboxConfig` the saved config (`savedConfig`), applied unless a
    /// save is pending.
    fn on_session(&mut self, cx: &mut Context<Self>) {
        let (status, saved) = {
            let s = self.session.read(cx);
            (
                newer(s.ancillary.get("chatboxState"), &self.status_raw),
                newer(s.ancillary.get("chatboxConfig"), &self.saved_raw),
            )
        };
        let mut changed = false;
        if let Some(raw) = status {
            if let Ok(status) = serde_json::from_value::<Status>(raw.clone()) {
                self.set_status(status);
                changed = true;
            }
            self.status_raw = Some(raw);
        }
        if let Some(raw) = saved {
            if self.pending_saves == 0 && self.latest.is_some() {
                if let Ok(config) = serde_json::from_value::<Config>(raw.clone()) {
                    self.latest = Some(config.clone());
                    self.config = Some(config);
                    changed = true;
                }
            }
            self.saved_raw = Some(raw);
        }
        if changed && self.previewing {
            cx.notify();
        }
    }

    // ------------------------------------------------------ Shown / hidden

    /// Once a second: a page drawn since the last tick is shown (and drawn
    /// again, for the countdown); one that was not has been left.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.rendered {
            self.rendered = false;
            self.poll_heart_rate(cx);
            cx.notify();
        } else if self.previewing {
            self.previewing = false;
            if self.preview_sent {
                self.preview_sent = false;
                self.set_previewing(false, cx);
            }
            self.composer
                .update(cx, |composer, cx| composer.on_hide(cx));
        }
    }

    fn set_previewing(&self, previewing: bool, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.background_spawn(async move {
            let _ = backend
                .call(move |h| h.chatbox().set_previewing(previewing))
                .await;
        })
        .detach();
    }

    /// The page was drawn: tell the runtime and load what it shows.
    fn on_shown(&mut self, cx: &mut Context<Self>) {
        self.rendered = true;
        if !self.previewing {
            self.previewing = true;
            self.preview_sent = false;
        }
        if self.preview_sent || self.session.read(cx).backend.is_none() {
            return;
        }
        self.preview_sent = true;
        self.set_previewing(true, cx);
        self.load(cx);
        self.composer
            .update(cx, |composer, cx| composer.on_show(cx));
        self.heart.update(cx, |heart, cx| heart.on_show(cx));
    }

    fn poll_heart_rate(&self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let value = backend
                .call(|h| serde_json::to_value(h.heart_rate().status()).ok())
                .await
                .flatten();
            let Some(status) =
                value.and_then(|value| serde_json::from_value::<HeartRateStatus>(value).ok())
            else {
                return;
            };
            let _ = this.update(cx, |page, cx| {
                if page.heart_rate.as_ref() != Some(&status) {
                    page.heart_rate = Some(status);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // -------------------------------------------------------------- Layout

    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let back = page_back_button(
            "chatbox-back",
            t("nav_tooltip.tools", cx),
            |_, window, cx| navigate("tools".to_string(), window, cx),
            cx,
        );
        let mut row = page_toolbar_row().items_center().child(back).child(
            page_header()
                .min_w_0()
                .p(px(0.))
                .child(page_title(t("view.tools.chatbox.title", cx), cx)),
        );
        if let Some(config) = &self.config {
            let switch = Switch::new("chatbox-enabled", config.enabled)
                .size(SwitchSize::Sm)
                .on_change(move |enabled, _, cx| {
                    let _ = page.update(cx, |page, cx| {
                        page.update_config(|config| config.enabled = enabled, cx)
                    });
                });
            row = row
                .child(hint_tooltip(
                    "chatbox-enabled-tip",
                    switch,
                    t("view.tools.chatbox.enabled", cx),
                ))
                .children(self.status.as_ref().map(|status| {
                    Badge::new(t(status_label_key(status), cx)).variant(BadgeVariant::Secondary)
                }))
                .child(
                    div()
                        .ml_auto()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(4.))
                        .child(self.connection.clone()),
                );
        }
        page_toolbar().child(row).into_any_element()
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let (Some(_), Some(meta)) = (&self.config, &self.meta) {
            let remaining = self
                .status
                .as_ref()
                .and_then(|status| seconds_until_next_page(status, self.received_at.elapsed()));
            let preview = preview_card(self.status.as_ref(), remaining, meta.limits.max_chars, cx);
            let wide = at_least(LG, window);
            let left = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .min_w_0()
                .child(preview)
                .child(self.composer.clone());
            let right = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .min_w_0()
                .child(self.pages.clone())
                .child(self.afk.clone())
                .child(self.heart.clone());
            let grid = div().flex().gap(px(12.)).items_start().pb(px(12.)).w_full();
            let grid = if wide {
                grid.child(left.w(relative(5. / 12.)).flex_none())
                    .child(right.flex_1())
            } else {
                grid.flex_col().child(left.w_full()).child(right.w_full())
            };
            return ScrollArea::new("chatbox-scroll")
                .flex_1()
                .min_h_0()
                .child(grid)
                .into_any_element();
        }
        if self.load == Load::Failed {
            let page = cx.weak_entity();
            return div()
                .flex()
                .flex_1()
                .child(
                    Empty::new(t("view.tools.chatbox.load_failed", cx)).child(
                        Button::new("chatbox-retry", t("common.action.retry", cx))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .on_click(move |_, _, cx| {
                                let _ = page.update(cx, |page, cx| page.retry(cx));
                            }),
                    ),
                )
                .into_any_element();
        }
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .child(spinner("chatbox-loading", cx))
            .into_any_element()
    }
}

/// The session's slice `new` when it is an object that differs from the
/// one handled.
fn newer(new: Option<&Value>, handled: &Option<Value>) -> Option<Value> {
    new.filter(|value| value.is_object() && Some(*value) != handled.as_ref())
        .cloned()
}

impl Render for ChatboxPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.on_shown(cx);
        let header = self.header(cx);
        let body = self.body(window, cx);
        page_scaffold(false)
            .child(header)
            .child(page_body().child(body))
    }
}

/// How the cards reach the page.
pub(crate) type PageHandle = WeakEntity<ChatboxPage>;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_session_slice_counts_once_until_it_changes() {
        let value = json!({"activity": "off"});
        assert_eq!(newer(Some(&value), &None), Some(value.clone()));
        assert_eq!(newer(Some(&value), &Some(value.clone())), None);
        assert_eq!(newer(None, &None), None);
        assert_eq!(newer(Some(&json!(null)), &None), None);
    }
}
