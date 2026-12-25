//! `ScreenshotBackfillDialog.tsx`: the wizard that adds player lists from the
//! local game history to screenshots that have none (setup, review, writing,
//! done), with `screenshotBackfillService.ts`'s progress events and
//! `WizardSteps.tsx`.
//!
//! It rewrites the user's photo files, so the order is fixed: a check that
//! only reads, a review with the counts, then a write the user confirms.
//! Every photo is written by the backend to a temporary file, verified and
//! renamed over the original. The backend records what it replaced, from
//! which the setup step's "Restore photos" (native only) puts every photo
//! back to the byte.

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, PathPromptOptions, SharedString,
    Subscription, WeakEntity, Window,
};
use serde::Deserialize;
use serde_json::Value;
use vrcx_0_core::screenshots::{ScreenshotBackfillProgress, ScreenshotLibraryScanStatus};
use vrcx_0_native_kit::components::{icon, progress, Button, ButtonSize, ButtonVariant, Switch};
use vrcx_0_native_kit::forms::{field, field_description, field_row, label};
use vrcx_0_native_kit::i18n::{t, t_count, t_with};
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::scale::{css_size, px};
use vrcx_0_native_kit::theme::{radius_lg, text, theme};
use vrcx_0_runtime_host_desktop::{ScreenshotBackfillReport, ScreenshotBackfillRestore};

use super::ScreenshotMetadataPage;
use crate::backend::Backend;
use crate::dialogs::chrome::{header, width_xl};
use crate::dialogs::host;
use crate::session::Session;

const DIALOG: &str = "screenshot-backfill";
const STRINGS: &str = "dialog.screenshot_metadata.backfill";
/// The event `subscribeScreenshotBackfillProgress` listens to.
const PROGRESS_EVENT: &str = "screenshotBackfillProgress";
/// `steps.length`.
const STEPS: usize = 4;

fn key(name: &str) -> String {
    format!("{STRINGS}.{name}")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Step {
    #[default]
    Setup,
    Review,
    Writing,
    Done,
}

impl Step {
    /// `current`: the step's number, from 1.
    fn number(self) -> usize {
        match self {
            Step::Setup => 1,
            Step::Review => 2,
            Step::Writing => 3,
            Step::Done => 4,
        }
    }
}

/// `ScreenshotBackfillReport`, read back from its serialized form (the
/// backend's fields are private).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    id: u32,
    directory: String,
    eligible: u32,
    unsupported: u32,
    damaged: u32,
    has_players: u32,
    missing_time: u32,
    unknown_author: u32,
    no_history: u32,
    written: u32,
    failed: u32,
    skipped: u32,
    remaining: u32,
}

impl Report {
    /// `countRows(reasons)`: the string key and count of each non-zero skip.
    fn skipped_rows(&self) -> Vec<(&'static str, u32)> {
        non_zero([
            ("noHistory", self.no_history),
            ("missingTime", self.missing_time),
            ("hasPlayers", self.has_players),
            ("unknownAuthor", self.unknown_author),
            ("unsupported", self.unsupported),
            ("damaged", self.damaged),
        ])
    }

    /// `countRows(outcomes)`.
    fn outcome_rows(&self) -> Vec<(&'static str, u32)> {
        non_zero([("failed", self.failed), ("remaining", self.remaining)])
    }
}

