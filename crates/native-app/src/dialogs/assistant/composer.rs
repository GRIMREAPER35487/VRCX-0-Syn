//! `Composer.tsx`, `MentionMenu.tsx` and the `RuntimeToolbar` of
//! `AssistantDialog.tsx`: the prompt field with the `@` friend menu, the
//! suggestion chips, and the model, reasoning effort and analysis mode menus
//! (opened upwards, like the dropdowns with `side="top"`).

use gpui::{
    div, prelude::*, AnyElement, Context, Focusable as _, FontWeight, KeyDownEvent, MouseButton,
    SharedString, Window,
};
use gpui_component::input::{Enter, InputState, MoveDown, MoveUp, Textarea};
use vrcx_0_assistant::PlaybookMode;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{text_input, TEXT_ENTRY_CONTEXT};
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, radius_xl, text, theme, Palette};

use super::logic::{model_reasoning, show_reasoning_effort, valid_reasoning_efforts};
use super::mentions::{encode_mentions, find_mention_query, MentionTarget};
use super::{AssistantDialog, Health, Menu};
use crate::entity::user::UserListItem;

const MENTION_CANDIDATE_LIMIT: usize = 8;
const MODES: [(PlaybookMode, &str); 3] = [
    (PlaybookMode::Auto, "assistant.settings.playbook_mode_auto"),
    (
        PlaybookMode::Guided,
        "assistant.settings.playbook_mode_guided",
    ),
    (PlaybookMode::Open, "assistant.settings.playbook_mode_open"),
];

/// The next highlighted row of an `n`-row menu, wrapping at both ends.
fn step_index(index: usize, n: usize, down: bool) -> usize {
    if down {
        (index + 1) % n
    } else {
        (index + n - 1) % n
    }
}

/// The `@query` being typed: where it starts and the text after the `@`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MentionQuery {
    pub start: usize,
    pub query: String,
}

/// A friend the menu offers.
#[derive(Clone)]
pub(super) struct Candidate {
    pub id: String,
    pub name: String,
    pub image: String,
}

impl AssistantDialog {
    // -------------------------------------------------------- Mentions

    /// The friends matching the query: names starting with it first.
    pub(super) fn mention_candidates(&self, cx: &gpui::App) -> Vec<Candidate> {
        let Some(mention) = self
            .mention
            .as_ref()
            .filter(|m| self.mention_dismissed != Some(m.start))
        else {
            return Vec::new();
        };
        let query = mention.query.to_lowercase();
        let session = self.session.read(cx);
        let (mut prefixed, mut matches) = (Vec::new(), Vec::new());
        for id in session.roster.order() {
            let Some(friend) = session.roster.friends.get(id) else {
                continue;
            };
            let name = friend.display_name.to_lowercase();
            if !name.contains(&query) {
                continue;
            }
            let candidate = Candidate {
                id: friend.id.clone(),
                name: friend.display_name.clone(),
                image: friend.icon_url.clone(),
            };
            if name.starts_with(&query) {
                prefixed.push(candidate);
            } else {
                matches.push(candidate);
            }
        }
        prefixed.extend(matches);
        prefixed.truncate(MENTION_CANDIDATE_LIMIT);
        prefixed
    }

    /// `syncMention`.
    pub(super) fn sync_mention(&mut self, cx: &mut Context<Self>) {
        let (value, caret) = {
            let input = self.input.read(cx);
            (input.value().to_string(), input.cursor())
        };
        let next =
            find_mention_query(&value, caret).map(|(start, query)| MentionQuery { start, query });
        if next.is_none() {
            self.mention_dismissed = None;
        }
        if self.mention != next {
            self.mention = next;
            self.mention_index = 0;
            cx.notify();
        }
    }

    /// `replaceRange`: the text with `start..end` replaced, the caret after.
    fn replace_range(
        &mut self,
        start: usize,
        end: usize,
        insert: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = self.input.read(cx).value().to_string();
        let (start, end) = (start.min(value.len()), end.min(value.len()));
        let next = format!("{}{}{}", &value[..start], insert, &value[end..]);
        let caret = start + insert.len();
        self.input.update(cx, |input, cx| {
            input.set_value(next, window, cx);
            input.set_selected_range(caret..caret, cx);
            input.focus(window, cx);
        });
        self.sync_mention(cx);
    }

