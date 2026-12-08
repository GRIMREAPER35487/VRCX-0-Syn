//! `vrcx-0://` links (`commands/application/deep_link.rs`,
//! `bootstrap/setup.rs`'s `queue_deep_link_url`, `services/deepLinkService.ts`).
//!
//! A link from argv or a second launch is parsed by the shared
//! `parse_deep_link` (the same one `src-tauri` queues with), held until the
//! user is signed in, dropped while the privacy lock is engaged, and then
//! handled like `handleDeepLinkAction`: world and avatar dialogs, the launch
//! dialog for an instance, and the shared collection import.

use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use gpui::{App, Entity, Global, Window};
use vrcx_0_application::collections::{
    SharedCollectionImportStartInput, SharedCollectionImportState,
};
use vrcx_0_core::vrchat_ids::{is_avatar_id, is_world_id};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;
pub use vrcx_0_runtime_host_desktop::deep_link::{parse_deep_link, DeepLinkAction};

use crate::backend::Backend;
use crate::entity::actions::{self, AvatarTarget, LaunchDialogTarget, WorldTarget};
use crate::entity::modal::{self, Prompt};
use crate::session::Session;

/// How often the queue is checked for a signed-in session.
const POLL: Duration = Duration::from_millis(400);
/// How often a running collection import is read.
const IMPORT_POLL: Duration = Duration::from_millis(500);

/// Links waiting for the app to be ready (`PendingDeepLinks`).
#[derive(Default)]
struct Pending(VecDeque<DeepLinkAction>);

impl Global for Pending {}

/// Shared collection imports run one at a time (`sharedCollectionImportQueue`).
#[derive(Default)]
struct ImportQueue {
    running: bool,
    waiting: VecDeque<String>,
}

impl Global for ImportQueue {}

/// `queue_deep_link_url`: parses `url` and holds the action.
pub fn queue(url: &str, cx: &mut App) {
    let Some(action) = parse_deep_link(url) else {
        tracing::warn!(%url, "ignored unsupported deep link");
        return;
    };
    cx.default_global::<Pending>().0.push_back(action);
}

/// `state.pending_deep_links().drain()` on engaging the privacy lock.
pub fn clear(cx: &mut App) {
    if cx.has_global::<Pending>() {
        cx.global_mut::<Pending>().0.clear();
    }
}

/// `isVrcxInstanceLink`.
pub fn is_instance_link(
    world_id: &str,
    instance_id: &str,
    short_name: &str,
    launch_token: &str,
) -> bool {
    let tail = format!("{short_name}{launch_token}");
    is_world_id(world_id)
        && world_id == world_id.trim()
        && !instance_id.is_empty()
        && !instance_id
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, ':' | '/' | '?' | '#' | '&'))
        && !tail.chars().any(char::is_whitespace)
        && !instance_id
            .chars()
            .chain(tail.chars())
            .any(|c| (c as u32) < 32 || (127..=159).contains(&(c as u32)))
}

/// `isCollectionShortcode`.
pub fn is_collection_shortcode(value: &str) -> bool {
    let value = value.trim();
    (6..=12).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Runs `f` with the app's window (the first one).
fn with_window(cx: &mut App, f: impl FnOnce(&mut Window, &mut App)) {
    if let Some(handle) = cx.windows().into_iter().next() {
        let _ = handle.update(cx, |_, window, cx| f(window, cx));
    }
}

/// Starts handling queued links as soon as a user is signed in and the
/// privacy lock is not engaged.
pub fn start_pump(session: &Entity<Session>, backend: &Backend, cx: &mut App) {
    let (session, backend) = (session.clone(), backend.clone());
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(POLL).await;
        let ready = cx.update(|cx| {
            cx.has_global::<Pending>()
                && !cx.global::<Pending>().0.is_empty()
                && !session.read(cx).user_id.is_empty()
        });
        if !ready {
            continue;
        }
        let locked = backend
            .call(|h| h.privacy_lock().snapshot().locked)
            .await
            .unwrap_or(false);
        let session = session.clone();
        let backend = backend.clone();
        cx.update(|cx| {
            let actions: Vec<DeepLinkAction> = cx.global_mut::<Pending>().0.drain(..).collect();
            if locked {
                tracing::info!("dropped deep link while the privacy lock is engaged");
                return;
            }
            with_window(cx, |window, cx| {
                for action in actions {
                    dispatch(action, &session, &backend, window, cx);
                }
            });
        });
    })
    .detach();
}

