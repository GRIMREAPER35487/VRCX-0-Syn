//! `UserNoteMemoDialog` with `useUserDialogMemoState`: edit the VRChat note
//! (`appVrchatToolsUserNoteSave`, 256 characters) and the local memo
//! (`memo_save_user`) in one dialog. Both are saved together; the dialog
//! closes when both succeed, and keeps what was saved when one fails.

use std::rc::Rc;

use gpui::{div, prelude::*, App, Context, Entity, SharedString, Window};
use gpui_component::input::TextareaState;
use vrcx_0_core::OwnerId;
use vrcx_0_native_kit::components::{Button, ButtonVariant};
use vrcx_0_native_kit::forms::{field, field_description, field_group, label};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{text_area, textarea_state};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::text;

use super::parts::{call, footer, header, response_ok};
use crate::entity::actions::toast;
use crate::entity::AppSession;
use crate::revisions::{self, Topic};
use crate::session::Session;

const DIALOG_ID: &str = "user-note-memo-dialog";
/// `sm:max-w-xl`.
const DIALOG_WIDTH: f32 = 576.;
/// `maxLength={256}`.
pub(super) const NOTE_MAX: usize = 256;

/// What a save changed: the user, then the note and the memo that were
/// saved (`None` when that part did not save or did not change).
pub(crate) type OnSaved = Rc<dyn Fn(&str, Option<String>, Option<String>, &mut App)>;

/// `createMemoDialogState`'s fields.
pub struct NoteMemoDialog {
    session: Entity<Session>,
    target_user_id: String,
    target_label: String,
    original_note: String,
    note: Entity<TextareaState>,
    memo: Entity<TextareaState>,
    saving: bool,
    on_saved: OnSaved,
}

/// `slice(0, 256)`, by characters.
pub(super) fn clamp_note(note: &str) -> String {
    note.chars().take(NOTE_MAX).collect()
}

impl NoteMemoDialog {
    #[allow(clippy::too_many_arguments)]
    fn new(
        session: Entity<Session>,
        target_user_id: String,
        target_label: String,
        note: String,
        memo: String,
        on_saved: OnSaved,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let original_note = clamp_note(&note);
        let note_state = textarea_state("", window, cx);
        note_state.update(cx, |s, cx| s.set_value(original_note.clone(), window, cx));
        let memo_state = textarea_state("", window, cx);
        memo_state.update(cx, |s, cx| s.set_value(memo, window, cx));
        // `onNoteChange`: `slice(0, 256)`, and the counter follows.
        cx.observe_in(&note_state, window, |_, state, window, cx| {
            let value = state.read(cx).value().to_string();
            if value.chars().count() > NOTE_MAX {
                let clamped = clamp_note(&value);
                state.update(cx, |s, cx| s.set_value(clamped, window, cx));
            }
            cx.notify();
        })
        .detach();
        Self {
            session,
            target_user_id,
            target_label,
            original_note,
            note: note_state,
            memo: memo_state,
            saving: false,
            on_saved,
        }
    }

