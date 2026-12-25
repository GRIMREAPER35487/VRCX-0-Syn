//! `AssistantTranscript.tsx`'s rows: `AssistantMessage` (the trace, the
//! approval and choice cards, the text, the screenshot strip and charts, an
//! error) and `AssistantFollowUps`.

use std::collections::{HashMap, HashSet};

use gpui::{
    div, prelude::*, AnyElement, App, FontWeight, HighlightStyle, InteractiveText, SharedString,
    StyledText, WeakEntity, Window,
};
use vrcx_0_native_kit::chat::{message, Bubble, BubbleVariant};
use vrcx_0_native_kit::components::{icon, spinner, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{format_pattern, local, parse_date};
use vrcx_0_native_kit::i18n::{current_locale, t, t_count, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_xl, text, theme};

use super::charts::assistant_charts;
use super::markdown::{assistant_markdown, streaming_marker};
use super::mentions::{mention_token, split_mentions, MentionSegment, MentionTarget};
use super::prompts::{brief_target, prompt_keys, DraftTopic};
use super::store::{
    ApprovalStatus, ChoiceStatus, FavoriteMoveItem, FavoriteMovePreview, Role, Screenshots,
    ToolStatus, UiApproval, UiChoice, UiMessage, UiToolCall,
};
use super::AssistantDialog;
use crate::entity::actions::{open_user, open_world, WorldTarget};

/// The screenshots of a strip, once loaded: file path and thumbnail path.
pub(super) type Strip = Vec<(String, Option<String>)>;

/// What the transcript's rows read, rebuilt every frame.
pub(super) struct Rows {
    pub dialog: WeakEntity<AssistantDialog>,
    pub messages: Vec<UiMessage>,
    pub busy: bool,
    pub open_traces: HashSet<String>,
    pub expanded_charts: HashSet<String>,
    pub picks: HashMap<String, String>,
    pub choice_errors: HashSet<String>,
    pub strips: HashMap<String, Strip>,
    pub friends: HashSet<String>,
}

impl Rows {
    /// The rows: one per message, and the pending line while the reply has
    /// not started.
    pub fn count(&self) -> usize {
        self.messages.len() + usize::from(self.awaiting_reply())
    }

    fn awaiting_reply(&self) -> bool {
        self.busy && self.messages.last().is_some_and(|m| m.role == Role::User)
    }

    pub fn render(&self, ix: usize, cx: &mut App) -> AnyElement {
        let body = match self.messages.get(ix) {
            Some(m) => self.message_row(ix, m, cx),
            None => trace_line(true, t("assistant.pending", cx), "assistant-pending", cx),
        };
        div()
            .w_full()
            .flex()
            .justify_center()
            .px(px(24.))
            .pt(px(if ix == 0 { 24. } else { 12. }))
            .pb(px(12.))
            .child(div().w_full().max_w(px(768.)).child(body))
            .into_any_element()
    }

    fn message_row(&self, ix: usize, m: &UiMessage, cx: &mut App) -> AnyElement {
        let user = m.role == Role::User;
        let has_text = !m.text.trim().is_empty();
        let entities: Vec<_> = m
            .tool_calls
            .iter()
            .flat_map(|c| c.entities.iter().cloned())
            .collect();
        let running = m.streaming
            && (!has_text || m.tool_calls.iter().any(|c| c.status == ToolStatus::Pending));
        let mut items: Vec<AnyElement> = Vec::new();
        if !m.tool_calls.is_empty() || running {
            items.push(self.trace(m, running, cx));
        }
        for call in &m.tool_calls {
            if let Some(approval) = call
                .approval
                .as_ref()
                .filter(|a| a.status == ApprovalStatus::Pending)
            {
                items.push(self.approval_card(call, approval, cx));
            }
        }
        for choice in &m.choices {
            items.push(self.choice_card(choice, m.streaming, cx));
        }
        if has_text {
            let content = if user {
                user_text(&m.id, &m.text, cx)
            } else {
                let mut el = div().w_full().child(assistant_markdown(
                    SharedString::from(format!("assistant-md-{}", m.id)),
                    &m.text,
                    &entities,
                    m.streaming,
                    cx,
                ));
                if m.streaming {
                    el = el.child(streaming_marker(cx));
                }
                el.into_any_element()
            };
            let bubble = Bubble::new(if user {
                BubbleVariant::User
            } else {
                BubbleVariant::Ghost
            });
            items.push(
                if user { bubble.end() } else { bubble }
                    .child(content)
                    .into_any_element(),
            );
        }
        if !user && !m.streaming {
            if let Some(strip) = m
                .tool_calls
                .iter()
                .rev()
                .find_map(|c| c.screenshots.as_ref())
            {
                items.push(self.screenshots(&m.id, strip, cx));
            }
            let dialog = self.dialog.clone();
            let id = m.id.clone();
            if let Some(charts) = assistant_charts(
                &m.id,
                &m.tool_calls,
                self.expanded_charts.contains(&m.id),
                move |window, cx| {
                    let id = id.clone();
                    let _ = dialog.update(cx, |d, cx| {
                        d.expanded_charts.insert(id);
                        d.list.remeasure();
                        cx.notify();
                    });
                    let _ = window;
                },
                cx,
            ) {
                items.push(charts);
            }
        }
        if let Some(error) = &m.error {
            items.push(
                Bubble::new(BubbleVariant::Destructive)
                    .paragraph(error.clone())
                    .into_any_element(),
            );
        }
        if ix + 1 == self.messages.len() && !self.busy {
            if let Some(follow) = self.follow_ups(m, cx) {
                items.push(follow);
            }
        }
        message(
            user,
            [div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .w_full()
                .min_w_0()
                .children(items)
                .into_any_element()],
        )
        .into_any_element()
    }

    // ---------------------------------------------------------- Trace

    fn trace(&self, m: &UiMessage, running: bool, cx: &mut App) -> AnyElement {
        if m.tool_calls.is_empty() {
            return trace_line(
                true,
                t("assistant.thinking", cx),
                format!("trace-{}", m.id),
                cx,
            );
        }
        let open = self.open_traces.contains(&m.id);
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let dialog = self.dialog.clone();
        let id = m.id.clone();
        let title = t(
            if running {
                "assistant.trace.working"
            } else {
                "assistant.trace.done"
            },
            cx,
        );
        let head = div()
            .id(SharedString::from(format!("trace-head-{}", m.id)))
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .on_click(move |_, _, cx| {
                let id = id.clone();
                let _ = dialog.update(cx, |d, cx| {
                    if !d.open_traces.remove(&id) {
                        d.open_traces.insert(id);
                    }
                    d.list.remeasure();
                    cx.notify();
                });
            })
            .child(summary_icon(running, &m.id, cx))
            .child(div().text_size(px(text::SM)).text_color(muted).child(title))
            .child(icon(
                if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                14.,
                muted,
            ));
        let mut col = div().flex().flex_col().gap(px(6.)).child(head);
        if open {
            let steps = m.tool_calls.iter().map(|call| {
                let action = tool_label(&call.name, cx);
                let (glyph, color) = match call.status {
                    ToolStatus::Pending => (None, muted),
                    ToolStatus::Done => (Some("check"), muted),
                    ToolStatus::Error => (Some("x"), p.get("destructive")),
                    ToolStatus::Denied => (Some("ban"), muted),
                };
                let label = if call.status == ToolStatus::Denied {
                    t_with(
                        "assistant.approval.declined",
                        &[("action", action.to_string())],
                        cx,
                    )
                } else {
                    action
                };
                let mark: AnyElement = match glyph {
                    Some(name) => icon(name, 14., color).into_any_element(),
                    None => spinner(format!("step-{}", call.id), cx).into_any_element(),
                };
                let line = div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(20.))
                    .text_size(px(text::XS))
                    .text_color(color)
                    .child(mark)
                    .child(label);
                if call.summary.is_empty() {
                    line.into_any_element()
                } else {
                    vrcx_0_native_kit::overlay::hint_tooltip(
                        SharedString::from(format!("step-tip-{}", call.id)),
                        line,
                        call.summary.clone(),
                    )
                    .into_any_element()
                }
            });
            col = col.children(steps);
        }
        col.into_any_element()
    }

    // ------------------------------------------------------- Approval

    fn approval_card(&self, call: &UiToolCall, approval: &UiApproval, cx: &mut App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let action = tool_label(&call.name, cx);
        let moving = approval.favorite_move.as_ref().map_or(0, |f| {
            f.items.iter().filter(|i| i.status == "wouldMove").count()
        });
        let answer = |approved: bool| {
            let dialog = self.dialog.clone();
            let (session, id) = (approval.session_id.clone(), approval.id.clone());
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                let (session, id) = (session.clone(), id.clone());
                let _ = dialog.update(cx, |d, cx| {
                    d.answer_approval(session, id, approved, window, cx)
                });
            }
        };
        let head = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .size(px(32.))
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded(radius_lg())
                    .bg(p.get("muted"))
                    .child(icon("shield-question-mark", 16., p.get("foreground"))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .font_weight(FontWeight::MEDIUM)
                            .child(t_with(
                                "assistant.approval.title",
                                &[("action", action.to_string())],
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .text_color(muted)
                            .child(t("assistant.approval.description", cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        Button::new(
                            format!("deny-{}", approval.id),
                            t("assistant.approval.deny", cx),
                        )
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_click(answer(false)),
                    )
                    .child(
                        Button::new(
                            format!("approve-{}", approval.id),
                            t(
                                if moving > 1 {
                                    "assistant.approval.approve_all"
                                } else {
                                    "assistant.approval.approve"
                                },
                                cx,
                            ),
                        )
                        .size(ButtonSize::Sm)
                        .on_click(answer(true)),
                    ),
            );
        let mut card = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .w_full()
            .p(px(12.))
            .rounded(radius_xl())
            .border_1()
            .border_color(p.get("border"))
            .child(head);
        if call.name == "favorite_move" {
            let kind = approval
                .favorite_move
                .as_ref()
                .map(|f| f.kind.clone())
                .or_else(|| {
                    approval
                        .fields
                        .iter()
                        .find(|f| f.name == "kind")
                        .map(|f| f.value.clone())
                })
                .unwrap_or_default();
            card = card.child(self.backup_notice(&kind, cx));
        }
        if let Some(preview) = &approval.favorite_move {
            card = card.child(favorite_move_list(&approval.id, preview, moving, cx));
        } else if !approval.fields.is_empty() {
            let rows = approval.fields.iter().map(|field| {
                div()
                    .flex()
                    .gap(px(12.))
                    .text_size(px(text::XS))
                    .child(
                        div()
                            .flex_none()
                            .text_color(muted)
                            .child(field_label(&field.name, cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family("Consolas")
                            .child(field.value.clone()),
                    )
            });
            card = card.child(div().flex().flex_col().gap(px(4.)).children(rows));
        }
        card.into_any_element()
    }

    fn backup_notice(&self, kind: &str, cx: &App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let page = match kind {
            "world" => Some("favorite-worlds"),
            "friend" => Some("favorite-friends"),
            "avatar" => Some("favorite-avatars"),
            _ => None,
        };
        let mut col = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(6.))
            .p(px(10.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .text_size(px(text::XS))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(icon("triangle-alert", 14., p.get("foreground")))
                    .child(t("assistant.approval.backup_hint", cx)),
            );
        if let Some(page) = page {
            let dialog = self.dialog.clone();
            col = col.child(
                Button::new("approval-backup", t("assistant.approval.backup_open", cx))
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Xs)
                    .on_click(move |_, window, cx| {
                        let _ = dialog.update(cx, |d, cx| {
                            d.close_and_navigate_with(page, &[("export", "1")], window, cx)
                        });
                    }),
            );
        }
        col.into_any_element()
    }

    // --------------------------------------------------------- Choice

    fn choice_card(&self, choice: &UiChoice, active: bool, cx: &mut App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        if choice.status != ChoiceStatus::Pending || !active {
            let picked = choice
                .candidates
                .iter()
                .find(|c| Some(&c.user_id) == choice.picked_user_id.as_ref());
            let line = match picked {
                Some(c) => t_with(
                    "assistant.choice.picked",
                    &[("name", c.display_name.clone())],
                    cx,
                ),
                None => t_with(
                    "assistant.choice.skipped",
                    &[("query", choice.query.clone())],
                    cx,
                ),
            };
            return div()
                .text_size(px(text::XS))
                .text_color(muted)
                .child(line)
                .into_any_element();
        }
        let picked = self.picks.get(&choice.id).cloned();
        let rows = choice.candidates.iter().map(|c| {
            let selected = picked.as_deref() == Some(c.user_id.as_str());
            let mut parts: Vec<String> = Vec::new();
            if c.is_friend {
                parts.push(t("assistant.choice.friend", cx).to_string());
            }
            parts.push(
                t_count(
                    "assistant.choice.encounters",
                    c.encounter_count,
                    &[("count", c.encounter_count.to_string())],
                    cx,
                )
                .to_string(),
            );
            if !c.last_seen.is_empty() {
                let date = parse_date(&c.last_seen)
                    .map(|d| {
                        format_pattern(
                            local(d),
                            "PP",
                            vrcx_0_native_kit::dates::calendar_locale_for_language(current_locale(
                                cx,
                            )),
                        )
                    })
                    .unwrap_or_else(|| c.last_seen.clone());
                parts.push(t_with("assistant.choice.last_seen", &[("date", date)], cx).to_string());
            }
            let dialog = self.dialog.clone();
            let (cid, uid) = (choice.id.clone(), c.user_id.clone());
            div()
                .id(SharedString::from(format!(
                    "choice-{}-{}",
                    choice.id, c.user_id
                )))
                .flex()
                .items_start()
                .gap(px(8.))
                .p(px(8.))
                .rounded(radius_lg())
                .cursor_pointer()
                .hover(|s| s.bg(p.get("state-hover-surface")))
                .on_click(move |_, _, cx| {
                    let (cid, uid) = (cid.clone(), uid.clone());
                    let _ = dialog.update(cx, |d, cx| {
                        d.picks.insert(cid.clone(), uid);
                        d.choice_errors.remove(&cid);
                        d.list.remeasure();
                        cx.notify();
                    });
                })
                .child(
                    div()
                        .mt(px(3.))
                        .flex()
                        .flex_none()
                        .size(px(14.))
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .border_1()
                        .border_color(p.get(if selected { "primary" } else { "input" }))
                        .when(selected, |el| {
                            el.child(div().size(px(8.)).rounded_full().bg(p.get("primary")))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(text::SM))
                                .font_weight(FontWeight::MEDIUM)
                                .child(c.display_name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(text::XS))
                                .text_color(muted)
                                .child(parts.join(" · ")),
                        ),
                )
        });
        let submit = {
            let dialog = self.dialog.clone();
            let (sid, cid, picked) = (choice.session_id.clone(), choice.id.clone(), picked.clone());
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                let (sid, cid, picked) = (sid.clone(), cid.clone(), picked.clone());
                let _ = dialog.update(cx, |d, cx| match picked {
                    Some(user) => d.answer_choice(sid, cid, Some(user), window, cx),
                    None => {
                        d.choice_errors.insert(cid);
                        d.list.remeasure();
                        cx.notify();
                    }
                });
            }
        };
        let skip = {
            let dialog = self.dialog.clone();
            let (sid, cid) = (choice.session_id.clone(), choice.id.clone());
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                let (sid, cid) = (sid.clone(), cid.clone());
                let _ = dialog.update(cx, |d, cx| d.answer_choice(sid, cid, None, window, cx));
            }
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .w_full()
            .p(px(16.))
            .rounded(radius_xl())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("card"))
            .child(
                div()
                    .text_size(px(text::SM))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t_with(
                        "assistant.choice.title",
                        &[("query", choice.query.clone())],
                        cx,
                    )),
            )
            .child(
                div()
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(t("assistant.choice.description", cx)),
            )
            .child(div().flex().flex_col().children(rows))
            .when(self.choice_errors.contains(&choice.id), |el| {
                el.child(
                    div()
                        .text_size(px(text::XS))
                        .text_color(p.get("destructive"))
                        .child(t("assistant.choice.required", cx)),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new(
                            format!("skip-{}", choice.id),
                            t("assistant.choice.skip", cx),
                        )
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_click(skip),
                    )
                    .child(
                        Button::new(
                            format!("confirm-{}", choice.id),
                            t("assistant.choice.confirm", cx),
                        )
                        .size(ButtonSize::Sm)
                        .on_click(submit),
                    ),
            )
            .into_any_element()
    }

    // ---------------------------------------------------- Screenshots

    fn screenshots(&self, message_id: &str, strip: &Screenshots, cx: &mut App) -> AnyElement {
        let key = strip.ids.join("\n");
        let images = self.strips.get(&key);
        let p = theme(cx).palette().clone();
        let thumbs = images.into_iter().flatten().map(|(path, thumb)| {
            let dialog = self.dialog.clone();
            let open_path = path.clone();
            let tile = div()
                // Two replies can show the same photo.
                .id(SharedString::from(format!("shot-{message_id}-{path}")))
                .flex()
                .size_full()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .rounded(radius_lg())
                .bg(p.get("muted"))
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    let _ = dialog.update(cx, |d, cx| {
                        d.close_and_navigate_with(
                            "tool-screenshot-metadata",
                            &[("path", open_path.as_str())],
                            window,
                            cx,
                        )
                    });
                });
            div().flex_none().w(px(132.)).h(px(88.)).child(match thumb {
                Some(thumb) => tile
                    .child(RemoteImage::new(thumb.clone()).size_hint(132.))
                    .into_any_element(),
                None => tile
                    .child(icon("image", 16., p.get("muted-foreground")))
                    .into_any_element(),
            })
        });
        let dialog = self.dialog.clone();
        let filter = strip.filter.to_string();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .w_full()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .min_h(px(64.))
                    .children(thumbs),
            )
            .child(
                Button::new(
                    format!("shots-all-{key}"),
                    t_with(
                        "assistant.screenshots.view_all",
                        &[("count", strip.total.to_string())],
                        cx,
                    ),
                )
                .icon("images")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Xs)
                .text_color(p.get("muted-foreground"))
                .on_click(move |_, window, cx| {
                    let filter = filter.clone();
                    let _ = dialog.update(cx, |d, cx| {
                        d.close_and_navigate_with(
                            "tool-screenshot-metadata",
                            &[("filter", filter.as_str())],
                            window,
                            cx,
                        )
                    });
                }),
            )
            .into_any_element()
    }

    // ------------------------------------------------------ Follow-ups

    fn follow_ups(&self, m: &UiMessage, cx: &App) -> Option<AnyElement> {
        let target = brief_target(m)?;
        let prompts = prompt_list(&target, self.friends.contains(&target.id), false, cx);
        if prompts.is_empty() {
            return None;
        }
        let p = theme(cx).palette().clone();
        let rows = prompts.into_iter().enumerate().map(|(i, (label, send))| {
            let dialog = self.dialog.clone();
            div()
                .id(SharedString::from(format!("follow-{i}")))
                .flex()
                .w_full()
                .items_center()
                .gap(px(10.))
                .px(px(8.))
                .py(px(6.))
                .rounded(radius_lg())
                .cursor_pointer()
                .text_size(px(text::SM))
                .hover(|s| s.bg(p.get("state-hover-surface")))
                .on_click(move |_, window, cx| {
                    let send = send.clone();
                    let _ = dialog.update(cx, |d, cx| d.send(send, window, cx));
                })
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .size(px(18.))
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .border_1()
                        .border_color(p.get("border"))
                        .text_size(px(11.))
                        .text_color(p.get("muted-foreground"))
                        .child((i + 1).to_string()),
                )
                .child(label)
        });
        Some(
            div()
                .w_full()
                .mt(px(4.))
                .pt(px(8.))
                .border_t_1()
                .border_color(p.alpha("border", 60.))
                .child(
                    div()
                        .px(px(8.))
                        .mb(px(4.))
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .child(t("assistant.follow_up.title", cx)),
                )
                .children(rows)
                .into_any_element(),
        )
    }
}