    /// `pickFriend`.
    pub(super) fn pick_friend(
        &mut self,
        friend: &Candidate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mention) = self.mention.take() else {
            return;
        };
        self.mentions.insert(
            friend.name.clone(),
            MentionTarget {
                kind: "user",
                id: friend.id.clone(),
                name: friend.name.clone(),
            },
        );
        self.replace_range(
            mention.start,
            mention.start + 1 + mention.query.len(),
            &format!("@{} ", friend.name),
            window,
            cx,
        );
    }

    /// `startMention`: the `@` button.
    fn start_mention(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (value, caret, end) = {
            let input = self.input.read(cx);
            let range = input.selected_range();
            (input.value().to_string(), range.start, range.end)
        };
        let spacer = if caret > 0
            && value[..caret]
                .chars()
                .next_back()
                .is_some_and(|c| !c.is_whitespace())
        {
            " "
        } else {
            ""
        };
        self.mention_dismissed = None;
        self.replace_range(caret, end, &format!("{spacer}@"), window, cx);
    }

    /// Moves the mention menu's highlight. `false` when the menu is closed,
    /// so the field keeps its caret movement.
    fn step_mention(&mut self, down: bool, cx: &mut Context<Self>) -> bool {
        let n = self.mention_candidates(cx).len();
        if n == 0 {
            return false;
        }
        self.mention_index = step_index(self.mention_index, n, down);
        cx.notify();
        true
    }

    /// Picks the highlighted friend. `false` when the menu is closed.
    fn pick_highlighted_mention(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let candidates = self.mention_candidates(cx);
        if candidates.is_empty() {
            return false;
        }
        if let Some(friend) = candidates.get(self.mention_index) {
            self.pick_friend(friend, window, cx);
        }
        true
    }

    /// Whether another of the dialog's text fields has the keyboard.
    fn other_field_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        let focused =
            |input: &gpui::Entity<InputState>| input.read(cx).focus_handle(cx).is_focused(window);
        (self.menu == Some(Menu::Model) && focused(&self.model_search))
            || self.renaming.as_ref().is_some_and(|r| focused(&r.input))
    }

    /// `submit`.
    pub(super) fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.input.read(cx).value().to_string();
        let text = value.trim();
        if text.is_empty() || !self.has_runtime() {
            return;
        }
        let encoded = encode_mentions(text, &self.mentions);
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.mentions.clear();
        self.mention = None;
        self.send(encoded, window, cx);
    }

    /// The composer's key handling, ahead of the field: the mention menu's
    /// Tab and Escape (its arrows and Enter are the field's actions), Escape in the open menus and the title
    /// editor, and `1`-`4` for the follow-up prompts. `true` when handled.
    pub(super) fn handle_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = &event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            if self.renaming.is_some() {
                self.finish_rename(false, window, cx);
                return true;
            }
            if self.menu.is_some() || self.row_menu.is_some() {
                self.menu = None;
                self.row_menu = None;
                cx.notify();
                return true;
            }
        }
        let candidates = self.mention_candidates(cx);
        if !candidates.is_empty() {
            match key {
                "tab" if !m.shift => return self.pick_highlighted_mention(window, cx),
                "escape" => {
                    self.mention_dismissed = self.mention.as_ref().map(|q| q.start);
                    cx.notify();
                    return true;
                }
                _ => {}
            }
        }
        if !m.control && !m.platform && !m.alt && !m.shift {
            if let Ok(digit) = key.parse::<usize>() {
                if digit >= 1
                    && self.input.read(cx).value().is_empty()
                    && !self.other_field_focused(window, cx)
                {
                    if let Some((_, text)) = self.follow_up_prompts(cx).into_iter().nth(digit - 1) {
                        self.send(text, window, cx);
                        return true;
                    }
                }
            }
        }
        false
    }

    // --------------------------------------------------------- Render

    pub(super) fn composer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let this = cx.weak_entity();
        let busy = self.busy();
        let disabled = !self.has_runtime();
        let focused = self.input.read(cx).focus_handle(cx).is_focused(window);
        let empty = self.input.read(cx).value().trim().is_empty();
        let suggestions = self.suggestions(cx);
        let chips = (!suggestions.is_empty()).then(|| {
            let chips = suggestions
                .into_iter()
                .enumerate()
                .map(|(i, (label, send))| {
                    let this = this.clone();
                    div()
                        .id(SharedString::from(format!("suggestion-{i}")))
                        .flex_none()
                        .px(px(12.))
                        .py(px(5.))
                        .rounded_full()
                        .border_1()
                        .border_color(p.get("border"))
                        .text_size(px(text::SM))
                        .text_color(muted)
                        .cursor_pointer()
                        .hover(|s| {
                            s.text_color(p.get("foreground"))
                                .bg(p.get("state-hover-surface"))
                        })
                        .on_click(move |_, window, cx| {
                            let send = send.clone();
                            let _ = this.update(cx, |d, cx| d.send(send, window, cx));
                        })
                        .child(label)
                });
            div().mb(px(8.)).child(
                ScrollArea::new("assistant-suggestions")
                    .horizontal()
                    .w_full()
                    .h(px(36.))
                    .child(div().flex().flex_none().gap(px(8.)).children(chips)),
            )
        });
        let candidates = self.mention_candidates(cx);
        let mention_menu = (!candidates.is_empty()).then(|| {
            let rows = candidates.iter().enumerate().map(|(i, friend)| {
                let this = this.clone();
                let picked = friend.clone();
                div()
                    .id(SharedString::from(format!("mention-{}", friend.id)))
                    .flex()
                    .w_full()
                    .rounded(radius_lg())
                    .when(i == self.mention_index, |el| {
                        el.bg(p.get("state-hover-surface"))
                    })
                    // `onMouseDown preventDefault`: the field keeps focus.
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        let picked = picked.clone();
                        let _ = this.update(cx, |d, cx| d.pick_friend(&picked, window, cx));
                    })
                    .child(
                        UserListItem::new(
                            format!("mention-row-{}", friend.id),
                            friend.name.clone(),
                        )
                        .image(friend.image.clone())
                        .hover_disabled(true),
                    )
            });
            div()
                .absolute()
                .bottom_full()
                .left_0()
                .mb(px(8.))
                .w(px(288.))
                .p(px(4.))
                .rounded(radius_xl())
                .border_1()
                .border_color(p.alpha("border", 70.))
                .bg(p.get("popover"))
                .text_color(p.get("popover-foreground"))
                .shadow_md()
                .occlude()
                .children(rows)
        });
        let send_button = if busy {
            hint_tooltip(
                "assistant-stop-tip",
                Button::new("assistant-stop", "")
                    .icon("square")
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::IconSm)
                    .on_click({
                        let this = this.clone();
                        move |_, window, cx| {
                            let _ = this.update(cx, |d, cx| d.cancel(window, cx));
                        }
                    }),
                t("assistant.stop", cx),
            )
            .into_any_element()
        } else {
            hint_tooltip(
                "assistant-send-tip",
                Button::new("assistant-send", "")
                    .icon("arrow-up")
                    .size(ButtonSize::IconSm)
                    .disabled(disabled || empty)
                    .on_click({
                        let this = this.clone();
                        move |_, window, cx| {
                            let _ = this.update(cx, |d, cx| d.submit(window, cx));
                        }
                    }),
                t("assistant.send", cx),
            )
            .into_any_element()
        };
        let fill = if theme(cx).is_dark() {
            p.get("input/30")
        } else {
            gpui::transparent_black()
        };
        let group = div()
            .flex()
            .flex_col()
            .w_full()
            .rounded(px(16.))
            .border_1()
            .border_color(if focused {
                p.get("ring")
            } else {
                p.alpha("border", 70.)
            })
            .bg(fill)
            .shadow_sm()
            .when(disabled, |el| el.opacity(0.6))
            .child(
                div()
                    .key_context(TEXT_ENTRY_CONTEXT)
                    .px(px(14.))
                    .pt(px(12.))
                    .max_h(px(192.))
                    // The field consumes these actions before any key
                    // listener, so the open mention menu takes them first.
                    .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                        if this.step_mention(false, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                        if this.step_mention(true, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .capture_action(cx.listener(|this, action: &Enter, window, cx| {
                        if !action.shift
                            && !this.input.read(cx).is_composing()
                            && this.pick_highlighted_mention(window, cx)
                        {
                            cx.stop_propagation();
                        }
                    }))
                    .child(
                        Textarea::new(&self.input)
                            .w_full()
                            .border_0()
                            .bg(gpui::transparent_black()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .p(px(8.))
                    .child(hint_tooltip(
                        "assistant-mention-tip",
                        Button::new("assistant-mention", "")
                            .icon("at-sign")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::IconSm)
                            .disabled(disabled)
                            .on_click(move |_, window, cx| {
                                let _ = this.update(cx, |d, cx| d.start_mention(window, cx));
                            }),
                        t("assistant.mention.add", cx),
                    ))
                    .child(self.runtime_toolbar(window, cx))
                    .child(div().ml_auto().child(send_button)),
            );
        div()
            .w_full()
            .flex()
            .justify_center()
            .px(px(24.))
            .pb(px(12.))
            .child(
                div()
                    .w_full()
                    .max_w(px(768.))
                    .children(chips)
                    .child(div().relative().children(mention_menu).child(group))
                    .child(
                        div()
                            .mt(px(8.))
                            .text_center()
                            .text_size(px(11.))
                            .text_color(p.alpha("muted-foreground", 70.))
                            .child(t("assistant.disclaimer", cx)),
                    ),
            )
            .into_any_element()
    }

    // ---------------------------------------------------- Runtime toolbar

    fn runtime_toolbar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let this = cx.weak_entity();
        let guided = self.selection.mode == PlaybookMode::Guided;
        let amber = gpui::hsla(38. / 360., 0.92, 0.50, 1.);
        let dot = match self.health {
            Health::Checking => amber,
            Health::Ok => gpui::hsla(160. / 360., 0.84, 0.39, 1.),
            Health::Error => p.get("destructive"),
            Health::Unconfigured => p.alpha("muted-foreground", 50.),
        };
        let toggle = |menu: Menu, this: gpui::WeakEntity<AssistantDialog>| {
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                let _ = this.update(cx, |d, cx| {
                    d.menu = if d.menu == Some(menu) {
                        None
                    } else {
                        Some(menu)
                    };
                    if d.menu == Some(Menu::Model) {
                        d.refresh_endpoints(cx);
                    }
                    cx.notify();
                });
            }
        };
        let model_label: SharedString = match self.selection.model.as_deref() {
            Some(model) if !model.is_empty() => model.to_string().into(),
            _ => t("assistant.runtime.model_unset", cx),
        };
        // The model picker: `InputGroupButton size="sm"` with the health dot.
        let model_button = div()
            .id("assistant-model")
            .flex()
            .h(px(28.))
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .rounded(radius_md())
            .cursor_pointer()
            .text_size(px(text::SM))
            .text_color(p.get("foreground"))
            .hover(|s| s.bg(p.get("accent")))
            .on_click(toggle(Menu::Model, this.clone()))
            .child(div().size(px(8.)).flex_none().rounded_full().bg(dot))
            .child(div().max_w(px(192.)).truncate().child(model_label));
        let model = div()
            .relative()
            .capture_any_mouse_down(cx.listener(|d, _, _, _| d.press_trigger(Menu::Model)))
            .child(hint_tooltip(
                "assistant-health-tip",
                model_button,
                t(self.health.label_key(), cx),
            ))
            .when(self.menu == Some(Menu::Model), |el| {
                el.child(self.model_menu(window, cx))
            });
        // The reasoning effort picker.
        let endpoint = self.selected_endpoint();
        let show_effort = show_reasoning_effort(endpoint, self.selection.model.as_deref());
        let effort = show_effort.then(|| {
            let reasoning = model_reasoning(endpoint, self.selection.model.as_deref());
            let options = valid_reasoning_efforts(reasoning);
            let current = self.effective_effort();
            let provider_default = t("assistant.runtime.reasoning_effort_provider_default", cx);
            let label = if current.is_empty() {
                provider_default.clone()
            } else {
                current.clone().into()
            };
            div()
                .relative()
                .capture_any_mouse_down(cx.listener(|d, _, _, _| d.press_trigger(Menu::Effort)))
                .child(hint_tooltip(
                    "assistant-effort-tip",
                    Button::new("assistant-effort", label)
                        .icon("brain")
                        .icon_end("chevron-down")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .on_click(toggle(Menu::Effort, this.clone())),
                    t("assistant.runtime.reasoning_effort", cx),
                ))
                .when(self.menu == Some(Menu::Effort), |el| {
                    let mut rows = vec![(String::new(), provider_default.to_string())];
                    rows.extend(options.iter().map(|o| (o.clone(), o.clone())));
                    el.child(menu_panel(
                        192.,
                        &p,
                        this.clone(),
                        div()
                            .flex()
                            .flex_col()
                            .child(menu_label(t("assistant.runtime.reasoning_effort", cx), &p))
                            .children(rows.into_iter().map(|(value, label)| {
                                let this = this.clone();
                                let selected = value == current;
                                radio_row(
                                    format!("effort-{value}"),
                                    label,
                                    selected,
                                    &p,
                                    move |_, window, cx| {
                                        let value = value.clone();
                                        let _ = this.update(cx, |d, cx| {
                                            d.menu = None;
                                            d.set_reasoning_effort(value, window, cx);
                                        });
                                    },
                                )
                            })),
                    ))
                })
        });
        // The analysis mode and settings.
        let mode_label: SharedString = if guided {
            t("assistant.runtime.guided_badge", cx)
        } else {
            SharedString::default()
        };
        let mode_button = Button::new("assistant-mode", mode_label)
            .icon("settings-2")
            .variant(ButtonVariant::Ghost)
            .size(if guided {
                ButtonSize::Sm
            } else {
                ButtonSize::IconSm
            })
            .when(guided, |b| b.text_color(amber))
            .on_click(toggle(Menu::Mode, this.clone()));
        let mode = div()
            .relative()
            .capture_any_mouse_down(cx.listener(|d, _, _, _| d.press_trigger(Menu::Mode)))
            .child(hint_tooltip(
                "assistant-mode-tip",
                mode_button,
                t(
                    if guided {
                        "assistant.runtime.guided_hint"
                    } else {
                        "assistant.runtime.title"
                    },
                    cx,
                ),
            ))
            .when(self.menu == Some(Menu::Mode), |el| {
                let scope = t(
                    if self.store.active.is_some() {
                        "assistant.runtime.scope_session"
                    } else {
                        "assistant.runtime.scope_default"
                    },
                    cx,
                );
                let current = self.selection.mode;
                let rows = MODES.iter().map(|(mode, key)| {
                    let (this, mode) = (this.clone(), *mode);
                    radio_row(
                        format!("mode-{key}"),
                        t(key, cx).to_string(),
                        mode == current,
                        &p,
                        move |_, window, cx| {
                            let _ = this.update(cx, |d, cx| {
                                d.menu = None;
                                d.update_runtime(None, None, Some(mode), window, cx);
                            });
                        },
                    )
                });
                let settings = {
                    let this = this.clone();
                    div()
                        .id("assistant-more-settings")
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(radius_lg())
                        .cursor_pointer()
                        .text_size(px(text::SM))
                        .hover(|s| s.bg(p.get("accent")))
                        .on_click(move |_, window, cx| {
                            let _ = this.update(cx, |d, cx| d.open_settings(window, cx));
                        })
                        .child(t("assistant.runtime.more_settings", cx))
                        .child(div().ml_auto().child(icon("arrow-up-right", 16., muted)))
                };
                el.child(menu_panel(
                    256.,
                    &p,
                    this.clone(),
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .px(px(6.))
                                .py(px(4.))
                                .text_size(px(text::XS))
                                .text_color(muted)
                                .child(scope),
                        )
                        .child(separator(&p))
                        .child(menu_label(t("assistant.runtime.playbook_mode", cx), &p))
                        .children(rows)
                        .when(guided, |el| {
                            el.child(
                                div()
                                    .px(px(6.))
                                    .py(px(4.))
                                    .text_size(px(text::XS))
                                    .text_color(amber)
                                    .child(t("assistant.runtime.guided_hint", cx)),
                            )
                        })
                        .child(separator(&p))
                        .child(settings),
                ))
            });
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(model)
            .children(effort)
            .child(mode)
            .into_any_element()
    }

    /// Called for a press on `menu`'s trigger, before the menu hears of it.
    fn press_trigger(&mut self, menu: Menu) {
        if self.menu == Some(menu) {
            self.menu_trigger_pressed = true;
        }
    }

    /// `RuntimeModelSelect`'s list: the models by endpoint, filtered by the
    /// search field.
    fn model_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let this = cx.weak_entity();
        let query = self.model_search.read(cx).value().to_lowercase();
        let current = (
            self.selection.endpoint_id.clone(),
            self.selection.model.clone(),
        );
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut height = 0f32;
        for endpoint in self.endpoints.iter().filter(|e| !e.models.is_empty()) {
            let models: Vec<&String> = endpoint
                .models
                .iter()
                .filter(|m| m.to_lowercase().contains(&query))
                .collect();
            if models.is_empty() {
                continue;
            }
            rows.push(menu_label(endpoint.name.clone().into(), &p).into_any_element());
            height += 28.;
            for model in models {
                let selected = current.0.as_deref() == Some(endpoint.id.as_str())
                    && current.1.as_deref() == Some(model.as_str());
                let (this, id, model) = (this.clone(), endpoint.id.clone(), model.clone());
                rows.push(
                    radio_row(
                        format!("model-{}-{}", endpoint.id, model),
                        model.clone(),
                        selected,
                        &p,
                        move |_, window, cx| {
                            let (id, model) = (id.clone(), model.clone());
                            let _ = this.update(cx, |d, cx| {
                                d.menu = None;
                                d.update_runtime(Some(id), Some(model), None, window, cx);
                            });
                        },
                    )
                    .into_any_element(),
                );
                height += 32.;
            }
        }
        let body: AnyElement = if rows.is_empty() {
            div()
                .px(px(8.))
                .py(px(12.))
                .text_center()
                .text_size(px(text::SM))
                .text_color(muted)
                .child(t("assistant.runtime.model_unset", cx))
                .into_any_element()
        } else {
            ScrollArea::new("assistant-model-list")
                .w_full()
                .h(px(height.min(260.)))
                .child(div().flex().flex_col().children(rows))
                .into_any_element()
        };
        menu_panel(
            288.,
            &p,
            this,
            div()
                .flex()
                .flex_col()
                .child(div().p(px(4.)).child(text_input(
                    &self.model_search,
                    None,
                    false,
                    window,
                    cx,
                )))
                .child(body),
        )
    }
}

