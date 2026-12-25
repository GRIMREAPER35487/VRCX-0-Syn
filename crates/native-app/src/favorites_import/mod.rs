//! The favorites import page (`FavoriteImportPage.tsx`), routed as
//! `favorite-import-<kind>`: paste exported ids, process the list into a
//! table of rows, then import them into a VRChat or a local favourite group.
//!
//! The web keeps its state in `favoriteImportStore` and drives the backend
//! from `favoriteImportService`; both live here. The service's status
//! comes from the runtime's `favoriteImportStatus` events (the session
//! keeps the latest and bumps `favorite_import_revision`); the status is
//! also read once when a run starts and again every [`FALLBACK`] in case an
//! event was missed. Nothing runs by itself: processing and
//! importing start only from the page's buttons. Pure parts (the id
//! patterns, the row texts, the group choices) are in [`parse`].

mod parse;

use std::time::Duration;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription,
    Window,
};
use gpui_component::input::{InputEvent, TextareaState};
use serde_json::{json, Value};
use vrcx_0_application::favorites::{
    FavoriteImportItemState, FavoriteImportOperation, FavoriteImportState, FavoriteImportStatus,
};
use vrcx_0_core::FavoriteEntityKind;
use vrcx_0_native_kit::components::{
    progress, Button, ButtonSize, ButtonVariant, ToggleGroup, ToggleGroupVariant,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::input::text_area;
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::page::{
    at_least, page_back_button, page_body, page_description, page_footer, page_header,
    page_scaffold, page_title, page_toolbar, page_toolbar_row,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use self::parse::{
    build_error, detected_count, extract_ids, import_target, remote_groups, row_detail, row_image,
    row_name, Kind, RemoteGroup,
};
use crate::entity::actions::{self, AvatarTarget, EntityActions, WorldTarget};
use crate::entity::user::image_url;
use crate::session::Session;

/// How long a watched run may be silent before its status is read again.
const FALLBACK: Duration = Duration::from_secs(5);
/// The row height of the table (a 40px picture and `py-2`).
const ROW_HEIGHT: f32 = 56.;
/// `lg`: the width from which the page lays out in a row.
const LG: f32 = 1024.;

/// `FavoriteImportRow`: the hydrated entity, `id` included.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    id: String,
    entity: Value,
}

/// `ImportLocation`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Location {
    Remote,
    Local,
}

/// A run being followed (`FavoriteImportWatcher`).
struct Watch {
    run_id: String,
    session_id: u64,
    /// `appliedItems`.
    applied: usize,
}

/// One item of a run's status.
#[derive(Clone, Debug)]
struct Item {
    id: String,
    ok: bool,
    message: String,
    entity: Option<Value>,
}

/// `FavoriteImportStatus`, reduced to what the page reads.
#[derive(Clone, Debug)]
struct StatusView {
    run_id: String,
    kind: Option<Kind>,
    active: bool,
    is_import: bool,
    failed_run: bool,
    total: u32,
    processed: u32,
    succeeded: u32,
    items: Vec<Item>,
    last_error: Option<String>,
}