/// `handleDeepLinkAction`.
pub fn dispatch(
    action: DeepLinkAction,
    session: &Entity<Session>,
    backend: &Backend,
    window: &mut Window,
    cx: &mut App,
) {
    match action {
        DeepLinkAction::OpenInstance {
            world_id,
            instance_id,
            short_name,
            launch_token,
        } => {
            if !is_instance_link(&world_id, &instance_id, &short_name, &launch_token) {
                tracing::warn!("ignored deep link with invalid instance parameters");
                return;
            }
            actions::open_world(
                WorldTarget {
                    target: world_id.clone(),
                    ..Default::default()
                },
                window,
                cx,
            );
            actions::launch_dialog(
                LaunchDialogTarget {
                    tag: format!("{world_id}:{instance_id}"),
                    short_name,
                    launch_token,
                    world_name: String::new(),
                },
                window,
                cx,
            );
        }
        DeepLinkAction::OpenWorld { world_id } => {
            if !is_world_id(&world_id) {
                tracing::warn!(%world_id, "ignored deep link with invalid world id");
                return;
            }
            actions::open_world(
                WorldTarget {
                    target: world_id,
                    ..Default::default()
                },
                window,
                cx,
            );
        }
        DeepLinkAction::OpenAvatar { avatar_id } => {
            if !is_avatar_id(&avatar_id) {
                tracing::warn!(%avatar_id, "ignored deep link with invalid avatar id");
                return;
            }
            actions::open_avatar(
                AvatarTarget {
                    avatar_id,
                    ..Default::default()
                },
                window,
                cx,
            );
        }
        DeepLinkAction::ImportCollection { collection_id } => {
            if !is_collection_shortcode(&collection_id) {
                tracing::warn!(%collection_id, "ignored deep link with invalid collection id");
                return;
            }
            enqueue_import(collection_id, session, backend, window, cx);
        }
    }
}

// ---- Shared collection import (`importSharedCollectionFlow`) ------------

fn enqueue_import(
    collection_id: String,
    session: &Entity<Session>,
    backend: &Backend,
    window: &mut Window,
    cx: &mut App,
) {
    let queue = cx.default_global::<ImportQueue>();
    if queue.running {
        queue.waiting.push_back(collection_id);
        return;
    }
    queue.running = true;
    run_import(collection_id, session.clone(), backend.clone(), window, cx);
}

/// One import finished: starts the next waiting one.
fn import_finished(session: Entity<Session>, backend: Backend, cx: &mut App) {
    let next = {
        let queue = cx.default_global::<ImportQueue>();
        let next = queue.waiting.pop_front();
        queue.running = next.is_some();
        next
    };
    if let Some(next) = next {
        with_window(cx, move |window, cx| {
            run_import(next, session, backend, window, cx)
        });
    }
}

fn toast(kind: ToastKind, title: impl Into<gpui::SharedString>, cx: &mut App) {
    actions::toast(kind, title, cx);
}

/// What the flow keeps between its steps.
struct Import {
    session: Entity<Session>,
    backend: Backend,
    world_ids: Vec<String>,
}

