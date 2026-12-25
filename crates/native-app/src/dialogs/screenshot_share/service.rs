//! `screenshotShareService.tsx` and `screenshotPrintService.ts`: the
//! backend calls behind the share and print dialogs, and the toasts that
//! report them. Nothing here runs on its own: a dialog or menu calls it
//! when the user presses a button.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, AppContext as _, AsyncApp, Entity, PathPromptOptions, Task};
use vrcx_0_contracts::resolve_config_key;
use vrcx_0_core::screenshots::{
    ScreenshotPrintInput, ScreenshotShareFacts, ScreenshotShareFields, ScreenshotShareRecord,
    ScreenshotShareSendResult, ScreenshotShareTarget, ScreenshotShareTargetInput,
};
use vrcx_0_native_kit::dates::{time_to_text, TimeUnitLabels};
use vrcx_0_native_kit::i18n::{t, t_count, t_with};
use vrcx_0_native_kit::panels::{ToastKind, ToastOptions, Toaster};

use super::caption::{self, PrintContent, PrintOptions, PrintText};
use super::messages::{build_messages, ShareText};
use super::raster;
use super::state::{self, error_text};
use crate::backend::Backend;
use crate::entity::actions::{toast, EntityActions};
use crate::revisions::{self, Topic};
use crate::session::Session;

/// `PROGRESS_TOAST_DELAY_MS` and `PROGRESS_POLL_INTERVAL_MS`.
const PROGRESS_TOAST_DELAY: Duration = Duration::from_millis(400);
const PROGRESS_POLL_INTERVAL: Duration = Duration::from_millis(150);
/// `OPTIONS_KEY`.
const OPTIONS_KEY: &str = "VRCX_ScreenshotPrintOptions";

fn backend(session: &Entity<Session>, cx: &App) -> Option<Backend> {
    session.read(cx).backend.clone()
}

const NO_BACKEND: &str = "The runtime is not running.";

fn no_backend<T>() -> Result<T, String> {
    Err(NO_BACKEND.to_string())
}

// ------------------------------------------------------------- Toasts

fn toaster(cx: &App) -> Option<Entity<Toaster>> {
    cx.try_global::<EntityActions>()
        .and_then(|actions| actions.toaster.clone())
}

fn show_toast(options: ToastOptions, cx: &mut App) -> Option<u64> {
    let toaster = toaster(cx)?;
    Some(toaster.update(cx, |toaster, cx| toaster.show(options, cx)))
}

fn dismiss_toast(id: u64, cx: &mut App) {
    if let Some(toaster) = toaster(cx) {
        toaster.update(cx, |toaster, cx| toaster.dismiss(id, cx));
    }
}

// -------------------------------------------------------------- Targets

/// `loadScreenshotShareTargets`, then `then` (the targets are loaded or
/// failed to load: the store says which).
pub fn ensure_targets(
    session: &Entity<Session>,
    cx: &mut App,
    then: impl FnOnce(&mut App) + 'static,
) {
    let store = state::store(cx);
    if store.read(cx).loaded {
        then(cx);
        return;
    }
    let Some(backend) = backend(session, cx) else {
        then(cx);
        return;
    };
    cx.spawn(async move |cx| {
        let result = backend
            .call(|h| h.screenshots().share_targets().map_err(|e| e.to_string()))
            .await;
        cx.update(|cx| {
            match result {
                Some(Ok(targets)) => store.update(cx, |store, cx| {
                    store.set_loaded_targets(targets);
                    cx.notify();
                }),
                Some(Err(error)) => {
                    tracing::warn!("Screenshot share targets unavailable: {error}")
                }
                None => tracing::warn!("Screenshot share targets unavailable"),
            }
            then(cx);
        });
    })
    .detach();
}