// ------------------------------------------------------------ Menu parts

/// A menu opening upwards over its trigger (`DropdownMenuContent
/// side="top"`).
fn menu_panel(
    width: f32,
    p: &Palette,
    this: gpui::WeakEntity<AssistantDialog>,
    content: impl IntoElement,
) -> AnyElement {
    div()
        .absolute()
        .bottom_full()
        .left_0()
        .mb(px(6.))
        .w(px(width))
        .p(px(4.))
        .rounded(radius_lg())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("popover"))
        .text_color(p.get("popover-foreground"))
        .shadow_md()
        .occlude()
        .on_mouse_down_out(move |_, _, cx| {
            let _ = this.update(cx, |d, cx| {
                if !std::mem::take(&mut d.menu_trigger_pressed) && d.menu.take().is_some() {
                    cx.notify();
                }
            });
        })
        .child(content)
        .into_any_element()
}

fn menu_label(label: SharedString, p: &Palette) -> gpui::Div {
    div()
        .px(px(6.))
        .py(px(4.))
        .text_size(px(text::XS))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.get("muted-foreground"))
        .child(label)
}

fn separator(p: &Palette) -> gpui::Div {
    div().my(px(4.)).h(px(1.)).bg(p.get("border"))
}

/// `DropdownMenuRadioItem`: the label, a check on the right when picked.
fn radio_row(
    id: String,
    label: String,
    selected: bool,
    p: &Palette,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id))
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(8.))
        .py(px(6.))
        .rounded(radius_lg())
        .cursor_pointer()
        .text_size(px(text::SM))
        .hover(|s| s.bg(p.get("accent")))
        .on_click(on_click)
        .child(div().flex_1().min_w_0().truncate().child(label))
        .when(selected, |el| {
            el.child(icon("check", 16., p.get("foreground")))
        })
}

#[cfg(test)]
mod tests {
    use super::step_index;

    #[test]
    fn mention_highlight_wraps() {
        assert_eq!(step_index(0, 3, false), 2);
        assert_eq!(step_index(2, 3, true), 0);
        assert_eq!(step_index(1, 3, true), 2);
    }
}
