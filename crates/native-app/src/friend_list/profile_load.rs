//! `FriendListUserLoadDialog` with `FriendProfileLoadHost` and
//! `friendProfileLoadService`: the friend details bulk load
//! (`appFriendProfileLoadStart`) shows a progress dialog with Minimize and
//! Cancel (`appFriendProfileLoadCancel`). The runtime's
//! `friendProfileLoadStatus` events (kept in the session's `ancillary`)
//! drive it; the dialog closes when the load is no longer active. The
//! completion and cancellation toasts are the session's.

use gpui::{
    div, prelude::*, relative, AnyElement, AnyWindowHandle, App, Context, Entity, Subscription,
    Window,
};
use serde_json::Value;
use vrcx_0_native_kit::components::{Button, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_xl, text, theme};

use crate::dialogs::host;
use crate::entity::actions::toast;
use crate::session::Session;

const DIALOG: &str = "friend-profile-load";
const STATUS_KEY: &str = "friendProfileLoadStatus";

/// `sm:max-w-md` inside the viewport's `calc(100% - 2rem)`.
fn width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    448f32.min(f32::from(viewport.width) - 32.)
}

/// What the dialog shows of a status payload.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Progress {
    pub current: u64,
    pub total: u64,
    /// `status === 'running' || 'cancelling'`.
    pub active: bool,
    /// `status === 'cancelling'`.
    pub cancelling: bool,
    /// `0..=100`.
    pub percent: u32,
}

/// `FriendProfileLoadHost`'s derived values.
pub(super) fn progress_of(status: Option<&Value>) -> Progress {
    let Some(status) = status else {
        return Progress::default();
    };
    let n = |k: &str| status.get(k).and_then(Value::as_u64).unwrap_or(0);
    let state = status.get("status").and_then(Value::as_str).unwrap_or("");
    let (current, total) = (n("processed"), n("total"));
    let percent = if total == 0 {
        0
    } else {
        ((current as f64 / total as f64 * 100.).round() as u32).min(100)
    };
    Progress {
        current,
        total,
        active: matches!(state, "running" | "cancelling"),
        cancelling: state == "cancelling",
        percent,
    }
}

fn status_of(session: &Session) -> Option<&Value> {
    session.ancillary.get(STATUS_KEY).filter(|v| v.is_object())
}

/// `openFriendProfileLoadDialog`: shows the progress of a load in
/// progress (the status bar's chip and the toolbar button use it).
pub fn open_dialog(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    if !progress_of(status_of(session.read(cx))).active {
        return;
    }
    let handle = window.window_handle();
    let dialog = cx.new(|cx| LoadDialog::new(session.clone(), handle, cx));
    let footer_dialog = dialog.clone();
    let mut spec = host::DialogSpec::popover(width).footer(move |_, cx| footer(&footer_dialog, cx));
    spec.close_button = false;
    host::open(DIALOG, dialog, spec, window, cx);
}

/// `startFriendProfileLoad`: opens the dialog, starts the load and reports
/// when there was nothing to load. Returns whether a start was sent.
pub fn start(session: &Entity<Session>, window: &mut Window, cx: &mut App) -> bool {
    if progress_of(status_of(session.read(cx))).active {
        return false;
    }
    let Some(backend) = session.read(cx).backend.clone() else {
        return false;
    };
    let handle = window.window_handle();
    let session = session.clone();
    cx.spawn(async move |cx| {
        let result = backend
            .call(|h| {
                h.start_friend_profile_bulk_load()
                    .map_err(|e| e.to_string())
                    .and_then(|p| serde_json::to_value(p).map_err(|e| e.to_string()))
            })
            .await
            .unwrap_or_else(|| Err("runtime stopped".into()));
        cx.update(|cx| match result {
            Ok(payload) => {
                session.update(cx, |s, cx| {
                    s.apply_friend_profile_status(&payload);
                    cx.notify();
                });
                let _ = handle.update(cx, |_, window, cx| open_dialog(&session, window, cx));
                if already_loaded(&payload) {
                    toast(
                        ToastKind::Success,
                        t(
                            "view.friend_list.label.friend_details_are_already_loaded",
                            cx,
                        ),
                        cx,
                    );
                }
            }
            Err(_) => toast(
                ToastKind::Error,
                t("view.friend_list.error.failed_to_load_friend_details", cx),
                cx,
            ),
        });
    })
    .detach();
    true
}

/// A start that found every profile loaded already.
pub(super) fn already_loaded(payload: &Value) -> bool {
    let n = |k: &str| payload.get(k).and_then(Value::as_u64).unwrap_or(0);
    payload.get("status").and_then(Value::as_str) == Some("completed")
        && n("processed") == n("total")
        && n("loaded") == 0
        && n("failed") == 0
}

