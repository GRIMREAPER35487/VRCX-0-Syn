//! `NoteExportDialog` (`NoteExportDialog.tsx`): the local user memos that
//! differ from the VRChat notes, editable and skippable, and the export run
//! that writes them to VRChat (`appNoteExportStart` / `Status` / `Cancel`,
//! `NoteExportRuntime`). Only the Export button starts a run; closing the
//! dialog cancels an active one.
//!
//! The current note of every friend with a memo is read first (`users/{id}`,
//! one at a time). A note that could not be read is shown as unknown, and its
//! row is only exported when the user includes it.
//!
//! The `noteExportStatus` event is not forwarded to the app session, so the
//! status is polled while a run is active.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui::{
    div, list, prelude::*, relative, AnyElement, App, AsyncApp, Context, Entity, FontWeight,
    ListAlignment, ListState, SharedString, Subscription, Task, Window,
};
use gpui_component::input::{InputEvent, Textarea, TextareaState};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use serde_json::{json, Value};
use vrcx_0_application::social::{
    NoteExportItemState, NoteExportItemStatus, NoteExportStartInput, NoteExportState,
    NoteExportStatus,
};
use vrcx_0_core::OwnerId;
use vrcx_0_native_kit::components::{icon, spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use super::super::chrome::width_3xl;
use super::super::host;
use super::export_lists::{current_user_id, dialog_header, friend_ids, memo_map};
use crate::backend::Backend;
use crate::entity::actions::{image_preview, open_user, toast};
use crate::entity::compare::name_or_id;
use crate::entity::user::image_url;
use crate::revisions::{self, Topic};
use crate::session::Session;

const DIALOG: &str = "tool-note-export";
/// `NOTE_CHAR_LIMIT`, `NOTE_CHAR_WARN`, `LIMITATION_KEYS`.
const NOTE_CHAR_LIMIT: usize = 256;
const NOTE_CHAR_WARN: usize = 230;
const LIMITATION_KEYS: [u32; 6] = [3, 4, 5, 6, 7, 8];
/// More rows than this always overflow the dialog, so they are virtualized.
const VIRTUAL_ROWS: usize = 30;
/// How often a running export is read.
const POLL: Duration = Duration::from_millis(500);
/// Between two reads of a current note.
const READ_INTERVAL: Duration = Duration::from_millis(500);

/// `normalizeExportMemo`: line breaks become spaces.
pub fn normalize_export_memo(value: &str) -> String {
    value.replace(['\r', '\n'], " ")
}

/// `truncateExportMemo`: the first 256 characters of the normalized memo.
pub fn truncate_export_memo(value: &str) -> String {
    normalize_export_memo(value)
        .chars()
        .take(NOTE_CHAR_LIMIT)
        .collect()
}

/// The memo and caret after a change to a memo that was `previous`, with the
/// caret at byte `cursor` of `raw`. Over the limit, what was just typed or
/// pasted is dropped (`maxLength`), then the end.
fn fit_memo(previous: &str, raw: &str, cursor: usize) -> (String, usize) {
    let text = normalize_export_memo(raw);
    let length = text.chars().count();
    let excess = length.saturating_sub(NOTE_CHAR_LIMIT);
    let typed = length.saturating_sub(previous.chars().count());
    let before = text.get(..cursor).unwrap_or(&text);
    let start = match excess.min(typed) {
        0 => before.len(),
        cut => before
            .char_indices()
            .rev()
            .nth(cut - 1)
            .map_or(0, |(ix, _)| ix),
    };
    let kept = format!("{}{}", &before[..start], &text[before.len()..]);
    let clean = truncate_export_memo(&kept);
    let caret = start.min(clean.len());
    (clean, caret)
}

/// `memoCounterClass`: the counter's colour by length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Counter {
    Limit,
    Warn,
    Normal,
}

fn counter_level(length: usize) -> Counter {
    if length >= NOTE_CHAR_LIMIT {
        Counter::Limit
    } else if length >= NOTE_CHAR_WARN {
        Counter::Warn
    } else {
        Counter::Normal
    }
}

/// What a `users/{id}` reply says about the note.
#[derive(Clone, Debug, PartialEq, Eq)]
enum NoteRead {
    Note(String),
    Unknown,
    /// 429: no more reads.
    RateLimited,
}

