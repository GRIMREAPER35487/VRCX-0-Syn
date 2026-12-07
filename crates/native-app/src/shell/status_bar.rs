//! `AppStatusBar`: the status bar under the shell.

use super::*;

impl Shell {
    pub(super) fn status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let s = self.session.read(cx);
        let servers_issue = !s.vrc_indicator.is_empty() && s.vrc_indicator != "none";
        let servers_major = matches!(s.vrc_indicator.as_str(), "major" | "critical");
        let left = [
            segment(
                "sb-servers",
                t("status_bar.servers", cx),
                dot(!servers_issue, servers_issue.then_some(servers_major), &p),
                &p,
            ),
            segment(
                "sb-ws",
                t("status_bar.realtime_connection", cx),
                dot(s.ws_connected, None, &p),
                &p,
            ),
            segment(
                "sb-vrchat",
                "VRChat".into(),
                dot(s.game_running, None, &p),
                &p,
            ),
            segment(
                "sb-steamvr",
                "SteamVR".into(),
                dot(s.steamvr_running, None, &p),
                &p,
            ),
        ];
        let toggle = |id: &'static str, name: &str, active: bool| -> AnyElement {
            let fg = if active {
                p.get("foreground")
            } else {
                p.get("muted-foreground")
            };
            let hover = if active {
                p.get("state-selected-hover-surface")
            } else {
                p.get("muted")
            };
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(24.))
                .cursor_pointer()
                .when(active, |el| el.bg(p.get("state-selected-surface")))
                .hover(move |st| st.bg(hover))
                .child(icon(name, 16., fg))
                .into_any_element()
        };
        let anc = &s.ancillary;
        let flag = |ptr: &str| {
            anc.pointer(ptr)
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false)
        };
        let widget = flag("/desktopWidgetState/enabled");
        let dnd = flag("/notificationDoNotDisturbState/active");
        let isolation = flag("/gameIsolationState/enabled");
        let muted = p.get("muted-foreground");
        let zoom = div()
            .id("sb-zoom")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h(px(24.))
            .px(px(8.))
            .cursor_pointer()
            .hover(|st| st.bg(p.get("muted")))
            .text_color(muted)
            .child(t("status_bar.zoom", cx))
            .child("100%");
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .min_h(px(24.))
            .bg(p.get("vrcx-0-statusbar-surface"))
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(4.))
                    .overflow_hidden()
                    .children(left),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .text_color(muted)
                    .child(zoom)
                    .child(toggle("sb-widget", "picture-in-picture-2", widget))
                    .child(toggle("sb-offline", "cloud-off", false))
                    .child(toggle("sb-chatbox", "message-square", false))
                    .child(toggle(
                        "sb-dnd",
                        if dnd { "bell-off" } else { "bell-minus" },
                        dnd,
                    ))
                    .child(toggle("sb-isolation", "unlink", isolation))
                    .child(toggle("sb-background", "minimize-2", false)),
            )
            .into_any_element()
    }
}

/// `StatusDot`: `size-2 rounded-full`, online green when active, the
/// "active" amber (warn) or destructive (danger) for an alert, else
/// `muted-foreground/40`.
fn dot(active: bool, alert_major: Option<bool>, p: &Palette) -> Hsla {
    match alert_major {
        Some(true) => p.get("destructive"),
        Some(false) => p.get("status-active"),
        None if active => p.get("status-online"),
        None => p.alpha("muted-foreground", 40.),
    }
}

/// `StatusSegment` as a ghost `sm` button: `h-6 px-2 gap-1.5`, the dot and
/// the `content-tertiary` label.
fn segment(id: &'static str, text: SharedString, dot: Hsla, p: &Palette) -> AnyElement {
    let hover = p.get("muted");
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(24.))
        .px(px(8.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(div().flex_none().size(px(8.)).rounded_full().bg(dot))
        .child(
            div()
                .flex_none()
                .text_color(p.get("content-tertiary"))
                .child(text),
        )
        .into_any_element()
}
