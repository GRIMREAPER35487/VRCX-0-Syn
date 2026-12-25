//! Presence automation (`presence-automation/PresenceAutomationDialog.tsx`):
//! `presence-schedule` (time rules), `presence-room-rules` (instance rules)
//! and `presence-invite-requests` (the invite request auto-reply), by
//! `key`. Rules and settings save as they are edited
//! (`appPresenceAutomationRulesSet`, `configRepository.setString`); a
//! write per config key waits for the one before it, the newest value
//! last (`enqueueConfigWrite`). Nothing here runs a rule or changes a
//! status.

mod invite;
mod model;
mod rooms;
mod schedule;
mod widgets;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_application::social::VrchatGroupUserGroupsInput;
use vrcx_0_contracts::vrchat_requests::InviteMessageType;
use vrcx_0_contracts::{resolve_config_key, ConfigWriteEntry};
use vrcx_0_core::FavoriteEntityKind;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::input_state;
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;

use self::model::{
    normalize_context_rule, normalize_time_rule, parse_json_array, update_rule, Choice, Rule,
    I18N_ROOT,
};
use self::widgets::{Changed, Handler};
use super::super::host;
use super::export_lists::{dialog_header, max_width};
use crate::dialogs::invite_messages::InviteMessagePicker;
use crate::entity::actions::toast;
use crate::revisions::{self, Topic};
use crate::session::Session;

const TIME_RULES_KEY: &str = "presenceAutomationTimeRules";
const CONTEXT_RULES_KEY: &str = "presenceAutomationContextRules";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Schedule,
    Rooms,
    Invite,
}

impl Tab {
    fn from_key(key: &str) -> Option<Self> {
        match key {
            "presence-schedule" => Some(Self::Schedule),
            "presence-room-rules" => Some(Self::Rooms),
            "presence-invite-requests" => Some(Self::Invite),
            _ => None,
        }
    }

    fn dialog_id(self) -> &'static str {
        match self {
            Self::Schedule => "presence-schedule-dialog",
            Self::Rooms => "presence-room-rules-dialog",
            Self::Invite => "presence-invite-requests-dialog",
        }
    }

    fn rules_key(self) -> &'static str {
        match self {
            Self::Rooms => CONTEXT_RULES_KEY,
            _ => TIME_RULES_KEY,
        }
    }

    fn title_key(self) -> &'static str {
        match self {
            Self::Schedule => "status_schedule",
            Self::Rooms => "room_status_rules",
            Self::Invite => "invite_request_auto_reply",
        }
    }

    fn description_key(self) -> &'static str {
        match self {
            Self::Schedule => "status_schedule_description",
            Self::Rooms => "room_status_rules_description",
            Self::Invite => "invite_request_auto_reply_description",
        }
    }

    fn load_failed_key(self) -> &'static str {
        match self {
            Self::Schedule => "failed_to_load_schedule_rules",
            Self::Rooms => "failed_to_load_room_rules",
            Self::Invite => "failed_to_load_invite_settings",
        }
    }

    fn save_failed_key(self) -> &'static str {
        match self {
            Self::Schedule => "failed_to_save_schedule_rules",
            Self::Rooms => "failed_to_save_room_rules",
            Self::Invite => "failed_to_save_invite_settings",
        }
    }
}

fn schedule_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    // `sm:max-w-4xl`.
    max_width(896., viewport)
}

fn rooms_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    // `sm:max-w-5xl`.
    max_width(1024., viewport)
}

fn invite_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    // `sm:max-w-2xl`.
    max_width(672., viewport)
}

/// `InviteRulesTabValues`.
#[derive(Clone, Default)]
struct InviteValues {
    requests: String,
    groups: Vec<String>,
    statuses: Vec<String>,
    slot: String,
}

/// The editor fields that write back into the selected rule.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Start,
    End,
    Description,
    Pronouns,
    FriendCount,
    PlayerCount,
}

/// What a tab reads from the backend.
enum Loaded {
    Rules {
        stored: String,
        world_groups: Vec<(String, String)>,
    },
    Invite(InviteValues),
}

