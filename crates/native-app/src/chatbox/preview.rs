//! `ChatboxPreviewCard`: what the chatbox shows in game right now, its
//! character and line count, the page and the countdown to the next one.

use gpui::{div, prelude::*, rgb, AnyElement, App};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

use super::model::{char_count, Status};
use super::ui::{card_content, card_sm, card_title};

/// The footer line: `characters · lines · page`.
pub fn summary(preview: &str, max_chars: u32, page: Option<(u32, u32)>, cx: &App) -> String {
    let mut line = t_with(
        "view.tools.chatbox.preview.characters",
        &[
            ("count", char_count(preview).to_string()),
            ("max", max_chars.to_string()),
        ],
        cx,
    )
    .to_string();
    let lines = if preview.is_empty() {
        0
    } else {
        preview.split('\n').count()
    };
    if lines > 0 {
        line.push_str(&format!(" · {lines}"));
    }
    if let Some((current, total)) = page {
        line.push_str(&format!(
            " · {}",
            t_with(
                "view.tools.chatbox.preview.page",
                &[
                    ("current", current.to_string()),
                    ("total", total.to_string()),
                ],
                cx,
            )
        ));
    }
    line
}

/// The card; `remaining` is `secondsUntilNextPage`.
pub fn preview_card(
    status: Option<&Status>,
    remaining: Option<u32>,
    max_chars: u32,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let preview = status.map_or("", |s| s.preview.as_str());
    let page = status.and_then(|s| s.page_number.map(|n| (n, s.page_count)));
    let bubble: AnyElement = if preview.is_empty() {
        div()
            .text_size(px(text::SM))
            .line_height(px(text::SM_LINE))
            .text_color(p.get("muted-foreground"))
            .child(t("view.tools.chatbox.preview.empty", cx))
            .into_any_element()
    } else {
        div()
            .max_w(px(256.))
            .rounded(radius_lg())
            .bg(rgb(0x171717))
            .px(px(12.))
            .py(px(8.))
            .text_center()
            .text_size(px(text::SM))
            .line_height(px(22.75))
            .text_color(gpui::white())
            .child(preview.to_string())
            .into_any_element()
    };
    card_sm(cx)
        .child(card_title(t("view.tools.chatbox.preview.title", cx)))
        .child(
            card_content()
                .flex_1()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .min_h(px(80.))
                        .rounded(radius_lg())
                        .p(px(12.))
                        .bg(p.alpha("muted", 40.))
                        .child(bubble),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .text_color(p.get("muted-foreground"))
                        .child(summary(preview, max_chars, page, cx))
                        .children(remaining.map(|seconds| {
                            t_with(
                                "view.tools.chatbox.preview.next_page",
                                &[("seconds", seconds.to_string())],
                                cx,
                            )
                        })),
                ),
        )
        .into_any_element()
}