fn run_import(
    collection_id: String,
    session: Entity<Session>,
    backend: Backend,
    _window: &mut Window,
    cx: &mut App,
) {
    let fetch = {
        let id = collection_id.clone();
        backend.call_async(move |h| async move {
            h.preview_shared_collection(&id)
                .await
                .map(|preview| (preview.title, preview.world_ids))
                .map_err(|error| error.to_string())
        })
    };
    cx.spawn(async move |cx| {
        let result = fetch.await.unwrap_or_else(|| Err("runtime stopped".into()));
        cx.update(|cx| match result {
            Err(error) => {
                toast(
                    ToastKind::Error,
                    message_or(
                        error,
                        t("deep_link.import_collection.toast.preview_failed", cx),
                    ),
                    cx,
                );
                import_finished(session, backend, cx);
            }
            Ok((_, world_ids)) if world_ids.is_empty() => {
                toast(
                    ToastKind::Error,
                    t("deep_link.import_collection.toast.empty", cx),
                    cx,
                );
                import_finished(session, backend, cx);
            }
            Ok((title, world_ids)) => {
                let name = if title.is_empty() {
                    collection_id
                } else {
                    title
                };
                let import = Rc::new(Import {
                    session: session.clone(),
                    backend: backend.clone(),
                    world_ids,
                });
                with_window(cx, move |window, cx| ask_name(import, name, window, cx));
            }
        });
    })
    .detach();
}

/// `errorMessage(error, fallback)`.
fn message_or(error: String, fallback: gpui::SharedString) -> gpui::SharedString {
    let error = error.trim();
    if error.is_empty() {
        fallback
    } else {
        error.to_string().into()
    }
}

/// The name prompt; re-asks while the name is taken.
fn ask_name(import: Rc<Import>, name: String, window: &mut Window, cx: &mut App) {
    let count = import.world_ids.len();
    let options = Prompt {
        title: t("deep_link.import_collection.prompt.title", cx).to_string(),
        description: t_with(
            "deep_link.import_collection.prompt.description",
            &[("count", count.to_string())],
            cx,
        )
        .to_string(),
        input_value: name,
        confirm_text: t("deep_link.import_collection.confirm.confirm", cx).to_string(),
        cancel_text: t("deep_link.import_collection.confirm.cancel", cx).to_string(),
    };
    modal::prompt(
        options,
        move |value, _, cx| {
            let name = value.map(|v| v.trim().to_string()).unwrap_or_default();
            if name.is_empty() {
                import_finished(import.session.clone(), import.backend.clone(), cx);
                return;
            }
            check_name(import, name, cx);
        },
        window,
        cx,
    );
}

fn check_name(import: Rc<Import>, name: String, cx: &mut App) {
    let groups = import.backend.call(|h| {
        h.local_data()
            .favorite_snapshot(vrcx_0_core::FavoriteEntityKind::World)
            .map(|snapshot| {
                snapshot
                    .groups
                    .iter()
                    .map(|group| group.name.clone())
                    .collect::<Vec<_>>()
            })
            .map_err(|error| error.to_string())
    });
    cx.spawn(async move |cx| {
        let groups = groups
            .await
            .unwrap_or_else(|| Err("runtime stopped".into()));
        cx.update(|cx| match groups {
            Err(error) => {
                toast(
                    ToastKind::Error,
                    message_or(
                        error,
                        t("deep_link.import_collection.toast.import_failed", cx),
                    ),
                    cx,
                );
                import_finished(import.session.clone(), import.backend.clone(), cx);
            }
            Ok(existing) if existing.contains(&name) => {
                toast(
                    ToastKind::Error,
                    t_with(
                        "deep_link.import_collection.prompt.name_already_exists",
                        &[("name", name.clone())],
                        cx,
                    ),
                    cx,
                );
                with_window(cx, move |window, cx| ask_name(import, name, window, cx));
            }
            Ok(_) => start_import(import, name, cx),
        });
    })
    .detach();
}

fn start_import(import: Rc<Import>, name: String, cx: &mut App) {
    let input = SharedCollectionImportStartInput {
        world_ids: import.world_ids.clone(),
        group_name: name,
    };
    let started = import.backend.call(move |h| {
        h.start_shared_collection_import(input)
            .map_err(|error| error.to_string())
    });
    let backend = import.backend.clone();
    cx.spawn(async move |cx| {
        let done = match started
            .await
            .unwrap_or_else(|| Err("runtime stopped".into()))
        {
            Err(error) => Err(error),
            Ok(mut status) => {
                let run_id = status.run_id.clone();
                loop {
                    if matches!(
                        status.status,
                        SharedCollectionImportState::Completed
                            | SharedCollectionImportState::Cancelled
                            | SharedCollectionImportState::Error
                    ) {
                        break Ok(status);
                    }
                    cx.background_executor().timer(IMPORT_POLL).await;
                    let next = backend.call(|h| h.shared_collection_import_status()).await;
                    match next {
                        Some(next) if next.run_id == run_id => status = next,
                        Some(next) => break Ok(next),
                        None => break Err("runtime stopped".to_string()),
                    }
                }
            }
        };
        cx.update(|cx| {
            report_import(done, cx);
            import_finished(import.session.clone(), import.backend.clone(), cx);
        });
    })
    .detach();
}

