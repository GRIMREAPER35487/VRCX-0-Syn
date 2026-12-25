//! `useInviteMessages`: one message type's templates, loaded from VRChat,
//! with the edit call and a clock for the cooldown labels.

use std::time::Duration;

use gpui::{App, Context, Entity};
use vrcx_0_contracts::vrchat_requests::InviteMessageType;
use vrcx_0_native_kit::i18n::t;

use super::model::{
    check_save, edit_took_effect, normalize_rows, response_json, InviteMessageRow, SaveCheck,
};
use crate::revisions::{self, Seen, Topic};
use crate::session::{now_ms, Session};

/// The clock the cooldown labels follow (`setInterval(.., 5000)`).
const CLOCK_INTERVAL: Duration = Duration::from_secs(5);

/// What `useInviteMessages` returns.
pub(crate) struct InviteMessages {
    session: Entity<Session>,
    pub message_type: InviteMessageType,
    pub rows: Vec<InviteMessageRow>,
    pub loading: bool,
    pub error: String,
    pub now_ms: f64,
    /// `requestIdRef`: only the newest load may write its result.
    request_id: u64,
    /// A template was edited by another picker or dialog.
    seen: Seen,
}

impl InviteMessages {
    /// Loads on creation, as the hook's effect does.
    pub fn new(
        session: &Entity<Session>,
        message_type: InviteMessageType,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            session: session.clone(),
            message_type,
            rows: Vec::new(),
            loading: false,
            error: String::new(),
            now_ms: now_ms(),
            request_id: 0,
            seen: Seen::new(Topic::InviteMessages),
        };
        this.reload(cx);
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(CLOCK_INTERVAL).await;
            if this
                .update(cx, |this, cx| {
                    this.now_ms = now_ms();
                    cx.notify();
                })
                .is_err()
            {
                break;
            }
        })
        .detach();
        this
    }

    fn current_user_id(&self, cx: &App) -> String {
        self.session.read(cx).user_id.to_string()
    }

    /// Loads again after an edit made elsewhere; the views that draw the
    /// templates call it.
    pub fn follow(&mut self, cx: &mut Context<Self>) {
        if self.seen.changed() {
            self.reload(cx);
        }
    }

    /// `reload`: `vrchatToolsRepository.getInviteMessages`.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.request_id += 1;
        let request = self.request_id;
        let user_id = self.current_user_id(cx);
        if user_id.is_empty() {
            self.rows.clear();
            self.error = t(
                "dialog.user.error.cannot_load_message_templates_no_current_user_session_is_available",
                cx,
            )
            .to_string();
            self.loading = false;
            cx.notify();
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.rows.clear();
            self.error = t(
                "dialog.edit_invite_messages.error.failed_to_load_templates",
                cx,
            )
            .to_string();
            cx.notify();
            return;
        };
        self.loading = true;
        self.error.clear();
        cx.notify();
        let message_type = self.message_type;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let response = h
                        .vrchat_remote()
                        .invite_messages(user_id, message_type)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "VRChat tool request failed")
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |this, cx| {
                if this.request_id != request {
                    return;
                }
                match result {
                    Ok(json) => this.rows = normalize_rows(&json, message_type),
                    Err(message) => {
                        this.rows.clear();
                        this.error = if message.trim().is_empty() {
                            t(
                                "dialog.edit_invite_messages.error.failed_to_load_templates",
                                cx,
                            )
                            .to_string()
                        } else {
                            message
                        };
                    }
                }
                this.loading = false;
                // The cooldown labels count from the fresh rows.
                this.now_ms = now_ms();
                cx.notify();
            });
        })
        .detach();
    }

    /// `save`: `saveInviteMessage` (`vrchatToolsRepository.editInviteMessage`,
    /// the VRChat API's message edit), then a reload. `done` gets the
    /// outcome. Only a user's own click on Save reaches this.
    ///
    /// `done` never runs inside this call: the caller is in its own update,
    /// and `done` updates it again.
    pub fn save(
        &mut self,
        row: &InviteMessageRow,
        message: String,
        done: impl FnOnce(Result<(), String>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let user_id = self.current_user_id(cx);
        match check_save(&user_id, row, &message) {
            SaveCheck::Invalid => {
                let text = t(
                    "dialog.edit_invite_messages.description.slot_must_be_number",
                    cx,
                );
                cx.defer(move |cx| done(Err(text.to_string()), cx));
                return;
            }
            SaveCheck::Unchanged => {
                self.reload(cx);
                cx.defer(move |cx| done(Ok(()), cx));
                return;
            }
            SaveCheck::Send => {}
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            let text = t(
                "dialog.edit_invite_messages.error.failed_to_update_template",
                cx,
            );
            cx.defer(move |cx| done(Err(text.to_string()), cx));
            return;
        };
        let (message_type, row) = (self.message_type, row.clone());
        let update_failed = t("dialog.edit_invite_messages.error.update_failed", cx).to_string();
        cx.spawn(async move |this, cx| {
            let slot = i32::try_from(row.slot).unwrap_or(i32::MAX);
            let sent = row.clone();
            let result = backend
                .call_async(move |h| async move {
                    let response = h
                        .vrchat_remote()
                        .edit_invite_message(user_id, message_type, slot, message)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "VRChat tool request failed")
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let outcome = match result {
                Ok(json) if edit_took_effect(&json, &sent) => Ok(()),
                Ok(_) => Err(update_failed),
                Err(message) => Err(message),
            };
            cx.update(|cx| {
                if outcome.is_ok() {
                    revisions::bump(Topic::InviteMessages, cx);
                    // This list loads now; the others when next drawn.
                    let _ = this.update(cx, |this, cx| {
                        this.seen.mark();
                        this.reload(cx);
                    });
                }
                done(outcome, cx);
            });
        })
        .detach();
    }
}