fn note_read(reply: Option<(i32, &str)>) -> NoteRead {
    match reply {
        Some((429, _)) => NoteRead::RateLimited,
        Some((200..=299, data)) => serde_json::from_str::<Value>(data)
            .ok()
            .and_then(|user| user.get("note")?.as_str().map(str::to_string))
            .map_or(NoteRead::Unknown, NoteRead::Note),
        _ => NoteRead::Unknown,
    }
}

/// Whether a row is exported: one with a known note unless the user skipped
/// it, one with an unknown note only when the user included it.
fn is_included(note_known: bool, toggled: bool) -> bool {
    note_known != toggled
}

/// Whether VRChat already holds what `memo` would write.
fn already_exported(note: &str, memo: &str) -> bool {
    note == truncate_export_memo(memo)
}

/// Whether a run is still going.
fn is_active(state: &NoteExportState) -> bool {
    matches!(
        state,
        NoteExportState::Running | NoteExportState::Cancelling
    )
}

/// Drops the cached users, which still hold the old note, and keeps the local
/// copies of the written notes, then announces them.
async fn announce_notes(
    backend: Backend,
    owner: OwnerId,
    items: Vec<NoteExportItemStatus>,
    cx: &mut AsyncApp,
) {
    backend
        .call_async(move |h| async move {
            for item in items {
                h.invalidate_user_query_cache(&item.user_id).await;
                if item.state == NoteExportItemState::Succeeded {
                    let _ = h.local_data().memo_save_user_note(
                        owner.clone(),
                        item.user_id,
                        item.display_name,
                        item.note,
                    );
                }
            }
        })
        .await;
    cx.update(|cx| revisions::bump(Topic::Notes, cx));
}

/// Cancels the run, waits for the save on its way to land and announces what
/// was written before the dialog closed.
fn cancel_and_announce(backend: Backend, owner: OwnerId, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut status = backend.call(|h| h.cancel_note_export()).await;
        // Half a minute at most.
        for _ in 0..60 {
            if !status.as_ref().is_some_and(|s| is_active(&s.status)) {
                break;
            }
            cx.background_executor().timer(POLL).await;
            status = backend.call(|h| h.note_export_status()).await;
        }
        let items = status.map(|s| s.items).unwrap_or_default();
        announce_notes(backend, owner, items, cx).await;
    })
    .detach();
}

/// A `NoteExportRow`.
#[derive(Clone)]
struct Row {
    id: String,
    name: String,
    memo: String,
    /// `ref.iconUrl` and `ref.note`; `None` while the note is unknown.
    icon_url: String,
    remote_note: Option<String>,
}

struct NoteExportDialog {
    session: Entity<Session>,
    rows: Vec<Row>,
    /// The scroll position of a long list of `rows`, one item per row.
    list: ListState,
    inputs: HashMap<String, Entity<TextareaState>>,
    subscriptions: Vec<Subscription>,
    loading: bool,
    progress: (u32, u32),
    errors: String,
    /// The rows whose include button was pressed an odd number of times
    /// ([`is_included`]).
    toggled: HashSet<String>,
    /// The account the rows and `notes` belong to.
    owner: String,
    /// The current notes read while the dialog is open.
    notes: HashMap<String, String>,
    /// The read of the current notes; dropping it stops it.
    reading: Option<Task<()>>,
    active_run_id: String,
    terminal_run_id: String,
    /// Bumped on every `refreshRows` (`refreshRequestRef`).
    refresh_request: u64,
    /// Bumped to end a poll loop.
    poll_generation: u64,
}

/// Opens the dialog (`initializeExportDialog`).
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let owner = current_user_id(session.read(cx));
    let dialog = cx.new(|_| NoteExportDialog {
        session: session.clone(),
        rows: Vec::new(),
        list: ListState::new(0, ListAlignment::Top, px(400.)),
        inputs: HashMap::new(),
        subscriptions: Vec::new(),
        loading: false,
        progress: (0, 0),
        errors: String::new(),
        toggled: HashSet::new(),
        owner,
        notes: HashMap::new(),
        reading: None,
        active_run_id: String::new(),
        terminal_run_id: String::new(),
        refresh_request: 0,
        poll_generation: 0,
    });
    let closing = dialog.clone();
    let mut spec = host::DialogSpec::popover(width_3xl);
    // Closing still cancels an active run.
    spec.on_close = Some(Box::new(move |_, cx| {
        let (session, active) = {
            let d = closing.read(cx);
            (d.session.clone(), !d.active_run_id.is_empty())
        };
        closing.update(cx, |d, _| {
            d.refresh_request += 1;
            d.poll_generation += 1;
            d.reading = None;
        });
        if active {
            let s = session.read(cx);
            let owner = OwnerId::new(s.user_id.to_string());
            if let Some(backend) = s.backend.clone() {
                cancel_and_announce(backend, owner, cx);
            }
        }
    }));
    host::open(DIALOG, dialog.clone(), spec, window, cx);
    dialog.update(cx, |d, cx| d.initialize(window, cx));
}