impl StatusView {
    /// The `favoriteImportStatus` event payload (camelCase JSON of
    /// `FavoriteImportStatus`).
    fn from_json(value: &Value) -> Option<Self> {
        let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let num = |k: &str| {
            value
                .get(k)
                .and_then(Value::as_u64)
                .map_or(0, |n| n.min(u64::from(u32::MAX)) as u32)
        };
        let status = value.get("status").and_then(Value::as_str)?;
        Some(Self {
            run_id: text(value, "runId"),
            kind: Kind::parse(&text(value, "kind")),
            active: matches!(status, "running" | "cancelling"),
            is_import: value.get("operation").and_then(Value::as_str) == Some("import"),
            failed_run: status == "error",
            total: num("total"),
            processed: num("processed"),
            succeeded: num("succeeded"),
            items: value
                .get("items")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|item| Item {
                            id: text(item, "id"),
                            ok: item.get("state").and_then(Value::as_str) == Some("succeeded"),
                            message: text(item, "message"),
                            entity: item.get("entity").filter(|e| !e.is_null()).cloned(),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            last_error: value
                .get("lastError")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
    }
}

impl From<FavoriteImportStatus> for StatusView {
    fn from(status: FavoriteImportStatus) -> Self {
        Self {
            run_id: status.run_id,
            kind: Kind::parse(match status.kind {
                FavoriteEntityKind::Friend => "friend",
                FavoriteEntityKind::World => "world",
                FavoriteEntityKind::Avatar => "avatar",
            }),
            active: matches!(
                status.status,
                FavoriteImportState::Running | FavoriteImportState::Cancelling
            ),
            is_import: status.operation == FavoriteImportOperation::Import,
            failed_run: status.status == FavoriteImportState::Error,
            total: status.total,
            processed: status.processed,
            succeeded: status.succeeded,
            items: status
                .items
                .into_iter()
                .map(|item| Item {
                    id: item.id,
                    ok: item.state == FavoriteImportItemState::Succeeded,
                    message: item.message,
                    entity: item.entity.map(|e| e.into_value()),
                })
                .collect(),
            last_error: status.last_error,
        }
    }
}

fn entity_kind(kind: Kind) -> FavoriteEntityKind {
    match kind {
        Kind::Friend => FavoriteEntityKind::Friend,
        Kind::World => FavoriteEntityKind::World,
        Kind::Avatar => FavoriteEntityKind::Avatar,
    }
}

/// `toast.add({ type, title, description })`.
fn toast_with(kind: ToastKind, title: impl Into<SharedString>, description: &str, cx: &mut App) {
    if let Some(toaster) = cx
        .try_global::<EntityActions>()
        .and_then(|a| a.toaster.clone())
    {
        let title = title.into();
        toaster.update(cx, |t, cx| {
            t.add(kind, title, Some(description), cx);
        });
    }
}

/// `addRow`: a row for `id` holding the entity (`{ ...entity, id }`), once.
fn add_row(rows: &mut Vec<Row>, id: &str, entity: Option<Value>) {
    if id.is_empty() || rows.iter().any(|r| r.id == id) {
        return;
    }
    let mut entity = entity.filter(Value::is_object).unwrap_or_else(|| json!({}));
    entity["id"] = json!(id);
    rows.push(Row {
        id: id.to_string(),
        entity,
    });
}

pub struct FavoriteImportPage {
    session: Entity<Session>,
    input: Entity<TextareaState>,
    /// The route's kind as last given (`set_kind` does nothing for the same).
    opened_for: Option<String>,
    kind: Kind,
    /// The route's kind is one of the three; else the page goes back to the
    /// worlds.
    kind_valid: bool,
    redirected: bool,
    /// The pasted text is emptied when next drawn (a new kind).
    clear_input: bool,
    rows: Vec<Row>,
    loading: bool,
    progress: (u32, u32),
    import_progress: (u32, u32),
    errors: String,
    location: Location,
    remote_group: String,
    local_group: Option<i64>,
    remote_groups: Vec<RemoteGroup>,
    local_groups: Vec<(i64, String)>,
    groups_ready: bool,
    groups_request: u64,
    /// `sessionId`: bumped when the kind changes or the work is cancelled;
    /// results of an older one are dropped.
    session_id: u64,
    /// The run being followed.
    watch: Option<Watch>,
    /// The session's `favorite_import_revision` last handled.
    seen_import_revision: u64,
    /// Whose groups and rows the page holds.
    account: SharedString,
    /// The session's `favorites_revision` the groups were read at.
    favorites_revision: u64,
    _subs: Vec<Subscription>,
}

impl FavoriteImportPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t("dialog.favorite_import.placeholder.paste_ids", cx);
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(placeholder)
                .auto_grow(8, 16)
        });
        vrcx_0_native_kit::i18n::on_locale_change(window, cx, |page: &mut Self, window, cx| {
            let text = t("dialog.favorite_import.placeholder.paste_ids", cx);
            page.input
                .update(cx, |input, cx| input.set_placeholder(text, window, cx));
        });
        let subs = vec![
            cx.observe(&session, |page, _, cx| page.on_session(cx)),
            cx.subscribe_in(&input, window, |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        let seen_import_revision = session.read(cx).favorite_import_revision;
        let account = session.read(cx).user_id.clone();
        let favorites_revision = session.read(cx).favorites_revision;
        Self {
            session,
            input,
            opened_for: None,
            kind: Kind::World,
            kind_valid: true,
            redirected: false,
            clear_input: false,
            rows: Vec::new(),
            loading: false,
            progress: (0, 0),
            import_progress: (0, 0),
            errors: String::new(),
            location: Location::Remote,
            remote_group: String::new(),
            local_group: None,
            remote_groups: Vec::new(),
            local_groups: Vec::new(),
            groups_ready: false,
            groups_request: 0,
            session_id: 0,
            watch: None,
            seen_import_revision,
            account,
            favorites_revision,
            _subs: subs,
        }
    }

    /// The route's `:kind` (`friend`, `world` or `avatar`). Does nothing
    /// when it is the kind already open; a new one is
    /// `openFavoriteImportDialog` (and `closeFavoriteImportDialog` for the
    /// old).
    pub fn set_kind(&mut self, kind: &str, cx: &mut Context<Self>) {
        if self.opened_for.as_deref() == Some(kind) {
            return;
        }
        let first = self.opened_for.is_none();
        self.opened_for = Some(kind.to_string());
        if !first {
            self.request_cancel(cx);
        }
        self.session_id += 1;
        self.redirected = false;
        match Kind::parse(kind) {
            Some(kind) => {
                self.kind = kind;
                self.kind_valid = true;
                self.reset();
                self.load_groups(cx);
                self.attach_running(cx);
            }
            None => self.kind_valid = false,
        }
        cx.notify();
    }

    /// `openDialog`: the initial state of the store.
    fn reset(&mut self) {
        self.rows.clear();
        self.loading = false;
        self.progress = (0, 0);
        self.import_progress = (0, 0);
        self.errors.clear();
        self.location = Location::Remote;
        self.remote_group.clear();
        self.local_group = None;
        self.remote_groups.clear();
        self.local_groups.clear();
        self.groups_ready = false;
        self.clear_input = true;
    }

    /// Ends the loading state and its progress.
    fn stop_loading(&mut self) {
        self.loading = false;
        self.progress = (0, 0);
        self.import_progress = (0, 0);
    }

    fn on_session(&mut self, cx: &mut Context<Self>) {
        self.on_import_event(cx);
        self.follow_session(cx);
        if self.kind_valid
            && self.opened_for.is_some()
            && !self.groups_ready
            && self.session.read(cx).ready()
        {
            self.load_groups(cx);
        }
    }

    /// Another account starts the page over; changed favorite groups are
    /// read again.
    fn follow_session(&mut self, cx: &mut Context<Self>) {
        let (account, revision) = {
            let s = self.session.read(cx);
            (s.user_id.clone(), s.favorites_revision)
        };
        let switched = account != self.account;
        if !switched && revision == self.favorites_revision {
            return;
        }
        self.account = account;
        self.favorites_revision = revision;
        if self.opened_for.is_none() || !self.kind_valid {
            return;
        }
        if switched {
            self.request_cancel(cx);
            self.session_id += 1;
            self.watch = None;
            self.reset();
            cx.notify();
        }
        if self.session.read(cx).ready() {
            self.load_groups(cx);
        }
    }

    // ------------------------------------------------------------ Groups

    /// The remote groups of the favourites baseline and the local groups of
    /// the database for the kind.
    fn load_groups(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.groups_request += 1;
        let request = self.groups_request;
        let (kind, session_id) = (self.kind, self.session_id);
        let favorites_snapshot = self.session.read(cx).favorites_snapshot();
        cx.spawn(async move |this, cx| {
            let snapshot = match favorites_snapshot {
                Some(snapshot) => Some(snapshot),
                None => backend
                    .call(|h| {
                        serde_json::to_value(h.backend_runtime_combined_snapshot())
                            .ok()?
                            .pointer("/authenticatedRuntimePhase/favoritesBaseline/snapshot")
                            .cloned()
                    })
                    .await
                    .flatten()
                    .filter(Value::is_object),
            };
            let local = backend
                .call(move |h| {
                    h.local_data()
                        .favorite_snapshot(entity_kind(kind))
                        .map(|s| {
                            s.groups
                                .into_iter()
                                .map(|g| (g.id, g.name))
                                .collect::<Vec<_>>()
                        })
                        .ok()
                })
                .await
                .flatten();
            let _ = this.update(cx, |page, cx| {
                if page.groups_request != request || page.session_id != session_id {
                    return;
                }
                if let Some(snapshot) = &snapshot {
                    page.remote_groups = remote_groups(snapshot, kind);
                    page.groups_ready = true;
                }
                if let Some(local) = local {
                    page.local_groups = local;
                }
                // A group deleted meanwhile is no longer chosen.
                let remote = &page.remote_groups;
                if !remote.iter().any(|g| g.name == page.remote_group) {
                    page.remote_group.clear();
                }
                let local = &page.local_groups;
                page.local_group = page
                    .local_group
                    .filter(|id| local.iter().any(|(other, _)| other == id));
                cx.notify();
            });
        })
        .detach();
    }

    // -------------------------------------------------------------- State

    fn append_error(&mut self, error: &str) {
        if error.is_empty() {
            return;
        }
        self.errors.push_str(error);
        if !error.ends_with('\n') {
            self.errors.push('\n');
        }
    }

    fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    /// The runtime's reply to `Kind`'s run: progress, items and the end.
    /// Returns whether to keep following the run.
    fn on_status(
        &mut self,
        status: &StatusView,
        run_id: &str,
        session_id: u64,
        applied: &mut usize,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.session_id != session_id {
            return false;
        }
        let ended = !status.active || status.run_id != run_id;
        if status.run_id == run_id {
            if status.is_import {
                self.import_progress = (status.processed, status.total);
            } else {
                self.progress = (status.processed, status.total);
            }
            // `applyFavoriteImportItems`.
            for item in status.items.iter().skip(*applied) {
                if !item.ok {
                    let text = build_error(self.kind, &item.id, &item.message);
                    self.append_error(&text);
                } else if status.is_import {
                    self.rows.retain(|r| r.id != item.id);
                } else {
                    add_row(&mut self.rows, &item.id, item.entity.clone());
                }
            }
            *applied = status.items.len();
        }
        if !ended {
            cx.notify();
            return true;
        }
        // The run is over: `runFavoriteImport`'s tail, then
        // `completeFavoriteImport`.
        if status.run_id == run_id {
            self.dismiss(run_id.to_string(), cx);
            if status.failed_run {
                if let Some(error) = status.last_error.as_deref().filter(|e| !e.is_empty()) {
                    let text = build_error(self.kind, "", error);
                    self.append_error(&text);
                }
            }
        }
        self.stop_loading();
        if status.is_import && status.run_id == run_id {
            self.complete_import(status.succeeded, cx);
        }
        cx.notify();
        false
    }

    /// `completeFavoriteImport`: refresh what the page knows of the groups
    /// and say how many items went in.
    fn complete_import(&mut self, succeeded: u32, cx: &mut Context<Self>) {
        if succeeded == 0 {
            return;
        }
        self.load_groups(cx);
        let title = t_with(
            "service.favorite_import_service.dynamic.value_import_complete",
            &[("value", self.kind.label().to_string())],
            cx,
        );
        let description = t_with(
            "service.favorite_import_service.dynamic.value_item_s_imported",
            &[("value", succeeded.to_string())],
            cx,
        );
        toast_with(ToastKind::Success, title, &description, cx);
    }

    /// `dismissFavoriteImportStatus`.
    fn dismiss(&self, run_id: String, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.background_spawn(async move {
            let _ = backend
                .call(move |h| h.favorite_import_dismiss(&run_id))
                .await;
        })
        .detach();
    }

    /// `requestFavoriteImportCancel`.
    fn request_cancel(&self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.background_spawn(async move {
            let status = backend.call(|h| h.favorite_import_cancel()).await;
            if let Some(status) = status.map(StatusView::from) {
                if !status.active && !status.run_id.is_empty() {
                    let run_id = status.run_id;
                    let _ = backend
                        .call(move |h| h.favorite_import_dismiss(&run_id))
                        .await;
                }
            }
        })
        .detach();
    }

    /// `attachPendingFavoriteImportStatus`: an import already running for
    /// this kind (the page was left meanwhile) is picked up again.
    fn attach_running(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let (kind, session_id) = (self.kind, self.session_id);
        cx.spawn(async move |this, cx| {
            let status = backend
                .call(|h| StatusView::from(h.favorite_import_status()))
                .await;
            let _ = this.update(cx, |page, cx| {
                let Some(status) = status else {
                    return;
                };
                if page.session_id != session_id
                    || !status.active
                    || status.kind != Some(kind)
                    || status.run_id.is_empty()
                {
                    return;
                }
                page.loading = true;
                page.watch(status.run_id, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Follows a run (`favoriteImportWatcher`): its status is read once now,
    /// then arrives as `favoriteImportStatus` events ([`Self::on_import_event`]).
    /// A run that stays silent for [`FALLBACK`] is read again.
    fn watch(&mut self, run_id: String, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.loading = false;
            return;
        };
        let session_id = self.session_id;
        self.loading = true;
        self.watch = Some(Watch {
            run_id: run_id.clone(),
            session_id,
            applied: 0,
        });
        self.seen_import_revision = self.session.read(cx).favorite_import_revision;
        cx.spawn(async move |this, cx| loop {
            let status = backend
                .call(|h| StatusView::from(h.favorite_import_status()))
                .await;
            let Some(status) = status else {
                break;
            };
            let keep = this
                .update(cx, |page, cx| {
                    page.apply_watched(&run_id, session_id, status, cx)
                })
                .unwrap_or(false);
            if !keep {
                break;
            }
            cx.background_executor().timer(FALLBACK).await;
        })
        .detach();
    }

    /// Applies a status to the run being followed; returns whether it still is.
    fn apply_watched(
        &mut self,
        run_id: &str,
        session_id: u64,
        status: StatusView,
        cx: &mut Context<Self>,
    ) -> bool {
        // A newer run's watch stays: an earlier run's poll may still wake.
        let Some(mut watch) = self
            .watch
            .take_if(|w| w.run_id == run_id && w.session_id == session_id)
        else {
            return false;
        };
        let keep = self.on_status(&status, run_id, session_id, &mut watch.applied, cx);
        if keep {
            self.watch = Some(watch);
        }
        keep
    }

    /// `handleFavoriteImportStatusEvent`: the latest event's status.
    fn on_import_event(&mut self, cx: &mut Context<Self>) {
        let (revision, payload) = {
            let s = self.session.read(cx);
            (
                s.favorite_import_revision,
                s.ancillary.get("favoriteImportStatus").cloned(),
            )
        };
        if revision == self.seen_import_revision {
            return;
        }
        self.seen_import_revision = revision;
        let Some(run) = self
            .watch
            .as_ref()
            .map(|w| (w.run_id.clone(), w.session_id))
        else {
            return;
        };
        // An event of another run changes nothing.
        if let Some(status) = payload
            .as_ref()
            .and_then(StatusView::from_json)
            .filter(|s| s.run_id == run.0)
        {
            self.apply_watched(&run.0, run.1, status, cx);
        }
    }

    /// `runFavoriteImport`: start the run and watch it. Failing to start
    /// is an error line, as in the service.
    fn run_import(
        &mut self,
        operation: &'static str,
        ids: Vec<String>,
        target: Option<Value>,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let (kind, session_id) = (self.kind, self.session_id);
        self.loading = true;
        if operation == "hydrate" {
            self.progress = (0, ids.len() as u32);
        } else {
            self.import_progress = (0, ids.len() as u32);
        }
        cx.notify();
        let input = json!({
            "kind": kind.name(),
            "operation": operation,
            "ids": ids,
            "target": target,
        });
        cx.spawn(async move |this, cx| {
            let started = backend
                .call(move |h| {
                    let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                    h.favorite_import_start(input)
                        .map(StatusView::from)
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.session_id != session_id {
                    return;
                }
                match started {
                    Some(Ok(status)) => page.watch(status.run_id, cx),
                    other => {
                        let message = match other {
                            Some(Err(e)) => e,
                            _ => "The runtime stopped.".to_string(),
                        };
                        let text = build_error(kind, "", &message);
                        page.append_error(&text);
                        page.stop_loading();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Actions

    /// `processFavoriteImportList`: hydrate the ids the text holds that no
    /// row has.
    fn process_list(&mut self, cx: &mut Context<Self>) {
        let existing: Vec<&str> = self.rows.iter().map(|r| r.id.as_str()).collect();
        let ids: Vec<String> = extract_ids(self.kind, &self.text(cx))
            .into_iter()
            .filter(|id| !existing.contains(&id.as_str()))
            .collect();
        self.errors.clear();
        if ids.is_empty() {
            self.progress = (0, 0);
            cx.notify();
            return;
        }
        self.run_import("hydrate", ids, None, cx);
    }

    /// `importFavoriteImportRows`: the rows into the chosen group. Runs only
    /// from the Import button.
    fn import_rows(&mut self, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let Some(target) = import_target(
            self.kind,
            &self.remote_group,
            &self.remote_groups,
            self.local_group,
        ) else {
            return;
        };
        let ids = self.rows.iter().map(|r| r.id.clone()).collect();
        self.run_import("import", ids, Some(target), cx);
    }

    /// `cancelFavoriteImport`.
    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.stop_loading();
        self.session_id += 1;
        self.request_cancel(cx);
        cx.notify();
    }

    /// `handleLocationChange`.
    fn set_location(&mut self, location: Location, cx: &mut Context<Self>) {
        if location == self.location {
            return;
        }
        self.location = location;
        // Both sides: the import target takes a chosen VRChat group first.
        self.remote_group.clear();
        self.local_group = None;
        cx.notify();
    }

    /// `handleGroupChange` for the select's option `index` (0 is the
    /// placeholder; a full VRChat group cannot be chosen).
    fn choose_group(&mut self, index: usize, cx: &mut Context<Self>) {
        match self.location {
            Location::Remote => {
                self.remote_group =
                    match index.checked_sub(1).and_then(|i| self.remote_groups.get(i)) {
                        Some(group) if group.full() => return,
                        Some(group) => group.name.clone(),
                        None => String::new(),
                    };
            }
            Location::Local => {
                self.local_group = index
                    .checked_sub(1)
                    .and_then(|i| self.local_groups.get(i))
                    .map(|(id, _)| *id);
            }
        }
        cx.notify();
    }

    /// `openRowDialog`.
    fn open_row(&self, row: &Row, window: &mut Window, cx: &mut App) {
        let name = row_name(self.kind, &row.entity, &row.id);
        match self.kind {
            Kind::Avatar => actions::open_avatar(
                AvatarTarget {
                    avatar_id: row.id.clone(),
                    title: name,
                    seed: Some(row.entity.clone()),
                },
                window,
                cx,
            ),
            // `openWorldDialog({ worldId, seedData: row })`.
            Kind::World => crate::dialogs::world::open_seeded(
                WorldTarget {
                    target: row.id.clone(),
                    title: name,
                    ..Default::default()
                },
                Some(row.entity.clone()),
                window,
                cx,
            ),
            Kind::Friend => actions::open_user((row.id.clone(), String::new()), window, cx),
        }
    }
}

// ---------------------------------------------------------------- Drawing

impl FavoriteImportPage {
    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let (route, title_key) = self.kind.back_route();
        let back = page_back_button(
            "favorite-import-back",
            t(title_key, cx),
            move |_, window, cx| actions::navigate(route.to_string(), window, cx),
            cx,
        );
        page_toolbar()
            .child(
                page_toolbar_row()
                    .child(back)
                    .child(
                        page_header()
                            .min_w_0()
                            .p(px(0.))
                            .child(page_title(
                                t(&format!("dialog.favorite_import.title.{}", self.kind.name()), cx),
                                cx,
                            ))
                            .child(page_description(
                                t(
                                    "dialog.favorite_import.description.paste_exported_ids_process_the_list_then_import_to_a_vrchat_or_local_favorite_group",
                                    cx,
                                ),
                                cx,
                            )),
                    ),
            )
            .into_any_element()
    }

    /// The left column: the pasted text, the detected count with Process
    /// list or Cancel, the progress and the errors.
    fn input_column(&self, wide: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let text_value = self.text(cx);
        let row_ids: Vec<&str> = self.rows.iter().map(|r| r.id.as_str()).collect();
        let detected = detected_count(self.kind, &text_value, &row_ids);
        let page = cx.weak_entity();

        let count_label = if self.loading {
            SharedString::default()
        } else {
            t_with(
                "dialog.favorite_import.dynamic.detected_count",
                &[("count", detected.to_string())],
                cx,
            )
        };
        let action = if self.loading {
            let page = page.clone();
            Button::new("favorite-import-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Secondary)
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| {
                    let _ = page.update(cx, |p, cx| p.cancel(cx));
                })
        } else {
            let page = page.clone();
            Button::new(
                "favorite-import-process",
                t("dialog.favorite_import.label.process_list", cx),
            )
            .size(ButtonSize::Sm)
            .disabled(detected == 0)
            .on_click(move |_, _, cx| {
                let _ = page.update(cx, |p, cx| p.process_list(cx));
            })
        };

        let mut column = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(8.))
            .p(px(4.))
            .when(wide, |el| el.w(px(320.)))
            .when(!wide, |el| el.w_full())
            .child(text_area(&self.input, window, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .text_color(muted)
                            .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                            .child(count_label),
                    )
                    .child(action),
            );

        if self.loading {
            let (done, total) = if self.progress.1 > 0 {
                self.progress
            } else {
                self.import_progress
            };
            let label = if self.progress.1 > 0 {
                t("dialog.favorite_import.status.processing", cx)
            } else {
                t("dialog.favorite_import.status.importing", cx)
            };
            let value = if total > 0 {
                (done as f32 / total as f32 * 100.).round()
            } else {
                0.
            };
            column = column.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(text::SM))
                            .child(div().text_color(muted).child(label))
                            .child(
                                div()
                                    .font_features(vrcx_0_native_kit::theme::text_features(&[
                                        "tnum",
                                    ]))
                                    .child(format!("{done} / {total}")),
                            ),
                    )
                    .child(progress(value, if wide { 312. } else { 480. }, cx)),
            );
        }

        if !self.errors.is_empty() {
            column = column.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .max_h(px(160.))
                    .min_h_0()
                    .child(
                        div().flex().child(
                            Button::new(
                                "favorite-import-clear-errors",
                                t("dialog.favorite_import.action.clear_errors", cx),
                            )
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Xs)
                            .on_click(move |_, _, cx| {
                                let _ = page.update(cx, |p, cx| {
                                    p.errors.clear();
                                    cx.notify();
                                });
                            }),
                        ),
                    )
                    .child(
                        div()
                            .id("favorite-import-errors")
                            .flex_1()
                            .min_h_0()
                            .smooth_scroll_y(window, cx)
                            .rounded(radius_md())
                            .border_1()
                            .border_color(p.get("border"))
                            .bg(p.get("muted").opacity(0.3))
                            .p(px(8.))
                            .text_size(px(text::XS))
                            .child(SharedString::from(self.errors.clone())),
                    ),
            );
        }
        column.into_any_element()
    }

    fn header_cell(label: impl IntoElement, width: Option<f32>) -> gpui::Div {
        let cell = div().min_w_0().px(px(8.)).child(label);
        match width {
            Some(width) => cell.w(px(width)).flex_none(),
            None => cell.flex_1(),
        }
    }

    /// The table of rows: `DataTableHeaderRow` and the rows.
    fn table(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(36.))
            .border_b_1()
            .border_color(p.get("border"))
            .text_size(px(text::SM))
            .font_weight(FontWeight::MEDIUM)
            .text_color(muted)
            .child(Self::header_cell(
                t("dialog.favorite_import.label.image", cx),
                Some(64.),
            ))
            .child(Self::header_cell(
                t("dialog.favorite_import.label.name", cx),
                None,
            ))
            .child(Self::header_cell(
                t("dialog.favorite_import.label.detail", cx),
                None,
            ))
            .child(Self::header_cell("ID", None))
            .child(
                Self::header_cell(t("dialog.favorite_import.label.actions", cx), Some(144.))
                    .flex()
                    .justify_end(),
            );
        let body = if self.rows.is_empty() {
            div()
                .flex()
                .items_center()
                .justify_center()
                .h(px(96.))
                .text_size(px(text::SM))
                .text_color(muted)
                .child(t(
                    &format!("dialog.favorite_import.empty.{}", self.kind.name()),
                    cx,
                ))
                .into_any_element()
        } else {
            let scroll = vrcx_0_native_kit::smooth_scroll::uniform_handle(
                "favorite-import-scroll",
                window,
                cx,
            );
            let list = gpui::uniform_list(
                "favorite-import-rows",
                self.rows.len(),
                cx.processor(|page, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|i| page.rows.get(i).cloned().map(|row| (i, row)))
                        .map(|(i, row)| page.row_element(i, &row, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&scroll)
            .size_full();
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(list)
                .child(vrcx_0_native_kit::smooth_scroll::smooth_wheel(
                    "favorite-import-smooth",
                    vrcx_0_native_kit::smooth_scroll::ScrollTarget::uniform(&scroll),
                    window,
                    cx,
                ))
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(160.))
            .min_w_0()
            .overflow_hidden()
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn row_element(&self, index: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let endpoint = self.session.read(cx).endpoint.clone();
        let picture_url = row_image(&row.entity);
        let picture_url = if picture_url.is_empty() {
            picture_url
        } else {
            image_url(&picture_url, 64, &endpoint)
        };
        let placeholder = || div().size(px(40.)).rounded(px(4.)).bg(p.get("muted"));
        let picture = if picture_url.is_empty() {
            placeholder().into_any_element()
        } else {
            div()
                .size(px(40.))
                .rounded(px(4.))
                .overflow_hidden()
                .bg(p.get("muted"))
                .child(
                    RemoteImage::new(picture_url)
                        .size_hint(40.)
                        .rounded(4.)
                        .fallback(placeholder()),
                )
                .into_any_element()
        };
        let name = row_name(self.kind, &row.entity, &row.id);
        let detail = row_detail(self.kind, &row.entity);
        let (open_page, exclude_page) = (cx.weak_entity(), cx.weak_entity());
        let (open_row, exclude_id) = (row.clone(), row.id.clone());
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(ROW_HEIGHT))
            .border_b_1()
            .border_color(p.get("border"))
            .text_size(px(text::SM))
            .child(div().flex_none().w(px(64.)).px(px(8.)).child(picture))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(8.))
                    .truncate()
                    .child(SharedString::from(name)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(8.))
                    .truncate()
                    .child(SharedString::from(detail)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(8.))
                    .truncate()
                    .font_family("Consolas")
                    .text_size(px(text::XS))
                    .child(SharedString::from(row.id.clone())),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .w(px(144.))
                    .justify_end()
                    .gap(px(8.))
                    .px(px(8.))
                    .child(
                        Button::new(
                            ("favorite-import-open", index),
                            t("common.actions.open", cx),
                        )
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Xs)
                        .on_click(move |_, window, cx| {
                            let row = open_row.clone();
                            let _ = open_page.update(cx, |p, cx| p.open_row(&row, window, cx));
                        }),
                    )
                    .child(
                        Button::new(
                            ("favorite-import-exclude", index),
                            t("dialog.favorite_import.action.exclude", cx),
                        )
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Xs)
                        .on_click(move |_, _, cx| {
                            let id = exclude_id.clone();
                            let _ = exclude_page.update(cx, |p, cx| {
                                p.rows.retain(|r| r.id != id);
                                cx.notify();
                            });
                        }),
                    ),
            )
            .into_any_element()
    }

    /// The footer: where to import, and Clear table and Import.
    fn footer(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let remote = self.location == Location::Remote;
        let location_page = page.clone();
        let location = ToggleGroup::new(
            "favorite-import-location",
            [
                "VRChat".to_string(),
                t("dialog.favorite_import.label.local", cx).to_string(),
            ],
        )
        .variant(ToggleGroupVariant::Outline)
        .separators()
        .selected(Some(usize::from(!remote)))
        .on_select(move |index, _, cx| {
            let location = if index == 0 {
                Location::Remote
            } else {
                Location::Local
            };
            let _ = location_page.update(cx, |p, cx| p.set_location(location, cx));
        });

        let placeholder = t("dialog.favorite_import.label.select_group", cx).to_string();
        let (labels, selected): (Vec<String>, usize) = if remote {
            let selected = self
                .remote_groups
                .iter()
                .position(|g| g.name == self.remote_group && !self.remote_group.is_empty())
                .map_or(0, |i| i + 1);
            (
                std::iter::once(placeholder)
                    .chain(self.remote_groups.iter().map(RemoteGroup::label))
                    .collect(),
                selected,
            )
        } else {
            let selected = self
                .local_group
                .and_then(|id| self.local_groups.iter().position(|(gid, _)| *gid == id))
                .map_or(0, |i| i + 1);
            (
                std::iter::once(placeholder)
                    .chain(self.local_groups.iter().map(|(_, name)| name.clone()))
                    .collect(),
                selected,
            )
        };
        let group_page = page.clone();
        let select = Select::new("favorite-import-group", labels, selected, 208.)
            .small()
            .on_change(move |index, _, cx| {
                let _ = group_page.update(cx, |p, cx| p.choose_group(index, cx));
            });

        let has_group = if remote {
            !self.remote_group.is_empty()
        } else {
            self.local_group.is_some()
        };
        let clear_page = page.clone();
        let import_page = page;
        page_footer(window, cx)
            .pt(px(12.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .text_color(theme(cx).palette().get("muted-foreground"))
                            .child(t("dialog.favorite_import.label.import_to", cx)),
                    )
                    .child(location)
                    .child(select),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Button::new(
                            "favorite-import-clear",
                            t("dialog.favorite_import.action.clear_table", cx),
                        )
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Sm)
                        .disabled(self.rows.is_empty())
                        .on_click(move |_, _, cx| {
                            let _ = clear_page.update(cx, |p, cx| {
                                p.rows.clear();
                                cx.notify();
                            });
                        }),
                    )
                    .child(
                        Button::new("favorite-import-run", t("view.favorite.import", cx))
                            .size(ButtonSize::Sm)
                            .disabled(self.rows.is_empty() || self.loading || !has_group)
                            .on_click(move |_, _, cx| {
                                let _ = import_page.update(cx, |p, cx| p.import_rows(cx));
                            }),
                    ),
            )
            .into_any_element()
    }
}