/// `saveScreenshotShareTarget`.
pub fn save_target(
    session: &Entity<Session>,
    input: ScreenshotShareTargetInput,
    cx: &mut App,
) -> Task<Result<ScreenshotShareTarget, String>> {
    let backend = backend(session, cx);
    let store = state::store(cx);
    cx.spawn(async move |cx| {
        let backend = backend.ok_or_else(|| NO_BACKEND.to_string())?;
        let saved = backend
            .call_async(move |h| async move {
                h.screenshots()
                    .clone()
                    .save_share_target(input)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(no_backend)?;
        cx.update(|cx| {
            store.update(cx, |store, cx| {
                store.upsert_target(saved.clone());
                cx.notify();
            })
        });
        Ok(saved)
    })
}

/// `deleteScreenshotShareTarget`.
pub fn delete_target(
    session: &Entity<Session>,
    id: String,
    cx: &mut App,
) -> Task<Result<(), String>> {
    let backend = backend(session, cx);
    let store = state::store(cx);
    cx.spawn(async move |cx| {
        let backend = backend.ok_or_else(|| NO_BACKEND.to_string())?;
        let key = id.clone();
        backend
            .call(move |h| {
                h.screenshots()
                    .delete_share_target(&key)
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(no_backend)?;
        cx.update(|cx| {
            store.update(cx, |store, cx| {
                store.remove_target(&id);
                cx.notify();
            })
        });
        Ok(())
    })
}

/// `appGetScreenshotShareHistory`.
pub fn load_history(
    session: &Entity<Session>,
    cx: &mut App,
) -> Task<Result<Vec<ScreenshotShareRecord>, String>> {
    let backend = backend(session, cx);
    cx.spawn(async move |_| {
        let backend = backend.ok_or_else(|| NO_BACKEND.to_string())?;
        backend
            .call(|h| h.screenshots().share_history().map_err(|e| e.to_string()))
            .await
            .unwrap_or_else(no_backend)
    })
}

/// `appDeleteScreenshotShareRecord`.
pub fn delete_record(
    session: &Entity<Session>,
    id: String,
    cx: &mut App,
) -> Task<Result<(), String>> {
    let backend = backend(session, cx);
    cx.spawn(async move |_| {
        let backend = backend.ok_or_else(|| NO_BACKEND.to_string())?;
        backend
            .call_async(move |h| async move {
                h.screenshots()
                    .clone()
                    .delete_share_record(&id)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(no_backend)
    })
}

/// `appGetScreenshotShareFacts`.
pub fn load_facts(
    session: &Entity<Session>,
    paths: Vec<String>,
    cx: &mut App,
) -> Task<Result<Vec<ScreenshotShareFacts>, String>> {
    let backend = backend(session, cx);
    cx.spawn(async move |_| {
        let backend = backend.ok_or_else(|| NO_BACKEND.to_string())?;
        backend
            .call(move |h| {
                h.screenshots()
                    .share_facts(&paths)
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(no_backend)
    })
}

// -------------------------------------------------------------- Wording

fn unit_labels(cx: &App) -> TimeUnitLabels {
    let unit = |name: &str| t(&format!("common.time_units.{name}"), cx).to_string();
    TimeUnitLabels {
        y: unit("y"),
        d: unit("d"),
        h: unit("h"),
        m: unit("m"),
        s: unit("s"),
    }
}

/// `screenshotShareText`.
pub fn share_text(cx: &App) -> ShareText<'_> {
    let labels = unit_labels(cx);
    ShareText {
        player_count: t("view.tools.screenshot_share.embed.player_count", cx).to_string(),
        people: t("view.tools.screenshot_share.embed.people", cx).to_string(),
        stay: t("view.tools.screenshot_share.embed.stay", cx).to_string(),
        stay_value: Box::new(move |ms, ongoing| {
            let key = if ongoing {
                "view.tools.screenshot_share.embed.stay_ongoing"
            } else {
                "view.tools.screenshot_share.embed.stay_total"
            };
            t_with(
                key,
                &[("duration", time_to_text(ms as f64, false, &labels, " "))],
                cx,
            )
            .to_string()
        }),
        more_people: Box::new(move |count| {
            t_with(
                "view.tools.screenshot_share.embed.more_people",
                &[("count", count.to_string())],
                cx,
            )
            .to_string()
        }),
    }
}

/// `screenshotPrintText` for one screenshot: the strings its caption can
/// need, worded now so the caption can be drawn off the UI thread.
pub fn print_text(fact: &ScreenshotShareFacts, cx: &App) -> PrintText {
    let key = |name: &str| format!("view.tools.screenshot_print.image.{name}");
    let captured_by = t(&key("captured_by"), cx).to_string();
    let by_author = t(&key("by_author"), cx).to_string();
    let separator = t(&key("name_separator"), cx).to_string();
    let with_names = t(&key("with_names"), cx).to_string();
    let with_names_more = t(&key("with_names_more"), cx).to_string();
    let people = fact.people.len();
    let with_count = t_count(
        &key("with_count"),
        people as i64,
        &[("count", people.to_string())],
        cx,
    )
    .to_string();
    let in_room = fact
        .player_count
        .map(|count| t_with(&key("in_room"), &[("count", count.to_string())], cx).to_string())
        .unwrap_or_default();
    let stayed = fact
        .stay
        .map(|stay| {
            let duration = time_to_text(stay.ms as f64, false, &unit_labels(cx), " ");
            t_with(&key("stayed"), &[("duration", duration)], cx).to_string()
        })
        .unwrap_or_default();
    PrintText {
        captured_by,
        by_author: Box::new(move |author| by_author.replace("{author}", author)),
        with_names: Box::new(move |names, total| {
            let joined = names.join(&separator);
            if total > names.len() {
                with_names_more
                    .replace("{names}", &joined)
                    .replace("{count}", &(total - names.len()).to_string())
                    .replace("{total}", &total.to_string())
            } else {
                with_names.replace("{names}", &joined)
            }
        }),
        with_count: Box::new(move |_| with_count.clone()),
        in_room: Box::new(move |_| in_room.clone()),
        stayed: Box::new(move |_| stayed.clone()),
    }
}

// ---------------------------------------------------------------- Sharing

/// `shareScreenshots`: sends `paths` to each of `targets` (each with its own
/// fields unless `fields` is given), with a progress toast, an error toast
/// per failed target and one success toast with Undo.
pub fn share_screenshots(
    session: &Entity<Session>,
    paths: Vec<String>,
    targets: Vec<ScreenshotShareTarget>,
    fields: Option<ScreenshotShareFields>,
    cx: &mut App,
) {
    let store = state::store(cx);
    if paths.is_empty() || targets.is_empty() || store.read(cx).sending {
        return;
    }
    set_sending(&store, true, cx);
    let session = session.clone();
    cx.spawn(async move |cx| {
        send_to_targets(&session, paths, targets, fields, cx).await;
        cx.update(|cx| set_sending(&store, false, cx));
    })
    .detach();
}

fn set_sending(store: &Entity<state::ShareStore>, sending: bool, cx: &mut App) {
    store.update(cx, |store, cx| {
        store.sending = sending;
        cx.notify();
    });
}

/// `sendToTargets`.
async fn send_to_targets(
    session: &Entity<Session>,
    paths: Vec<String>,
    targets: Vec<ScreenshotShareTarget>,
    fields: Option<ScreenshotShareFields>,
    cx: &mut AsyncApp,
) {
    let facts = match cx.update(|cx| load_facts(session, paths, cx)).await {
        Ok(facts) => facts,
        Err(error) => {
            cx.update(|cx| {
                let text = error_text(&error, cx);
                toast(ToastKind::Error, text, cx);
            });
            return;
        }
    };
    if facts.is_empty() {
        return;
    }
    let mut sent: Vec<ScreenshotShareRecord> = Vec::new();
    let mut sent_targets: Vec<String> = Vec::new();
    let mut captions: Option<HashMap<String, String>> = None;
    for target in targets {
        let target_fields = fields.unwrap_or(target.fields);
        let progress = start_progress_toast(session, target.name.clone(), cx);
        let outcome = send_one(session, &facts, &target, &target_fields, &mut captions, cx).await;
        progress.stop(cx);
        cx.update(|cx| match outcome {
            Ok(result) => {
                sent.extend(result.records);
                if result.target_invalid {
                    state::store(cx).update(cx, |store, cx| {
                        store.mark_invalid(&target.id);
                        cx.notify();
                    });
                }
                match result.error {
                    Some(error) => failed_toast(&target.name, &error, cx),
                    None => sent_targets.push(target.name.clone()),
                }
            }
            Err(error) => failed_toast(&target.name, &error, cx),
        });
    }
    if sent_targets.is_empty() {
        return;
    }
    cx.update(|cx| {
        let title = t_with(
            "view.tools.screenshot_share.sent",
            &[
                ("count", facts.len().to_string()),
                ("target", sent_targets.join(", ")),
            ],
            cx,
        );
        let session = session.clone();
        let options = ToastOptions::new(ToastKind::Success, title)
            .action(t("view.tools.screenshot_share.undo", cx), move |_, cx| {
                undo_share(&session, sent.clone(), cx)
            });
        show_toast(options, cx);
    });
}

fn failed_toast(target: &str, error: &str, cx: &mut App) {
    let title = t_with(
        "view.tools.screenshot_share.failed",
        &[
            ("target", target.to_string()),
            ("reason", error_text(error, cx)),
        ],
        cx,
    );
    toast(ToastKind::Error, title, cx);
}

/// One target: its captions (drawn once for all targets), its messages and
/// `appShareScreenshots`.
async fn send_one(
    session: &Entity<Session>,
    facts: &[ScreenshotShareFacts],
    target: &ScreenshotShareTarget,
    fields: &ScreenshotShareFields,
    captions: &mut Option<HashMap<String, String>>,
    cx: &mut AsyncApp,
) -> Result<ScreenshotShareSendResult, String> {
    if fields.print && captions.is_none() {
        let task = cx.update(|cx| {
            render_captions(session, facts.to_vec(), None, PrintContent::default(), cx)
        });
        *captions = Some(task.await?);
    }
    let print = if fields.print {
        captions.as_ref()
    } else {
        None
    };
    let mut messages = cx.update(|cx| build_messages(facts, fields, &share_text(cx)));
    for message in &mut messages {
        message.print_captions = match print {
            Some(captions) => message
                .paths
                .iter()
                .map(|path| captions.get(path).cloned().unwrap_or_default())
                .collect(),
            None => Vec::new(),
        };
    }
    let backend = cx
        .update(|cx| backend(session, cx))
        .ok_or_else(|| NO_BACKEND.to_string())?;
    let id = target.id.clone();
    backend
        .call_async(move |h| async move {
            h.screenshots()
                .clone()
                .share(&id, messages)
                .await
                .map_err(|e| e.to_string())
        })
        .await
        .unwrap_or_else(no_backend)
}

/// `undoShare`.
fn undo_share(session: &Entity<Session>, records: Vec<ScreenshotShareRecord>, cx: &mut App) {
    let session = session.clone();
    cx.spawn(async move |cx| {
        let mut failure = None;
        for record in records {
            let task = cx.update(|cx| delete_record(&session, record.id, cx));
            if let Err(error) = task.await {
                failure = Some(error);
                break;
            }
        }
        cx.update(|cx| match failure {
            None => {
                let title = t("view.tools.screenshot_share.undone", cx);
                toast(ToastKind::Success, title, cx);
            }
            Some(error) => {
                let title = t_with(
                    "view.tools.screenshot_share.undo_failed",
                    &[("reason", error_text(&error, cx))],
                    cx,
                );
                toast(ToastKind::Error, title, cx);
            }
        });
    })
    .detach();
}

/// `startProgressToast`: after 400 ms a loading toast with the target and
/// the files done, refreshed while the send runs.
struct ProgressToast {
    stopped: Arc<AtomicBool>,
    toast: Rc<Cell<Option<u64>>>,
}

impl ProgressToast {
    /// The returned closure of `startProgressToast`.
    fn stop(self, cx: &mut AsyncApp) {
        self.stopped.store(true, Ordering::SeqCst);
        if let Some(id) = self.toast.take() {
            cx.update(|cx| dismiss_toast(id, cx));
        }
    }
}

fn start_progress_toast(
    session: &Entity<Session>,
    target: String,
    cx: &mut AsyncApp,
) -> ProgressToast {
    let stopped = Arc::new(AtomicBool::new(false));
    let toast = Rc::new(Cell::new(None::<u64>));
    let handle = ProgressToast {
        stopped: stopped.clone(),
        toast: toast.clone(),
    };
    let Some(backend) = cx.update(|cx| backend(session, cx)) else {
        return handle;
    };
    cx.update(|cx| {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(PROGRESS_TOAST_DELAY).await;
            let mut first = true;
            let mut last = None;
            while !stopped.load(Ordering::SeqCst) {
                let progress = backend.call(|h| h.screenshots().share_progress()).await;
                let Some(progress) = progress else {
                    tracing::warn!("Failed to read screenshot share progress");
                    break;
                };
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                let counts = (progress.processed_files, progress.total_files);
                if first || (progress.running && last != Some(counts)) {
                    first = false;
                    last = Some(counts);
                    let target = target.clone();
                    let toast = toast.clone();
                    cx.update(|cx| {
                        if let Some(old) = toast.take() {
                            dismiss_toast(old, cx);
                        }
                        let title = t_with(
                            "view.tools.screenshot_share.progress",
                            &[
                                ("target", target),
                                ("done", counts.0.to_string()),
                                ("total", counts.1.to_string()),
                            ],
                            cx,
                        );
                        toast.set(show_toast(
                            ToastOptions::new(ToastKind::Loading, title).timeout(None),
                            cx,
                        ));
                    });
                }
                cx.background_executor().timer(PROGRESS_POLL_INTERVAL).await;
            }
        })
        .detach();
    });
    handle
}

// ------------------------------------------------------------------ Print

/// `loadScreenshotPrintOptions`.
pub fn load_print_options(
    session: &Entity<Session>,
    cx: &mut App,
) -> Task<Result<PrintOptions, String>> {
    let store = state::store(cx);
    if store.read(cx).print_loaded {
        return Task::ready(Ok(store.read(cx).print_options));
    }
    let backend = backend(session, cx);
    cx.spawn(async move |cx| {
        let backend = backend.ok_or_else(|| NO_BACKEND.to_string())?;
        let raw = backend
            .call(|h| h.config_string(&resolve_config_key(OPTIONS_KEY), ""))
            .await
            .ok_or_else(|| NO_BACKEND.to_string())?;
        let options = if raw.is_empty() {
            caption::DEFAULT_OPTIONS
        } else {
            caption::parse_options(&raw)
        };
        cx.update(|cx| {
            store.update(cx, |store, cx| {
                store.set_print_options(options);
                cx.notify();
            })
        });
        Ok(options)
    })
}

/// `saveScreenshotPrintOptions`.
pub fn save_print_options(session: &Entity<Session>, options: PrintOptions, cx: &mut App) {
    state::store(cx).update(cx, |store, cx| {
        store.set_print_options(options);
        cx.notify();
    });
    let json = caption::options_json(&options);
    session.update(cx, |session, cx| {
        session.set_config(vec![(OPTIONS_KEY, json)], cx)
    });
}

/// `renderPrintCaptions`: the caption (base64 PNG) of each screenshot, by
/// path, drawn off the UI thread. `options` `None`: the saved ones.
pub fn render_captions(
    session: &Entity<Session>,
    facts: Vec<ScreenshotShareFacts>,
    options: Option<PrintOptions>,
    content: PrintContent,
    cx: &mut App,
) -> Task<Result<HashMap<String, String>, String>> {
    let session = session.clone();
    cx.spawn(async move |cx| {
        let options = match options {
            Some(options) => options,
            None => cx.update(|cx| load_print_options(&session, cx)).await?,
        };
        let jobs: Vec<(ScreenshotShareFacts, PrintText)> = cx.update(|cx| {
            facts
                .into_iter()
                .map(|fact| {
                    let text = print_text(&fact, cx);
                    (fact, text)
                })
                .collect()
        });
        cx.background_spawn(async move {
            let mut captions = HashMap::new();
            for (fact, text) in jobs {
                let caption = raster::render_caption(&fact, &options, &content, &text)?;
                captions.insert(fact.path, caption);
            }
            Ok(captions)
        })
        .await
    })
}

pub(super) fn print_failed(reason: &str, cx: &mut App) {
    let title = t_with(
        "view.tools.screenshot_print.failed",
        &[("reason", reason.to_string())],
        cx,
    );
    toast(ToastKind::Error, title, cx);
}

/// `copyScreenshotPrint`.
pub fn copy_print(
    session: &Entity<Session>,
    path: String,
    options: PrintOptions,
    content: PrintContent,
    cx: &mut App,
) {
    let session = session.clone();
    cx.spawn(async move |cx| {
        let result: Result<bool, String> = async {
            let facts = cx
                .update(|cx| load_facts(&session, vec![path.clone()], cx))
                .await?;
            if facts.is_empty() {
                return Ok(false);
            }
            let captions = cx
                .update(|cx| render_captions(&session, facts, Some(options), content, cx))
                .await?;
            let input = ScreenshotPrintInput {
                caption: captions.get(&path).cloned().unwrap_or_default(),
                path,
            };
            let backend = cx
                .update(|cx| backend(&session, cx))
                .ok_or_else(|| NO_BACKEND.to_string())?;
            backend
                .call(move |h| {
                    h.screenshots()
                        .copy_print(&input)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(no_backend)?;
            Ok(true)
        }
        .await;
        cx.update(|cx| match result {
            Ok(true) => {
                let title = t("view.tools.screenshot_print.copied", cx);
                toast(ToastKind::Success, title, cx);
            }
            Ok(false) => {}
            Err(error) => print_failed(&error, cx),
        });
    })
    .detach();
}

/// `saveScreenshotPrints`: renders the captions, asks where to save (a file
/// for one screenshot, a folder for several, as `appSaveScreenshotPrints`
/// does) and writes the framed screenshots.
pub fn save_prints(
    session: &Entity<Session>,
    paths: Vec<String>,
    options: PrintOptions,
    content: PrintContent,
    cx: &mut App,
) {
    let session = session.clone();
    cx.spawn(async move |cx| {
        let result: Result<Vec<PathBuf>, String> = async {
            let facts = cx.update(|cx| load_facts(&session, paths, cx)).await?;
            let captions = cx
                .update(|cx| render_captions(&session, facts.clone(), Some(options), content, cx))
                .await?;
            let items: Vec<ScreenshotPrintInput> = facts
                .iter()
                .map(|fact| ScreenshotPrintInput {
                    path: fact.path.clone(),
                    caption: captions.get(&fact.path).cloned().unwrap_or_default(),
                })
                .collect();
            let backend = cx
                .update(|cx| backend(&session, cx))
                .ok_or_else(|| NO_BACKEND.to_string())?;
            let directory = default_directory();
            match items.as_slice() {
                [] => Ok(Vec::new()),
                [item] => {
                    let source = item.path.clone();
                    let name = backend
                        .call(move |h| h.screenshots().print_file_name(&source))
                        .await
                        .ok_or_else(|| NO_BACKEND.to_string())?;
                    let receiver = cx.update(|cx| cx.prompt_for_new_path(&directory, Some(&name)));
                    let mut target = match receiver.await {
                        Ok(Ok(Some(path))) => path,
                        Ok(Err(error)) => return Err(error.to_string()),
                        _ => return Ok(Vec::new()),
                    };
                    if target.extension().is_none() {
                        target.set_extension("png");
                    }
                    let item = item.clone();
                    let written = target.clone();
                    backend
                        .call(move |h| {
                            h.register_host_file_access(&written);
                            h.screenshots()
                                .save_print(&item, &written)
                                .map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(no_backend)?;
                    Ok(vec![target])
                }
                _ => {
                    let receiver = cx.update(|cx| {
                        cx.prompt_for_paths(PathPromptOptions {
                            files: false,
                            directories: true,
                            multiple: false,
                            prompt: None,
                        })
                    });
                    let folder = match receiver.await {
                        Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                            Some(path) => path,
                            None => return Ok(Vec::new()),
                        },
                        Ok(Err(error)) => return Err(error.to_string()),
                        _ => return Ok(Vec::new()),
                    };
                    backend
                        .call(move |h| {
                            h.register_host_file_access(&folder);
                            h.screenshots()
                                .save_prints_to_folder(&items, &folder)
                                .map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(no_backend)
                }
            }
        }
        .await;
        cx.update(|cx| match result {
            Ok(saved) => {
                let Some(first) = saved.first().cloned() else {
                    return;
                };
                // The new files may be in a screenshot folder.
                revisions::bump(Topic::Screenshots, cx);
                let title = t_with(
                    "view.tools.screenshot_print.saved",
                    &[("count", saved.len().to_string())],
                    cx,
                );
                let options = ToastOptions::new(ToastKind::Success, title).action(
                    t("dialog.screenshot_metadata.open_folder", cx),
                    move |_, cx| {
                        let path = first.to_string_lossy().into_owned();
                        if let Err(error) =
                            vrcx_0_host_desktop::shell_actions::open_folder_and_select_item(
                                &path, false,
                            )
                        {
                            print_failed(&error.to_string(), cx);
                        }
                    },
                );
                show_toast(options, cx);
            }
            Err(error) => print_failed(&error, cx),
        });
    })
    .detach();
}

/// Where the save prompt starts: Pictures, else the home folder.
fn default_directory() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    home.as_ref()
        .map(|home| home.join("Pictures"))
        .filter(|dir| dir.is_dir())
        .or(home)
        .unwrap_or_else(std::env::temp_dir)
}

/// `openExternalLink`.
pub fn open_link(url: &str, cx: &mut App) {
    if let Err(error) = vrcx_0_host_desktop::shell_actions::open_link(url) {
        toast(ToastKind::Error, error.to_string(), cx);
    }
}