impl NoteExportDialog {
    /// The `useEffect` body: the running export when there is one, else
    /// the rows.
    fn initialize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let status = backend.call(|h| h.note_export_status()).await;
            let _ = this.update_in(cx, |d, window, cx| match status {
                Some(status) if is_active(&status.status) => {
                    d.apply_status(status, window, cx);
                    d.start_polling(window, cx);
                }
                _ => d.refresh_rows(window, cx),
            });
        })
        .detach();
    }

    /// `refreshRows`: the memos that differ from the VRChat notes.
    fn refresh_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.refresh_request += 1;
        let request = self.refresh_request;
        self.reading = None;
        self.loading = true;
        self.progress = (0, 0);
        self.errors.clear();
        cx.notify();
        let (ids, user, friends): (Vec<String>, String, HashMap<String, (String, String)>) = {
            let s = self.session.read(cx);
            let friends = s
                .roster
                .friends
                .iter()
                .map(|(id, f)| (id.clone(), (f.display_name.clone(), f.icon_url.clone())))
                .collect();
            (friend_ids(s), current_user_id(s), friends)
        };
        if user != self.owner {
            self.owner = user;
            self.notes.clear();
        }
        cx.spawn_in(window, async move |this, cx| {
            let memos = backend.call(memo_map).await;
            let _ = this.update_in(cx, |d, window, cx| {
                if request != d.refresh_request {
                    return;
                }
                let Some(memos) = memos else {
                    d.loading = false;
                    cx.notify();
                    load_failed(cx);
                    return;
                };
                let memos: HashMap<String, String> = memos.into_iter().collect();
                let mut rows = Vec::new();
                for id in &ids {
                    let Some((display_name, icon_url)) = friends.get(id) else {
                        continue;
                    };
                    let memo = normalize_export_memo(memos.get(id).map_or("", String::as_str));
                    let note = d.notes.get(id);
                    if memo.is_empty() || note.is_some_and(|n| already_exported(n, &memo)) {
                        continue;
                    }
                    rows.push(Row {
                        id: id.clone(),
                        name: name_or_id(display_name, id),
                        memo,
                        icon_url: icon_url.clone(),
                        remote_note: note.cloned(),
                    });
                }
                d.set_rows(rows, window, cx);
                d.toggled.clear();
                d.read_notes(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads the notes still unknown, one at a time, until a 429, another
    /// account or the dialog's Cancel or close.
    fn read_notes(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self
            .rows
            .iter()
            .filter(|r| r.remote_note.is_none())
            .map(|r| r.id.clone())
            .collect();
        let backend = self.session.read(cx).backend.clone();
        let (false, Some(backend)) = (ids.is_empty(), backend) else {
            self.loading = false;
            return;
        };
        self.progress = (0, ids.len() as u32);
        self.reading = Some(cx.spawn(async move |this, cx| {
            for (index, id) in ids.into_iter().enumerate() {
                if index > 0 {
                    cx.background_executor().timer(READ_INTERVAL).await;
                }
                if !this.update(cx, |d, cx| d.same_account(cx)).unwrap_or(false) {
                    break;
                }
                let target = id.clone();
                let reply = backend
                    .call_async(move |h| async move {
                        h.get_user_via_cache(target, false, true, Some(true))
                            .await
                            .ok()
                    })
                    .await
                    .flatten();
                let read = note_read(reply.as_ref().map(|r| (r.status, r.data.as_str())));
                if !this
                    .update(cx, |d, cx| d.apply_note(&id, read, cx))
                    .unwrap_or(false)
                {
                    break;
                }
            }
            let _ = this.update(cx, |d, cx| {
                d.loading = false;
                if d.same_account(cx) && d.rows.iter().any(|r| r.remote_note.is_none()) {
                    load_failed(cx);
                }
                cx.notify();
            });
        }));
    }

    fn same_account(&self, cx: &App) -> bool {
        current_user_id(self.session.read(cx)) == self.owner
    }

    /// Takes one read, dropping the row when VRChat already holds its memo.
    /// `false` ends the reading.
    fn apply_note(&mut self, id: &str, read: NoteRead, cx: &mut Context<Self>) -> bool {
        let note = match read {
            NoteRead::Note(note) => note,
            NoteRead::Unknown => {
                self.progress.0 += 1;
                cx.notify();
                return true;
            }
            NoteRead::RateLimited => return false,
        };
        self.progress.0 += 1;
        self.notes.insert(id.to_string(), note.clone());
        if let Some(ix) = self.rows.iter().position(|r| r.id == id) {
            if already_exported(&note, &self.rows[ix].memo) {
                self.rows.remove(ix);
                self.list.splice(ix..ix + 1, 0);
                self.inputs.remove(id);
            } else {
                self.rows[ix].remote_note = Some(note);
                // Its height changed.
                self.list.splice(ix..ix + 1, 1);
            }
        }
        cx.notify();
        true
    }

    /// Replaces the rows and gives each a memo field.
    fn set_rows(&mut self, rows: Vec<Row>, window: &mut Window, cx: &mut Context<Self>) {
        self.inputs.clear();
        self.subscriptions.clear();
        for row in &rows {
            let memo = row.memo.clone();
            let state = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .default_value(memo)
                    .auto_grow(2, 2)
            });
            let id = row.id.clone();
            self.subscriptions.push(cx.subscribe_in(
                &state,
                window,
                move |d, state, event: &InputEvent, window, cx| {
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }
                    let Some(row) = d.rows.iter_mut().find(|r| r.id == id) else {
                        return;
                    };
                    let (raw, cursor) = {
                        let s = state.read(cx);
                        (s.value().to_string(), s.cursor())
                    };
                    let (clean, caret) = fit_memo(&row.memo, &raw, cursor);
                    if clean != raw {
                        let value = clean.clone();
                        state.update(cx, |s, cx| {
                            s.set_value(value, window, cx);
                            s.set_selected_range(caret..caret, cx);
                        });
                    }
                    row.memo = clean;
                    cx.notify();
                },
            ));
            self.inputs.insert(row.id.clone(), state);
        }
        self.list.reset(rows.len());
        self.rows = rows;
    }

    /// `applyExportStatus`.
    fn apply_status(
        &mut self,
        status: NoteExportStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = is_active(&status.status);
        if active && self.terminal_run_id == status.run_id {
            return;
        }
        if self.active_run_id.is_empty() && !status.run_id.is_empty() {
            self.active_run_id = status.run_id.clone();
        }
        if self.active_run_id != status.run_id {
            return;
        }
        for item in &status.items {
            if item.state == NoteExportItemState::Succeeded {
                self.notes.insert(item.user_id.clone(), item.note.clone());
            }
        }
        let succeeded: HashSet<&str> = status
            .items
            .iter()
            .filter(|i| i.state == NoteExportItemState::Succeeded)
            .map(|i| i.user_id.as_str())
            .collect();
        if self.rows.is_empty() {
            let rows = status
                .items
                .iter()
                .filter(|i| i.state != NoteExportItemState::Succeeded)
                .map(|i| Row {
                    id: i.user_id.clone(),
                    name: name_or_id(&i.display_name, &i.user_id),
                    memo: i.note.clone(),
                    icon_url: String::new(),
                    remote_note: self.notes.get(&i.user_id).cloned(),
                })
                .collect();
            self.set_rows(rows, window, cx);
        } else {
            // From the end, so the list keeps its place.
            for ix in (0..self.rows.len()).rev() {
                if succeeded.contains(self.rows[ix].id.as_str()) {
                    self.rows.remove(ix);
                    self.list.splice(ix..ix + 1, 0);
                }
            }
            self.inputs.retain(|id, _| !succeeded.contains(id.as_str()));
        }
        self.progress = (status.processed, status.total);
        self.loading = active;
        if let Some(failed) = status
            .items
            .iter()
            .find(|i| i.state == NoteExportItemState::Failed)
        {
            let name = name_or_id(&failed.display_name, &failed.user_id);
            let reason = failed
                .error
                .clone()
                .filter(|e| !e.is_empty())
                .or_else(|| status.last_error.clone().filter(|e| !e.is_empty()))
                .unwrap_or_else(|| {
                    t("dialog.note_export.failed_to_update_local_note", cx).to_string()
                });
            self.errors = format!("Name: {name}\n{reason}\n\n");
        }
        if !active {
            self.terminal_run_id = status.run_id;
            self.active_run_id.clear();
            self.poll_generation += 1;
            let items: Vec<NoteExportItemStatus> = status
                .items
                .iter()
                .filter(|i| i.state == NoteExportItemState::Succeeded)
                .cloned()
                .collect();
            let s = self.session.read(cx);
            let owner = OwnerId::new(s.user_id.to_string());
            if let (false, Some(backend)) = (items.is_empty(), s.backend.clone()) {
                cx.spawn(async move |_, cx| announce_notes(backend, owner, items, cx).await)
                    .detach();
            }
        }
        cx.notify();
    }

    /// Reads the status until the run ends.
    fn start_polling(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.poll_generation += 1;
        let generation = self.poll_generation;
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(POLL).await;
            let status = backend.call(|h| h.note_export_status()).await;
            let Ok(keep) = this.update_in(cx, |d, window, cx| {
                if d.poll_generation != generation {
                    return false;
                }
                if let Some(status) = status {
                    d.apply_status(status, window, cx);
                }
                d.poll_generation == generation
            }) else {
                break;
            };
            if !keep {
                break;
            }
        })
        .detach();
    }

    /// `exportNotes`.
    fn export_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The rows of another account are never written.
        if !self.same_account(cx) {
            self.refresh_rows(window, cx);
            return;
        }
        let snapshot: Vec<Row> = self
            .rows
            .iter()
            .rev()
            .filter(|r| self.included(r))
            .cloned()
            .collect();
        if snapshot.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.reading = None;
        self.loading = true;
        self.progress = (0, snapshot.len() as u32);
        self.errors.clear();
        self.terminal_run_id.clear();
        cx.notify();
        let items: Vec<_> = snapshot
            .iter()
            .map(|r| {
                json!({
                    "userId": r.id,
                    "displayName": r.name,
                    "note": truncate_export_memo(&r.memo),
                })
            })
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            let result = backend
                .call(move |h| {
                    let input: NoteExportStartInput =
                        serde_json::from_value(json!({ "items": items }))
                            .map_err(|e| e.to_string())?;
                    h.start_note_export(input).map_err(|e| e.to_string())?;
                    Ok::<NoteExportStatus, String>(h.note_export_status())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update_in(cx, |d, window, cx| match result {
                Ok(status) => {
                    d.apply_status(status, window, cx);
                    d.start_polling(window, cx);
                }
                Err(error) => {
                    let fallback = t("dialog.note_export.failed_to_update_local_note", cx);
                    d.errors = vrcx_0_native_kit::layout::user_facing_error(&error, &fallback);
                    d.loading = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `cancelExport`.
    fn cancel_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Cancel while the notes are read stops the reading.
        if self.reading.take().is_some() {
            self.loading = false;
            cx.notify();
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let status = backend.call(|h| h.cancel_note_export()).await;
            let _ = this.update_in(cx, |d, window, cx| {
                if let Some(status) = status {
                    d.apply_status(status, window, cx);
                }
            });
        })
        .detach();
    }

    fn toggle_skip(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.toggled.remove(id) {
            self.toggled.insert(id.to_string());
        }
        cx.notify();
    }

    fn included(&self, row: &Row) -> bool {
        is_included(row.remote_note.is_some(), self.toggled.contains(&row.id))
    }

    fn included_count(&self) -> usize {
        self.rows.iter().filter(|r| self.included(r)).count()
    }
}

/// The toast for memos or notes that could not be read.
fn load_failed(cx: &mut App) {
    let text = t(
        "host.tools_dialogs.toast.failed_to_load_memo_export_rows",
        cx,
    );
    toast(ToastKind::Error, text, cx);
}

impl NoteExportDialog {
    fn limitations(&self, cx: &App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let items: Vec<AnyElement> = LIMITATION_KEYS
            .iter()
            .map(|key| {
                let line = t(&format!("dialog.note_export.description{key}"), cx);
                // `.replace(/^[-•]\s*/, '')`.
                let line = line.trim_start_matches(['-', '•']).trim_start().to_string();
                div()
                    .flex()
                    .gap(px(6.))
                    .w(relative(0.5))
                    .pr(px(10.))
                    .text_size(px(text::XS))
                    .line_height(px(text::XS * 1.375))
                    .text_color(p.alpha("muted-foreground", 80.))
                    .child(
                        div()
                            .mt(px(1.))
                            .text_color(p.alpha("muted-foreground", 40.))
                            .child("\u{2022}"),
                    )
                    .child(div().min_w_0().flex_1().child(line))
                    .into_any_element()
            })
            .collect();
        div()
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.alpha("muted", 40.))
            .p(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(text::XS))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.get("muted-foreground"))
                    .child(icon("triangle-alert", 14., p.get("muted-foreground")))
                    .child(t("dialog.note_export.description2", cx)),
            )
            .child(
                div()
                    .mt(px(8.))
                    .flex()
                    .flex_wrap()
                    .gap_y(px(4.))
                    .children(items),
            )
            .into_any_element()
    }

    fn actions_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let included = self.included_count();
        let loading = self.loading;
        let (export, refresh, cancel) = (cx.entity(), cx.entity(), cx.entity());
        let label = if included > 0 {
            format!("{} {included}", t("dialog.note_export.export", cx))
        } else {
            t("dialog.note_export.export", cx).to_string()
        };
        let percent = if self.progress.1 > 0 {
            (f64::from(self.progress.0) / f64::from(self.progress.1) * 100.0).round() as f32
        } else {
            0.
        };
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                Button::new("note-export-start", label)
                    .disabled(loading || included == 0)
                    .on_click(move |_, window, cx| {
                        export.update(cx, |d, cx| d.export_notes(window, cx))
                    }),
            )
            .child(
                Button::new("note-export-refresh", t("dialog.note_export.refresh", cx))
                    .variant(ButtonVariant::Outline)
                    .icon("refresh-cw")
                    .disabled(loading)
                    .on_click(move |_, window, cx| {
                        refresh.update(cx, |d, cx| d.refresh_rows(window, cx))
                    }),
            );
        if loading {
            row = row
                .child(
                    Button::new("note-export-cancel", t("dialog.note_export.cancel", cx))
                        .variant(ButtonVariant::Outline)
                        .on_click(move |_, window, cx| {
                            cancel.update(cx, |d, cx| d.cancel_export(window, cx))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w(px(160.))
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .h(px(4.))
                                .rounded_full()
                                .overflow_hidden()
                                .bg(p.get("muted"))
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(percent.clamp(0., 100.) / 100.))
                                        .bg(p.get("primary")),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(text::XS))
                                .text_color(p.get("muted-foreground"))
                                .child(format!("{}/{}", self.progress.0, self.progress.1)),
                        ),
                );
        }
        row.into_any_element()
    }

    fn errors_alert(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.errors.is_empty() {
            return None;
        }
        let p = theme(cx).palette().clone();
        let clear = cx.entity();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .w_full()
                .px(px(10.))
                .py(px(8.))
                .rounded(radius_lg())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.get("card"))
                .child(
                    div()
                        .text_size(px(text::XS))
                        .text_color(p.alpha("destructive", 90.))
                        .child(self.errors.clone()),
                )
                .child(
                    div().flex().justify_end().child(
                        Button::new(
                            "note-export-clear-errors",
                            t("dialog.note_export.clear_errors", cx),
                        )
                        .size(ButtonSize::Sm)
                        .variant(ButtonVariant::Outline)
                        .on_click(move |_, _, cx| {
                            clear.update(cx, |d, cx| {
                                d.errors.clear();
                                cx.notify();
                            })
                        }),
                    ),
                )
                .into_any_element(),
        )
    }

    fn row_card(&self, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let skipped = !self.included(row);
        let loading = self.loading;
        let endpoint = self.session.read(cx).endpoint.clone();
        let sized = |size| {
            if row.icon_url.is_empty() {
                String::new()
            } else {
                image_url(&row.icon_url, size, &endpoint)
            }
        };
        let (thumb, full) = (sized(64), sized(512));
        let circle = |inner: Option<AnyElement>| {
            div()
                .flex_none()
                .size(px(44.))
                .rounded_full()
                .overflow_hidden()
                .border_1()
                .border_color(p.get("border"))
                .bg(p.get("muted"))
                .children(inner)
        };
        let avatar = if thumb.is_empty() {
            circle(None).into_any_element()
        } else {
            let (title, url) = (row.name.clone(), full);
            circle(Some(
                RemoteImage::new(thumb)
                    .size_hint(44.)
                    .rounded(22.)
                    .fallback(div().size_full().rounded_full().bg(p.get("muted")))
                    .into_any_element(),
            ))
            .id(SharedString::from(format!("note-export-thumb-{}", row.id)))
            .cursor_pointer()
            .on_click(move |_, window, cx| {
                if !url.is_empty() {
                    image_preview((url.clone(), title.clone()), window, cx);
                }
            })
            .into_any_element()
        };

        let (open_id, open_name) = (row.id.clone(), row.name.clone());
        let name_button = div()
            .id(SharedString::from(format!("note-export-name-{}", row.id)))
            .min_w_0()
            .truncate()
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .child(row.name.clone())
            .on_click(move |_, window, cx| {
                open_user((open_id.clone(), open_name.clone()), window, cx)
            });

        let toggle = cx.entity();
        let toggle_id = row.id.clone();
        let (label_key, icon_name) = if skipped {
            ("dialog.note_export.include", "rotate-ccw")
        } else {
            ("table.import.skip_export", "x")
        };
        let toggle_button = hint_tooltip(
            SharedString::from(format!("note-export-skip-tip-{}", row.id)),
            Button::new(
                SharedString::from(format!("note-export-skip-{}", row.id)),
                "",
            )
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconSm)
            .icon(icon_name)
            .text_color(if skipped {
                p.get("primary")
            } else {
                p.get("muted-foreground")
            })
            .hover_text_color(if skipped {
                p.get("primary")
            } else {
                p.get("destructive")
            })
            .disabled(loading)
            .on_click(move |_, _, cx| {
                toggle.update(cx, |d, cx| d.toggle_skip(&toggle_id, cx));
            }),
            t(label_key, cx),
        );

        let mut column = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(name_button)
                    .child(toggle_button),
            );
        let current = match &row.remote_note {
            Some(note) if note.trim().is_empty() => None,
            Some(note) => Some((SharedString::from(note.trim().to_string()), true)),
            None => Some((t("view.activity.access.unknown", cx), false)),
        };
        if let Some((note, known)) = current {
            column = column.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .min_w_0()
                    .rounded(radius_md())
                    .border_1()
                    .border_color(p.alpha("destructive", 25.))
                    .bg(p.alpha("destructive", 5.))
                    .px(px(10.))
                    .py(px(6.))
                    .child(
                        div()
                            .flex_none()
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.alpha("destructive", 70.))
                            .child("\u{2212}"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.alpha("destructive", 70.))
                                    .child(t("dialog.note_export.current_note", cx).to_uppercase()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(text::XS))
                                    .text_color(p.alpha("destructive", 90.))
                                    .when(known, |el| el.line_through())
                                    .child(note),
                            ),
                    ),
            );
        }
        if let Some(state) = self.inputs.get(&row.id) {
            column = column.child(
                Textarea::new(state)
                    .disabled(loading || skipped)
                    .w_full()
                    .bg(if theme(cx).is_dark() {
                        p.get("input/30")
                    } else {
                        gpui::transparent_black()
                    }),
            );
        }
        let length = row.memo.chars().count();
        let counter_color = match counter_level(length) {
            Counter::Limit => p.get("destructive"),
            Counter::Warn => gpui::rgb(0xf59e0b).into(),
            Counter::Normal => p.alpha("muted-foreground", 60.),
        };
        column = column.child(
            div()
                .self_end()
                .text_size(px(11.))
                .text_color(counter_color)
                .child(format!("{length}/{NOTE_CHAR_LIMIT}")),
        );
        div()
            .flex()
            .gap(px(12.))
            .p(px(12.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.alpha("card", 40.))
            .when(skipped, |el| el.opacity(0.55))
            .child(avatar)
            .child(column)
            .into_any_element()
    }
}