/// Opens the dialog.
pub fn open(session: &Entity<Session>, key: &str, window: &mut Window, cx: &mut App) {
    let Some(tab) = Tab::from_key(key) else {
        return;
    };
    // name, start, end, description, pronouns, friend count, player
    // count, friend search.
    let mut inputs = Vec::new();
    for ix in 0..8 {
        let placeholder = match ix {
            3 => t(
                "view.settings.general.automation.status_description_placeholder",
                cx,
            )
            .to_string(),
            7 => t("view.friend_list.search_placeholder", cx).to_string(),
            _ => String::new(),
        };
        inputs.push(input_state(&placeholder, "", window, cx));
    }
    let dialog = cx.new(|cx| PresenceDialog::new(session.clone(), tab, inputs, window, cx));
    let width = match tab {
        Tab::Schedule => schedule_width,
        Tab::Rooms => rooms_width,
        Tab::Invite => invite_width,
    };
    let mut spec = host::DialogSpec::popover(width);
    let closing = dialog.clone();
    spec.on_close = Some(Box::new(move |window, cx| {
        // A time still being typed.
        closing.update(cx, |d, cx| {
            d.settle_time(Field::Start, window, cx);
            d.settle_time(Field::End, window, cx);
        });
    }));
    host::open(tab.dialog_id(), dialog.clone(), spec, window, cx);
    dialog.update(cx, |d, cx| d.load(window, cx));
}

pub(super) struct PresenceDialog {
    session: Entity<Session>,
    tab: Tab,
    loading: bool,
    /// The time or the context rules, by [`Tab`].
    rules: Vec<Rule>,
    /// `useRuleSelection`.
    selected: Option<String>,
    invite: InviteValues,
    name: Entity<InputState>,
    start: Entity<InputState>,
    end: Entity<InputState>,
    description: Entity<InputState>,
    pronouns: Entity<InputState>,
    friend_count: Entity<InputState>,
    player_count: Entity<InputState>,
    /// The friend picker's search field.
    friend_query: Entity<InputState>,
    /// The filter field of each long check list.
    filters: HashMap<String, Entity<InputState>>,
    /// The rule the editor fields show.
    fields_for: String,
    /// `useFavoriteFriendGroupOptions` need nothing here; the world
    /// favourite groups load with the rules.
    world_groups: Vec<Choice>,
    /// `useJoinedGroupOptions`.
    joined_groups: Vec<Choice>,
    joined_requested: bool,
    picker: Option<Entity<InviteMessagePicker>>,
    picker_disabled: Option<bool>,
    /// The next value per config key, and the keys being written.
    pending: HashMap<&'static str, (String, &'static str)>,
    writing: HashSet<&'static str>,
    subscriptions: Vec<Subscription>,
}

