//! Pieces the user dialog's own dialogs share (`DialogHeader`,
//! `DialogFooter`, the backend call and the failure text of a VRChat
//! response).

use std::future::Future;
use std::sync::Arc;

use gpui::{div, prelude::*, App, SharedString};
use serde_json::Value;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_xl, text, theme};
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use crate::backend::Backend;

pub(super) type Host = Arc<DesktopRuntimeHostState>;

/// `DialogHeader`: `DialogTitle` (`text-base font-medium`) over
/// `DialogDescription` (`text-sm text-muted-foreground`).
pub(super) fn header(
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    cx: &App,
) -> gpui::Div {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .text_size(px(text::BASE))
                .line_height(px(text::BASE))
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(title.into()),
        )
        .children(description.map(|d| {
            div()
                .text_size(px(text::SM))
                .text_color(p.get("muted-foreground"))
                .child(d)
        }))
}

/// `DialogFooter` on the dialog's muted band: the caller adds the buttons,
/// which sit at the end.
pub(super) fn footer(cx: &App) -> gpui::Div {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
}

/// Runs `f` on the backend; a stopped runtime or no session is an error.
pub(super) async fn call<T, F, Fut>(backend: Option<Backend>, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(Host) -> Fut + Send + 'static,
    Fut: Future<Output = Result<T, String>> + Send + 'static,
{
    match backend {
        Some(backend) => backend
            .call_async(f)
            .await
            .unwrap_or_else(|| Err("runtime stopped".into())),
        None => Err("not signed in".into()),
    }
}

/// What `unwrapVrchat*Response` throws for a failed response: its status
/// and the API's error message. `None` for a 2xx response.
pub(super) fn response_failure(status: i32, data: &str) -> Option<(i32, String)> {
    if (200..300).contains(&status) {
        return None;
    }
    let json = serde_json::from_str::<Value>(data).ok();
    let error = json.as_ref().and_then(|j| j.get("error"));
    let message = error
        .and_then(|e| {
            e.as_str()
                .map(str::to_string)
                .or_else(|| e.get("message").and_then(Value::as_str).map(str::to_string))
        })
        .or_else(|| {
            json.as_ref()
                .and_then(|j| j.get("message"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default();
    Some((status, message))
}

/// A response as a result: the API's message (or `VRChat request failed
/// (status)`) when it failed.
pub(super) fn response_ok(status: i32, data: &str) -> Result<(), String> {
    match response_failure(status, data) {
        None => Ok(()),
        Some((status, message)) if message.trim().is_empty() => {
            Err(format!("VRChat request failed ({status})"))
        }
        Some((_, message)) => Err(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_reads_the_api_message() {
        assert_eq!(response_failure(200, "{}"), None);
        assert_eq!(
            response_failure(400, r#"{"error":{"message":"nope","status_code":400}}"#),
            Some((400, "nope".into()))
        );
        assert_eq!(
            response_failure(403, r#"{"error":"denied"}"#),
            Some((403, "denied".into()))
        );
        assert_eq!(
            response_ok(500, "x"),
            Err("VRChat request failed (500)".into())
        );
    }
}