/// `usePrompts`: the label and the text (with the mention token) of each
/// prompt for `target`.
pub(super) fn prompt_list(
    target: &MentionTarget,
    is_friend: bool,
    include_brief: bool,
    cx: &App,
) -> Vec<(SharedString, String)> {
    prompts_for(
        Some(target),
        DraftTopic::Profile,
        is_friend,
        include_brief,
        cx,
    )
}

/// `usePrompts` for any topic and target.
pub(super) fn prompts_for(
    target: Option<&MentionTarget>,
    topic: DraftTopic,
    is_friend: bool,
    include_brief: bool,
    cx: &App,
) -> Vec<(SharedString, String)> {
    let name = target.map(|t| t.name.clone()).unwrap_or_default();
    let token = target.map(mention_token).unwrap_or_default();
    prompt_keys(target, topic, is_friend, include_brief)
        .into_iter()
        .map(|key| {
            (
                t_with(key, &[("mention", name.clone())], cx),
                t_with(key, &[("mention", token.clone())], cx).to_string(),
            )
        })
        .collect()
}

fn tool_label(name: &str, cx: &App) -> SharedString {
    label_or_name("assistant.tools", name, cx)
}

fn field_label(name: &str, cx: &App) -> SharedString {
    label_or_name("assistant.approval.fields", name, cx)
}

