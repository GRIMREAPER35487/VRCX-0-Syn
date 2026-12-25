//! `AssistantDialog.tsx` with `assistantActions.ts`, `useAssistantEvents.ts`,
//! `useAssistantHealth.ts` and `useAssistantRuntimeStatus.ts`: the chat with
//! the LLM assistant. A sessions sidebar, the transcript, the composer and,
//! when open, the panel of the people and worlds the answers mentioned.
//!
//! The runtime's `assistant*` events arrive through [`ingest`] (called by the
//! session for every runtime event). The chat view is kept across openings:
//! once there is one, events queue and it drains them every frame-ish tick
//! (slower while closed), which also coalesces the streamed deltas (the web's
//! one commit per animation frame).

mod charts;
mod composer;
mod entity_panel;
mod logic;
mod markdown;
mod mentions;
mod message;
mod prompts;
mod sidebar;
mod store;

pub(crate) use logic::valid_reasoning_efforts;
pub use mentions::MentionTarget;
pub use prompts::DraftTopic;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::{
    div, list, prelude::*, AnyElement, App, Context, Entity, FollowMode, FontWeight, KeyDownEvent,
    ListAlignment, ListState, SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState, TextareaState};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use serde_json::Value;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use vrcx_0_assistant::{LlmEndpointDetectModelsInput, LlmEndpointDto, PlaybookMode};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{current_locale, t};
use vrcx_0_native_kit::input::input_state;
use vrcx_0_native_kit::layout::Empty;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::panels::{ResizablePanelGroup, ResizableState, ToastKind, ToastOptions};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{radius_xl, text, theme};

use super::host;
use super::settings_llm_endpoints::assistant_call;
use crate::entity::actions::{toast, EntityActions};
use crate::revisions::Topic;
use crate::session::Session;
use composer::MentionQuery;
use logic::{effective_reasoning_effort, model_reasoning, show_reasoning_effort};
use message::{prompt_list, prompts_for, Rows, Strip};
use prompts::brief_target;
use sidebar::Renaming;
use store::{ChatEvent, LoadedSession, SessionSummary, Store};

pub use prompts::Draft;

const DIALOG: &str = "assistant";
/// `UNDO_DELETE_MS`.
const UNDO_DELETE: Duration = Duration::from_millis(5000);
/// A turn with no event for this long is read back from the runtime.
const STALE_AFTER: Duration = Duration::from_secs(2);
const TICK: Duration = Duration::from_millis(33);
/// The tick while the dialog is closed.
const IDLE_TICK: Duration = Duration::from_millis(250);
/// How often a pending delete looks whether its undo toast is still up.
const UNDO_POLL: Duration = Duration::from_millis(100);
/// `isEndpointRemovedError`.
const ENDPOINT_REMOVED: &str = "assistant endpoint was removed";

// ------------------------------------------------------------ Event queue

/// A chat view exists to read the queue.
static LIVE: AtomicBool = AtomicBool::new(false);
static GENERATION: AtomicU64 = AtomicU64::new(0);
static QUEUE: Mutex<Vec<(String, Value)>> = Mutex::new(Vec::new());
/// `pendingDeletes`: chats hidden while their undo toast shows.
static PENDING_DELETES: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// The tool calls that write shared data and have not answered, by call id.
static WRITES: Mutex<Option<HashMap<String, Topic>>> = Mutex::new(None);
/// Where a finished write's topic goes ([`watch_writes`]).
static WRITTEN: OnceLock<UnboundedSender<Topic>> = OnceLock::new();

/// A runtime event. Writes are noted whether or not the dialog is open. Only
/// `assistant*` events are queued, once the dialog has been opened (it reads
/// a session's state back when it opens one).
pub fn ingest(name: &str, payload: &Value) {
    if !name.starts_with("assistant") {
        return;
    }
    let written = {
        let mut calls = WRITES.lock().unwrap_or_else(|e| e.into_inner());
        note_write(calls.get_or_insert_with(HashMap::new), name, payload)
    };
    if let (Some(topic), Some(sender)) = (written, WRITTEN.get()) {
        let _ = sender.send(topic);
    }
    if !LIVE.load(Ordering::Acquire) {
        return;
    }
    if let Ok(mut queue) = QUEUE.lock() {
        queue.push((name.to_string(), payload.clone()));
    }
}

fn pending_delete(id: &str, add: Option<bool>) -> bool {
    let mut guard = PENDING_DELETES.lock().unwrap_or_else(|e| e.into_inner());
    let set = guard.get_or_insert_with(HashSet::new);
    match add {
        Some(true) => {
            set.insert(id.to_string());
            true
        }
        Some(false) => set.remove(id),
        None => set.contains(id),
    }
}

// ----------------------------------------------------------------- State

/// `AssistantHealth`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Health {
    Checking,
    Ok,
    Error,
    Unconfigured,
}

impl Health {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Checking => "assistant.connection.checking",
            Self::Ok => "assistant.connection.ok",
            Self::Error => "assistant.connection.error",
            Self::Unconfigured => "assistant.connection.unconfigured",
        }
    }
}

/// The composer's open menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Menu {
    Model,
    Effort,
    Mode,
}

/// `AssistantRuntimeSelection`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Selection {
    pub endpoint_id: Option<String>,
    pub model: Option<String>,
    pub mode: PlaybookMode,
}