/// The toasts after the import ends.
fn report_import(
    done: Result<vrcx_0_application::collections::SharedCollectionImportStatus, String>,
    cx: &mut App,
) {
    let failed = |error: Option<String>, cx: &mut App| {
        let fallback = t("deep_link.import_collection.toast.import_failed", cx);
        toast(
            ToastKind::Error,
            message_or(error.unwrap_or_default(), fallback),
            cx,
        );
    };
    match done {
        Err(error) => failed(Some(error), cx),
        Ok(result) => {
            if matches!(
                result.status,
                SharedCollectionImportState::Cancelled | SharedCollectionImportState::Error
            ) || result.imported == 0
            {
                failed(result.last_error, cx);
                return;
            }
            toast(
                ToastKind::Success,
                t_with(
                    "deep_link.import_collection.toast.import_success",
                    &[
                        ("count", result.imported.to_string()),
                        ("title", result.group_name.clone()),
                    ],
                    cx,
                ),
                cx,
            );
            if result.failed > 0 {
                toast(
                    ToastKind::Error,
                    t_with(
                        "deep_link.import_collection.toast.import_partial_failed",
                        &[("count", result.failed.to_string())],
                        cx,
                    ),
                    cx,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORLD: &str = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";

    #[test]
    fn instance_links_validate_like_the_web_helper() {
        assert!(is_instance_link(WORLD, "12345", "", ""));
        assert!(is_instance_link(WORLD, "12345", "abc", "tok"));
        assert!(!is_instance_link("nope", "12345", "", ""));
        assert!(!is_instance_link(WORLD, "", "", ""));
        assert!(!is_instance_link(WORLD, "12 345", "", ""));
        assert!(!is_instance_link(WORLD, "123:45", "", ""));
        assert!(!is_instance_link(WORLD, "123&45", "", ""));
        assert!(!is_instance_link(WORLD, "12345", "a b", ""));
        assert!(!is_instance_link(WORLD, "12345", "", "t\tk"));
        assert!(!is_instance_link(WORLD, "123\u{7f}45", "", ""));
        assert!(!is_instance_link(&format!(" {WORLD}"), "12345", "", ""));
    }

    #[test]
    fn collection_shortcodes_are_six_to_twelve_alphanumerics() {
        assert!(is_collection_shortcode("abc123"));
        assert!(is_collection_shortcode(" ABCdef123456 "));
        assert!(!is_collection_shortcode("abc12"));
        assert!(!is_collection_shortcode("abc1234567890"));
        assert!(!is_collection_shortcode("abc-123"));
    }

    #[test]
    fn links_parse_to_actions() {
        assert_eq!(
            parse_deep_link(&format!("vrcx-0://world/open?id={WORLD}")),
            Some(DeepLinkAction::OpenWorld {
                world_id: WORLD.to_string()
            })
        );
        assert_eq!(
            parse_deep_link("vrcx-0://collection/import?id=abc123"),
            Some(DeepLinkAction::ImportCollection {
                collection_id: "abc123".to_string()
            })
        );
        assert_eq!(parse_deep_link("https://example.com"), None);
        assert_eq!(parse_deep_link("vrcx-0://world/open?id=nope"), None);
    }

    #[test]
    fn an_error_message_wins_over_the_fallback_only_when_present() {
        assert_eq!(message_or("  boom ".into(), "fallback".into()), "boom");
        assert_eq!(message_or("   ".into(), "fallback".into()), "fallback");
    }
}