/// The translation of `{prefix}.{name}`, or `name` itself when there is none.
fn label_or_name(prefix: &str, name: &str, cx: &App) -> SharedString {
    let key = format!("{prefix}.{name}");
    let label = t(&key, cx);
    if label.as_ref() == key {
        name.to_string().into()
    } else {
        label
    }
}

fn summary_icon(running: bool, id: &str, cx: &App) -> AnyElement {
    if running {
        spinner(format!("trace-spin-{id}"), cx).into_any_element()
    } else {
        icon("sparkles", 14., theme(cx).palette().get("muted-foreground")).into_any_element()
    }
}

/// `TraceLine` with an icon and a title.
fn trace_line(running: bool, title: SharedString, id: impl Into<String>, cx: &App) -> AnyElement {
    let id = id.into();
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(text::SM))
        .text_color(theme(cx).palette().get("muted-foreground"))
        .child(summary_icon(running, &id, cx))
        .child(title)
        .into_any_element()
}

fn group_label(group: &super::store::FavoriteGroup) -> String {
    if group.display_name.is_empty() {
        group.name.clone()
    } else {
        group.display_name.clone()
    }
}

fn favorite_move_list(
    id: &str,
    preview: &FavoriteMovePreview,
    moving: usize,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let note = |item: &FavoriteMoveItem| -> Option<String> {
        match item.status.as_str() {
            "alreadyInTarget" => {
                Some(t("assistant.approval.favorite_move.already_in_target", cx).to_string())
            }
            "notFavorited" => {
                Some(t("assistant.approval.favorite_move.not_favorited", cx).to_string())
            }
            _ => item.source.as_ref().map(|s| {
                t_with(
                    "assistant.approval.favorite_move.source",
                    &[("group", group_label(s))],
                    cx,
                )
                .to_string()
            }),
        }
    };
    let rows = preview.items.iter().map(|item| {
        let dim = item.status != "wouldMove";
        div()
            .flex()
            .items_baseline()
            .justify_between()
            .gap(px(12.))
            .when(dim, |el| el.text_color(p.get("muted-foreground")))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(item.name.clone().unwrap_or_else(|| item.entity_id.clone())),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(p.get("muted-foreground"))
                    .children(note(item)),
            )
    });
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .w_full()
        .text_size(px(text::XS))
        .child(div().font_weight(FontWeight::MEDIUM).child(t_with(
            "assistant.approval.favorite_move.summary",
            &[
                ("target", group_label(&preview.target)),
                ("count", moving.to_string()),
            ],
            cx,
        )))
        .child(
            ScrollArea::new(SharedString::from(format!("favorite-move-{id}")))
                .max_h(px(224.))
                .child(div().flex().flex_col().gap(px(4.)).children(rows)),
        )
        .into_any_element()
}