pub struct AssistantDialog {
    pub(super) session: Entity<Session>,
    pub(super) store: Store,
    pub(super) endpoints: Vec<LlmEndpointDto>,
    endpoints_loaded: bool,
    pub(super) selection: Selection,
    reasoning_effort: String,
    pub(super) health: Health,
    health_revision: u64,
    pub(super) list: ListState,
    list_session: Option<String>,
    list_rows: usize,
    split_two: Entity<ResizableState>,
    split_three: Entity<ResizableState>,
    pub(super) input: Entity<TextareaState>,
    pub(super) mentions: HashMap<String, MentionTarget>,
    pub(super) mention: Option<MentionQuery>,
    pub(super) mention_dismissed: Option<usize>,
    pub(super) mention_index: usize,
    pub(super) menu: Option<Menu>,
    /// The press now being handled is on the open menu's trigger, so the menu
    /// leaves closing to the trigger's click.
    pub(super) menu_trigger_pressed: bool,
    pub(super) row_trigger_pressed: bool,
    pub(super) model_search: Entity<InputState>,
    pub(super) row_menu: Option<String>,
    pub(super) renaming: Option<Renaming>,
    pub(super) open_traces: HashSet<String>,
    pub(super) expanded_charts: HashSet<String>,
    pub(super) picks: HashMap<String, String>,
    pub(super) choice_errors: HashSet<String>,
    strips: HashMap<String, Strip>,
    strips_requested: HashSet<String>,
    draft: Option<Draft>,
    last_event: Instant,
    resynced: bool,
    generation: u64,
    /// The account the chats were read for.
    user: String,
    _subscriptions: Vec<Subscription>,
}

fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    1360f32.min(f32::from(viewport.width) * 0.96)
}

fn dialog_height(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    f32::from(viewport.height) * 0.84
}

/// Opens the dialog (`setOpen(true)`).
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    open_with(session, None, window, cx);
}

/// Opens the dialog on a draft (`startAssistantDraft`): the composer starts
/// with the target mentioned, and the prompts for it are offered.
pub fn open_with_draft(session: &Entity<Session>, draft: Draft, window: &mut Window, cx: &mut App) {
    open_with(session, Some(draft), window, cx);
}

/// The chat view of the last opening: the open chat, the running ones and
/// their waiting cards stay (the web's global store).
struct KeptChat {
    dialog: Entity<AssistantDialog>,
    window: gpui::AnyWindowHandle,
}

impl gpui::Global for KeptChat {}

fn open_with(session: &Entity<Session>, draft: Option<Draft>, window: &mut Window, cx: &mut App) {
    watch_writes(cx);
    let handle = window.window_handle();
    let kept = cx
        .try_global::<KeptChat>()
        .map(|k| (k.dialog.clone(), k.window))
        .filter(|(dialog, _)| dialog.read(cx).session == *session);
    let dialog = match kept {
        Some((dialog, shown_in)) if shown_in == handle => {
            dialog.update(cx, |d, cx| d.reopen(draft, window, cx));
            dialog
        }
        kept => {
            // Its window is gone (or there is none yet): a new view takes
            // over the chats, and the events still queued.
            if kept.is_none() {
                if let Ok(mut queue) = QUEUE.lock() {
                    queue.clear();
                }
            }
            LIVE.store(true, Ordering::Release);
            let generation = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
            let previous = kept.map(|(old, _)| {
                old.update(cx, |d, _| {
                    (std::mem::take(&mut d.store), std::mem::take(&mut d.user))
                })
            });
            let dialog = cx.new(|cx| AssistantDialog::new(session.clone(), generation, window, cx));
            dialog.update(cx, |d, cx| {
                if let Some((store, user)) = previous {
                    d.store = store;
                    d.user = user;
                    d.sync_list(true, cx);
                }
                d.start(draft, window, cx);
            });
            cx.set_global(KeptChat {
                dialog: dialog.clone(),
                window: handle,
            });
            dialog
        }
    };
    let spec = host::DialogSpec::panel(dialog_width, dialog_height);
    host::open(DIALOG, dialog, spec, window, cx);
}

/// `selectionFromSession`, from the session's JSON.
fn selection_of(session: &Value) -> Selection {
    let text = |key: &str| session.get(key).and_then(Value::as_str).map(str::to_string);
    Selection {
        endpoint_id: text("endpointId"),
        model: text("model"),
        mode: match session.get("playbookMode").and_then(Value::as_str) {
            Some("guided") => PlaybookMode::Guided,
            Some("open") => PlaybookMode::Open,
            _ => PlaybookMode::Auto,
        },
    }
}

/// Remembers a call that writes, and gives its topic once it succeeded.
fn note_write(calls: &mut HashMap<String, Topic>, name: &str, payload: &Value) -> Option<Topic> {
    let text = |key: &str| payload.get(key).and_then(Value::as_str);
    let flag = |key: &str| payload.get(key).and_then(Value::as_bool).unwrap_or(false);
    let id = text("toolCallId")?;
    match name {
        "assistantToolCall" => {
            let topic = text("name").and_then(topic_written_by)?;
            calls.insert(id.to_string(), topic);
            None
        }
        "assistantToolResult" => {
            let topic = calls.remove(id)?;
            (flag("ok") && !flag("denied")).then_some(topic)
        }
        _ => None,
    }
}

/// Bumps the topics of the assistant's writes for as long as the app runs: a
/// tool can finish after the dialog closed. Turns only start from the dialog,
/// so starting this when it first opens is early enough.
fn watch_writes(cx: &mut App) {
    if WRITTEN.get().is_some() {
        return;
    }
    let (sender, mut written) = unbounded_channel();
    if WRITTEN.set(sender).is_err() {
        return;
    }
    cx.spawn(async move |cx| {
        while let Some(topic) = written.recv().await {
            cx.update(|cx| crate::revisions::bump(topic, cx));
        }
    })
    .detach();
}

/// The data a tool that writes changed. Favorites and the chatbox report
/// their own changes.
fn topic_written_by(tool: &str) -> Option<Topic> {
    match tool {
        "set_friend_note" => Some(Topic::Notes),
        "update_my_avatar" => Some(Topic::Avatars),
        _ => None,
    }
}

/// A session read back from the runtime, as the JSON the TS bindings give.
type Loaded = (LoadedSession, Selection);