    /// `saveMemoDialog`.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let user_id = self.target_user_id.trim().to_string();
        if user_id.is_empty() || self.saving {
            return;
        }
        let next_note = clamp_note(self.note.read(cx).value().as_ref());
        let next_memo = self.memo.read(cx).value().to_string();
        let note_changed = next_note != self.original_note;
        self.saving = true;
        super::super::host::set_busy(DIALOG_ID, true, cx);
        cx.notify();
        let backend = self.session.read(cx).backend.clone();
        let (note_user, note_text, memo_user, memo_text) = (
            user_id.clone(),
            next_note.clone(),
            user_id.clone(),
            next_memo,
        );
        let on_saved = self.on_saved.clone();
        let owner = OwnerId::new(self.session.read(cx).user_id.to_string());
        let display_name = self.target_label.clone();
        cx.spawn_in(window, async move |this, cx| {
            // `Promise.allSettled([noteSave, memoSave])`.
            let result = call(backend, move |h| async move {
                let note: Result<(), String> = if note_changed {
                    let target = note_user.clone();
                    let saved = match h
                        .vrchat_remote()
                        .save_user_note(note_user, note_text.clone())
                        .await
                    {
                        Ok(response) => response_ok(response.status, &response.data),
                        Err(e) => Err(e.to_string()),
                    };
                    if saved.is_ok() {
                        // The cached user still holds the old note.
                        h.invalidate_user_query_cache(&target).await;
                        // The copy the friend list searches.
                        let _ = h.local_data().memo_save_user_note(
                            owner,
                            target,
                            display_name,
                            note_text,
                        );
                    }
                    saved
                } else {
                    Ok(())
                };
                let memo: Result<String, String> = h
                    .local_data()
                    .memo_save_user(memo_user, memo_text)
                    .map(|r| r.memo)
                    .map_err(|e| e.to_string());
                Ok((note, memo))
            })
            .await;
            let (note_result, memo_result) = match result {
                Ok(pair) => pair,
                Err(e) => (Err(e.clone()), Err(e)),
            };
            // Told to the app even when the dialog was closed meanwhile.
            let _ = cx.update(|window, cx| {
                let saved_note = (note_changed && note_result.is_ok()).then(|| next_note.clone());
                let saved_memo = memo_result.as_ref().ok().cloned();
                let note_saved = note_result.is_ok();
                let succeeded = note_saved && memo_result.is_ok();
                let error = note_result
                    .err()
                    .or_else(|| memo_result.as_ref().err().cloned());
                if saved_note.is_some() || saved_memo.is_some() {
                    revisions::bump(Topic::Notes, cx);
                }
                on_saved(&user_id, saved_note, saved_memo.clone(), cx);
                if succeeded {
                    let memo = saved_memo.unwrap_or_default();
                    let key = if memo.is_empty() {
                        "dialog.user.toast.memo_cleared"
                    } else {
                        "dialog.user.toast.memo_saved"
                    };
                    let text = t(key, cx);
                    toast(ToastKind::Success, text, cx);
                } else {
                    let text: SharedString = match error.filter(|e| !e.trim().is_empty()) {
                        Some(e) => e.into(),
                        None => t("dialog.user.toast.failed_to_save_memo", cx),
                    };
                    toast(ToastKind::Error, text, cx);
                }
                let _ = this.update(cx, |d, cx| {
                    d.saving = false;
                    super::super::host::set_busy(DIALOG_ID, false, cx);
                    if note_saved {
                        d.original_note = next_note;
                    }
                    if succeeded {
                        super::super::host::close(DIALOG_ID, window, cx);
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
}

impl Render for NoteMemoDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let description =
            (!self.target_label.is_empty()).then(|| SharedString::from(self.target_label.clone()));
        let head = header(t("dialog.user.note_memo.header", cx), description, cx);
        let count = self.note.read(cx).value().chars().count();
        let saving = self.saving;
        div().flex().flex_col().gap(px(16.)).child(head).child(
            field_group()
                .child(
                    field()
                        .child(label(t("dialog.user.info.note", cx), cx))
                        .child(
                            div()
                                .when(saving, |el| el.opacity(0.5))
                                .child(text_area(&self.note, window, cx)),
                        )
                        .child(
                            field_description(format!("{count}/{NOTE_MAX}"), cx)
                                .flex()
                                .justify_end()
                                .text_size(px(text::XS)),
                        ),
                )
                .child(
                    field()
                        .child(label(t("dialog.user.info.memo", cx), cx))
                        .child(
                            div()
                                .when(saving, |el| el.opacity(0.5))
                                .child(text_area(&self.memo, window, cx)),
                        ),
                ),
        )
    }
}

fn dialog_footer(state: &Entity<NoteMemoDialog>, cx: &App) -> gpui::AnyElement {
    let saving = state.read(cx).saving;
    let save = state.clone();
    footer(cx)
        .child(
            Button::new("user-note-memo-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Outline)
                .disabled(saving)
                .on_click(|_, window, cx| super::super::host::close(DIALOG_ID, window, cx)),
        )
        .child(
            Button::new("user-note-memo-save", t("common.actions.save", cx))
                .loading(saving)
                .disabled(saving)
                .on_click(move |_, window, cx| save.update(cx, |d, cx| d.save(window, cx))),
        )
        .into_any_element()
}

/// `editMemo`: opens the dialog for the profile's note and the memo.
pub(crate) fn open(
    user_id: String,
    label: String,
    note: String,
    memo: String,
    on_saved: OnSaved,
    window: &mut Window,
    cx: &mut App,
) {
    if user_id.trim().is_empty() {
        return;
    }
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    let state =
        cx.new(|cx| NoteMemoDialog::new(session, user_id, label, note, memo, on_saved, window, cx));
    let footer_state = state.clone();
    super::super::host::open(
        DIALOG_ID,
        state,
        super::super::host::DialogSpec::popover(|viewport| {
            DIALOG_WIDTH.min(f32::from(viewport.width) - 32.)
        })
        .footer(move |_, cx| dialog_footer(&footer_state, cx)),
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_note_is_capped_at_256_characters() {
        let long: String = "あ".repeat(300);
        assert_eq!(clamp_note(&long).chars().count(), NOTE_MAX);
        assert_eq!(clamp_note("short"), "short");
    }
}