impl Render for FavoriteImportPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.kind_valid {
            // `<Navigate to="/favorites/worlds" replace />`.
            if !self.redirected {
                self.redirected = true;
                window.defer(cx, |window, cx| {
                    actions::navigate("favorite-worlds".to_string(), window, cx)
                });
            }
            return div().size_full().into_any_element();
        }
        if self.clear_input {
            self.clear_input = false;
            self.input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        let wide = at_least(LG, window);
        let toolbar = self.toolbar(cx);
        let input_column = self.input_column(wide, window, cx);
        let table = self.table(window, cx);
        let footer = self.footer(window, cx);
        page_scaffold(false)
            .child(toolbar)
            .child(
                page_body()
                    .when(wide, |el| el.flex_row())
                    .child(input_column)
                    .child(table),
            )
            .child(footer)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_views_read_the_runtime_status() {
        let mut runtime = FavoriteImportStatus::default();
        assert!(!StatusView::from(runtime.clone()).active);
        runtime.status = FavoriteImportState::Running;
        runtime.kind = FavoriteEntityKind::World;
        let view = StatusView::from(runtime);
        assert!(view.active);
        assert_eq!(view.kind, Some(Kind::World));
        assert!(!view.is_import);
    }

    #[test]
    fn status_views_read_the_event_payload() {
        let view = StatusView::from_json(&json!({
            "runId": "r1",
            "status": "running",
            "operation": "import",
            "kind": "avatar",
            "total": 3,
            "processed": 1,
            "succeeded": 1,
            "items": [
                { "id": "avtr_1", "state": "succeeded", "message": "", "entity": { "name": "A" } },
                { "id": "avtr_2", "state": "failed", "message": "no", "entity": null }
            ],
            "lastError": null
        }))
        .unwrap();
        assert!(view.active && view.is_import && !view.failed_run);
        assert_eq!(view.kind, Some(Kind::Avatar));
        assert_eq!((view.total, view.processed, view.succeeded), (3, 1, 1));
        assert!(view.items[0].ok && view.items[0].entity.is_some());
        assert!(!view.items[1].ok && view.items[1].entity.is_none());
        let failed =
            StatusView::from_json(&json!({ "runId": "r", "status": "error", "lastError": "x" }))
                .unwrap();
        assert!(!failed.active && failed.failed_run);
        assert_eq!(failed.last_error.as_deref(), Some("x"));
        assert!(StatusView::from_json(&json!({})).is_none());
    }

    #[test]
    fn rows_are_added_once_with_their_id() {
        let mut rows: Vec<Row> = Vec::new();
        add_row(
            &mut rows,
            "wrld_1",
            Some(json!({ "name": "A", "id": "other" })),
        );
        add_row(&mut rows, "wrld_1", Some(json!({ "name": "B" })));
        add_row(&mut rows, "", None);
        add_row(&mut rows, "wrld_2", None);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].entity["id"], "wrld_1");
        assert_eq!(rows[0].entity["name"], "A");
        assert_eq!(rows[1].entity, json!({ "id": "wrld_2" }));
    }
}