fn load(session: &impl serde::Serialize) -> Option<Loaded> {
    let value = serde_json::to_value(session).ok()?;
    let selection = selection_of(&value);
    let loaded: LoadedSession = serde_json::from_value(value).ok()?;
    Some((loaded, selection))
}

impl AssistantDialog {
    fn new(
        session: Entity<Session>,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = t("assistant.composer_placeholder", cx);
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(placeholder)
                .auto_grow(2, 8)
                .submit_on_enter(true)
        });
        let model_search = input_state(&t("assistant.runtime.search_models", cx), "", window, cx);
        let list = ListState::new(0, ListAlignment::Top, px(400.));
        list.set_follow_mode(FollowMode::Tail);
        let subscriptions = vec![
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::Change => this.sync_mention(cx),
                    // An Enter that ends an IME composition is not a send.
                    InputEvent::PressEnter { shift: false, .. }
                        if !this.input.read(cx).is_composing() =>
                    {
                        this.submit(window, cx)
                    }
                    InputEvent::Blur if this.mention.take().is_some() => {
                        cx.notify();
                    }
                    _ => {}
                }
            }),
            cx.subscribe_in(&model_search, window, |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        let user = session.read(cx).user_id.to_string();
        Self {
            user,
            session,
            store: Store::default(),
            endpoints: Vec::new(),
            endpoints_loaded: false,
            selection: Selection::default(),
            reasoning_effort: String::new(),
            health: Health::Unconfigured,
            health_revision: 0,
            list,
            list_session: None,
            list_rows: 0,
            split_two: cx.new(|_| ResizableState::new([20., 80.])),
            split_three: cx.new(|_| ResizableState::new([20., 56., 24.])),
            input,
            mentions: HashMap::new(),
            mention: None,
            mention_dismissed: None,
            mention_index: 0,
            menu: None,
            menu_trigger_pressed: false,
            row_trigger_pressed: false,
            model_search,
            row_menu: None,
            renaming: None,
            open_traces: HashSet::new(),
            expanded_charts: HashSet::new(),
            picks: HashMap::new(),
            choice_errors: HashSet::new(),
            strips: HashMap::new(),
            strips_requested: HashSet::new(),
            draft: None,
            last_event: Instant::now(),
            resynced: false,
            generation,
            _subscriptions: subscriptions,
        }
    }

    /// The composer starts with the draft's target mentioned.
    fn apply_draft(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(target) = draft.target.clone() {
            let text = format!("@{} ", target.name);
            self.mentions.clear();
            self.mentions.insert(target.name.clone(), target);
            self.input.update(cx, |input, cx| {
                input.set_value(text.clone(), window, cx);
                input.set_selected_range(text.len()..text.len(), cx);
            });
        }
        self.draft = Some(draft);
    }

    /// The first opening: what is read on every opening, and the event pump.
    fn start(&mut self, draft: Option<Draft>, window: &mut Window, cx: &mut Context<Self>) {
        match draft {
            Some(draft) => self.start_draft(draft, window, cx),
            None => self.refresh(window, cx),
        }
        // The event pump.
        cx.spawn_in(window, async move |this, cx| {
            let mut wait = TICK;
            loop {
                cx.background_executor().timer(wait).await;
                let Ok(next) = this.update_in(cx, |this, window, cx| this.pump(window, cx)) else {
                    break;
                };
                wait = next;
            }
        })
        .detach();
    }

    /// Shown again: what was open stays, unless a draft starts a new chat.
    fn reopen(&mut self, draft: Option<Draft>, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.row_menu = None;
        self.renaming = None;
        self.mention = None;
        self.draft = None;
        self.resynced = false;
        match draft {
            Some(draft) => self.start_draft(draft, window, cx),
            None => {
                self.refresh(window, cx);
                // The chat's runtime may have changed since.
                if let Some(id) = self.store.active.clone() {
                    self.fetch_session(id, false, window, cx);
                }
            }
        }
        cx.notify();
    }

    /// `startAssistantDraft`: the draft goes to a new chat.
    fn start_draft(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(previous) = self.store.active.clone() {
            self.store.evict(&previous);
            self.store.set_active(None);
            self.sync_list(true, cx);
        }
        self.apply_draft(draft, window, cx);
        self.refresh(window, cx);
    }

    /// The effects of `open`: the sessions, endpoints, reasoning effort and
    /// default runtime are read.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
        self.refresh_sessions(window, cx);
        self.refresh_endpoints(cx);
        let backend = self.session.read(cx).backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = assistant_call(backend, |a| async move {
                let effort = a.assistant_reasoning_effort().map_err(|e| e.to_string())?;
                let status = a.runtime_status().map_err(|e| e.to_string())?;
                Ok((effort, status.last_selection))
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                if let Ok((effort, last)) = result {
                    this.reasoning_effort = effort;
                    // `useAssistantRuntimeStatus`: the default applies until
                    // a chat is open.
                    if this.store.active.is_none() {
                        this.selection = Selection {
                            endpoint_id: last.endpoint_id,
                            model: last.model,
                            mode: last.playbook_mode,
                        };
                        this.check_health(cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The default runtime, read again once no chat is open.
    fn apply_default_runtime(&mut self, cx: &mut Context<Self>) {
        let backend = self.session.read(cx).backend.clone();
        cx.spawn(async move |this, cx| {
            let result = assistant_call(backend, |a| async move {
                a.runtime_status()
                    .map(|s| s.last_selection)
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                if let (Ok(last), true) = (result, this.store.active.is_none()) {
                    this.selection = Selection {
                        endpoint_id: last.endpoint_id,
                        model: last.model,
                        mode: last.playbook_mode,
                    };
                    this.check_health(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ------------------------------------------------------- Accessors

    pub(super) fn busy(&self) -> bool {
        self.store
            .active
            .as_deref()
            .is_some_and(|id| self.store.is_busy(id))
    }

    pub(super) fn selected_endpoint(&self) -> Option<&LlmEndpointDto> {
        let id = self.selection.endpoint_id.as_deref()?;
        self.endpoints.iter().find(|e| e.id == id)
    }

    /// `hasRuntime`: an endpoint that exists and a model.
    pub(super) fn has_runtime(&self) -> bool {
        self.selected_endpoint().is_some()
            && self
                .selection
                .model
                .as_deref()
                .is_some_and(|m| !m.is_empty())
    }

    /// `effectiveAssistantEffort`.
    pub(super) fn effective_effort(&self) -> String {
        let model = self.selection.model.as_deref();
        if !show_reasoning_effort(self.selected_endpoint(), model) {
            return String::new();
        }
        effective_reasoning_effort(
            &self.reasoning_effort,
            model_reasoning(self.selected_endpoint(), model),
        )
        .unwrap_or_default()
    }

    fn is_friend(&self, id: &str, cx: &App) -> bool {
        self.session.read(cx).roster.friends.contains_key(id)
    }

    /// The prompts offered below an empty chat: for the draft, or the
    /// examples.
    pub(super) fn suggestions(&self, cx: &App) -> Vec<(SharedString, String)> {
        let empty = self.store.active_messages().is_none_or(|m| m.is_empty());
        if !empty || !self.has_runtime() {
            return Vec::new();
        }
        match &self.draft {
            Some(draft) => {
                let friend = draft
                    .target
                    .as_ref()
                    .is_some_and(|t| t.kind == "user" && self.is_friend(&t.id, cx));
                prompts_for(draft.target.as_ref(), draft.topic, friend, true, cx)
            }
            None => [
                "assistant.example_1",
                "assistant.example_2",
                "assistant.example_3",
            ]
            .iter()
            .map(|key| {
                let text = t(key, cx);
                (text.clone(), text.to_string())
            })
            .collect(),
        }
    }

    /// The prompts after the last answer (`AssistantFollowUps`).
    pub(super) fn follow_up_prompts(&self, cx: &App) -> Vec<(SharedString, String)> {
        if self.busy() {
            return Vec::new();
        }
        let Some(target) = self
            .store
            .active_messages()
            .and_then(|m| m.last())
            .and_then(brief_target)
        else {
            return Vec::new();
        };
        prompt_list(&target, self.is_friend(&target.id, cx), false, cx)
    }

    // ------------------------------------------------------- Backend calls

    /// `refreshSessions`: pending deletes stay hidden.
    pub(super) fn refresh_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.session.read(cx).backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = assistant_call(backend, |a| async move {
                let value = serde_json::to_value(a.list_sessions()).map_err(|e| e.to_string())?;
                serde_json::from_value::<Vec<SessionSummary>>(value).map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(sessions) = result {
                    this.store.set_sessions(
                        sessions
                            .into_iter()
                            .filter(|s| !pending_delete(&s.id, None))
                            .collect(),
                    );
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `loadLlmEndpoints`.
    pub(super) fn refresh_endpoints(&mut self, cx: &mut Context<Self>) {
        let backend = self.session.read(cx).backend.clone();
        cx.spawn(async move |this, cx| {
            let result = assistant_call(backend, |a| async move {
                a.endpoint_list().map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.endpoints_loaded = true;
                if let Ok(list) = result {
                    this.endpoints = list;
                    this.check_health(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `useAssistantHealth`: a model detection that is not saved.
    fn check_health(&mut self, cx: &mut Context<Self>) {
        self.health_revision += 1;
        let revision = self.health_revision;
        let Some(endpoint) = self
            .selected_endpoint()
            .filter(|_| self.has_runtime())
            .map(|e| e.id.clone())
        else {
            self.health = Health::Unconfigured;
            return;
        };
        self.health = Health::Checking;
        let backend = self.session.read(cx).backend.clone();
        cx.spawn(async move |this, cx| {
            let result = assistant_call(backend, move |a| async move {
                a.endpoint_detect_models(LlmEndpointDetectModelsInput {
                    id: Some(endpoint),
                    base_url: None,
                    api_key: None,
                    persist: Some(false),
                })
                .await
                .map(|_| ())
                .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                if this.health_revision == revision {
                    this.health = if result.is_ok() {
                        Health::Ok
                    } else {
                        Health::Error
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `openSession`: a chat already loaded stays as the events left it.
    pub(super) fn open_session(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.active.as_deref() == Some(id.as_str()) {
            return;
        }
        if let Some(previous) = self.store.active.clone() {
            self.store.evict(&previous);
        }
        self.store.set_active(Some(id.clone()));
        self.resynced = false;
        self.sync_list(true, cx);
        self.fetch_session(id, true, window, cx);
        cx.notify();
    }

    /// `appAssistantGetSession`: hydrates the chat when it has no messages
    /// yet (`hydrate`) and takes its runtime selection. A resync replaces the
    /// messages too, unless an event arrived while it was reading.
    fn fetch_session(
        &mut self,
        id: String,
        hydrate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let backend = self.session.read(cx).backend.clone();
        let asked = Instant::now();
        let resync = self.resynced;
        cx.spawn_in(window, async move |this, cx| {
            let wanted = id.clone();
            let result = assistant_call(backend, move |a| async move {
                let session = a.get_session(&wanted).map_err(|e| e.to_string())?;
                Ok(session.and_then(|s| load(&s)))
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                let Ok(Some((loaded, selection))) = result else {
                    return;
                };
                if this.store.active.as_deref() != Some(id.as_str()) {
                    return;
                }
                let quiet = resync && this.last_event <= asked;
                if hydrate && (quiet || !this.store.loaded.contains(&id)) {
                    this.store.hydrate(&loaded);
                    let running = loaded
                        .active_turn
                        .as_ref()
                        .is_some_and(|t| t.status == "running");
                    this.store.mark_busy(&id, running);
                    this.last_event = Instant::now();
                }
                this.selection = selection;
                this.check_health(cx);
                this.sync_list(false, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `startNewSession`.
    pub(super) fn start_new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.session.read(cx).backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = assistant_call(backend, |a| async move {
                load(&a.new_session()).ok_or_else(|| "unreadable session".to_string())
            })
            .await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok((loaded, selection)) => {
                    if let Some(previous) = this.store.active.clone() {
                        this.store.evict(&previous);
                    }
                    this.store.set_active(Some(loaded.id.clone()));
                    this.store.hydrate(&loaded);
                    this.selection = selection;
                    this.check_health(cx);
                    this.sync_list(true, cx);
                    this.refresh_sessions(window, cx);
                    cx.notify();
                }
                Err(error) => toast(ToastKind::Error, error, cx),
            });
        })
        .detach();
    }

    /// `updateSession`: the change shows at once, is saved, then the list is
    /// read back.
    fn update_session(
        &mut self,
        id: &str,
        patch: impl FnOnce(&mut SessionSummary),
        cx: &mut Context<Self>,
    ) {
        let mut sessions = self.store.sessions.clone();
        if let Some(session) = sessions.iter_mut().find(|s| s.id == id) {
            patch(session);
        }
        self.store.set_sessions(sessions);
        cx.notify();
    }

    /// `renameSession`.
    pub(super) fn rename_session(
        &mut self,
        id: String,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trimmed = title.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        let shown = trimmed.clone();
        self.update_session(&id, move |s| s.title = shown, cx);
        let backend = self.session.read(cx).backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = assistant_call(backend, move |a| async move {
                a.rename_session(&id, &trimmed).map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Err(error) = result {
                    toast(ToastKind::Error, error, cx);
                }
                this.refresh_sessions(window, cx);
            });
        })
        .detach();
    }

    /// `setSessionPinned`.
    pub(super) fn set_session_pinned(
        &mut self,
        id: String,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_session(&id, move |s| s.pinned = pinned, cx);
        let backend = self.session.read(cx).backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = assistant_call(backend, move |a| async move {
                a.set_session_pinned(&id, pinned).map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Err(error) = result {
                    toast(ToastKind::Error, error, cx);
                }
                this.refresh_sessions(window, cx);
            });
        })
        .detach();
    }

    /// `deleteSession`: the chat leaves the list now and is deleted when the
    /// undo toast closes.
    pub(super) fn delete_session(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        pending_delete(&id, Some(true));
        let was_active = self.store.active.as_deref() == Some(id.as_str());
        self.store.remove(&id);
        if was_active {
            self.sync_list(true, cx);
            // The next message starts a chat with the default runtime.
            self.apply_default_runtime(cx);
        }
        cx.notify();
        let undone = Arc::new(AtomicBool::new(false));
        let key = format!("assistant-delete-{id}");
        let options = ToastOptions::new(ToastKind::Info, t("assistant.session_deleted", cx))
            .key(key.clone())
            .timeout(Some(UNDO_DELETE))
            .action(t("assistant.undo", cx), {
                let (undone, id, this) = (undone.clone(), id.clone(), cx.weak_entity());
                move |window, cx| {
                    undone.store(true, Ordering::Release);
                    pending_delete(&id, Some(false));
                    let _ = this.update(cx, |d, cx| d.refresh_sessions(window, cx));
                }
            });
        let toaster = cx
            .try_global::<EntityActions>()
            .and_then(|a| a.toaster.clone());
        if let Some(toaster) = &toaster {
            toaster.update(cx, |t, cx| {
                t.show(options, cx);
            });
        }
        // `onClose`: delete unless undone. Runs apart from the dialog, which
        // may be closed by then.
        let backend = self.session.read(cx).backend.clone();
        let this = cx.weak_entity();
        let _ = window;
        cx.spawn(async move |_, cx| {
            // The toast's countdown pauses while it is hovered, so wait for
            // the toast itself to close.
            match toaster {
                Some(toaster) => {
                    while !undone.load(Ordering::Acquire)
                        && cx.update(|cx| toaster.read(cx).find(&key).is_some())
                    {
                        cx.background_executor().timer(UNDO_POLL).await;
                    }
                }
                None => cx.background_executor().timer(UNDO_DELETE).await,
            }
            if undone.load(Ordering::Acquire) {
                return;
            }
            let wanted = id.clone();
            let result = assistant_call(backend, move |a| async move {
                a.delete_session(&wanted);
                Ok(())
            })
            .await;
            pending_delete(&id, Some(false));
            cx.update(|cx| {
                if let Err(error) = result {
                    toast(ToastKind::Error, error, cx);
                }
                if let Some(window) = cx.active_window() {
                    let _ = window.update(cx, |_, window, cx| {
                        let _ = this.update(cx, |d, cx| d.refresh_sessions(window, cx));
                    });
                }
            });
        })
        .detach();
    }

    /// `updateRuntimeSelection`.
    pub(super) fn update_runtime(
        &mut self,
        endpoint: Option<String>,
        model: Option<String>,
        mode: Option<PlaybookMode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if endpoint.is_some() {
            self.selection.endpoint_id = endpoint;
        }
        if model.is_some() {
            self.selection.model = model;
        }
        if let Some(mode) = mode {
            self.selection.mode = mode;
        }
        let next = self.selection.clone();
        self.check_health(cx);
        cx.notify();
        let session_id = self.store.active.clone();
        let backend = self.session.read(cx).backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = assistant_call(backend, move |a| async move {
                match session_id {
                    None => a
                        .set_default_runtime(next.endpoint_id, next.model, next.mode)
                        .map(|s| Selection {
                            endpoint_id: s.endpoint_id,
                            model: s.model,
                            mode: s.playbook_mode,
                        })
                        .map_err(|e| e.to_string()),
                    Some(id) => {
                        let session = a
                            .set_session_runtime(&id, next.endpoint_id, next.model, next.mode)
                            .map_err(|e| e.to_string())?;
                        let value = serde_json::to_value(&session).map_err(|e| e.to_string())?;
                        Ok(selection_of(&value))
                    }
                }
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(selection) => {
                        this.selection = selection;
                        crate::revisions::bump(crate::revisions::Topic::LlmEndpoints, cx);
                        this.check_health(cx);
                    }
                    Err(error) => toast(ToastKind::Error, error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `updateReasoningEffort`.
    pub(super) fn set_reasoning_effort(
        &mut self,
        effort: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = std::mem::replace(&mut self.reasoning_effort, effort.clone());
        cx.notify();
        let backend = self.session.read(cx).backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = assistant_call(backend, move |a| async move {
                a.set_assistant_reasoning_effort(&effort)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    this.reasoning_effort = previous;
                    toast(ToastKind::Error, error, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `sendMessage` with `handleSend`'s error handling.
    pub(super) fn send(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        let session_id = self.store.active.clone();
        if let Some(id) = &session_id {
            // The prompt is recorded before the runtime can stream, so
            // deltas and errors never render ahead of it.
            self.store.append_user(id, &text);
            self.store.mark_busy(id, true);
            self.last_event = Instant::now();
            self.resynced = false;
            self.sync_list(false, cx);
            self.list.scroll_to_end();
        }
        cx.notify();
        let backend = self.session.read(cx).backend.clone();
        let locale = current_locale(cx).to_string();
        let sent = text.clone();
        let before = session_id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = assistant_call(backend, move |a| async move {
                a.send_message(before, sent, Some(locale))
                    .await
                    .map(|r| r.session_id)
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(result_id) => {
                    if session_id.as_deref() != Some(result_id.as_str()) {
                        this.store.loaded.insert(result_id.clone());
                        this.store.append_user(&result_id, &text);
                        this.store.mark_busy(&result_id, true);
                        this.last_event = Instant::now();
                        this.resynced = false;
                    }
                    if this.store.active.as_deref() != Some(result_id.as_str()) {
                        this.store.set_active(Some(result_id));
                        this.sync_list(true, cx);
                    } else {
                        this.sync_list(false, cx);
                    }
                    this.refresh_sessions(window, cx);
                    cx.notify();
                }
                Err(error) => {
                    if let Some(id) = &session_id {
                        this.store.drop_trailing_user(id);
                        this.store.mark_busy(id, false);
                    }
                    this.sync_list(false, cx);
                    if error.contains(ENDPOINT_REMOVED) {
                        this.selection.endpoint_id = None;
                        this.selection.model = None;
                        this.check_health(cx);
                        toast(ToastKind::Error, t("assistant.not_configured", cx), cx);
                    } else {
                        toast(ToastKind::Error, error, cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `cancelActiveTurn`.
    pub(super) fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.store.active.clone() else {
            return;
        };
        let backend = self.session.read(cx).backend.clone();
        cx.spawn_in(window, async move |_, _| {
            let _ = assistant_call(backend, move |a| async move {
                a.cancel(&id);
                Ok(())
            })
            .await;
        })
        .detach();
    }

    /// `answerChoice`.
    pub(super) fn answer_choice(
        &mut self,
        session_id: String,
        choice_id: String,
        user_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.store
            .resolve_choice(&session_id, &choice_id, user_id.as_deref());
        self.list.remeasure();
        cx.notify();
        let backend = self.session.read(cx).backend.clone();
        cx.spawn_in(window, async move |_, _| {
            let _ = assistant_call(backend, move |a| async move {
                a.answer_choice(&session_id, &choice_id, user_id);
                Ok(())
            })
            .await;
        })
        .detach();
    }

    /// `answerApproval`.
    pub(super) fn answer_approval(
        &mut self,
        session_id: String,
        approval_id: String,
        approved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.store
            .resolve_approval(&session_id, &approval_id, approved);
        self.list.remeasure();
        cx.notify();
        let backend = self.session.read(cx).backend.clone();
        cx.spawn_in(window, async move |_, _| {
            let _ = assistant_call(backend, move |a| async move {
                a.answer_approval(&session_id, &approval_id, approved);
                Ok(())
            })
            .await;
        })
        .detach();
    }

    /// `setEntityPanelOpen`.
    fn set_entity_panel(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.store.set_panel_open(open);
        cx.notify();
        let Some(id) = self.store.active.clone() else {
            return;
        };
        let backend = self.session.read(cx).backend.clone();
        cx.spawn_in(window, async move |_, _| {
            let _ = assistant_call(backend, move |a| async move {
                a.set_entity_panel_open(&id, open);
                Ok(())
            })
            .await;
        })
        .detach();
    }

    /// `setOpen(false)` and `navigate(`${page}?${params}`)`.
    pub(super) fn close_and_navigate_with(
        &mut self,
        key: &str,
        params: &[(&str, &str)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        host::close(DIALOG, window, cx);
        crate::route_params::navigate_with(key, params, window, cx);
    }

    /// `openAssistantSettings`: `/settings?tab=ai`.
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_and_navigate_with("settings", &[("tab", "ai")], window, cx);
    }

    // --------------------------------------------------------- Events

    /// One tick: the queued events are applied, and a turn that went quiet
    /// is read back once. Returns the wait until the next tick.
    fn pump(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Duration {
        let wait = if host::is_open(DIALOG, cx) {
            TICK
        } else {
            IDLE_TICK
        };
        // A newer view reads the queue.
        if GENERATION.load(Ordering::Acquire) != self.generation {
            return IDLE_TICK;
        }
        let events = match QUEUE.lock() {
            Ok(mut queue) => std::mem::take(&mut *queue),
            Err(_) => Vec::new(),
        };
        let user = self.session.read(cx).user_id.to_string();
        if self.user != user {
            // Chats belong to the account that wrote them.
            self.user = user.clone();
            self.store = Store::default();
            self.mentions.clear();
            self.draft = None;
            self.sync_list(true, cx);
            self.refresh_sessions(window, cx);
            self.apply_default_runtime(cx);
            cx.notify();
        }
        let mut changed = false;
        let mut finished = false;
        for (name, payload) in events {
            let Some(event) = ChatEvent::parse(&name, &payload) else {
                continue;
            };
            // `isCurrentAccountEvent`.
            if event.owner_user_id().is_empty() || event.owner_user_id() != user {
                continue;
            }
            finished |= matches!(event, ChatEvent::Done(_) | ChatEvent::Error(_));
            if event.session_id() == self.store.active.as_deref().unwrap_or("") {
                self.last_event = Instant::now();
            }
            self.store.apply(event);
            changed = true;
        }
        if changed {
            self.sync_list(false, cx);
            if finished {
                self.refresh_sessions(window, cx);
            }
            cx.notify();
        } else if self.busy()
            && !self.resynced
            && self.last_event.elapsed() > STALE_AFTER
            && !self
                .store
                .active
                .as_deref()
                .is_some_and(|id| self.store.awaiting_user(id))
        {
            // No event for a while on a busy turn: the runtime may have
            // finished while the events were not being read.
            self.resynced = true;
            if let Some(id) = self.store.active.clone() {
                self.fetch_session(id, true, window, cx);
            }
        }
        wait
    }

    // ----------------------------------------------------- Transcript

    fn rows(&self, dialog: gpui::WeakEntity<Self>, cx: &App) -> Rows {
        let friends = self
            .session
            .read(cx)
            .roster
            .friends
            .keys()
            .cloned()
            .collect();
        Rows {
            dialog,
            messages: self.store.active_messages().cloned().unwrap_or_default(),
            busy: self.busy(),
            open_traces: self.open_traces.clone(),
            expanded_charts: self.expanded_charts.clone(),
            picks: self.picks.clone(),
            choice_errors: self.choice_errors.clone(),
            strips: self.strips.clone(),
            friends,
        }
    }

    /// Keeps the list's row count in step with the messages (`reset`: a
    /// different chat), and asks for the screenshots the answers show.
    pub(super) fn sync_list(&mut self, reset: bool, cx: &mut Context<Self>) {
        let messages = self.store.active_messages();
        let awaiting = self.busy()
            && messages.is_some_and(|m| m.last().is_some_and(|l| l.role == store::Role::User));
        let rows = messages.map_or(0, |m| m.len()) + usize::from(awaiting);
        if reset || self.list_session != self.store.active || rows < self.list_rows {
            self.list.reset(rows);
            self.list.set_follow_mode(FollowMode::Tail);
            self.list_session = self.store.active.clone();
            self.list_rows = rows;
            self.open_traces.clear();
            self.expanded_charts.clear();
            self.picks.clear();
            self.choice_errors.clear();
            self.list.scroll_to_end();
        } else if rows > self.list_rows {
            self.list
                .splice(self.list_rows..self.list_rows, rows - self.list_rows);
            self.list_rows = rows;
        }
        // The rows that changed are the last ones.
        if rows > 0 {
            self.list.remeasure_items(rows.saturating_sub(2)..rows);
        }
        self.request_strips(cx);
    }

    /// The screenshots of the answers' strips, with their thumbnails.
    fn request_strips(&mut self, cx: &mut Context<Self>) {
        let Some(messages) = self.store.active_messages() else {
            return;
        };
        let wanted: Vec<Vec<String>> = messages
            .iter()
            .filter(|m| !m.streaming)
            .filter_map(|m| {
                m.tool_calls
                    .iter()
                    .rev()
                    .find_map(|c| c.screenshots.as_ref())
            })
            .map(|s| s.ids.clone())
            .filter(|ids| !ids.is_empty())
            .collect();
        for ids in wanted {
            let key = ids.join("\n");
            if !self.strips_requested.insert(key.clone()) {
                continue;
            }
            let Some(backend) = self.session.read(cx).backend.clone() else {
                continue;
            };
            cx.spawn(async move |this, cx| {
                let found = backend
                    .call(move |h| {
                        let images = h.screenshots().by_file_names(&ids).ok()?;
                        Some(
                            images
                                .into_iter()
                                .map(|image| {
                                    let thumb = h.screenshots().ensure_thumbnail(&image.path).ok();
                                    (image.path, thumb)
                                })
                                .collect::<Strip>(),
                        )
                    })
                    .await
                    .flatten();
                let _ = this.update(cx, |this, cx| {
                    if let Some(strip) = found {
                        this.strips.insert(key, strip);
                        this.list.remeasure();
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    fn transcript(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let rows = self.rows(cx.weak_entity(), cx);
        if rows.count() == 0 {
            return self.empty_state(cx);
        }
        let count = rows.count();
        if count != self.list_rows {
            self.list_rows = count;
            self.list.reset(count);
        }
        let list_state = self.list.clone();
        let rows_list = list(self.list.clone(), move |ix, _, cx| rows.render(ix, cx)).size_full();
        let thumb = p.get("border");
        let bar = Scrollbar::new(&self.list)
            .axis(ScrollbarAxis::Vertical)
            .id("assistant-transcript-bar")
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
        let away = self.list.is_scrolled_to_end() == Some(false);
        div()
            .id("assistant-transcript")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(div().size_full().pr(px(10.)).child(rows_list))
            .child(div().absolute().inset_0().child(bar))
            .child(smooth_wheel(
                "assistant-transcript-smooth",
                ScrollTarget::List(list_state.clone()),
                window,
                cx,
            ))
            .when(away, |el| {
                el.child(
                    div()
                        .absolute()
                        .bottom(px(12.))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(hint_tooltip(
                            "assistant-latest-tip",
                            Button::new("assistant-latest", "")
                                .icon("arrow-down")
                                .variant(ButtonVariant::Outline)
                                .size(ButtonSize::IconSm)
                                .text_color(muted)
                                .on_click(move |_, _, _| {
                                    list_state.set_follow_mode(FollowMode::Tail);
                                    list_state.scroll_to_end();
                                }),
                            t("assistant.scroll_to_latest", cx),
                        )),
                )
            })
            .into_any_element()
    }

    /// The `Empty` of an empty chat: the examples, or the set-up gate.
    fn empty_state(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let gate = !self.has_runtime() && self.endpoints_loaded;
        let this = cx.weak_entity();
        let mut empty = Empty::new(t(
            if gate {
                "assistant.setup_title"
            } else {
                "assistant.empty_title"
            },
            cx,
        ))
        .icon("message-circle-dashed");
        if gate {
            empty = empty.child(
                Button::new("assistant-setup", t("assistant.open_settings", cx))
                    .size(ButtonSize::Sm)
                    .on_click(move |_, window, cx| {
                        let _ = this.update(cx, |d, cx| d.open_settings(window, cx));
                    })
                    .into_any_element(),
            );
        } else {
            empty = empty.description(t("assistant.empty_description", cx));
        }
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .pb(px(64.))
            .child(empty)
            .into_any_element()
    }

    fn header(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let this = cx.weak_entity();
        let panel_open = self.store.active_panel_open();
        let title = self.store.active_title().map(str::to_string);
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .py(px(10.))
            .pr(px(12.))
            .pl(px(16.))
            .border_b_1()
            .border_color(p.alpha("border", 40.))
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(text::SM))
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted)
                            .child(t("assistant.title", cx)),
                    )
                    .children(title.map(|title| {
                        div()
                            .flex()
                            .min_w_0()
                            .items_center()
                            .gap(px(6.))
                            .child(icon("chevron-right", 14., p.alpha("muted-foreground", 60.)))
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(title),
                            )
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(hint_tooltip(
                        "assistant-panel-tip",
                        Button::new("assistant-panel-toggle", "")
                            .icon("panel-right")
                            .variant(if panel_open {
                                ButtonVariant::Secondary
                            } else {
                                ButtonVariant::Ghost
                            })
                            .size(ButtonSize::IconSm)
                            .on_click(move |_, window, cx| {
                                let _ = this.update(cx, |d, cx| {
                                    let open = !d.store.active_panel_open();
                                    d.set_entity_panel(open, window, cx);
                                });
                            }),
                        t("assistant.entities_title", cx),
                    ))
                    .child(hint_tooltip(
                        "assistant-close-tip",
                        Button::new("assistant-close", "")
                            .icon("x")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::IconSm)
                            .on_click(move |_, window, cx| host::close(DIALOG, window, cx)),
                        t("assistant.close", cx),
                    )),
            )
            .into_any_element()
    }
}

impl Render for AssistantDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.weak_entity();
        let panel_open = self.store.active_panel_open();
        let gate = !self.has_runtime() && self.endpoints_loaded;
        let has_messages = self.store.active_messages().is_some_and(|m| !m.is_empty());
        let transcript = self.transcript(window, cx);
        let sidebar = self.sidebar(window, cx);
        let composer = self.composer(window, cx);
        let notice = (gate && has_messages).then(|| {
            let this = this.clone();
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .px(px(24.))
                .pb(px(8.))
                .text_size(px(text::XS))
                .text_color(p.get("muted-foreground"))
                .child(t("assistant.not_configured", cx))
                .child(
                    Button::new(
                        "assistant-notice-settings",
                        t("assistant.open_settings", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Xs)
                    .on_click(move |_, window, cx| {
                        let _ = this.update(cx, |d, cx| d.open_settings(window, cx));
                    }),
                )
        });
        let chat = div()
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .child(transcript)
            .children(notice)
            .child(composer)
            .into_any_element();
        let sidebar_panel = div().size_full().child(sidebar).into_any_element();
        let panels = if panel_open {
            let entities = self.entity_panel(window, cx);
            ResizablePanelGroup::new("assistant-splitter-3", &self.split_three)
                .panel(sidebar_panel)
                .handle(true)
                .panel(chat)
                .handle(true)
                .panel(div().size_full().child(entities).into_any_element())
                .size_full()
                .into_any_element()
        } else {
            ResizablePanelGroup::new("assistant-splitter-2", &self.split_two)
                .panel(sidebar_panel)
                .handle(true)
                .panel(chat)
                .size_full()
                .into_any_element()
        };
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(radius_xl())
            .bg(p.get("popover"))
            .text_color(p.get("popover-foreground"))
            .text_size(px(text::SM))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.handle_key(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(self.header(cx))
            .child(div().flex().flex_1().min_h_0().child(panels))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_write_is_reported_once_it_succeeds() {
        let mut calls = HashMap::new();
        let call = |id: &str, name: &str| json!({ "toolCallId": id, "name": name });
        let result = |id: &str, ok: bool, denied: bool| json!({ "toolCallId": id, "ok": ok, "denied": denied });
        for payload in [
            call("a", "set_friend_note"),
            call("b", "update_my_avatar"),
            call("c", "find_user"),
        ] {
            assert_eq!(note_write(&mut calls, "assistantToolCall", &payload), None);
        }
        let mut finish = |payload: Value| note_write(&mut calls, "assistantToolResult", &payload);
        assert_eq!(finish(result("a", true, false)), Some(Topic::Notes));
        assert_eq!(finish(result("a", true, false)), None);
        assert_eq!(finish(result("b", false, true)), None);
        assert_eq!(finish(result("c", true, false)), None);
    }
}