/// `MentionText`: the user's words with each mention as a chip.
fn user_text(id: &str, source: &str, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let style = HighlightStyle {
        color: Some(p.get("foreground")),
        font_weight: Some(FontWeight::MEDIUM),
        background_color: Some(p.get("state-hover-surface")),
        ..Default::default()
    };
    let mut display = String::new();
    let mut highlights = Vec::new();
    let mut ranges = Vec::new();
    let mut targets = Vec::new();
    for segment in split_mentions(source) {
        match segment {
            MentionSegment::Text(text) => display.push_str(&text),
            MentionSegment::Mention(target) => {
                let start = display.len();
                display.push('@');
                display.push_str(&target.name);
                highlights.push((start..display.len(), style));
                ranges.push(start..display.len());
                targets.push(target);
            }
        }
    }
    InteractiveText::new(
        SharedString::from(format!("user-text-{id}")),
        StyledText::new(display).with_highlights(highlights),
    )
    .on_click(ranges, move |index, window, cx| {
        let Some(target) = targets.get(index) else {
            return;
        };
        if target.kind == "world" {
            open_world(
                WorldTarget {
                    target: target.id.clone(),
                    ..Default::default()
                },
                window,
                cx,
            );
        } else {
            open_user((target.id.clone(), String::new()), window, cx);
        }
    })
    .into_any_element()
}
