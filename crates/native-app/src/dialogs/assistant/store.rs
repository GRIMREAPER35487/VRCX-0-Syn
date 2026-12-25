//! `assistantChatStore.ts` and `domain/assistant/types.ts`: the chat's state
//! (sessions, the transcript of each, busy flags, surfaced entities) and how
//! each runtime event (`assistantDelta` ... `assistantError`) and a loaded
//! session change it. Pure data, no UI.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::Value;

// ------------------------------------------------------------------ Types

/// `Entity`: a user or world a tool returned.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entity {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub display_name: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct ChartPoint {
    pub key: String,
    pub value: i64,
}

/// `AssistantChart`: `kind` is `myPlaytime`, `bestTimes`, `friendPattern`,
/// `topCompanions`, `topWorlds` or `sharedWorlds`; `axis` is `hourOfDay`,
/// `dayOfWeek` or `label`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Chart {
    pub kind: String,
    pub axis: String,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub points: Vec<ChartPoint>,
}

/// `AssistantScreenshots`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Screenshots {
    #[serde(default)]
    pub total: i64,
    #[serde(default)]
    pub ids: Vec<String>,
    #[serde(default)]
    pub filter: Value,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct ApprovalField {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FavoriteGroup {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub display_name: String,
}

/// `AssistantFavoriteMoveItem`; `status` is `wouldMove`, `alreadyInTarget`
/// or `notFavorited`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FavoriteMoveItem {
    pub entity_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub source: Option<FavoriteGroup>,
    #[serde(default)]
    pub status: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct FavoriteMovePreview {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub target: FavoriteGroup,
    #[serde(default)]
    pub items: Vec<FavoriteMoveItem>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub id: String,
    #[serde(default)]
    pub tool_call_id: String,
    #[serde(default)]
    pub tool: String,
    #[serde(default)]
    pub fields: Vec<ApprovalField>,
    #[serde(default)]
    pub favorite_move: Option<FavoriteMovePreview>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChoiceCandidate {
    pub user_id: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub is_friend: bool,
    #[serde(default)]
    pub encounter_count: i64,
    #[serde(default)]
    pub last_seen: String,
}

/// `SessionSummary`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub updated_at: String,
}

/// `ToolCallStatus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolStatus {
    Pending,
    Done,
    Error,
    Denied,
}

/// `ApprovalStatus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalStatus {
    Pending,
    Approved,
    Denied,
}

/// `UIApproval`.
#[derive(Clone, Debug, PartialEq)]
pub struct UiApproval {
    pub id: String,
    pub session_id: String,
    pub fields: Vec<ApprovalField>,
    pub favorite_move: Option<FavoriteMovePreview>,
    pub status: ApprovalStatus,
}

impl UiApproval {
    fn pending(approval: &Approval, session_id: &str) -> Self {
        Self {
            id: approval.id.clone(),
            session_id: session_id.to_string(),
            fields: approval.fields.clone(),
            favorite_move: approval.favorite_move.clone(),
            status: ApprovalStatus::Pending,
        }
    }
}

/// `UIToolCall`.
#[derive(Clone, Debug, PartialEq)]
pub struct UiToolCall {
    pub id: String,
    pub name: String,
    pub args: String,
    pub status: ToolStatus,
    pub summary: String,
    pub entities: Vec<Entity>,
    pub charts: Vec<Chart>,
    pub screenshots: Option<Screenshots>,
    pub approval: Option<UiApproval>,
}

impl UiToolCall {
    fn pending(id: String, name: String, args: String) -> Self {
        Self {
            id,
            name,
            args,
            status: ToolStatus::Pending,
            summary: String::new(),
            entities: Vec::new(),
            charts: Vec::new(),
            screenshots: None,
            approval: None,
        }
    }
}

/// `UserChoiceStatus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceStatus {
    Pending,
    Picked,
    Skipped,
}

/// `UIUserChoice`.
#[derive(Clone, Debug, PartialEq)]
pub struct UiChoice {
    pub id: String,
    pub session_id: String,
    pub query: String,
    pub candidates: Vec<ChoiceCandidate>,
    pub status: ChoiceStatus,
    pub picked_user_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

/// `UIMessage`.
#[derive(Clone, Debug, PartialEq)]
pub struct UiMessage {
    pub id: String,
    pub role: Role,
    pub text: String,
    pub turn_id: Option<String>,
    pub streaming: bool,
    pub tool_calls: Vec<UiToolCall>,
    pub choices: Vec<UiChoice>,
    pub error: Option<String>,
}

impl UiMessage {
    fn user(id: String, text: String) -> Self {
        Self {
            id,
            role: Role::User,
            text,
            turn_id: None,
            streaming: false,
            tool_calls: Vec::new(),
            choices: Vec::new(),
            error: None,
        }
    }