impl PresenceDialog {
    fn new(
        session: Entity<Session>,
        tab: Tab,
        inputs: Vec<Entity<InputState>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let [name, start, end, description, pronouns, friend_count, player_count, friend_query]: [Entity<InputState>; 8] =
            inputs.try_into().unwrap_or_else(|_| unreachable!());
        let mut subscriptions = Vec::new();
        for (state, field) in [
            (&name, Field::Name),
            (&start, Field::Start),
            (&end, Field::End),
            (&description, Field::Description),
            (&pronouns, Field::Pronouns),
            (&friend_count, Field::FriendCount),
            (&player_count, Field::PlayerCount),
        ] {
            subscriptions.push(cx.subscribe_in(
                state,
                window,
                move |d: &mut PresenceDialog, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let value = input.read(cx).value().to_string();
                        d.field_changed(field, value, window, cx);
                    }
                    InputEvent::Blur | InputEvent::PressEnter { .. } => {
                        d.settle_time(field, window, cx);
                    }
                    _ => {}
                },
            ));
        }
        subscriptions.push(cx.subscribe_in(
            &friend_query,
            window,
            |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));
        let picker = (tab == Tab::Invite).then(|| {
            let this = cx.weak_entity();
            let session = session.clone();
            cx.new(|cx| {
                InviteMessagePicker::new(
                    &session,
                    InviteMessageType::Message,
                    None,
                    move |slot, _, cx| {
                        if let Some(this) = this.upgrade() {
                            let value = slot.map_or_else(String::new, |s| s.to_string());
                            this.update(cx, |d, cx| {
                                d.save_invite("autoAcceptInviteMessageSlot", value, cx)
                            });
                        }
                    },
                    window,
                    cx,
                )
            })
        });
        Self {
            session,
            tab,
            loading: false,
            rules: Vec::new(),
            selected: None,
            invite: InviteValues {
                requests: "Off".into(),
                ..InviteValues::default()
            },
            name,
            start,
            end,
            description,
            pronouns,
            friend_count,
            player_count,
            friend_query,
            filters: HashMap::new(),
            fields_for: String::new(),
            world_groups: Vec::new(),
            joined_groups: Vec::new(),
            joined_requested: false,
            picker,
            picker_disabled: None,
            pending: HashMap::new(),
            writing: HashSet::new(),
            subscriptions,
        }
    }

    // ----------------------------------------------------------------- load

    /// The `useEffect` that reads the rules or settings when the dialog opens.
    fn load(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.loading = true;
        cx.notify();
        let tab = self.tab;
        let remote_world_groups = self.remote_world_groups(cx);
        cx.spawn(async move |this, cx| {
            let loaded = backend
                .call(move |h| match tab {
                    Tab::Invite => Loaded::Invite(InviteValues {
                        requests: model::normalize_auto_accept_value(
                            &h.config_string("autoAcceptInviteRequests", "Off"),
                        )
                        .to_string(),
                        groups: parse_json_array(&h.config_string("autoAcceptInviteGroups", "[]")),
                        statuses: parse_json_array(
                            &h.config_string("autoAcceptInviteStatuses", "[]"),
                        ),
                        slot: h.config_string("autoAcceptInviteMessageSlot", ""),
                    }),
                    _ => {
                        let stored = h.config_string(tab.rules_key(), "[]");
                        let mut world_groups = Vec::new();
                        if tab == Tab::Rooms {
                            if let Ok(snapshot) =
                                h.local_data().favorite_snapshot(FavoriteEntityKind::World)
                            {
                                world_groups = snapshot
                                    .groups
                                    .iter()
                                    .map(|g| (g.id.to_string(), g.name.clone()))
                                    .collect();
                            }
                        }
                        Loaded::Rules {
                            stored,
                            world_groups,
                        }
                    }
                })
                .await;
            let _ = this.update(cx, |d, cx| {
                d.loading = false;
                match loaded {
                    Some(Loaded::Rules {
                        stored,
                        world_groups,
                    }) => {
                        let list = serde_json::from_str::<Vec<Value>>(&stored).unwrap_or_default();
                        d.rules = list
                            .iter()
                            .map(|r| {
                                if d.tab == Tab::Rooms {
                                    normalize_context_rule(r)
                                } else {
                                    normalize_time_rule(r)
                                }
                            })
                            .collect();
                        d.world_groups =
                            model::create_group_options(&remote_world_groups, &world_groups);
                    }
                    Some(Loaded::Invite(values)) => {
                        d.invite = values;
                        let slot = d.invite.slot.trim().parse::<i64>().ok();
                        if let Some(picker) = d.picker.clone() {
                            picker.update(cx, |p, cx| p.set_value(slot, cx));
                        }
                    }
                    None => {
                        let title = t(&format!("{I18N_ROOT}.{}", d.tab.load_failed_key()), cx);
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The remote world favourite groups (`favoriteWorldGroups`).
    fn remote_world_groups(&self, cx: &App) -> Vec<Choice> {
        let session = self.session.read(cx);
        let Some(groups) = session
            .phase_snapshot
            .pointer("/favoritesBaseline/snapshot/favoriteWorldGroups")
            .and_then(Value::as_array)
        else {
            return Vec::new();
        };
        let text = |g: &Value, k: &str| g.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        groups
            .iter()
            .map(|g| {
                let key = text(g, "key");
                let label = [text(g, "displayName"), text(g, "name"), key.clone()]
                    .into_iter()
                    .find(|l| !l.is_empty())
                    .unwrap_or_default();
                (key, label)
            })
            .collect()
    }

    /// `useJoinedGroupOptions(enabled)`.
    fn ensure_joined_groups(&mut self, cx: &mut Context<Self>) {
        if self.joined_requested {
            return;
        }
        let (backend, user_id) = {
            let s = self.session.read(cx);
            (s.backend.clone(), s.user_id.to_string())
        };
        let Some(backend) = backend else {
            return;
        };
        if user_id.is_empty() {
            return;
        }
        self.joined_requested = true;
        cx.spawn(async move |this, cx| {
            let rows = backend
                .call_async(move |h| async move {
                    let response = h
                        .groups()
                        .user_groups(VrchatGroupUserGroupsInput { user_id })
                        .await
                        .ok()?;
                    let json = serde_json::from_str::<Value>(&response.data).ok()?;
                    json.as_array().cloned()
                })
                .await
                .flatten()
                .unwrap_or_default();
            let options = joined_group_options(&rows);
            let _ = this.update(cx, |d, cx| {
                d.joined_groups = options;
                cx.notify();
            });
        })
        .detach();
    }

    // ----------------------------------------------------------------- save

    /// `enqueueConfigWrite`: writes `value` to `key` after the write that
    /// is running; of several waiting only the newest goes out.
    fn queue_write(&mut self, key: &'static str, value: String, cx: &mut Context<Self>) {
        self.pending
            .insert(key, (value, self.tab.save_failed_key()));
        if !self.writing.contains(key) {
            self.flush(key, cx);
        }
    }

    fn flush(&mut self, key: &'static str, cx: &mut Context<Self>) {
        let Some((value, failed_key)) = self.pending.remove(key) else {
            self.writing.remove(key);
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.writing.remove(key);
            return;
        };
        self.writing.insert(key);
        // Held, so a value queued behind this write is saved after a close.
        let dialog = cx.entity();
        cx.spawn(async move |this, cx| {
            let entry = ConfigWriteEntry {
                key: resolve_config_key(key),
                value,
            };
            let result = backend
                .call(move |h| h.config_set_values(vec![entry]).map_err(|e| e.to_string()))
                .await;
            let _ = this.update(cx, |d, cx| {
                match result {
                    Some(Ok(_)) => {
                        revisions::config_written(key);
                        revisions::bump(Topic::ToolsStatus, cx);
                    }
                    Some(Err(message)) => {
                        let fallback = t(&format!("{I18N_ROOT}.{failed_key}"), cx);
                        toast(ToastKind::Error, user_facing_error(&message, &fallback), cx);
                    }
                    None => {}
                }
                d.flush(key, cx);
            });
            drop(dialog);
        })
        .detach();
    }

    /// `saveTimeRules` / `saveContextRules`.
    fn save_rules(&mut self, rules: Vec<Rule>, cx: &mut Context<Self>) {
        let rules = if self.tab == Tab::Rooms {
            rules
                .iter()
                .map(|r| normalize_context_rule(&Value::Object(r.clone())))
                .collect()
        } else {
            rules
        };
        let json = serde_json::to_string(&rules).unwrap_or_else(|_| "[]".into());
        self.rules = rules;
        self.queue_write(self.tab.rules_key(), json, cx);
        cx.notify();
    }

    /// The invite tab's `saveValue`.
    fn save_invite(&mut self, key: &'static str, value: String, cx: &mut Context<Self>) {
        match key {
            "autoAcceptInviteRequests" => self.invite.requests = value.clone(),
            "autoAcceptInviteGroups" => self.invite.groups = parse_json_array(&value),
            "autoAcceptInviteStatuses" => self.invite.statuses = parse_json_array(&value),
            _ => self.invite.slot = value.clone(),
        }
        self.queue_write(key, value, cx);
        cx.notify();
    }

    fn save_invite_list(&mut self, key: &'static str, values: Vec<String>, cx: &mut Context<Self>) {
        let json = serde_json::to_string(&values).unwrap_or_else(|_| "[]".into());
        self.save_invite(key, json, cx);
    }

    // ------------------------------------------------------------ selection

    /// `useRuleSelection`'s effect.
    fn ensure_selection(&mut self) {
        if self.rules.is_empty() {
            self.selected = None;
            return;
        }
        let known = self
            .selected
            .as_ref()
            .is_some_and(|id| self.rules.iter().any(|r| rule_id(r) == *id));
        if !known {
            self.selected = Some(rule_id(&self.rules[0]));
        }
    }

    fn selected_rule(&self) -> Option<&Rule> {
        let id = self.selected.as_ref()?;
        self.rules.iter().find(|r| rule_id(r) == *id)
    }

    /// `removeRule` of `useRuleSelection`, then the save.
    fn remove_rule(&mut self, id: &str, cx: &mut Context<Self>) {
        let index = self.rules.iter().position(|r| rule_id(r) == id);
        let next: Vec<Rule> = self
            .rules
            .iter()
            .filter(|r| rule_id(r) != id)
            .cloned()
            .collect();
        if self.selected.as_deref() == Some(id) {
            self.selected = index
                .and_then(|i| next.get(i.min(next.len().saturating_sub(1))))
                .map(rule_id);
        }
        self.save_rules(next, cx);
    }

    fn add_rule(&mut self, rule: Rule, cx: &mut Context<Self>) {
        self.selected = Some(rule_id(&rule));
        let mut next = self.rules.clone();
        next.push(rule);
        self.save_rules(next, cx);
    }

    /// The tab's `update(ruleId, updater)`.
    fn update_rule(
        &mut self,
        id: &str,
        updater: impl FnOnce(Rule) -> Rule,
        cx: &mut Context<Self>,
    ) {
        let next = update_rule(&self.rules, id, |rule| {
            let rule = updater(rule);
            if self.tab == Tab::Rooms {
                normalize_context_rule(&Value::Object(rule))
            } else {
                rule
            }
        });
        self.save_rules(next, cx);
    }

    fn update_selected(&mut self, updater: impl FnOnce(Rule) -> Rule, cx: &mut Context<Self>) {
        if let Some(id) = self.selected.clone() {
            self.update_rule(&id, updater, cx);
        }
    }

    // -------------------------------------------------------------- fields

    /// Puts the selected rule's values into the editor fields when the
    /// selection changed.
    fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rule) = self.selected_rule().cloned() else {
            self.fields_for.clear();
            return;
        };
        let id = rule_id(&rule);
        if self.fields_for == id {
            return;
        }
        self.fields_for = id;
        let window_values = model::get_time_window(&rule);
        let count = |key: &str| {
            let n = model::js_number(rule.get(key));
            if n.is_finite() && n >= 1. {
                (n.trunc() as i64).to_string()
            } else {
                "1".into()
            }
        };
        for (state, value) in [
            (self.name.clone(), model::rule_label(&rule)),
            (self.start.clone(), window_values.start),
            (self.end.clone(), window_values.end),
            (
                self.description.clone(),
                model::action_text(&rule, "statusDescription"),
            ),
            (self.pronouns.clone(), model::action_text(&rule, "pronouns")),
            (self.friend_count.clone(), count("friendCountValue")),
            (self.player_count.clone(), count("playerCountValue")),
        ] {
            set_text(&state, &value, window, cx);
        }
    }

    /// A typed value of an editor field goes into the selected rule when
    /// it differs from what the rule has.
    fn field_changed(
        &mut self,
        field: Field,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(rule) = self.selected_rule().cloned() else {
            return;
        };
        // `maxLength={32}`: the field and the rule both get the cut text.
        let mut value = value;
        if matches!(field, Field::Description | Field::Pronouns) {
            if let Some(cut) = over_limit_cut(&value) {
                let state = if field == Field::Description {
                    self.description.clone()
                } else {
                    self.pronouns.clone()
                };
                set_text(&state, &cut, window, cx);
                value = cut;
            }
        }
        match field {
            Field::Name => {
                if model::rule_label(&rule) != value {
                    self.update_selected(
                        |mut r| {
                            r.insert("label".into(), Value::from(value));
                            r
                        },
                        cx,
                    );
                }
            }
            Field::Start | Field::End => {
                if !valid_time(&value) {
                    return;
                }
                let current = model::get_time_window(&rule);
                let same = if field == Field::Start {
                    current.start == value
                } else {
                    current.end == value
                };
                if !same {
                    self.update_selected(
                        |r| {
                            model::update_time_window(r, |w| {
                                if field == Field::Start {
                                    w.start = value;
                                } else {
                                    w.end = value;
                                }
                            })
                        },
                        cx,
                    );
                }
            }
            Field::Description | Field::Pronouns => {
                let key = if field == Field::Description {
                    "statusDescription"
                } else {
                    "pronouns"
                };
                if model::has_rule_action(&rule, key) && model::action_text(&rule, key) != value {
                    self.update_selected(
                        |r| model::update_rule_action(r, &[(key, Value::from(value))]),
                        cx,
                    );
                }
            }
            Field::FriendCount | Field::PlayerCount => {
                let key = if field == Field::FriendCount {
                    "friendCountValue"
                } else {
                    "playerCountValue"
                };
                let Ok(typed) = value.trim().parse::<f64>() else {
                    return;
                };
                let n = if typed.trunc() >= 1. {
                    typed.trunc()
                } else {
                    1.
                };
                let current = model::js_number(rule.get(key));
                if current != n {
                    self.update_selected(
                        |mut r| {
                            r.insert(key.into(), model::number_value(n));
                            r
                        },
                        cx,
                    );
                }
            }
        }
    }

    /// Leaving a time field: what was typed is saved if the `type="time"`
    /// input would take it, and the field then shows the time in effect.
    fn settle_time(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab != Tab::Schedule
            || !matches!(field, Field::Start | Field::End)
            || self.selected.as_deref() != Some(self.fields_for.as_str())
        {
            return;
        }
        let state = if field == Field::Start {
            self.start.clone()
        } else {
            self.end.clone()
        };
        let typed = state.read(cx).value();
        if let Some(time) = normalize_time(&typed) {
            self.field_changed(field, time, window, cx);
        }
        let Some(rule) = self.selected_rule() else {
            return;
        };
        let current = model::get_time_window(rule);
        let shown = if field == Field::Start {
            current.start
        } else {
            current.end
        };
        set_text(&state, &shown, window, cx);
    }

    /// The filter field of a check list, made on first use.
    fn filter_state(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(state) = self.filters.get(id) {
            return state.clone();
        }
        let placeholder = t("common.actions.search", cx).to_string();
        let state = input_state(&placeholder, "", window, cx);
        self.subscriptions.push(cx.subscribe_in(
            &state,
            window,
            |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));
        self.filters.insert(id.to_string(), state.clone());
        state
    }

    // ------------------------------------------------------------- helpers

    fn handler(
        this: &Entity<Self>,
        f: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Handler {
        let this = this.clone();
        Rc::new(move |window, cx| this.update(cx, |d, cx| f(d, window, cx)))
    }

    fn changed<T: 'static>(
        this: &Entity<Self>,
        f: impl Fn(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) -> Changed<T> {
        let this = this.clone();
        Rc::new(move |value, window, cx| this.update(cx, |d, cx| f(d, value, window, cx)))
    }

    /// The friend groups of `useFavoriteFriendGroupOptions`.
    fn friend_group_options(&self, cx: &App) -> Vec<Choice> {
        self.session
            .read(cx)
            .favorite_group_items
            .iter()
            .filter(|(key, _)| !key.is_empty())
            .cloned()
            .collect()
    }

    fn tr<'a>(cx: &'a App) -> impl Fn(&str) -> String + 'a {
        move |key| t(key, cx).to_string()
    }
}

/// `rule.id`.
fn rule_id(rule: &Rule) -> String {
    rule.get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// The first 32 characters of a text longer than that.
fn over_limit_cut(value: &str) -> Option<String> {
    let (end, _) = value.char_indices().nth(32)?;
    Some(value[..end].to_string())
}

/// Sets a field's text when it differs.
fn set_text(state: &Entity<InputState>, value: &str, window: &mut Window, cx: &mut App) {
    if state.read(cx).value().as_ref() == value {
        return;
    }
    let value = value.to_string();
    state.update(cx, |s, cx| s.set_value(value, window, cx));
}

/// Typed text as a `type="time"` input takes it: `9:5` is `09:05`.
fn normalize_time(value: &str) -> Option<String> {
    let (h, m) = value.trim().split_once(':')?;
    let part = |s: &str| (1..=2).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    if !part(h) || !part(m) {
        return None;
    }
    let time = format!("{h:0>2}:{m:0>2}");
    valid_time(&time).then_some(time)
}

/// The `type="time"` input's value: `HH:MM`.
fn valid_time(value: &str) -> bool {
    let Some((h, m)) = value.split_once(':') else {
        return false;
    };
    h.len() == 2
        && m.len() == 2
        && h.parse::<u8>().is_ok_and(|h| h < 24)
        && m.parse::<u8>().is_ok_and(|m| m < 60)
}

/// `useJoinedGroupOptions`' mapping: `groupIdForRow` and the name.
fn joined_group_options(rows: &[Value]) -> Vec<Choice> {
    let text_at = |row: &Value, path: &str| -> String {
        let mut cur = row;
        for part in path.split('.') {
            match cur.get(part) {
                Some(next) => cur = next,
                None => return String::new(),
            }
        }
        match cur {
            Value::String(s) => s.trim().to_string(),
            Value::Number(n) => n.to_string(),
            _ => String::new(),
        }
    };
    rows.iter()
        .filter(|r| r.is_object())
        .filter_map(|row| {
            let id = [
                "groupId",
                "group_id",
                "group.id",
                "group.groupId",
                "group.group_id",
            ]
            .iter()
            .map(|p| text_at(row, p))
            .find(|v| !v.is_empty())
            .or_else(|| Some(text_at(row, "id")).filter(|id| id.starts_with("grp_")))?;
            let name = [text_at(row, "name"), text_at(row, "group.name")]
                .into_iter()
                .find(|n| !n.is_empty())
                .unwrap_or_else(|| id.clone());
            Some((id, name))
        })
        .collect()
}

impl gpui::Render for PresenceDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_selection();
        self.sync_fields(window, cx);
        let title = t(&format!("{I18N_ROOT}.{}", self.tab.title_key()), cx);
        let description = t(&format!("{I18N_ROOT}.{}", self.tab.description_key()), cx);
        let body: AnyElement = match self.tab {
            Tab::Schedule => self.schedule_tab(window, cx),
            Tab::Rooms => self.rooms_tab(window, cx),
            Tab::Invite => self.invite_tab(window, cx),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .min_h(px(if self.tab == Tab::Schedule { 440. } else { 0. }))
            .child(dialog_header(title, Some(description), cx))
            .child(body)
    }
}

/// The select options of `labels`.
fn shared(labels: impl IntoIterator<Item = impl Into<SharedString>>) -> Vec<SharedString> {
    labels.into_iter().map(Into::into).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn long_texts_are_cut_to_32_characters() {
        assert_eq!(over_limit_cut(&"é".repeat(32)), None);
        assert_eq!(over_limit_cut(&"é".repeat(40)), Some("é".repeat(32)));
    }

    #[test]
    fn times_are_hh_mm() {
        assert!(valid_time("21:00"));
        assert!(valid_time("00:59"));
        assert!(!valid_time("24:00"));
        assert!(!valid_time("9:00"));
        assert!(!valid_time("12:60"));
        assert!(!valid_time(""));
    }

    #[test]
    fn typed_times_are_padded_or_refused() {
        assert_eq!(normalize_time("9:00").as_deref(), Some("09:00"));
        assert_eq!(normalize_time(" 21:5 ").as_deref(), Some("21:05"));
        assert_eq!(normalize_time("24:00"), None);
        assert_eq!(normalize_time("9:"), None);
        assert_eq!(normalize_time("900"), None);
        assert_eq!(normalize_time("+9:00"), None);
    }

    #[test]
    fn joined_groups_use_the_group_id_and_name() {
        let rows = vec![
            json!({ "groupId": "grp_a", "name": "Alpha" }),
            json!({ "group": { "id": "grp_b", "name": "Beta" } }),
            json!({ "id": "grp_c" }),
            json!({ "id": "mem_1" }),
        ];
        assert_eq!(
            joined_group_options(&rows),
            vec![
                ("grp_a".to_string(), "Alpha".to_string()),
                ("grp_b".to_string(), "Beta".to_string()),
                ("grp_c".to_string(), "grp_c".to_string()),
            ]
        );
    }

    #[test]
    fn tabs_come_from_the_dialog_keys() {
        assert_eq!(Tab::from_key("presence-schedule"), Some(Tab::Schedule));
        assert_eq!(Tab::from_key("presence-room-rules"), Some(Tab::Rooms));
        assert_eq!(Tab::from_key("presence-invite-requests"), Some(Tab::Invite));
        assert_eq!(Tab::from_key("other"), None);
        assert_eq!(Tab::Rooms.rules_key(), CONTEXT_RULES_KEY);
        assert_eq!(Tab::Schedule.rules_key(), TIME_RULES_KEY);
    }
}
