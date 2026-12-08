//! `ContextRulesTab.tsx` and `FriendMultiSelect.tsx`: the instance rules
//! (list and editor).

use gpui::{div, prelude::*, AnyElement, Context, Entity, SharedString, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, Button, ButtonVariant};
use vrcx_0_native_kit::forms::label;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::layout::{Empty, ScrollArea};
use vrcx_0_native_kit::overlay::{Align, Popover};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::model::{self, Choice, Rule, CONTEXT_PRESETS, I18N_ROOT};
use super::schedule::{enabled_of, set_enabled};
use super::widgets::{
    action_fields, choice_select, editor_panel, field_block, hint, rule_item, rule_list,
    split_layout, Changed, CheckList, ItemProps, ListProps,
};
use super::{rule_id, shared, PresenceDialog};

const FALLBACK_KEY: &str = "view.tools.social_automation.room_rule_default";
/// `FriendMultiSelectList`'s `limit`.
const FRIEND_LIMIT: usize = 100;

impl PresenceDialog {
    /// `PresenceRoomRulesDialog`'s body: `ContextRulesTab`.
    pub(super) fn rooms_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self
            .selected_rule()
            .is_some_and(|r| model::preset_of(r) == "inSelectedGroupInstances")
        {
            self.ensure_joined_groups(cx);
        }
        let this = cx.entity();
        let list_height = css(window.viewport_size().height) * 0.88 - 240.;
        let items: Vec<AnyElement> = {
            let tr = Self::tr(cx);
            self.rules
                .iter()
                .map(|rule| {
                    let id = rule_id(rule);
                    let badges = vec![
                        tr(model::priority_label_key_from_number(
                            model::rule_priority(rule),
                            "medium",
                        )),
                        model::rule_action_summary(rule, &tr),
                    ];
                    let preset = model::preset_of(rule);
                    let (select_id, toggle_id, remove_id) = (id.clone(), id.clone(), id.clone());
                    rule_item(
                        ItemProps {
                            id: SharedString::from(format!("presence-room-{id}")),
                            selected: self.selected.as_deref() == Some(id.as_str()),
                            title: model::rule_title(rule, &tr, FALLBACK_KEY),
                            description: tr(model::context_preset_label_key(Some(&preset))),
                            badges,
                            enabled: enabled_of(rule),
                            disabled: self.loading,
                            remove_label: t(&format!("{I18N_ROOT}.remove_room_rule"), cx),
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
                .collect()
        };
        let list = rule_list(
            ListProps {
                id: "presence-room-list",
                title: t(&format!("{I18N_ROOT}.room_social_rules"), cx),
                description: t(&format!("{I18N_ROOT}.room_social_rules_description"), cx),
                add_label: t(&format!("{I18N_ROOT}.add_rule"), cx),
                disabled: self.loading,
                empty_title: t("empty_state.context_rules_title", cx),
                empty_description: t("empty_state.context_rules_description", cx),
                max_height: list_height,
            },
            Self::handler(&this, |d, _, cx| {
                let label = t(FALLBACK_KEY, cx);
                d.add_rule(model::create_context_rule(&label), cx);
            }),
            items,
            cx,
        );

        let selected = self.selected_rule().cloned();
        let (title, description, body) = match &selected {
            Some(rule) => {
                let title = model::rule_title(rule, &Self::tr(cx), FALLBACK_KEY);
                let preset = model::preset_of(rule);
                let description = t(model::context_preset_label_key(Some(&preset)), cx).to_string();
                (
                    title,
                    description,
                    self.rooms_editor(rule, &this, window, cx),
                )
            }
            None => (
                t(FALLBACK_KEY, cx).to_string(),
                t("empty_state.context_rules_title", cx).to_string(),
                Empty::new(t("empty_state.context_rules_title", cx))
                    .description(t("empty_state.context_rules_description", cx))
                    .bordered()
                    .h(px(288.))
                    .into_any_element(),
            ),
        };
        split_layout(list, editor_panel(title, description, body, cx))
    }

    /// A [`CheckList`] with its filter field, saving through `on_change`.
    pub(super) fn check_list(
        &mut self,
        id: &str,
        values: Vec<String>,
        options: Vec<Choice>,
        on_change: Changed<Vec<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let filter = CheckList::filterable(options.len()).then(|| {
            let state = self.filter_state(id, window, cx);
            let query = state.read(cx).value().to_string();
            (state, query)
        });
        CheckList {
            id: format!("presence-check-{id}"),
            values,
            options,
            disabled: self.loading,
            filter,
        }
        .into_element(on_change, cx)
    }

    fn rooms_editor(
        &mut self,
        rule: &Rule,
        this: &Entity<Self>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = rule_id(rule);
        let disabled = self.loading;
        let preset = model::preset_of(rule);
        let p = theme(cx).palette().clone();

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
                self.priority_select(rule, "medium", 400, this, cx),
                cx,
            )));

        // `when`.
        let preset_ix = CONTEXT_PRESETS
            .iter()
            .position(|(v, _)| *v == if preset.is_empty() { "alone" } else { &preset })
            .unwrap_or(0);
        let preset_labels = shared(CONTEXT_PRESETS.iter().map(|(_, key)| t(key, cx)));
        let preset_select = choice_select(
            "presence-room-preset",
            preset_labels,
            preset_ix,
            360.,
            disabled,
            Self::changed(this, {
                let id = id.clone();
                move |d, ix: usize, _, cx| {
                    let Some((value, _)) = CONTEXT_PRESETS.get(ix) else {
                        return;
                    };
                    d.update_rule(&id, |r| model::set_context_preset(r, value), cx)
                }
            }),
        );
        let mut when = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .border_t_1()
            .border_color(p.get("border"))
            .pt(px(16.))
            .child(label(t(&format!("{I18N_ROOT}.when"), cx), cx))
            .child(preset_select);

        match preset.as_str() {
            "withSelectedGroups" => {
                let options = self.friend_group_options(cx);
                let list = self.check_list(
                    "friend-groups",
                    model::string_array(rule, "selectedGroups"),
                    options,
                    self.string_list_changed(this, "selectedGroups"),
                    window,
                    cx,
                );
                when = when.child(field_block(
                    t(&format!("{I18N_ROOT}.friend_groups"), cx),
                    list,
                    cx,
                ));
            }
            "inFavoriteWorlds" => {
                let options = self.world_groups.clone();
                let list = self.check_list(
                    "world-groups",
                    model::string_array(rule, "selectedWorldGroups"),
                    options,
                    self.string_list_changed(this, "selectedWorldGroups"),
                    window,
                    cx,
                );
                when = when.child(
                    field_block(t(&format!("{I18N_ROOT}.world_groups"), cx), list, cx)
                        .child(hint(t(&format!("{I18N_ROOT}.world_groups_hint"), cx), cx)),
                );
            }
            "inSelectedGroupInstances" => {
                let options = self.joined_groups.clone();
                let list = self.check_list(
                    "instance-groups",
                    model::string_array(rule, "selectedInstanceGroupIds"),
                    options,
                    self.string_list_changed(this, "selectedInstanceGroupIds"),
                    window,
                    cx,
                );
                when = when.child(field_block(
                    t(&format!("{I18N_ROOT}.instance_groups"), cx),
                    list,
                    cx,
                ));
            }
            "friendCountAtLeast" => {
                when = when.child(field_block(
                    t(&format!("{I18N_ROOT}.minimum_friends"), cx),
                    vrcx_0_native_kit::forms::NumberField::new(
                        "presence-friend-count",
                        &self.friend_count,
                    )
                    .min(1.)
                    .width(160.)
                    .disabled(disabled),
                    cx,
                ));
            }
            "playerCountAtLeast" => {
                when = when.child(field_block(
                    t(&format!("{I18N_ROOT}.minimum_players"), cx),
                    vrcx_0_native_kit::forms::NumberField::new(
                        "presence-player-count",
                        &self.player_count,
                    )
                    .min(1.)
                    .width(160.)
                    .disabled(disabled),
                    cx,
                ));
            }
            "withSelectedFriend" => {
                let picker = self.friend_picker(rule, this, cx);
                when = when.child(field_block(t("common.affinity.friend", cx), picker, cx));
            }
            _ => {}
        }

        // `room_types`.
        let instance_options = {
            let tr = Self::tr(cx);
            model::create_instance_options(&model::INSTANCE_TYPES, &tr)
        };
        let types = self.check_list(
            "instance-types",
            model::string_array(rule, "selectedInstanceTypes"),
            instance_options,
            self.string_list_changed(this, "selectedInstanceTypes"),
            window,
            cx,
        );
        when = when.child(
            field_block(t(&format!("{I18N_ROOT}.room_types"), cx), types, cx)
                .child(hint(t(&format!("{I18N_ROOT}.room_types_hint"), cx), cx)),
        );

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(name_priority)
            .child(when)
            .child(action_fields(
                self.action_values(rule, cx),
                Self::action_handlers(this),
                cx,
            ))
            .into_any_element()
    }