impl Render for NoteExportDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let viewport = window.viewport_size();
        // The rows' area takes what the header, notice and buttons leave of
        // `max-h-[85vh]`.
        let list_height = (css(viewport.height) * 0.85 - 330.).max(160.);

        let rows = &self.rows;
        let body: AnyElement = if rows.is_empty() {
            let content = if self.loading {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(spinner_sized(
                        "note-export-loading",
                        20.,
                        p.alpha("muted-foreground", 60.),
                    ))
                    .child(t("common.loading", cx))
            } else {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(icon("inbox", 24., p.alpha("muted-foreground", 40.)))
                    .child(t("dialog.note_export.no_local_note_differences", cx))
            };
            div()
                .flex()
                .items_center()
                .justify_center()
                .h(px(160.))
                .text_size(px(text::SM))
                .text_color(p.get("muted-foreground"))
                .child(content)
                .into_any_element()
        } else if rows.len() > VIRTUAL_ROWS {
            let cards = cx.processor(|d, ix: usize, _, cx| match d.rows.get(ix) {
                Some(row) => div()
                    .pb(px(8.))
                    .pr(px(12.))
                    .child(d.row_card(row, cx))
                    .into_any_element(),
                None => div().into_any_element(),
            });
            let thumb = p.get("border");
            let bar = Scrollbar::new(&self.list)
                .axis(ScrollbarAxis::Vertical)
                .id("note-export-bar")
                .mode(ScrollbarMode::Always)
                .viewport_from_layout()
                .styles(move |s| {
                    let t = move |t: gpui_component::scroll::ScrollbarThumbStyle| {
                        t.bg(thumb).width(px(7.)).inset(px(1.)).radius(px(3.5))
                    };
                    s.track(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                        .track_hover(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                        .track_active(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                        .thumb(t)
                        .thumb_hover(t)
                        .thumb_active(t)
                });
            let state = self.list.clone();
            div()
                .id("note-export-virtual-rows")
                .relative()
                .h(px(list_height))
                .overflow_hidden()
                .child(list(state.clone(), cards).size_full())
                .child(div().absolute().inset_0().child(bar))
                .child(smooth_wheel(
                    "note-export-rows-smooth",
                    ScrollTarget::List(state),
                    window,
                    cx,
                ))
                .into_any_element()
        } else {
            let cards: Vec<AnyElement> = rows.iter().map(|row| self.row_card(row, cx)).collect();
            ScrollArea::new("note-export-rows")
                .max_h(px(list_height))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .pr(px(4.))
                        .children(cards),
                )
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(dialog_header(
                t("dialog.note_export.header", cx),
                Some(t("dialog.note_export.description1", cx)),
                cx,
            ))
            .child(self.limitations(cx))
            .child(self.actions_row(cx))
            .children(self.errors_alert(cx))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_memos_lose_their_line_breaks() {
        assert_eq!(normalize_export_memo("a\r\nb\nc"), "a  b c");
        assert_eq!(normalize_export_memo("plain"), "plain");
    }

    #[test]
    fn export_memos_are_cut_to_the_vrchat_note_limit() {
        let long = "x".repeat(300);
        assert_eq!(truncate_export_memo(&long).chars().count(), 256);
        assert_eq!(truncate_export_memo("a\nb"), "a b");
    }

    #[test]
    fn a_memo_keeps_its_caret_and_drops_what_overflows() {
        assert_eq!(fit_memo("ab", "a\nb", 2), ("a b".into(), 2));
        let full = "x".repeat(256);
        let typed = format!("xy{}", "x".repeat(255));
        assert_eq!(fit_memo(&full, &typed, 2), (full.clone(), 1));
        // A memo that was already too long is cut at its end.
        let long = "x".repeat(300);
        let typed = format!("y{long}");
        let (memo, caret) = fit_memo(&long, &typed, 1);
        assert_eq!((memo.len(), caret), (256, 0));
    }

    #[test]
    fn a_note_that_was_not_read_is_unknown_not_empty() {
        assert_eq!(
            note_read(Some((200, r#"{"note":""}"#))),
            NoteRead::Note(String::new())
        );
        assert_eq!(
            note_read(Some((200, r#"{"note":"kept"}"#))),
            NoteRead::Note("kept".into())
        );
        for reply in [
            None,
            Some((200, "{}")),
            Some((404, r#"{"note":"x"}"#)),
            Some((500, "")),
        ] {
            assert_eq!(note_read(reply), NoteRead::Unknown);
        }
        assert_eq!(note_read(Some((429, "{}"))), NoteRead::RateLimited);
    }

    #[test]
    fn an_unknown_note_is_exported_only_when_included_by_hand() {
        assert!(is_included(true, false));
        assert!(!is_included(true, true));
        assert!(!is_included(false, false));
        assert!(is_included(false, true));
        assert!(already_exported("a b", "a\nb"));
        assert!(!already_exported("written in game", "memo"));
    }

    #[test]
    fn the_counter_warns_at_230_and_fails_at_256() {
        assert_eq!(counter_level(0), Counter::Normal);
        assert_eq!(counter_level(229), Counter::Normal);
        assert_eq!(counter_level(230), Counter::Warn);
        assert_eq!(counter_level(255), Counter::Warn);
        assert_eq!(counter_level(256), Counter::Limit);
    }
}