fn non_zero<const N: usize>(rows: [(&'static str, u32); N]) -> Vec<(&'static str, u32)> {
    rows.into_iter().filter(|(_, count)| *count > 0).collect()
}

fn report_of(report: &ScreenshotBackfillReport) -> Result<Report, String> {
    serde_json::to_value(report)
        .and_then(serde_json::from_value)
        .map_err(|e| e.to_string())
}

/// `folderName`: the last non-empty part of a path.
fn folder_name(path: &str) -> &str {
    path.split(['\\', '/'])
        .rfind(|part| !part.is_empty())
        .unwrap_or(path)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FolderKind {
    Main,
    External,
    Picked,
}

/// `folderItems`: the main folder, the external folders, then the browsed
/// one when it is neither.
fn folder_choices(root: &str, externals: &[String], picked: &str) -> Vec<(String, FolderKind)> {
    let mut items = Vec::new();
    if !root.is_empty() {
        items.push((root.to_string(), FolderKind::Main));
    }
    items.extend(
        externals
            .iter()
            .map(|path| (path.clone(), FolderKind::External)),
    );
    if !picked.is_empty() && picked != root && !externals.iter().any(|path| path == picked) {
        items.push((picked.to_string(), FolderKind::Picked));
    }
    items
}

/// `percent`: `processed / max(total, 1) * 100`.
fn percent(progress: Option<&ScreenshotBackfillProgress>) -> f32 {
    progress.map_or(0., |p| p.processed as f32 / p.total.max(1) as f32 * 100.)
}

/// The listener's filter: any event while checking (the preview's id is not
/// known yet), else only the confirmed preview's.
fn accepts_progress(checking: bool, report_id: Option<u32>, id: u32) -> bool {
    checking || report_id == Some(id)
}

/// What a finished check does (`check`).
#[derive(Debug, PartialEq)]
enum CheckOutcome {
    Show(Report),
    /// A late result of a cancelled check: its preview is discarded.
    Discard(u32),
    /// The check stopped before a result.
    Nothing,
    Failed(String),
}

fn settle_check(
    attempt: u64,
    current: u64,
    result: Result<Option<Report>, String>,
) -> CheckOutcome {
    match result {
        Ok(Some(report)) if attempt != current => CheckOutcome::Discard(report.id),
        Ok(Some(report)) => CheckOutcome::Show(report),
        Ok(None) => CheckOutcome::Nothing,
        Err(error) => CheckOutcome::Failed(error),
    }
}

/// `ScreenshotBackfillDialog`'s state.
struct BackfillDialog {
    page: WeakEntity<ScreenshotMetadataPage>,
    session: Entity<Session>,
    backend: Backend,
    step: Step,
    /// `rootPath`.
    root_path: String,
    /// `(id, name)`.
    accounts: Vec<(String, String)>,
    account: String,
    folder: String,
    picked: String,
    include_subfolders: bool,
    report: Option<Report>,
    progress: Option<ScreenshotBackfillProgress>,
    /// The last progress payload read, so an earlier run's is not taken.
    seen: Option<Value>,
    busy: bool,
    checking: bool,
    /// `checkRun`.
    check_run: u64,
    stopping: bool,
    /// How many photos an earlier write changed that can be put back.
    restorable: u32,
    restoring: bool,
    /// The last restore's outcome.
    restored: Option<ScreenshotBackfillRestore>,
    error: String,
    _subs: Vec<Subscription>,
}

/// Opens the wizard (`setOpenDialog('backfill')`, then `begin`).
pub(super) fn open(page: WeakEntity<ScreenshotMetadataPage>, window: &mut Window, cx: &mut App) {
    let Some(entity) = page.upgrade() else {
        return;
    };
    let (session, root) = {
        let p = entity.read(cx);
        (
            p.session.clone(),
            p.folder_tree.as_ref().map(|tree| tree.root_path.clone()),
        )
    };
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    let dialog = cx.new(|cx| {
        let subs = vec![
            cx.observe(&session, |d: &mut BackfillDialog, _, cx| {
                d.read_progress(cx)
            }),
            // The external folders are the page's.
            cx.observe(&entity, |_, _, cx| cx.notify()),
        ];
        BackfillDialog {
            page,
            session,
            backend,
            step: Step::Setup,
            root_path: String::new(),
            accounts: Vec::new(),
            account: String::new(),
            folder: String::new(),
            picked: String::new(),
            include_subfolders: true,
            report: None,
            progress: None,
            seen: None,
            busy: false,
            checking: false,
            check_run: 0,
            stopping: false,
            restorable: 0,
            restoring: false,
            restored: None,
            error: String::new(),
            _subs: subs,
        }
    });
    let mut spec = host::DialogSpec::popover(width_xl);
    // Drawn by the view: there is none while photos are written.
    spec.close_button = false;
    let closing = dialog.clone();
    spec.on_close = Some(Box::new(move |_: &mut Window, cx: &mut App| {
        closing.update(cx, |d, cx| d.on_close(cx));
    }));
    host::open(DIALOG, dialog.clone(), spec, window, cx);
    dialog.update(cx, |d, cx| d.begin(root, cx));
}

impl BackfillDialog {
    fn start(&mut self, cx: &mut Context<Self>) {
        self.busy = true;
        self.error.clear();
        cx.notify();
    }

    /// The backend's message; `None` is a call that never answered.
    fn fail(&mut self, error: Option<String>, cx: &App) {
        self.error = error.unwrap_or_else(|| t("common.error.action_failed", cx).to_string());
    }

    /// `begin`: the root folder (the page's, else the folder tree's) and the
    /// local accounts.
    fn begin(&mut self, root: Option<String>, cx: &mut Context<Self>) {
        self.start(cx);
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    let root = match root {
                        Some(root) => root,
                        None => {
                            h.screenshots()
                                .folder_tree()
                                .map_err(|e| e.to_string())?
                                .root_path
                        }
                    };
                    let accounts = h
                        .screenshots()
                        .backfill_accounts()
                        .map_err(|e| e.to_string());
                    let restorable = h.screenshots().restorable_backfill().unwrap_or(0);
                    Ok::<_, String>((root, accounts, restorable))
                })
                .await;
            let _ = this.update(cx, |d, cx| {
                d.busy = false;
                match result {
                    Some(Ok((root, accounts, restorable))) => {
                        d.restorable = restorable;
                        d.root_path = root.clone();
                        d.folder = root;
                        match accounts {
                            Ok(accounts) => {
                                d.accounts = accounts
                                    .into_iter()
                                    .map(|(id, name)| {
                                        let name = if name.is_empty() { id.clone() } else { name };
                                        (id, name)
                                    })
                                    .collect();
                                if let [(id, _)] = d.accounts.as_slice() {
                                    d.account = id.clone();
                                }
                            }
                            Err(error) => d.fail(Some(error), cx),
                        }
                    }
                    Some(Err(error)) => d.fail(Some(error), cx),
                    None => d.fail(None, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `browse` (`appPickScreenshotBackfillFolder`): the picked folder is
    /// granted to the backend, which refuses any other unknown folder.
    fn browse(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.start(cx);
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let picked = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let display = match picked {
                Some(path) => {
                    backend
                        .call(move |h| h.screenshots().grant_backfill_folder(path))
                        .await
                }
                None => None,
            };
            let _ = this.update(cx, |d, cx| {
                d.busy = false;
                if let Some(path) = display {
                    d.picked = path.clone();
                    d.folder = path;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Takes the progress events published from now on.
    fn watch_progress(&mut self, cx: &App) {
        self.progress = None;
        self.seen = self.session.read(cx).ancillary.get(PROGRESS_EVENT).cloned();
    }

    fn read_progress(&mut self, cx: &mut Context<Self>) {
        if !self.checking && !self.restoring && self.step != Step::Writing {
            return;
        }
        let latest = self.session.read(cx).ancillary.get(PROGRESS_EVENT).cloned();
        if latest.is_none() || latest == self.seen {
            return;
        }
        self.seen = latest.clone();
        let Some(value) =
            latest.and_then(|v| serde_json::from_value::<ScreenshotBackfillProgress>(v).ok())
        else {
            return;
        };
        let report_id = self.report.as_ref().map(|r| r.id);
        if accepts_progress(self.checking || self.restoring, report_id, value.id) {
            self.progress = Some(value);
            cx.notify();
        }
    }

    /// `check` (`appPreviewScreenshotBackfill`): reads the photos, writes
    /// nothing.
    fn check(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.account.is_empty() || self.folder.is_empty() {
            return;
        }
        self.check_run += 1;
        let attempt = self.check_run;
        self.watch_progress(cx);
        self.checking = true;
        self.start(cx);
        let (folder, subfolders, account) = (
            self.folder.clone(),
            self.include_subfolders,
            self.account.clone(),
        );
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.screenshots()
                        .preview_backfill(folder, subfolders, account)
                        .map_err(|e| e.to_string())
                        .and_then(|report| report.as_ref().map(report_of).transpose())
                })
                .await;
            let id = match &result {
                Some(Ok(Some(report))) => Some(report.id),
                _ => None,
            };
            // With the dialog gone, the result is discarded too.
            let discard = this
                .update(cx, |d, cx| d.finish_check(attempt, result, cx))
                .unwrap_or(id);
            if let Some(id) = discard {
                backend
                    .call(move |h| h.screenshots().cancel_backfill(id))
                    .await;
            }
        })
        .detach();
    }

    /// Returns the preview to discard, if any.
    fn finish_check(
        &mut self,
        attempt: u64,
        result: Option<Result<Option<Report>, String>>,
        cx: &mut Context<Self>,
    ) -> Option<u32> {
        self.checking = false;
        self.busy = false;
        cx.notify();
        let Some(result) = result else {
            self.fail(None, cx);
            return None;
        };
        match settle_check(attempt, self.check_run, result) {
            CheckOutcome::Show(report) => {
                self.report = Some(report);
                self.step = Step::Review;
                None
            }
            CheckOutcome::Discard(id) => Some(id),
            CheckOutcome::Nothing => None,
            CheckOutcome::Failed(error) => {
                self.fail(Some(error), cx);
                None
            }
        }
    }

    /// `cancelCheck` (`appCancelScreenshotBackfillCheck`). The check stays
    /// "checking" until the backend returns.
    fn cancel_check(&mut self, cx: &mut Context<Self>) {
        self.check_run += 1;
        self.backend
            .fire(|h| h.screenshots().cancel_backfill_check());
        cx.notify();
    }

    /// `discardPreview`'s condition.
    fn preview_id(&self) -> Option<u32> {
        match self.step {
            Step::Review => self.report.as_ref().map(|r| r.id),
            _ => None,
        }
    }

    /// `close`'s cleanup. A write is never cancelled by closing: the close
    /// gestures are blocked while it runs.
    fn on_close(&mut self, cx: &mut Context<Self>) {
        if self.step == Step::Writing {
            return;
        }
        if self.checking {
            self.cancel_check(cx);
        }
        if let Some(id) = self.preview_id() {
            self.backend
                .fire(move |h| h.screenshots().cancel_backfill(id));
        }
    }

    /// `back`.
    fn back(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let id = self.preview_id();
        self.start(cx);
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            if let Some(id) = id {
                backend
                    .call(move |h| h.screenshots().cancel_backfill(id))
                    .await;
            }
            let _ = this.update(cx, |d, cx| {
                d.busy = false;
                d.report = None;
                d.step = Step::Setup;
                cx.notify();
            });
        })
        .detach();
    }

    /// `write` (`appRunScreenshotBackfill`), only from the review step's
    /// button. The library rescan runs with it, as in the web command.
    fn write(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.step != Step::Review {
            return;
        }
        let Some(id) = self.report.as_ref().map(|r| r.id) else {
            return;
        };
        self.watch_progress(cx);
        self.stopping = false;
        self.step = Step::Writing;
        host::set_busy(DIALOG, true, cx);
        self.start(cx);
        let backend = self.backend.clone();
        let page = self.page.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    let report = h
                        .screenshots()
                        .run_backfill(id)
                        .map_err(|e| e.to_string())?;
                    let scan = h
                        .screenshots()
                        .should_scan_after_backfill(&report)
                        .then(|| h.start_screenshot_library_scan(false));
                    Ok::<_, String>((report_of(&report)?, scan))
                })
                .await;
            cx.update(|cx| host::set_busy(DIALOG, false, cx));
            // Players were written into the photos.
            if matches!(result, Some(Ok(_))) {
                let _ = page.update(cx, |page, cx| page.players_written(cx));
            }
            if let Some(Ok((_, Some(status)))) = &result {
                let status = status.clone();
                let _ = page.update(cx, |page, cx| page.follow_backfill_scan(status, cx));
            }
            let _ = this.update(cx, |d, cx| {
                d.busy = false;
                match result {
                    Some(Ok((report, _))) => {
                        d.report = Some(report);
                        d.step = Step::Done;
                    }
                    failed => {
                        d.report = None;
                        d.step = Step::Setup;
                        d.fail(failed.and_then(Result::err), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Puts the photos earlier writes changed back as they were.
    fn restore(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.watch_progress(cx);
        self.restoring = true;
        self.restored = None;
        host::set_busy(DIALOG, true, cx);
        self.start(cx);
        let backend = self.backend.clone();
        let page = self.page.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    let outcome = h
                        .screenshots()
                        .restore_backfill()
                        .map_err(|e| e.to_string())?;
                    let left = h.screenshots().restorable_backfill().unwrap_or(0);
                    let scan =
                        (outcome.restored > 0).then(|| h.start_screenshot_library_scan(false));
                    Ok::<_, String>((outcome, left, scan))
                })
                .await;
            cx.update(|cx| host::set_busy(DIALOG, false, cx));
            if matches!(&result, Some(Ok((outcome, ..))) if outcome.restored > 0) {
                let _ = page.update(cx, |page, cx| page.players_written(cx));
            }
            if let Some(Ok((_, _, Some(status)))) = &result {
                let status = status.clone();
                let _ = page.update(cx, |page, cx| page.follow_backfill_scan(status, cx));
            }
            let _ = this.update(cx, |d, cx| {
                d.busy = false;
                d.restoring = false;
                match result {
                    Some(Ok((outcome, left, _))) => {
                        d.restored = Some(outcome);
                        d.restorable = left;
                    }
                    failed => d.fail(failed.and_then(Result::err), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The setup step's restore block: the photos that can be put back, the
    /// running restore's progress, then its outcome.
    fn restore_block(&self, width: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.restoring {
            let value = self
                .progress
                .as_ref()
                .map(|p| format!("{} / {}", p.processed, p.total))
                .unwrap_or_default();
            let done = percent(self.progress.as_ref());
            return Some(progress_row("restoring", value, done, width, cx));
        }
        if self.restorable == 0 && self.restored.is_none() {
            return None;
        }
        let outcome = self.restored.map(|outcome| {
            let counts = [
                ("restored", outcome.restored.to_string()),
                ("failed", outcome.failed.to_string()),
            ];
            small_text(t_with(&key("restore_result"), &counts, cx), cx)
        });
        let offer = (self.restorable > 0).then(|| {
            let count = [("count", self.restorable.to_string())];
            let restore = button(
                "screenshot-backfill-restore",
                t(&key("restore"), cx),
                true,
                self.busy,
                act(cx, |d, cx| d.restore(cx)),
            );
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(small_text(t_with(&key("restore_hint"), &count, cx), cx).flex_1())
                .child(div().flex_none().child(restore))
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .rounded(radius_lg())
                .bg(theme(cx).palette().alpha("muted", 50.))
                .p(px(12.))
                .children(outcome)
                .children(offer)
                .into_any_element(),
        )
    }

    /// `stop`: the photo being written is finished, the rest are left.
    fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.report.as_ref().map(|r| r.id) else {
            return;
        };
        if self.stopping {
            return;
        }
        self.stopping = true;
        self.backend
            .fire(move |h| h.screenshots().cancel_backfill(id));
        cx.notify();
    }
}

impl ScreenshotMetadataPage {
    /// Photos were written: the other screens are told, and the open
    /// screenshot's details are read again.
    fn players_written(&mut self, cx: &mut Context<Self>) {
        self.changed_here(cx);
        if !self.route_path.is_empty() {
            let path = self.route_path.clone();
            self.load_screenshot(&path, cx);
        }
    }

    /// Follows the scan the write started, as the web page follows its
    /// status events.
    fn follow_backfill_scan(
        &mut self,
        status: ScreenshotLibraryScanStatus,
        cx: &mut Context<Self>,
    ) {
        let running = status.running;
        self.scan_status = Some(status);
        if running {
            self.follow_scan(cx);
        } else {
            self.load_tree(true, cx);
        }
        cx.notify();
    }

    /// The title row's button (`users-round`).
    pub(super) fn backfill_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        Button::new("screenshot-backfill-open", t(&key("title"), cx))
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .icon("users-round")
            .on_click(move |_, window, cx| open(page.clone(), window, cx))
            .into_any_element()
    }
}

// ---------------------------------------------------------------- View

/// A handler that updates the dialog.
fn act<F>(cx: &Context<BackfillDialog>, f: F) -> impl Fn(&mut Window, &mut App) + 'static
where
    F: Fn(&mut BackfillDialog, &mut Context<BackfillDialog>) + 'static,
{
    let dialog = cx.weak_entity();
    move |_, cx| {
        let _ = dialog.update(cx, |d, cx| f(d, cx));
    }
}

fn button(
    id: &'static str,
    label: SharedString,
    outline: bool,
    disabled: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Button {
    let button = Button::new(id, label)
        .disabled(disabled)
        .on_click(move |_, window, cx| on_click(window, cx));
    if outline {
        button.variant(ButtonVariant::Outline)
    } else {
        button
    }
}

/// `WizardProgress`: the step label and one bar per step.
fn wizard_progress(current: usize, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let text_label = t_with(
        &key("progress"),
        &[
            ("current", current.to_string()),
            ("total", STEPS.to_string()),
        ],
        cx,
    );
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .text_size(px(text::XS))
                .text_color(p.get("muted-foreground"))
                .child(text_label),
        )
        .child(div().flex().gap(px(6.)).children((0..STEPS).map(|index| {
            div()
                .h(px(4.))
                .flex_1()
                .rounded_full()
                .bg(p.get(if index < current { "primary" } else { "muted" }))
        })))
        .into_any_element()
}

/// `WizardStep`: title, description, the content and the actions.
fn wizard_step(
    title: SharedString,
    description: SharedString,
    content: Vec<AnyElement>,
    actions: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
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
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(field_description(description, cx)),
        )
        .children(content)
        .child(div().flex().justify_end().gap(px(8.)).children(actions))
        .into_any_element()
}

/// `CountList`.
fn count_list(rows: &[(&'static str, u32)], cx: &App) -> AnyElement {
    let border = theme(cx).palette().get("border");
    let muted = theme(cx).palette().get("muted-foreground");
    div()
        .flex()
        .flex_col()
        .rounded(radius_lg())
        .border_1()
        .border_color(border)
        .text_size(px(text::SM))
        .children(rows.iter().enumerate().map(|(index, (name, count))| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.))
                .px(px(12.))
                .py(px(8.))
                .when(index > 0, |row| row.border_t_1().border_color(border))
                .child(div().min_w_0().child(t(&key(name), cx)))
                .child(div().flex_none().text_color(muted).child(count.to_string()))
        }))
        .into_any_element()
}

/// `Progress` with `ProgressLabel` and `ProgressValue`.
fn progress_row(name: &str, value: String, percent: f32, width: f32, cx: &App) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .justify_between()
                .gap(px(8.))
                .text_size(px(text::SM))
                .text_color(muted)
                .child(t(&key(name), cx))
                .child(value),
        )
        .child(progress(percent, width, cx))
        .into_any_element()
}

fn small_text(content: impl Into<SharedString>, cx: &App) -> gpui::Div {
    div()
        .min_w_0()
        .text_size(px(text::XS))
        .line_height(px(19.))
        .text_color(theme(cx).palette().get("muted-foreground"))
        .child(content.into())
}

impl BackfillDialog {
    fn setup_step(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy;
        let externals: Vec<String> = self
            .page
            .upgrade()
            .map(|page| page.read(cx).active_external_directories())
            .unwrap_or_default()
            .into_iter()
            .map(|directory| directory.path)
            .collect();
        let choices = folder_choices(&self.root_path, &externals, &self.picked);
        let labels: Vec<SharedString> = choices
            .iter()
            .map(|(path, kind)| match kind {
                FolderKind::Main => t(&key("main"), cx),
                FolderKind::External => {
                    format!("{} \u{b7} {}", folder_name(path), t(&key("external"), cx)).into()
                }
                FolderKind::Picked => folder_name(path).to_string().into(),
            })
            .collect();
        let selected = choices
            .iter()
            .position(|(path, _)| *path == self.folder)
            .unwrap_or(choices.len());
        let paths: Vec<String> = choices.into_iter().map(|(path, _)| path).collect();
        let dialog = cx.weak_entity();
        let folder_select = Select::new(
            "screenshot-backfill-folder",
            labels,
            selected,
            (width - 140.).max(144.),
        )
        .disabled(busy)
        .on_change(move |index, _, cx| {
            let Some(path) = paths.get(index).cloned() else {
                return;
            };
            let _ = dialog.update(cx, |d, cx| {
                d.folder = path;
                cx.notify();
            });
        });

        // `text-amber-600 dark:text-amber-400`.
        let amber = gpui::rgb(if theme(cx).is_dark() {
            0xfbbf24
        } else {
            0xd97706
        });
        let outside_library = self.folder != self.root_path;
        let browse = button(
            "screenshot-backfill-browse",
            t(&key("browse"), cx),
            true,
            busy,
            act(cx, |d, cx| d.browse(cx)),
        )
        .icon("folder-open");
        let folder_field = field()
            .child(label(t(&key("folder"), cx), cx))
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .gap(px(8.))
                    .child(div().min_w_0().flex_1().child(folder_select))
                    .child(div().flex_none().child(browse)),
            )
            .child(field_description(self.folder.clone(), cx).min_w_0())
            .when(outside_library, |el| {
                el.child(field_description(t(&key("cloud"), cx), cx).text_color(amber))
            });

        let include = self.include_subfolders;
        let dialog = cx.weak_entity();
        let subfolders = field_row()
            .child(
                Switch::new("screenshot-backfill-subfolders", include)
                    .disabled(busy)
                    .on_change(move |value, _, cx| {
                        let _ = dialog.update(cx, |d, cx| {
                            d.include_subfolders = value;
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(label(t(&key("subfolders"), cx), cx))
                    .child(field_description(t(&key("subfolders_hint"), cx), cx)),
            );

        let mut content = vec![
            folder_field.into_any_element(),
            subfolders.into_any_element(),
        ];
        match self.accounts.as_slice() {
            [] => {
                if !busy && self.error.is_empty() {
                    content.push(field_description(t(&key("none"), cx), cx).into_any_element());
                }
            }
            [(_, name)] => content.push(
                field_description(
                    t_with(&key("author_single"), &[("name", name.clone())], cx),
                    cx,
                )
                .into_any_element(),
            ),
            accounts => {
                let labels: Vec<String> = accounts
                    .iter()
                    .map(|(id, name)| {
                        if name == id {
                            id.clone()
                        } else {
                            format!("{name} \u{b7} {id}")
                        }
                    })
                    .collect();
                let selected = accounts
                    .iter()
                    .position(|(id, _)| *id == self.account)
                    .unwrap_or(accounts.len());
                let ids: Vec<String> = accounts.iter().map(|(id, _)| id.clone()).collect();
                let dialog = cx.weak_entity();
                content.push(
                    field()
                        .child(label(t(&key("account"), cx), cx))
                        .child(
                            Select::new("screenshot-backfill-account", labels, selected, width)
                                .placeholder("\u{2014}")
                                .disabled(busy)
                                .on_change(move |index, _, cx| {
                                    let Some(id) = ids.get(index).cloned() else {
                                        return;
                                    };
                                    let _ = dialog.update(cx, |d, cx| {
                                        d.account = id;
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(field_description(t(&key("author"), cx), cx))
                        .into_any_element(),
                );
            }
        }
        if self.checking {
            let value = self
                .progress
                .as_ref()
                .map(|p| format!("{} / {}", p.processed, p.total))
                .unwrap_or_default();
            content.push(progress_row(
                "checking_label",
                value,
                percent(self.progress.as_ref()),
                width,
                cx,
            ));
        }

        content.extend(self.restore_block(width, cx));

        let cancel = button(
            "screenshot-backfill-cancel",
            t(&key("cancel"), cx),
            true,
            self.restoring,
            {
                let checking = self.checking;
                let cancel = act(cx, |d, cx| d.cancel_check(cx));
                move |window: &mut Window, cx: &mut App| {
                    if checking {
                        cancel(window, cx)
                    } else {
                        host::close(DIALOG, window, cx)
                    }
                }
            },
        );
        let check = button(
            "screenshot-backfill-check",
            t(&key(if self.checking { "checking" } else { "check" }), cx),
            false,
            busy || self.account.is_empty() || self.folder.is_empty(),
            act(cx, |d, cx| d.check(cx)),
        );
        wizard_step(
            t(&key("setup_title"), cx),
            t(&key("setup_description"), cx),
            content,
            vec![cancel.into_any_element(), check.into_any_element()],
            cx,
        )
    }

    fn review_step(&self, report: &Report, cx: &mut Context<Self>) -> AnyElement {
        let eligible = i64::from(report.eligible);
        let title = if report.eligible > 0 {
            t_count(&key("review_ready"), eligible, &[], cx)
        } else {
            t(&key("review_none"), cx)
        };
        let description = t_count(
            &key("review_checked"),
            i64::from(report.eligible + report.skipped),
            &[],
            cx,
        );
        let mut content = vec![small_text(report.directory.clone(), cx).into_any_element()];
        let skipped = report.skipped_rows();
        if !skipped.is_empty() {
            content.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label(t(&key("skipped"), cx), cx))
                    .child(count_list(&skipped, cx))
                    .when(report.no_history > 0, |el| {
                        el.child(small_text(t(&key("historyHint"), cx), cx))
                    })
                    .into_any_element(),
            );
        }
        if report.eligible > 0 {
            content.push(
                small_text(t(&key("privacy"), cx), cx)
                    .rounded(radius_lg())
                    .bg(theme(cx).palette().alpha("muted", 50.))
                    .p(px(12.))
                    .into_any_element(),
            );
        }
        let back = button(
            "screenshot-backfill-back",
            t(&key("back"), cx),
            true,
            self.busy,
            act(cx, |d, cx| d.back(cx)),
        );
        let next = if report.eligible > 0 {
            button(
                "screenshot-backfill-write",
                t_count(&key("write"), eligible, &[], cx),
                false,
                self.busy,
                act(cx, |d, cx| d.write(cx)),
            )
        } else {
            button(
                "screenshot-backfill-close",
                t(&key("close"), cx),
                false,
                false,
                |window, cx| host::close(DIALOG, window, cx),
            )
        };
        wizard_step(
            title,
            description,
            content,
            vec![back.into_any_element(), next.into_any_element()],
            cx,
        )
    }

    fn writing_step(&self, report: &Report, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let processed = self.progress.as_ref().map_or(0, |p| p.processed);
        let total = self.progress.as_ref().map_or(report.eligible, |p| p.total);
        let row = progress_row(
            "writing_label",
            format!("{processed} / {total}"),
            percent(self.progress.as_ref()),
            width,
            cx,
        );
        let stop = button(
            "screenshot-backfill-stop",
            t(&key(if self.stopping { "cancelling" } else { "stop" }), cx),
            true,
            self.stopping,
            act(cx, |d, cx| d.stop(cx)),
        );
        wizard_step(
            t(&key("writing_title"), cx),
            t(&key("writing_description"), cx),
            vec![row],
            vec![stop.into_any_element()],
            cx,
        )
    }

    fn done_step(&self, report: &Report, cx: &mut Context<Self>) -> AnyElement {
        let title = if report.written > 0 {
            t_count(&key("done_title"), i64::from(report.written), &[], cx)
        } else {
            t(&key("done_none"), cx)
        };
        let rows = report.outcome_rows();
        let content = if rows.is_empty() {
            Vec::new()
        } else {
            vec![count_list(&rows, cx)]
        };
        let close = button(
            "screenshot-backfill-close",
            t(&key("close"), cx),
            false,
            false,
            |window, cx| host::close(DIALOG, window, cx),
        );
        wizard_step(
            title,
            t(&key("done_description"), cx),
            content,
            vec![close.into_any_element()],
            cx,
        )
    }
}

impl Render for BackfillDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The content's width: the dialog less its padding.
        let width = width_xl(css_size(window.viewport_size())) - 32.;
        let report = self.report.clone();
        let step = match (self.step, &report) {
            (Step::Setup, _) => Some(self.setup_step(width, cx)),
            (Step::Review, Some(report)) => Some(self.review_step(report, cx)),
            (Step::Writing, Some(report)) => Some(self.writing_step(report, width, cx)),
            (Step::Done, Some(report)) => Some(self.done_step(report, cx)),
            _ => None,
        };
        let destructive = theme(cx).palette().get("destructive");
        let foreground = theme(cx).palette().get("foreground");
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(20.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(header(
                        t(&key("title"), cx),
                        t(&key("description"), cx),
                        cx,
                    )))
                    .when(self.step != Step::Writing && !self.restoring, |el| {
                        el.child(
                            div()
                                .id("screenshot-backfill-x")
                                .flex_none()
                                .size(px(28.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .child(icon("x", 16., foreground))
                                .on_click(|_, window, cx| host::close(DIALOG, window, cx)),
                        )
                    }),
            )
            .child(wizard_progress(self.step.number(), cx))
            .children(step)
            .when(!self.error.is_empty(), |el| {
                el.child(
                    div()
                        .text_size(px(text::XS))
                        .text_color(destructive)
                        .child(self.error.clone()),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(id: u32) -> Report {
        Report {
            id,
            eligible: 3,
            skipped: 2,
            no_history: 2,
            ..Default::default()
        }
    }

    #[test]
    fn reads_every_field_of_the_backend_report() {
        assert_eq!(
            report_of(&ScreenshotBackfillReport::default()),
            Ok(Report::default())
        );
    }

    #[test]
    fn lists_the_main_external_and_browsed_folders() {
        let externals = vec!["/archive".to_string()];
        assert_eq!(
            folder_choices("/photos", &externals, ""),
            vec![
                ("/photos".to_string(), FolderKind::Main),
                ("/archive".to_string(), FolderKind::External),
            ]
        );
        assert_eq!(
            folder_choices("/photos", &externals, "/elsewhere").last(),
            Some(&("/elsewhere".to_string(), FolderKind::Picked))
        );
        assert_eq!(folder_choices("/photos", &externals, "/archive").len(), 2);
        assert_eq!(folder_choices("/photos", &externals, "/photos").len(), 2);
        assert_eq!(folder_name("D:\\Photos\\sub\\"), "sub");
        assert_eq!(folder_name("/archive"), "archive");
    }

    #[test]
    fn shows_only_non_zero_counts() {
        let mut r = report(4);
        assert_eq!(r.skipped_rows(), vec![("noHistory", 2)]);
        assert!(r.outcome_rows().is_empty());
        r.remaining = 2;
        assert_eq!(r.outcome_rows(), vec![("remaining", 2)]);
    }

    #[test]
    fn takes_progress_of_the_check_or_the_confirmed_preview() {
        assert!(accepts_progress(true, None, 11));
        assert!(accepts_progress(false, Some(4), 4));
        assert!(!accepts_progress(false, Some(4), 9));
        let progress = ScreenshotBackfillProgress {
            id: 4,
            processed: 1,
            total: 4,
        };
        assert_eq!(percent(Some(&progress)), 25.);
        assert_eq!(percent(None), 0.);
    }

    #[test]
    fn discards_a_late_result_of_a_cancelled_check() {
        assert_eq!(
            settle_check(1, 2, Ok(Some(report(6)))),
            CheckOutcome::Discard(6)
        );
        assert_eq!(
            settle_check(2, 2, Ok(Some(report(6)))),
            CheckOutcome::Show(report(6))
        );
        assert_eq!(settle_check(1, 2, Ok(None)), CheckOutcome::Nothing);
    }
}