    fn assistant(id: String, text: String) -> Self {
        Self {
            role: Role::Assistant,
            ..Self::user(id, text)
        }
    }
}

// ----------------------------------------------------------------- Events

/// `AssistantDeltaEvent`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeltaEvent {
    #[serde(default)]
    pub owner_user_id: String,
    pub session_id: String,
    pub turn_id: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub replace: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallEvent {
    #[serde(default)]
    pub owner_user_id: String,
    pub session_id: String,
    pub turn_id: String,
    pub tool_call_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub args: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResultEvent {
    #[serde(default)]
    pub owner_user_id: String,
    pub session_id: String,
    pub turn_id: String,
    pub tool_call_id: String,
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub entities: Vec<Entity>,
    #[serde(default)]
    pub charts: Vec<Chart>,
    #[serde(default)]
    pub screenshots: Option<Screenshots>,
    #[serde(default)]
    pub denied: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChoiceRequestEvent {
    #[serde(default)]
    pub owner_user_id: String,
    pub session_id: String,
    pub turn_id: String,
    #[serde(default)]
    pub choice_id: String,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub candidates: Vec<ChoiceCandidate>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRequestEvent {
    #[serde(default)]
    pub owner_user_id: String,
    pub session_id: String,
    pub turn_id: String,
    pub approval: Approval,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnEntitiesEvent {
    #[serde(default)]
    pub owner_user_id: String,
    pub session_id: String,
    #[serde(default)]
    pub entities: Vec<Entity>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoneEvent {
    #[serde(default)]
    pub owner_user_id: String,
    pub session_id: String,
    pub turn_id: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorEvent {
    #[serde(default)]
    pub owner_user_id: String,
    pub session_id: String,
    pub turn_id: String,
    #[serde(default)]
    pub message: String,
}

/// A runtime event the chat reads.
#[derive(Clone, Debug)]
pub enum ChatEvent {
    Delta(DeltaEvent),
    ToolCall(ToolCallEvent),
    ToolResult(ToolResultEvent),
    ChoiceRequest(ChoiceRequestEvent),
    ApprovalRequest(ApprovalRequestEvent),
    TurnEntities(TurnEntitiesEvent),
    Done(DoneEvent),
    Error(ErrorEvent),
}

impl ChatEvent {
    /// Parses the `assistant*` runtime event `name`; `None` for any other
    /// event or an unreadable payload.
    pub fn parse(name: &str, payload: &Value) -> Option<Self> {
        fn read<T: serde::de::DeserializeOwned>(payload: &Value) -> Option<T> {
            serde_json::from_value(payload.clone()).ok()
        }
        Some(match name {
            "assistantDelta" => Self::Delta(read(payload)?),
            "assistantToolCall" => Self::ToolCall(read(payload)?),
            "assistantToolResult" => Self::ToolResult(read(payload)?),
            "assistantChoiceRequest" => Self::ChoiceRequest(read(payload)?),
            "assistantApprovalRequest" => Self::ApprovalRequest(read(payload)?),
            "assistantTurnEntities" => Self::TurnEntities(read(payload)?),
            "assistantDone" => Self::Done(read(payload)?),
            "assistantError" => Self::Error(read(payload)?),
            _ => return None,
        })
    }

    pub fn owner_user_id(&self) -> &str {
        match self {
            Self::Delta(e) => &e.owner_user_id,
            Self::ToolCall(e) => &e.owner_user_id,
            Self::ToolResult(e) => &e.owner_user_id,
            Self::ChoiceRequest(e) => &e.owner_user_id,
            Self::ApprovalRequest(e) => &e.owner_user_id,
            Self::TurnEntities(e) => &e.owner_user_id,
            Self::Done(e) => &e.owner_user_id,
            Self::Error(e) => &e.owner_user_id,
        }
    }

    pub fn session_id(&self) -> &str {
        match self {
            Self::Delta(e) => &e.session_id,
            Self::ToolCall(e) => &e.session_id,
            Self::ToolResult(e) => &e.session_id,
            Self::ChoiceRequest(e) => &e.session_id,
            Self::ApprovalRequest(e) => &e.session_id,
            Self::TurnEntities(e) => &e.session_id,
            Self::Done(e) => &e.session_id,
            Self::Error(e) => &e.session_id,
        }
    }
}

// ---------------------------------------------------------- Loaded session

/// What `appAssistantGetSession` returns (`Session`), as the chat reads it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedSession {
    pub id: String,
    #[serde(default)]
    pub messages: Vec<LoadedMessage>,
    #[serde(default)]
    pub active_turn: Option<ActiveTurn>,
    #[serde(default)]
    pub pending_approval: Option<Approval>,
    #[serde(default)]
    pub pending_choices: Vec<LoadedChoice>,
    #[serde(default)]
    pub entity_panel_open: bool,
    #[serde(default)]
    pub surfaced_entities: Vec<Entity>,
}

/// A choice card the runtime is still waiting on.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedChoice {
    pub choice_id: String,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub candidates: Vec<ChoiceCandidate>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveTurn {
    #[serde(default)]
    pub turn_id: String,
    #[serde(default)]
    pub status: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedMessage {
    pub id: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub tool_call: Option<LoadedToolCall>,
    #[serde(default)]
    pub tool_result: Option<LoadedToolResult>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct LoadedToolCall {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub arguments: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedToolResult {
    pub tool_call_id: String,
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub entities: Vec<Entity>,
    #[serde(default)]
    pub charts: Vec<Chart>,
    #[serde(default)]
    pub denied: bool,
    #[serde(default)]
    pub screenshots: Option<Screenshots>,
}

fn tool_status(ok: bool, denied: bool) -> ToolStatus {
    if denied {
        ToolStatus::Denied
    } else if ok {
        ToolStatus::Done
    } else {
        ToolStatus::Error
    }
}

/// `foldTranscript`: persisted tool rows belong to the assistant reply that
/// follows them; a run that ended before its reply (cancel, error) still
/// shows its tool cards.
pub fn fold_transcript(messages: &[LoadedMessage], running: bool) -> Vec<UiMessage> {
    let settle = |mut message: UiMessage| {
        for call in &mut message.tool_calls {
            if call.status == ToolStatus::Pending && !running {
                call.status = ToolStatus::Error;
            }
        }
        message
    };
    let mut folded = Vec::new();
    let mut pending: Option<UiMessage> = None;
    for message in messages {
        match message.role.as_str() {
            "user" => {
                if let Some(p) = pending.take() {
                    folded.push(settle(p));
                }
                folded.push(UiMessage::user(message.id.clone(), message.content.clone()));
            }
            "assistant" => {
                let mut reply = UiMessage::assistant(message.id.clone(), message.content.clone());
                if let Some(p) = pending.take() {
                    reply.tool_calls = p.tool_calls;
                }
                folded.push(settle(reply));
            }
            "tool_call" => {
                let Some(call) = &message.tool_call else {
                    continue;
                };
                pending
                    .get_or_insert_with(|| UiMessage::assistant(message.id.clone(), String::new()))
                    .tool_calls
                    .push(UiToolCall::pending(
                        call.id.clone(),
                        call.name.clone(),
                        call.arguments.clone(),
                    ));
            }
            "tool_result" => {
                let (Some(result), Some(p)) = (&message.tool_result, pending.as_mut()) else {
                    continue;
                };
                for call in &mut p.tool_calls {
                    if call.id == result.tool_call_id {
                        call.status = tool_status(result.ok, result.denied);
                        call.summary = result.summary.clone();
                        call.entities = result.entities.clone();
                        call.charts = result.charts.clone();
                        call.screenshots = result.screenshots.clone();
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(p) = pending {
        folded.push(settle(p));
    }
    folded
}

/// `attachRunningTurn`: tool rows after the last user message belong to the
/// running turn, so the reloaded transcript keeps receiving that turn's
/// events and its waiting card.
fn attach_running_turn(mut folded: Vec<UiMessage>, session: &LoadedSession) -> Vec<UiMessage> {
    let Some(turn) = session
        .active_turn
        .as_ref()
        .filter(|turn| turn.status == "running")
    else {
        return folded;
    };
    let Some(last) = folded.last_mut().filter(|m| m.role == Role::Assistant) else {
        return folded;
    };
    last.turn_id = Some(turn.turn_id.clone());
    last.streaming = true;
    if let Some(approval) = &session.pending_approval {
        for call in &mut last.tool_calls {
            if call.id == approval.tool_call_id {
                call.approval = Some(UiApproval::pending(approval, &session.id));
            }
        }
    }
    folded
}

/// The transcript has no choice cards, so the ones still waiting here move
/// to the reloaded message of their turn.
fn keep_pending_choices(old: &[UiMessage], new: &mut [UiMessage]) {
    for message in old {
        let Some(target) = new.iter_mut().rev().find(|m| {
            m.role == Role::Assistant && m.turn_id.is_some() && m.turn_id == message.turn_id
        }) else {
            continue;
        };
        target.choices.extend(
            message
                .choices
                .iter()
                .filter(|c| c.status == ChoiceStatus::Pending)
                .cloned(),
        );
    }
}

/// Adds the cards the runtime waits on that this chat does not have (it was
/// read after the dialog was closed). One answered here is not asked again.
fn add_waiting_choices(
    old: &[UiMessage],
    new: &mut Vec<UiMessage>,
    session: &LoadedSession,
    turn_id: &str,
) {
    for choice in &session.pending_choices {
        let answered = old
            .iter()
            .flat_map(|m| &m.choices)
            .any(|c| c.id == choice.choice_id && c.status != ChoiceStatus::Pending);
        if answered || has_choice(new, &choice.choice_id) {
            continue;
        }
        assistant_message(new, turn_id).choices.push(UiChoice {
            id: choice.choice_id.clone(),
            session_id: session.id.clone(),
            query: choice.query.clone(),
            candidates: choice.candidates.clone(),
            status: ChoiceStatus::Pending,
            picked_user_id: None,
        });
    }
}

/// The running reply's text is not in the transcript until the turn ends, so
/// what has streamed here stays.
fn keep_streamed_text(old: &[UiMessage], new: &mut Vec<UiMessage>, turn_id: &str) {
    let Some(streamed) = old.iter().find(|m| {
        m.role == Role::Assistant
            && m.streaming
            && m.turn_id.as_deref() == Some(turn_id)
            && !m.text.is_empty()
    }) else {
        return;
    };
    let message = assistant_message(new, turn_id);
    if message.text.is_empty() {
        message.text = streamed.text.clone();
    }
}

fn has_choice(messages: &[UiMessage], choice_id: &str) -> bool {
    messages
        .iter()
        .flat_map(|m| &m.choices)
        .any(|c| c.id == choice_id)
}

// ------------------------------------------------------------------ Store

fn random_id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("{prefix}_{:08x}", NEXT.fetch_add(1, Ordering::Relaxed))
}

fn without_pending_approvals(messages: &mut [UiMessage]) {
    for message in messages {
        for call in &mut message.tool_calls {
            if call
                .approval
                .as_ref()
                .is_some_and(|a| a.status == ApprovalStatus::Pending)
            {
                call.approval = None;
            }
        }
    }
}

/// The finished (or running) assistant message of `turn_id`, created when
/// the turn's first event arrives (`withAssistantMessage`).
fn assistant_message<'a>(messages: &'a mut Vec<UiMessage>, turn_id: &str) -> &'a mut UiMessage {
    let index = messages
        .iter()
        .position(|m| m.role == Role::Assistant && m.turn_id.as_deref() == Some(turn_id));
    let index = index.unwrap_or_else(|| {
        let mut message = UiMessage::assistant(random_id("asst"), String::new());
        message.turn_id = Some(turn_id.to_string());
        message.streaming = true;
        messages.push(message);
        messages.len() - 1
    });
    &mut messages[index]
}

/// `useAssistantChatStore`'s data.
#[derive(Default)]
pub struct Store {
    pub sessions: Vec<SessionSummary>,
    pub active: Option<String>,
    pub messages: HashMap<String, Vec<UiMessage>>,
    /// The chats read from the runtime (or started here). `messages` alone
    /// may hold only the events that arrived since the dialog opened.
    pub loaded: HashSet<String>,
    pub surfaced: HashMap<String, Vec<Entity>>,
    pub panel_open: HashMap<String, bool>,
    pub busy: HashMap<String, bool>,
}

impl Store {
    pub fn is_busy(&self, session_id: &str) -> bool {
        self.busy.get(session_id).copied().unwrap_or(false)
    }

    /// `getBusySessionIds`.
    fn busy_ids(&self) -> HashSet<String> {
        let mut ids: HashSet<String> = self
            .sessions
            .iter()
            .filter(|s| s.busy)
            .map(|s| s.id.clone())
            .collect();
        ids.extend(
            self.busy
                .iter()
                .filter(|(_, b)| **b)
                .map(|(id, _)| id.clone()),
        );
        ids
    }

    pub fn set_sessions(&mut self, sessions: Vec<SessionSummary>) {
        self.sessions = sessions;
    }

    pub fn set_active(&mut self, session_id: Option<String>) {
        self.active = session_id;
    }

    /// `evictSessionData`: drops a session's loaded data unless it runs.
    pub fn evict(&mut self, session_id: &str) {
        if self.busy_ids().contains(session_id) {
            return;
        }
        self.drop_data(session_id);
    }

    fn drop_data(&mut self, session_id: &str) {
        self.messages.remove(session_id);
        self.loaded.remove(session_id);
        self.surfaced.remove(session_id);
        self.panel_open.remove(session_id);
        self.busy.remove(session_id);
    }

    /// `removeSession`.
    pub fn remove(&mut self, session_id: &str) {
        self.sessions.retain(|s| s.id != session_id);
        if self.active.as_deref() == Some(session_id) {
            self.active = None;
        }
        self.drop_data(session_id);
    }

    /// `hydrateSession`.
    pub fn hydrate(&mut self, session: &LoadedSession) {
        let turn = session
            .active_turn
            .as_ref()
            .filter(|t| t.status == "running");
        let mut folded =
            attach_running_turn(fold_transcript(&session.messages, turn.is_some()), session);
        let old = self
            .messages
            .get(&session.id)
            .map_or(&[][..], Vec::as_slice);
        keep_pending_choices(old, &mut folded);
        if let Some(turn) = turn {
            keep_streamed_text(old, &mut folded, &turn.turn_id);
            add_waiting_choices(old, &mut folded, session, &turn.turn_id);
        }
        self.loaded.insert(session.id.clone());
        self.messages.insert(session.id.clone(), folded);
        self.panel_open
            .insert(session.id.clone(), session.entity_panel_open);
        self.surfaced
            .insert(session.id.clone(), session.surfaced_entities.clone());
    }

    /// Whether a choice card or an approval waits for the user.
    pub fn awaiting_user(&self, session_id: &str) -> bool {
        self.messages.get(session_id).is_some_and(|messages| {
            messages.iter().any(|m| {
                m.choices.iter().any(|c| c.status == ChoiceStatus::Pending)
                    || m.tool_calls.iter().any(|call| {
                        call.approval
                            .as_ref()
                            .is_some_and(|a| a.status == ApprovalStatus::Pending)
                    })
            })
        })
    }

    pub fn set_panel_open(&mut self, open: bool) {
        if let Some(id) = &self.active {
            self.panel_open.insert(id.clone(), open);
        }
    }

    pub fn active_panel_open(&self) -> bool {
        self.active
            .as_ref()
            .and_then(|id| self.panel_open.get(id))
            .copied()
            .unwrap_or(false)
    }

    pub fn active_messages(&self) -> Option<&Vec<UiMessage>> {
        self.active.as_ref().and_then(|id| self.messages.get(id))
    }

    pub fn active_title(&self) -> Option<&str> {
        let id = self.active.as_ref()?;
        self.sessions
            .iter()
            .find(|s| &s.id == id)
            .map(|s| s.title.as_str())
            .filter(|t| !t.is_empty())
    }

    fn update(&mut self, session_id: &str, f: impl FnOnce(&mut Vec<UiMessage>)) {
        f(self.messages.entry(session_id.to_string()).or_default());
    }

    /// `appendUserMessage`.
    pub fn append_user(&mut self, session_id: &str, text: &str) {
        self.update(session_id, |messages| {
            without_pending_approvals(messages);
            messages.push(UiMessage::user(random_id("user"), text.to_string()));
        });
    }

    /// `dropTrailingUserMessage`.
    pub fn drop_trailing_user(&mut self, session_id: &str) {
        self.update(session_id, |messages| {
            if messages.last().is_some_and(|m| m.role == Role::User) {
                messages.pop();
            }
        });
    }

    pub fn mark_busy(&mut self, session_id: &str, busy: bool) {
        self.busy.insert(session_id.to_string(), busy);
    }

    /// `markSessionIdle`.
    fn mark_idle(&mut self, session_id: &str) {
        self.busy.insert(session_id.to_string(), false);
        for session in &mut self.sessions {
            if session.id == session_id {
                session.busy = false;
            }
        }
    }

    /// `resolveChoice`.
    pub fn resolve_choice(&mut self, session_id: &str, choice_id: &str, user_id: Option<&str>) {
        self.update(session_id, |messages| {
            for choice in messages
                .iter_mut()
                .flat_map(|m| m.choices.iter_mut())
                .filter(|c| c.id == choice_id)
            {
                choice.status = if user_id.is_some() {
                    ChoiceStatus::Picked
                } else {
                    ChoiceStatus::Skipped
                };
                choice.picked_user_id = user_id.map(str::to_string);
            }
        });
    }

    /// `resolveApproval`.
    pub fn resolve_approval(&mut self, session_id: &str, approval_id: &str, approved: bool) {
        self.update(session_id, |messages| {
            for approval in messages
                .iter_mut()
                .flat_map(|m| m.tool_calls.iter_mut())
                .filter_map(|c| c.approval.as_mut())
                .filter(|a| a.id == approval_id)
            {
                approval.status = if approved {
                    ApprovalStatus::Approved
                } else {
                    ApprovalStatus::Denied
                };
            }
        });
    }

    /// Applies one runtime event.
    pub fn apply(&mut self, event: ChatEvent) {
        match event {
            ChatEvent::Delta(e) => self.update(&e.session_id, |messages| {
                let message = assistant_message(messages, &e.turn_id);
                if e.replace {
                    message.text = e.text;
                } else {
                    message.text.push_str(&e.text);
                }
                message.streaming = true;
            }),
            ChatEvent::ToolCall(e) => self.update(&e.session_id, |messages| {
                let message = assistant_message(messages, &e.turn_id);
                // A reload can already hold what a queued event carries.
                if message.tool_calls.iter().any(|c| c.id == e.tool_call_id) {
                    return;
                }
                message
                    .tool_calls
                    .push(UiToolCall::pending(e.tool_call_id, e.name, e.args));
            }),
            ChatEvent::ToolResult(e) => self.update(&e.session_id, |messages| {
                let message = assistant_message(messages, &e.turn_id);
                for call in &mut message.tool_calls {
                    if call.id == e.tool_call_id {
                        call.status = tool_status(e.ok, e.denied);
                        call.summary = e.summary.clone();
                        call.entities = e.entities.clone();
                        call.charts = e.charts.clone();
                        call.screenshots = e.screenshots.clone();
                    }
                }
            }),
            ChatEvent::ChoiceRequest(e) => self.update(&e.session_id, |messages| {
                if has_choice(messages, &e.choice_id) {
                    return;
                }
                assistant_message(messages, &e.turn_id)
                    .choices
                    .push(UiChoice {
                        id: e.choice_id,
                        session_id: e.session_id.clone(),
                        query: e.query,
                        candidates: e.candidates,
                        status: ChoiceStatus::Pending,
                        picked_user_id: None,
                    });
            }),
            ChatEvent::ApprovalRequest(e) => self.update(&e.session_id, |messages| {
                let message = assistant_message(messages, &e.turn_id);
                for call in &mut message.tool_calls {
                    if call.id == e.approval.tool_call_id {
                        call.approval = Some(UiApproval::pending(&e.approval, &e.session_id));
                    }
                }
            }),
            ChatEvent::TurnEntities(e) => {
                // Auto-open this session's panel when it surfaces entities,
                // but never force-close it: a manual toggle on an empty turn
                // is respected.
                if !e.entities.is_empty() {
                    self.panel_open.insert(e.session_id.clone(), true);
                }
                self.surfaced.insert(e.session_id, e.entities);
            }
            ChatEvent::Done(e) => {
                self.update(&e.session_id, |messages| {
                    without_pending_approvals(messages);
                    assistant_message(messages, &e.turn_id).streaming = false;
                });
                self.mark_idle(&e.session_id);
            }
            ChatEvent::Error(e) => {
                self.update(&e.session_id, |messages| {
                    without_pending_approvals(messages);
                    let message = assistant_message(messages, &e.turn_id);
                    message.streaming = false;
                    message.error = Some(e.message);
                });
                self.mark_idle(&e.session_id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn session_json() -> Value {
        json!({
            "id": "s1",
            "messages": [
                { "id": "m1", "role": "user", "content": "hi" },
                { "id": "m2", "role": "tool_call",
                  "toolCall": { "id": "c1", "name": "find_user", "arguments": "{}" } },
                { "id": "m3", "role": "tool_result",
                  "toolResult": { "toolCallId": "c1", "ok": true, "summary": "found",
                                  "entities": [{ "kind": "user", "id": "usr_1", "displayName": "Al" }],
                                  "charts": [] } },
                { "id": "m4", "role": "assistant", "content": "done" },
                { "id": "m5", "role": "user", "content": "again" },
                { "id": "m6", "role": "tool_call",
                  "toolCall": { "id": "c2", "name": "find_user", "arguments": "{}" } }
            ],
            "activeTurn": { "turnId": "t2", "status": "running" },
            "pendingApproval": { "id": "a1", "toolCallId": "c2", "tool": "find_user",
                                 "fields": [{ "name": "note", "value": "x" }] },
            "entityPanelOpen": true,
            "surfacedEntities": []
        })
    }

    #[test]
    fn folds_tool_rows_into_the_reply_that_follows_them() {
        let session: LoadedSession = serde_json::from_value(session_json()).unwrap();
        let folded = fold_transcript(&session.messages, true);
        assert_eq!(folded.len(), 4);
        assert_eq!(folded[1].role, Role::Assistant);
        assert_eq!(folded[1].text, "done");
        assert_eq!(folded[1].tool_calls.len(), 1);
        assert_eq!(folded[1].tool_calls[0].status, ToolStatus::Done);
        assert_eq!(folded[1].tool_calls[0].entities[0].display_name, "Al");
        // The unanswered call stays pending while the turn runs ...
        assert_eq!(folded[3].tool_calls[0].status, ToolStatus::Pending);
        // ... and fails once the run is over.
        let settled = fold_transcript(&session.messages, false);
        assert_eq!(settled[3].tool_calls[0].status, ToolStatus::Error);
    }

    #[test]
    fn hydrating_a_running_session_keeps_its_turn_and_waiting_card() {
        let session: LoadedSession = serde_json::from_value(session_json()).unwrap();
        let mut store = Store::default();
        store.hydrate(&session);
        let last = store.messages["s1"].last().unwrap();
        assert!(last.streaming);
        assert_eq!(last.turn_id.as_deref(), Some("t2"));
        let approval = last.tool_calls[0].approval.as_ref().unwrap();
        assert_eq!(approval.id, "a1");
        assert_eq!(approval.status, ApprovalStatus::Pending);
        assert!(store.panel_open["s1"]);
    }

    #[test]
    fn deltas_append_or_replace_on_the_turns_message() {
        let mut store = Store::default();
        let delta = |text: &str, replace: bool| {
            ChatEvent::parse(
                "assistantDelta",
                &json!({ "ownerUserId": "u", "sessionId": "s", "turnId": "t",
                         "text": text, "replace": replace }),
            )
            .unwrap()
        };
        store.apply(delta("Hel", false));
        store.apply(delta("lo", false));
        assert_eq!(store.messages["s"].len(), 1);
        assert_eq!(store.messages["s"][0].text, "Hello");
        assert!(store.messages["s"][0].streaming);
        store.apply(delta("Hi", true));
        assert_eq!(store.messages["s"][0].text, "Hi");
    }

    #[test]
    fn tool_call_result_and_approval_cycle() {
        let mut store = Store::default();
        let parse = |name: &str, payload: Value| ChatEvent::parse(name, &payload).unwrap();
        store.apply(parse(
            "assistantToolCall",
            json!({ "sessionId": "s", "turnId": "t", "toolCallId": "c", "name": "n", "args": "{}" }),
        ));
        store.apply(parse(
            "assistantApprovalRequest",
            json!({ "sessionId": "s", "turnId": "t",
                    "approval": { "id": "a", "toolCallId": "c", "tool": "n", "fields": [] } }),
        ));
        assert_eq!(
            store.messages["s"][0].tool_calls[0]
                .approval
                .as_ref()
                .unwrap()
                .status,
            ApprovalStatus::Pending
        );
        store.resolve_approval("s", "a", true);
        assert_eq!(
            store.messages["s"][0].tool_calls[0]
                .approval
                .as_ref()
                .unwrap()
                .status,
            ApprovalStatus::Approved
        );
        store.apply(parse(
            "assistantToolResult",
            json!({ "sessionId": "s", "turnId": "t", "toolCallId": "c", "ok": false,
                    "summary": "no", "entities": [], "charts": [], "denied": true }),
        ));
        let call = &store.messages["s"][0].tool_calls[0];
        assert_eq!(call.status, ToolStatus::Denied);
        assert_eq!(call.summary, "no");
    }

    #[test]
    fn done_and_error_end_the_turn_and_drop_waiting_approvals() {
        let mut store = Store::default();
        store.sessions.push(SessionSummary {
            id: "s".into(),
            busy: true,
            ..Default::default()
        });
        store.mark_busy("s", true);
        let parse = |name: &str, payload: Value| ChatEvent::parse(name, &payload).unwrap();
        store.apply(parse(
            "assistantToolCall",
            json!({ "sessionId": "s", "turnId": "t", "toolCallId": "c", "name": "n", "args": "{}" }),
        ));
        store.apply(parse(
            "assistantApprovalRequest",
            json!({ "sessionId": "s", "turnId": "t",
                    "approval": { "id": "a", "toolCallId": "c", "tool": "n", "fields": [] } }),
        ));
        store.apply(parse(
            "assistantError",
            json!({ "sessionId": "s", "turnId": "t", "code": "x", "message": "boom" }),
        ));
        let message = &store.messages["s"][0];
        assert!(!message.streaming);
        assert_eq!(message.error.as_deref(), Some("boom"));
        assert!(message.tool_calls[0].approval.is_none());
        assert!(!store.is_busy("s"));
        assert!(!store.sessions[0].busy);
        store.apply(parse(
            "assistantDone",
            json!({ "sessionId": "s", "turnId": "t" }),
        ));
        assert!(!store.messages["s"][0].streaming);
    }

    #[test]
    fn turn_entities_open_the_panel_but_never_close_it() {
        let mut store = Store::default();
        let parse = |payload: Value| ChatEvent::parse("assistantTurnEntities", &payload).unwrap();
        store.apply(parse(
            json!({ "sessionId": "s", "turnId": "t", "entities": [] }),
        ));
        assert!(!store.panel_open.contains_key("s"));
        store.apply(parse(json!({ "sessionId": "s", "turnId": "t",
            "entities": [{ "kind": "user", "id": "usr_1", "displayName": "Al" }] })));
        assert!(store.panel_open["s"]);
        store.panel_open.insert("s".into(), true);
        store.apply(parse(
            json!({ "sessionId": "s", "turnId": "t", "entities": [] }),
        ));
        assert!(store.panel_open["s"]);
        assert!(store.surfaced["s"].is_empty());
    }

    #[test]
    fn a_reload_keeps_the_waiting_choice() {
        let session: LoadedSession = serde_json::from_value(json!({
            "id": "s1",
            "activeTurn": { "turnId": "t", "status": "running" },
            "messages": [
                { "id": "m1", "role": "user", "content": "hi" },
                { "id": "m2", "role": "assistant", "content": "which?" }
            ]
        }))
        .unwrap();
        let mut store = Store::default();
        store.hydrate(&session);
        store.apply(
            ChatEvent::parse(
                "assistantChoiceRequest",
                &json!({ "sessionId": "s1", "turnId": "t", "toolCallId": "c", "choiceId": "k",
                         "candidates": [] }),
            )
            .unwrap(),
        );
        assert!(store.awaiting_user("s1"));
        store.hydrate(&session);
        assert!(store.awaiting_user("s1"));
        store.resolve_choice("s1", "k", None);
        store.hydrate(&session);
        assert!(!store.awaiting_user("s1"));
    }

    #[test]
    fn reading_a_running_chat_keeps_streamed_text_and_the_waiting_choice() {
        let session: LoadedSession = serde_json::from_value(json!({
            "id": "s1",
            "activeTurn": { "turnId": "t", "status": "running" },
            "pendingChoices": [{ "choiceId": "k", "toolCallId": "c", "query": "Al",
                                 "candidates": [] }],
            "messages": [{ "id": "m1", "role": "user", "content": "hi" }]
        }))
        .unwrap();
        let mut store = Store::default();
        // Only what arrived since the dialog opened.
        store.apply(
            ChatEvent::parse(
                "assistantDelta",
                &json!({ "sessionId": "s1", "turnId": "t", "text": "tail" }),
            )
            .unwrap(),
        );
        assert!(!store.loaded.contains("s1"));
        store.hydrate(&session);
        assert!(store.loaded.contains("s1"));
        let messages = &store.messages["s1"];
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1].text, "tail");
        assert_eq!(messages[1].choices.len(), 1);
        store.hydrate(&session);
        assert_eq!(store.messages["s1"][1].choices.len(), 1);
        // Answered here before the runtime took the answer.
        store.resolve_choice("s1", "k", None);
        store.hydrate(&session);
        assert!(!store.awaiting_user("s1"));
    }

    #[test]
    fn choices_resolve_to_picked_or_skipped() {
        let mut store = Store::default();
        store.apply(
            ChatEvent::parse(
                "assistantChoiceRequest",
                &json!({ "sessionId": "s", "turnId": "t", "toolCallId": "c", "choiceId": "k",
                         "query": "al", "candidates": [{ "userId": "usr_1", "displayName": "Al",
                         "isFriend": true, "encounterCount": 2, "lastSeen": "" }] }),
            )
            .unwrap(),
        );
        assert_eq!(
            store.messages["s"][0].choices[0].status,
            ChoiceStatus::Pending
        );
        store.resolve_choice("s", "k", Some("usr_1"));
        let choice = &store.messages["s"][0].choices[0];
        assert_eq!(choice.status, ChoiceStatus::Picked);
        assert_eq!(choice.picked_user_id.as_deref(), Some("usr_1"));
        store.resolve_choice("s", "k", None);
        assert_eq!(
            store.messages["s"][0].choices[0].status,
            ChoiceStatus::Skipped
        );
    }

    #[test]
    fn user_messages_are_dropped_again_when_the_send_fails() {
        let mut store = Store::default();
        store.append_user("s", "hello");
        assert_eq!(store.messages["s"].len(), 1);
        store.drop_trailing_user("s");
        assert!(store.messages["s"].is_empty());
    }

    #[test]
    fn eviction_keeps_running_sessions_and_removal_clears_the_active_one() {
        let mut store = Store::default();
        store.append_user("a", "x");
        store.append_user("b", "y");
        store.mark_busy("b", true);
        store.evict("a");
        store.evict("b");
        assert!(!store.messages.contains_key("a"));
        assert!(store.messages.contains_key("b"));
        store.active = Some("b".into());
        store.sessions.push(SessionSummary {
            id: "b".into(),
            ..Default::default()
        });
        store.remove("b");
        assert!(store.active.is_none());
        assert!(store.sessions.is_empty());
        assert!(!store.messages.contains_key("b"));
    }

    #[test]
    fn other_events_are_not_chat_events() {
        assert!(ChatEvent::parse("friendsChanged", &json!({})).is_none());
        assert!(ChatEvent::parse("assistantDelta", &json!({ "nope": 1 })).is_none());
    }
}