    /// An `onChange` that stores a string list in the selected rule.
    fn string_list_changed(&self, this: &Entity<Self>, key: &'static str) -> Changed<Vec<String>> {
        Self::changed(this, move |d, next: Vec<String>, _, cx| {
            d.update_selected(
                |mut r| {
                    r.insert(
                        key.into(),
                        Value::Array(next.into_iter().map(Value::from).collect()),
                    );
                    r
                },
                cx,
            )
        })
    }

    /// `FriendMultiSelect`: the chosen friends on a button, a searchable
    /// list in the popover.
    fn friend_picker(&self, rule: &Rule, this: &Entity<Self>, cx: &gpui::App) -> AnyElement {
        let selected = model::string_array(rule, "specificFriendIds");
        let labels: Vec<String> = {
            let roster = &self.session.read(cx).roster;
            selected
                .iter()
                .map(|id| {
                    roster
                        .friends
                        .get(id)
                        .map(|f| f.display_name.clone())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| id.clone())
                })
                .collect()
        };
        let trigger_label =
            model::format_selected_labels(&labels, &t("common.affinity.friend", cx));
        let trigger = Button::new("presence-friend-trigger", trigger_label)
            .variant(ButtonVariant::Outline)
            .icon_end("chevrons-up-down")
            .disabled(self.loading);
        let this = this.clone();
        let query_state = self.friend_query.clone();
        let session = self.session.clone();
        let empty = t("empty_state.search_no_results", cx);
        div()
            .w_full()
            .child(
                Popover::new("presence-friend-popover", trigger)
                    .width(384.)
                    .align(Align::Start)
                    .content(move |_, _, cx| {
                        let p = theme(cx).palette().clone();
                        let query = query_state.read(cx).value().trim().to_lowercase();
                        let rows: Vec<(String, String)> = {
                            let roster = &session.read(cx).roster;
                            roster
                                .order()
                                .iter()
                                .filter_map(|id| roster.friends.get(id))
                                .map(|f| {
                                    let name = if f.display_name.is_empty() {
                                        f.id.clone()
                                    } else {
                                        f.display_name.clone()
                                    };
                                    (f.id.clone(), name)
                                })
                                .filter(|(id, name)| {
                                    query.is_empty()
                                        || format!("{name} {id}").to_lowercase().contains(&query)
                                })
                                .take(FRIEND_LIMIT)
                                .collect()
                        };
                        let chosen: Vec<String> = this
                            .read(cx)
                            .selected_rule()
                            .map(|r| model::string_array(r, "specificFriendIds"))
                            .unwrap_or_default();
                        let hover = p.alpha("accent", 50.);
                        let items: Vec<AnyElement> = rows
                            .into_iter()
                            .enumerate()
                            .map(|(ix, (id, name))| {
                                let checked = chosen.contains(&id);
                                let (this, chosen) = (this.clone(), chosen.clone());
                                div()
                                    .id(SharedString::from(format!("presence-friend-{ix}")))
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .px(px(8.))
                                    .py(px(6.))
                                    .rounded(radius_md())
                                    .text_size(px(text::SM))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover))
                                    .on_click(move |_, _, cx| {
                                        let next =
                                            model::update_array_value(&chosen, &id, !checked);
                                        this.update(cx, |d, cx| {
                                            d.update_selected(
                                                |mut r| {
                                                    r.insert(
                                                        "specificFriendIds".into(),
                                                        Value::Array(
                                                            next.into_iter()
                                                                .map(Value::from)
                                                                .collect(),
                                                        ),
                                                    );
                                                    r
                                                },
                                                cx,
                                            )
                                        });
                                    })
                                    .child(div().w(px(16.)).flex_none().children(
                                        checked.then(|| icon("check", 16., p.get("foreground"))),
                                    ))
                                    .child(div().flex_1().min_w_0().truncate().child(name))
                                    .into_any_element()
                            })
                            .collect();
                        let body: AnyElement = if items.is_empty() {
                            div()
                                .py(px(16.))
                                .text_center()
                                .text_size(px(text::SM))
                                .text_color(p.get("muted-foreground"))
                                .child(empty)
                                .into_any_element()
                        } else {
                            ScrollArea::new("presence-friend-list")
                                .max_h(px(288.))
                                .child(div().flex().flex_col().children(items))
                                .into_any_element()
                        };
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(TextInput::new(&query_state))
                            .child(body)
                    }),
            )
            .into_any_element()
    }
}
