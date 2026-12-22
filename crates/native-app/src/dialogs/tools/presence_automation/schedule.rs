//! `TimeRulesTab.tsx`: the schedule rules (list and editor), and the parts
//! of the editor both rule tabs share.

use gpui::{div, prelude::*, AnyElement, Context, Entity, SharedString, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::{Switch, ToggleGroup, ToggleGroupVariant};
use vrcx_0_native_kit::date_time_input::DateTimeInput;
use vrcx_0_native_kit::forms::label;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::layout::Empty;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{text, theme};

use super::model::{self, Rule, I18N_ROOT, PRIORITY_OPTIONS};
use super::widgets::{
    self, action_fields, choice_select, editor_panel, field_block, hint, rule_item, rule_list,
    split_layout, ActionHandlers, ActionValues, ItemProps, ListProps,
};
use super::{rule_id, set_text, shared, Field, PresenceDialog};

const FALLBACK_KEY: &str = "view.tools.social_automation.schedule_rule_default";

impl PresenceDialog {
    /// `PresenceScheduleDialog`'s body: `TimeRulesTab`.
    pub(super) fn schedule_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity();
        let tr = Self::tr(cx);
        let list_height = css(window.viewport_size().height) * 0.88 - 240.;
        let items: Vec<AnyElement> = self
            .rules
            .iter()
            .map(|rule| {
                let id = rule_id(rule);
                let window_values = model::get_time_window(rule);
                let badges = vec![
                    tr(model::priority_label_key_from_number(
                        model::rule_priority(rule),
                        "high",
                    )),
                    model::rule_action_summary(rule, &tr),
                    if model::has_game_running_condition(rule) {
                        tr(&format!("{I18N_ROOT}.only_when_game_running"))
                    } else {
                        String::new()
                    },
                ];
                let (select_id, toggle_id, remove_id) = (id.clone(), id.clone(), id.clone());
                rule_item(
                    ItemProps {
                        id: SharedString::from(format!("presence-time-{id}")),
                        selected: self.selected.as_deref() == Some(id.as_str()),
                        title: model::rule_title(rule, &tr, FALLBACK_KEY),
                        description: format!(
                            "{} - {} / {}",
                            window_values.start,
                            window_values.end,
                            model::days_summary(&window_values.days, &tr)
                        ),
                        badges,
                        enabled: enabled_of(rule),
                        disabled: self.loading,
                        remove_label: t(&format!("{I18N_ROOT}.remove_schedule_rule"), cx),
                    },
                    Self::handler(&this, move |d, _, cx| {
                        d.selected = Some(select_id.clone());
                        cx.notify();
                    }),
                    Self::changed(&this, move |d, checked: bool, _, cx| {
                        d.update_rule(&toggle_id, |r| set_enabled(r, checked), cx)
                    }),
                    Self::handler(&this, move |d, _, cx| d.remove_rule(&remove_id, cx)),
                    cx,
                )
            })
            .collect();
        let list = rule_list(
            ListProps {
                id: "presence-time-list",
                title: t(&format!("{I18N_ROOT}.schedule_rules"), cx),
                description: t(&format!("{I18N_ROOT}.schedule_rules_description"), cx),
                add_label: t(&format!("{I18N_ROOT}.add_rule"), cx),
                disabled: self.loading,
                empty_title: t("empty_state.schedule_rules_title", cx),
                empty_description: t("empty_state.schedule_rules_description", cx),
                max_height: list_height,
            },
            Self::handler(&this, |d, _, cx| {
                let label = t(&format!("{I18N_ROOT}.scheduled_presence_default"), cx);
                d.add_rule(model::create_time_rule(&label), cx);
            }),
            items,
            cx,
        );

        let selected = self.selected_rule().cloned();
        let (title, description, body) = match &selected {
            Some(rule) => {
                let window_values = model::get_time_window(rule);
                (
                    model::rule_title(rule, &tr, FALLBACK_KEY),
                    format!("{} - {}", window_values.start, window_values.end),
                    self.schedule_editor(rule, &this, cx),
                )
            }
            None => (
                t(&format!("{I18N_ROOT}.schedule_rule_default"), cx).to_string(),
                t("empty_state.schedule_rules_title", cx).to_string(),
                Empty::new(t("empty_state.schedule_rules_title", cx))
                    .description(t("empty_state.schedule_rules_description", cx))
                    .bordered()
                    .h(px(288.))
                    .into_any_element(),
            ),
        };
        split_layout(list, editor_panel(title, description, body, cx), window)
    }

    fn schedule_editor(&self, rule: &Rule, this: &Entity<Self>, cx: &gpui::App) -> AnyElement {
        let id = rule_id(rule);
        let window_values = model::get_time_window(rule);
        let disabled = self.loading;
        let p = theme(cx).palette().clone();

        // Name and priority.
        let name_priority = div()
            .flex()
            .gap(px(12.))
            .child(div().flex_1().min_w_0().child(field_block(
                t(&format!("{I18N_ROOT}.rule_name"), cx),
                TextInput::new(&self.name).disabled(disabled),
                cx,
            )))
            .child(div().flex_none().w(px(160.)).child(field_block(
                t(&format!("{I18N_ROOT}.priority"), cx),
                self.priority_select(rule, "high", 700, this, cx),
                cx,
            )));

        // Start and end.
        let times = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(
                        div().flex_1().min_w_0().child(field_block(
                            t(&format!("{I18N_ROOT}.start"), cx),
                            DateTimeInput::time("presence-time-start", &self.start)
                                .disabled(disabled)
                                .on_change({
                                    let changed =
                                        Self::changed(this, |d, value: String, window, cx| {
                                            d.field_changed(Field::Start, value, window, cx)
                                        });
                                    move |value, window, cx| changed(value, window, cx)
                                }),
                            cx,
                        )),
                    )
                    .child(
                        div().flex_1().min_w_0().child(field_block(
                            t(&format!("{I18N_ROOT}.end"), cx),
                            DateTimeInput::time("presence-time-end", &self.end)
                                .disabled(disabled)
                                .on_change({
                                    let changed =
                                        Self::changed(this, |d, value: String, window, cx| {
                                            d.field_changed(Field::End, value, window, cx)
                                        });
                                    move |value, window, cx| changed(value, window, cx)
                                }),
                            cx,
                        )),
                    ),
            )
            .child(hint(t(&format!("{I18N_ROOT}.same_start_end_hint"), cx), cx));

        // Days.
        let day_labels: Vec<SharedString> = model::DAY_OPTIONS
            .iter()
            .map(|(_, key)| t(key, cx))
            .collect();
        let selected_days: Vec<usize> = model::DAY_OPTIONS
            .iter()
            .enumerate()
            .filter(|(_, (day, _))| window_values.days.contains(day))
            .map(|(i, _)| i)
            .collect();
        let day_handler = Self::changed(this, {
            let id = id.clone();
            move |d, ix: usize, _, cx| {
                let day = model::DAY_OPTIONS[ix].0;
                d.update_rule(
                    &id,
                    |r| {
                        model::update_time_window(r, |w| {
                            if w.days.contains(&day) {
                                w.days.retain(|x| *x != day);
                            } else {
                                w.days.push(day);
                                w.days.sort_unstable();
                            }
                        })
                    },
                    cx,
                )
            }
        });
        let days = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(label(t(&format!("{I18N_ROOT}.days"), cx), cx))
            .child(hint(t(&format!("{I18N_ROOT}.run_every_day_hint"), cx), cx))
            .child(
                div().w_full().when(disabled, |el| el.opacity(0.5)).child(
                    ToggleGroup::new("presence-time-days", day_labels)
                        .variant(ToggleGroupVariant::Outline)
                        .separators()
                        .selected_many(selected_days)
                        .disabled_items(if disabled { vec![true; 7] } else { Vec::new() })
                        .on_select(move |ix, window, cx| day_handler(ix, window, cx)),
                ),
            );

        // The two gates.
        let game_id = id.clone();
        let restore_id = id.clone();
        let gates = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .border_t_1()
            .border_color(p.get("border"))
            .pt(px(16.))
            .child(switch_row(
                format!("{id}-game-running"),
                model::has_game_running_condition(rule),
                disabled,
                t(&format!("{I18N_ROOT}.only_when_game_running"), cx),
                t(
                    &format!("{I18N_ROOT}.only_when_game_running_description"),
                    cx,
                ),
                Self::changed(this, move |d, checked: bool, _, cx| {
                    d.update_rule(
                        &game_id,
                        |r| model::set_game_running_condition(r, checked),
                        cx,
                    )
                }),
                cx,
            ))
            .child(switch_row(
                format!("{id}-restore-previous"),
                model::should_restore_previous_state(rule),
                disabled,
                t(&format!("{I18N_ROOT}.restore_previous_status"), cx),
                t(
                    &format!("{I18N_ROOT}.restore_previous_status_description"),
                    cx,
                ),
                Self::changed(this, move |d, checked: bool, _, cx| {
                    d.update_rule(
                        &restore_id,
                        |mut r| {
                            r.insert("restorePreviousState".into(), Value::Bool(checked));
                            r
                        },
                        cx,
                    )
                }),
                cx,
            ));

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(name_priority)
            .child(times)
            .child(days)
            .child(gates)
            .child(action_fields(
                self.action_values(rule, cx),
                Self::action_handlers(this),
                cx,
            ))
            .into_any_element()
    }

    /// The priority `Select` (`priorityOptions`); `fallback` is the bucket
    /// and `fallback_number` the number a bad value maps to.
    pub(super) fn priority_select(
        &self,
        rule: &Rule,
        fallback: &str,
        fallback_number: i64,
        this: &Entity<Self>,
        cx: &gpui::App,
    ) -> AnyElement {
        let id = rule_id(rule);
        let value = model::priority_value_from_number(model::rule_priority(rule), fallback);
        let selected = PRIORITY_OPTIONS
            .iter()
            .position(|(v, _, _)| *v == value)
            .unwrap_or(0);
        let labels = shared(PRIORITY_OPTIONS.iter().map(|(_, key, _)| t(key, cx)));
        choice_select(
            "presence-rule-priority",
            labels,
            selected,
            160.,
            self.loading,
            Self::changed(this, move |d, ix: usize, _, cx| {
                let value = PRIORITY_OPTIONS.get(ix).map(|(v, _, _)| *v);
                let number = model::priority_number_from_value(value, fallback_number);
                d.update_rule(
                    &id,
                    |mut r| {
                        r.insert("priority".into(), Value::from(number));
                        r
                    },
                    cx,
                )
            }),
        )
    }

    /// The values of `PresenceRuleActionFields` for `rule`.
    pub(super) fn action_values(&self, rule: &Rule, cx: &gpui::App) -> ActionValues {
        let status = model::action_text(rule, "status");
        ActionValues {
            id_prefix: rule_id(rule),
            disabled: self.loading,
            status: if status.is_empty() {
                "no-change".into()
            } else {
                status
            },
            description_enabled: model::has_rule_action(rule, "statusDescription"),
            description: self.description.clone(),
            description_len: self.description.read(cx).value().chars().count(),
            pronouns_enabled: model::has_rule_action(rule, "pronouns"),
            pronouns: self.pronouns.clone(),
            pronouns_len: self.pronouns.read(cx).value().chars().count(),
        }
    }

    /// The `onStatusChange` and `on*EnabledChange` of the action fields.
    pub(super) fn action_handlers(this: &Entity<Self>) -> ActionHandlers {
        ActionHandlers {
            on_status: Self::changed(this, |d, value: String, _, cx| {
                d.update_selected(
                    |r| {
                        if value == "no-change" {
                            model::remove_rule_action(r, "status")
                        } else {
                            model::update_rule_action(r, &[("status", Value::from(value))])
                        }
                    },
                    cx,
                )
            }),
            on_description_enabled: Self::changed(this, |d, checked: bool, window, cx| {
                d.toggle_text_action("statusDescription", checked, window, cx)
            }),
            on_pronouns_enabled: Self::changed(this, |d, checked: bool, window, cx| {
                d.toggle_text_action("pronouns", checked, window, cx)
            }),
        }
    }

    /// Turning the signature or pronouns action on starts it empty.
    fn toggle_text_action(
        &mut self,
        key: &'static str,
        checked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if checked {
            let state = if key == "pronouns" {
                self.pronouns.clone()
            } else {
                self.description.clone()
            };
            set_text(&state, "", window, cx);
        }
        self.update_selected(
            |r| {
                if checked {
                    model::update_rule_action(r, &[(key, Value::from(""))])
                } else {
                    model::remove_rule_action(r, key)
                }
            },
            cx,
        );
    }
}

/// `rule.enabled !== false`.
pub(super) fn enabled_of(rule: &Rule) -> bool {
    rule.get("enabled") != Some(&Value::Bool(false))
}

pub(super) fn set_enabled(mut rule: Rule, enabled: bool) -> Rule {
    rule.insert("enabled".into(), Value::Bool(enabled));
    rule
}

/// A `Field orientation="horizontal"`: a switch, its label and a hint.
pub(super) fn switch_row(
    id: String,
    checked: bool,
    disabled: bool,
    title: SharedString,
    description: SharedString,
    on_change: widgets::Changed<bool>,
    cx: &gpui::App,
) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(px(8.))
        .child(
            div().pt(px(2.)).child(
                Switch::new(SharedString::from(id), checked)
                    .disabled(disabled)
                    .on_change(move |value, window, cx| on_change(value, window, cx)),
            ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(label(title, cx))
                .child(
                    div()
                        .text_size(px(text::XS))
                        .line_height(px(16.))
                        .child(hint(description, cx)),
                ),
        )
        .into_any_element()
}