/// `cancelFriendProfileLoad`: only a running load is cancelled; the dialog
/// closes at once and comes back if the cancel fails.
fn cancel(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let running = status_of(session.read(cx)).and_then(|s| s.get("status").and_then(Value::as_str))
        == Some("running");
    let Some(backend) = session.read(cx).backend.clone().filter(|_| running) else {
        return;
    };
    host::close(DIALOG, window, cx);
    let handle = window.window_handle();
    let session = session.clone();
    cx.spawn(async move |cx| {
        let result = backend
            .call(|h| {
                h.cancel_friend_profile_bulk_load()
                    .map_err(|e| e.to_string())
                    .and_then(|p| serde_json::to_value(p).map_err(|e| e.to_string()))
            })
            .await
            .unwrap_or_else(|| Err("runtime stopped".into()));
        cx.update(|cx| match result {
            Ok(payload) => session.update(cx, |s, cx| {
                s.apply_friend_profile_status(&payload);
                cx.notify();
            }),
            Err(_) => {
                // The load goes on: the dialog is shown again.
                if progress_of(status_of(session.read(cx))).active {
                    let _ = handle.update(cx, |_, window, cx| open_dialog(&session, window, cx));
                }
            }
        });
    })
    .detach();
}

struct LoadDialog {
    session: Entity<Session>,
    _sub: Subscription,
}

impl LoadDialog {
    fn new(session: Entity<Session>, window: AnyWindowHandle, cx: &mut Context<Self>) -> Self {
        // `open={active && dialogOpen}`: the dialog goes when the load ends.
        let sub = cx.observe(&session, move |_, session, cx| {
            if !progress_of(status_of(session.read(cx))).active {
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, cx| host::close(DIALOG, window, cx));
                });
            }
            cx.notify();
        });
        Self { session, _sub: sub }
    }
}

/// `DialogFooter className="sm:justify-between"`: Minimize and Cancel.
fn footer(dialog: &Entity<LoadDialog>, cx: &App) -> AnyElement {
    let session = dialog.read(cx).session.clone();
    let progress = progress_of(status_of(session.read(cx)));
    let p = theme(cx).palette().clone();
    let cancel_session = session.clone();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
        .child(
            Button::new("fpl-minimize", t("nativeShell.menu.window.minimize", cx))
                .variant(ButtonVariant::Outline)
                .on_click(move |_, window, cx| host::close(DIALOG, window, cx)),
        )
        .child(
            Button::new(
                "fpl-cancel",
                if progress.cancelling {
                    t("view.friend_list.description.cancelling", cx)
                } else {
                    t("view.friend_list.load_cancel", cx)
                },
            )
            .variant(ButtonVariant::Secondary)
            .disabled(progress.cancelling)
            .on_click(move |_, window, cx| cancel(&cancel_session, window, cx)),
        )
        .into_any_element()
}

impl Render for LoadDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let progress = progress_of(status_of(self.session.read(cx)));
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(t("view.friend_list.loading.loading_friend_details", cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .h(px(16.))
                            .overflow_hidden()
                            .rounded_full()
                            .border_1()
                            .border_color(p.get("border"))
                            .bg(p.get("muted"))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(progress.percent as f32 / 100.))
                                    .bg(p.get("primary")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .child(format!("{} / {}", progress.current, progress.total)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn progress_follows_the_status() {
        let p = progress_of(Some(
            &json!({"status": "running", "processed": 1, "total": 3}),
        ));
        assert_eq!((p.current, p.total, p.percent), (1, 3, 33));
        assert!(p.active && !p.cancelling);
        let p = progress_of(Some(
            &json!({"status": "cancelling", "processed": 3, "total": 3}),
        ));
        assert!(p.active && p.cancelling);
        assert_eq!(p.percent, 100);
        let p = progress_of(Some(
            &json!({"status": "completed", "processed": 2, "total": 2}),
        ));
        assert!(!p.active);
        assert_eq!(progress_of(None), Progress::default());
        // No total: no percentage.
        assert_eq!(progress_of(Some(&json!({"status": "running"}))).percent, 0);
    }

    #[test]
    fn nothing_to_load_is_reported() {
        assert!(already_loaded(
            &json!({"status": "completed", "processed": 4, "total": 4, "loaded": 0, "failed": 0})
        ));
        assert!(!already_loaded(
            &json!({"status": "completed", "processed": 4, "total": 4, "loaded": 1, "failed": 0})
        ));
        assert!(!already_loaded(&json!({"status": "running"})));
    }
}
