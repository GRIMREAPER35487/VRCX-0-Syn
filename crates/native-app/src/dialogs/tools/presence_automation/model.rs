//! The pure side of the presence automation dialogs
//! (`presenceAutomationDialogUtils.ts`, and `normalizeAutoAcceptValue`,
//! `normalizeAutoAcceptMode`, `parseJsonArray`, `updateArrayValue` of
//! `toolsDialogUtils.ts`). Rules stay JSON objects, so fields this build
//! does not know survive a round trip.

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

/// A rule (`PresenceAutomationRule`).
pub type Rule = Map<String, Value>;

pub const I18N_ROOT: &str = "view.tools.social_automation";

/// `statusOptions`.
pub const STATUS_OPTIONS: [&str; 4] = ["join me", "active", "ask me", "busy"];

/// `instanceTypes`.
pub const INSTANCE_TYPES: [&str; 8] = [
    "invite",
    "invite+",
    "friends",
    "friends+",
    "public",
    "groupPublic",
    "groupPlus",
    "groupOnly",
];

/// `dayOptions`.
pub const DAY_OPTIONS: [(i64, &str); 7] = [
    (1, "common.days.monday"),
    (2, "common.days.tuesday"),
    (3, "common.days.wednesday"),
    (4, "common.days.thursday"),
    (5, "common.days.friday"),
    (6, "common.days.saturday"),
    (7, "common.days.sunday"),
];

/// `contextPresetOptions`.
pub const CONTEXT_PRESETS: [(&str, &str); 10] = [
    ("alone", "view.tools.social_automation.preset_alone"),
    (
        "withAnyone",
        "view.tools.social_automation.preset_with_anyone",
    ),
    (
        "withAnyFriend",
        "view.tools.social_automation.preset_with_any_friend",
    ),
    (
        "friendCountAtLeast",
        "view.tools.social_automation.preset_friend_count_at_least",
    ),
    (
        "playerCountAtLeast",
        "view.tools.social_automation.preset_player_count_at_least",
    ),
    (
        "withSelectedGroups",
        "view.tools.social_automation.preset_with_selected_groups",
    ),
    (
        "withSelectedFriend",
        "view.tools.social_automation.preset_with_selected_friend",
    ),
    (
        "inSelectedInstanceTypes",
        "view.tools.social_automation.preset_in_selected_room_types",
    ),
    (
        "inFavoriteWorlds",
        "view.tools.social_automation.preset_in_favorite_worlds",
    ),
    (
        "inSelectedGroupInstances",
        "view.tools.social_automation.preset_in_selected_group_instances",
    ),
];

/// `priorityOptions`: value, label key, priority.
pub const PRIORITY_OPTIONS: [(&str, &str, i64); 3] = [
    ("high", "view.tools.social_automation.priority_high", 700),
    (
        "medium",
        "view.tools.social_automation.priority_medium",
        400,
    ),
    ("low", "view.tools.social_automation.priority_low", 100),
];

/// `PresenceOption`: value and label.
pub type Choice = (String, String);

// ------------------------------------------------------------------ numbers

/// JS `Number(value)` (`NaN` for what does not convert).
pub fn js_number(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => {
            let s = s.trim();
            if s.is_empty() {
                0.
            } else {
                s.parse::<f64>().unwrap_or(f64::NAN)
            }
        }
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Null) => 0.,
        _ => f64::NAN,
    }
}

/// A JS number as JSON (an integer when it is one).
pub fn number_value(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0. && n.abs() < 9e15 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

/// `Number(value) || fallback`.
fn number_or(value: Option<&Value>, fallback: f64) -> f64 {
    let n = js_number(value);
    if n.is_nan() || n == 0. {
        fallback
    } else {
        n
    }
}

/// `priorityValueFromNumber`.
pub fn priority_value_from_number(priority: f64, fallback: &str) -> String {
    if !priority.is_finite() {
        return fallback.to_string();
    }
    if priority >= 600. {
        "high"
    } else if priority >= 300. {
        "medium"
    } else {
        "low"
    }
    .to_string()
}

/// `priorityLabelKeyFromNumber`.
pub fn priority_label_key_from_number(priority: f64, fallback: &str) -> &'static str {
    let value = priority_value_from_number(priority, fallback);
    PRIORITY_OPTIONS
        .iter()
        .find(|(v, _, _)| *v == value)
        .map_or(PRIORITY_OPTIONS[1].1, |(_, key, _)| key)
}

/// `priorityNumberFromValue`.
pub fn priority_number_from_value(value: Option<&str>, fallback: i64) -> i64 {
    PRIORITY_OPTIONS
        .iter()
        .find(|(v, _, _)| Some(*v) == value)
        .map_or(fallback, |(_, _, n)| *n)
}

/// The `priority` of a rule as a number.
pub fn rule_priority(rule: &Rule) -> f64 {
    js_number(rule.get("priority"))
}

/// `contextPresetLabelKeyFromValue`.
pub fn context_preset_label_key(value: Option<&str>) -> &'static str {
    CONTEXT_PRESETS
        .iter()
        .find(|(v, _)| Some(*v) == value)
        .map_or("view.tools.social_automation.preset_custom", |(_, k)| k)
}

// ------------------------------------------------------------------ options

/// `accessTypeLocaleKeyMap`.
fn access_type_key(type_: &str) -> Option<&'static str> {
    Some(match type_ {
        "public" => "dialog.new_instance.access_type_public",
        "group" => "dialog.new_instance.access_type_group",
        "friends+" => "dialog.new_instance.access_type_friend_plus",
        "friends" => "dialog.new_instance.access_type_friend",
        "invite+" => "dialog.new_instance.access_type_invite_plus",
        "invite" => "dialog.new_instance.access_type_invite",
        "groupPublic" => "dialog.new_instance.group_access_type_public",
        "groupPlus" => "dialog.new_instance.group_access_type_plus",
        "groupMembers" => "dialog.new_instance.group_access_type_members",
        _ => return None,
    })
}

/// `createInstanceOptions`.
pub fn create_instance_options(types: &[&str], tr: &dyn Fn(&str) -> String) -> Vec<Choice> {
    types
        .iter()
        .map(|type_| {
            let map_key = if *type_ == "groupOnly" {
                "groupMembers"
            } else {
                type_
            };
            let key = access_type_key(map_key);
            let is_group = matches!(map_key, "groupPublic" | "groupPlus" | "groupMembers");
            if !is_group {
                let label = key.map_or_else(|| (*type_).to_string(), tr);
                return ((*type_).to_string(), label);
            }
            let group_label = tr(access_type_key("group").unwrap_or_default());
            let type_label = key.map_or_else(String::new, tr);
            let label = if type_label
                .to_lowercase()
                .starts_with(&group_label.to_lowercase())
            {
                type_label
            } else {
                format!("{group_label} {type_label}")
            };
            ((*type_).to_string(), label)
        })
        .collect()
}

/// `createGroupOptions`: the remote groups (key, label), then the local
/// ones (`local:<id>`, name); the empty values go.
pub fn create_group_options(remote: &[Choice], local: &[(String, String)]) -> Vec<Choice> {
    remote
        .iter()
        .cloned()
        .chain(
            local
                .iter()
                .map(|(id, name)| (format!("local:{id}"), name.clone())),
        )
        .filter(|(value, _)| !value.is_empty())
        .collect()
}

/// `statusLabelKeys` for the plain statuses of `statusOptions`.
pub fn status_label_key(status: &str) -> Option<&'static str> {
    Some(match status {
        "active" => "dialog.user.status.online",
        "join me" => "dialog.user.status.join_me",
        "ask me" => "dialog.user.status.ask_me",
        "busy" => "dialog.user.status.busy",
        "offline" => "dialog.user.status.offline",
        _ => return None,
    })
}

// ------------------------------------------------------------------- rules

fn rule_id(prefix: &str) -> String {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let tail = base36(u64::from(elapsed.subsec_nanos()).wrapping_mul(2_654_435_761) % 1_679_616);
    format!(
        "{prefix}-{}-{tail:0>4}",
        base36(u64::try_from(elapsed.as_millis()).unwrap_or(0))
    )
}

fn base36(mut n: u64) -> String {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n == 0 {
        return "0".into();
    }
    let mut out = Vec::new();
    while n > 0 {
        out.push(DIGITS[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// A string field, `""` when missing or not a string.
fn str_field(map: &Map<String, Value>, key: &str) -> String {
    map.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn actions_of(rule: &Rule) -> Option<&Map<String, Value>> {
    rule.get("actions").and_then(Value::as_object)
}

/// `hasRuleAction`.
pub fn has_rule_action(rule: &Rule, key: &str) -> bool {
    actions_of(rule).is_some_and(|a| a.contains_key(key))
}

/// The text of an action (`rule.actions?.<key> || ''`).
pub fn action_text(rule: &Rule, key: &str) -> String {
    actions_of(rule)
        .map(|a| str_field(a, key))
        .unwrap_or_default()
}

fn edit_actions(mut rule: Rule, edit: impl FnOnce(&mut Map<String, Value>)) -> Rule {
    let mut actions = actions_of(&rule).cloned().unwrap_or_default();
    edit(&mut actions);
    rule.insert("actions".into(), Value::Object(actions));
    rule
}

/// `updateRuleAction`.
pub fn update_rule_action(rule: Rule, patch: &[(&str, Value)]) -> Rule {
    edit_actions(rule, |actions| {
        for (key, value) in patch {
            actions.insert((*key).to_string(), value.clone());
        }
    })
}

/// `removeRuleAction`.
pub fn remove_rule_action(rule: Rule, key: &str) -> Rule {
    edit_actions(rule, |actions| {
        actions.remove(key);
    })
}

/// The `label` of a rule.
pub fn rule_label(rule: &Rule) -> String {
    str_field(rule, "label")
}

/// `ruleTitle`.
pub fn rule_title(rule: &Rule, tr: &dyn Fn(&str) -> String, fallback_key: &str) -> String {
    let label = rule_label(rule);
    if label.is_empty() {
        tr(fallback_key)
    } else {
        label
    }
}

/// `ruleActionSummary`.
pub fn rule_action_summary(rule: &Rule, tr: &dyn Fn(&str) -> String) -> String {
    let mut parts = Vec::new();
    let status = action_text(rule, "status");
    if !status.is_empty() {
        parts.push(status_label_key(&status).map_or(status, tr));
    }
    if has_rule_action(rule, "statusDescription") {
        parts.push(tr(&format!("{I18N_ROOT}.signature")));
    }
    if has_rule_action(rule, "pronouns") {
        parts.push(tr(&format!("{I18N_ROOT}.pronouns")));
    }
    if parts.is_empty() {
        tr(&format!("{I18N_ROOT}.do_not_change"))
    } else {
        parts.join(" / ")
    }
}

fn base_rule(prefix: &str, domain: &str, priority: i64, label: &str) -> Rule {
    let mut rule = Rule::new();
    rule.insert("id".into(), json!(rule_id(prefix)));
    rule.insert("enabled".into(), json!(true));
    rule.insert("domain".into(), json!(domain));
    rule.insert("priority".into(), json!(priority));
    rule.insert("label".into(), json!(label));
    rule
}

/// `createTimeRule`.
pub fn create_time_rule(label: &str) -> Rule {
    let mut rule = base_rule("time", "time", 700, label);
    rule.insert("restorePreviousState".into(), json!(true));
    rule.insert(
        "conditions".into(),
        json!([{ "type": "timeWindow", "start": "21:00", "end": "02:00", "days": [] }]),
    );
    rule.insert("actions".into(), json!({}));
    rule
}

/// `getTimeWindow`'s result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeWindow {
    pub start: String,
    pub end: String,
    pub days: Vec<i64>,
}

fn conditions_of(rule: &Rule) -> Vec<Value> {
    rule.get("conditions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// `isTimeWindowCondition`.
fn time_window_of(condition: &Value) -> Option<TimeWindow> {
    if condition.get("type").and_then(Value::as_str) != Some("timeWindow") {
        return None;
    }
    let start = condition.get("start")?.as_str()?.to_string();
    let end = condition.get("end")?.as_str()?.to_string();
    let days = condition
        .get("days")?
        .as_array()?
        .iter()
        .map(Value::as_i64)
        .collect::<Option<Vec<_>>>()?;
    Some(TimeWindow { start, end, days })
}

/// `getTimeWindow`.
pub fn get_time_window(rule: &Rule) -> TimeWindow {
    conditions_of(rule)
        .iter()
        .find_map(time_window_of)
        .unwrap_or(TimeWindow {
            start: "21:00".into(),
            end: "02:00".into(),
            days: Vec::new(),
        })
}

/// `updateTimeWindow` of `TimeRulesTab`: the edited window leads, the other
/// conditions follow.
pub fn update_time_window(mut rule: Rule, patch: impl FnOnce(&mut TimeWindow)) -> Rule {
    let mut window = get_time_window(&rule);
    patch(&mut window);
    let others = conditions_of(&rule)
        .into_iter()
        .filter(|c| c.get("type").and_then(Value::as_str) != Some("timeWindow"));
    let mut conditions = vec![json!({
        "type": "timeWindow",
        "start": window.start,
        "end": window.end,
        "days": window.days,
    })];
    conditions.extend(others);
    rule.insert("conditions".into(), Value::Array(conditions));
    rule
}

/// `daysSummary`.
pub fn days_summary(days: &[i64], tr: &dyn Fn(&str) -> String) -> String {
    if days.is_empty() {
        return tr(&format!("{I18N_ROOT}.every_day"));
    }
    DAY_OPTIONS
        .iter()
        .filter(|(day, _)| days.contains(day))
        .map(|(_, key)| tr(key))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `shouldRestorePreviousState`.
pub fn should_restore_previous_state(rule: &Rule) -> bool {
    rule.get("restorePreviousState") != Some(&Value::Bool(false))
}

/// `hasGameRunningCondition`.
pub fn has_game_running_condition(rule: &Rule) -> bool {
    conditions_of(rule).iter().any(|c| {
        c.get("type").and_then(Value::as_str) == Some("isGameRunning")
            && c.get("value") != Some(&Value::Bool(false))
    })
}

/// `setGameRunningCondition`.
pub fn set_game_running_condition(mut rule: Rule, enabled: bool) -> Rule {
    let others = conditions_of(&rule)
        .into_iter()
        .filter(|c| c.get("type").and_then(Value::as_str) != Some("isGameRunning"));
    let mut conditions = Vec::new();
    if enabled {
        conditions.push(json!({ "type": "isGameRunning" }));
    }
    conditions.extend(others);
    rule.insert("conditions".into(), Value::Array(conditions));
    rule
}

/// A string array field (`asStringArray`).
pub fn string_array(rule: &Rule, key: &str) -> Vec<String> {
    rule.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The preset of a context rule.
pub fn preset_of(rule: &Rule) -> String {
    str_field(rule, "preset")
}

/// `buildContextConditions`.
pub fn build_context_conditions(rule: &Rule) -> Vec<Value> {
    let mut conditions = vec![json!({ "type": "isGameRunning" })];
    let values = |key: &str| string_array(rule, key);
    match preset_of(rule).as_str() {
        "alone" => conditions.push(json!({ "type": "isAlone" })),
        "withAnyone" => conditions.push(json!({ "type": "withCompany" })),
        "withAnyFriend" => conditions.push(json!({ "type": "hasAnyFriend" })),
        "friendCountAtLeast" => conditions.push(json!({
            "type": "friendCount",
            "op": ">=",
            "value": number_value(number_or(rule.get("friendCountValue"), 1.)),
        })),
        "playerCountAtLeast" => conditions.push(json!({
            "type": "playerCount",
            "op": ">=",
            "value": number_value(number_or(rule.get("playerCountValue"), 1.)),
        })),
        "withSelectedGroups" => conditions
            .push(json!({ "type": "hasFriendInGroups", "values": values("selectedGroups") })),
        "withSelectedFriend" => conditions
            .push(json!({ "type": "hasSpecificFriend", "values": values("specificFriendIds") })),
        "inFavoriteWorlds" => conditions.push(
            json!({ "type": "worldInFavoriteGroups", "values": values("selectedWorldGroups") }),
        ),
        "inSelectedGroupInstances" => conditions.push(
            json!({ "type": "instanceGroupIn", "values": values("selectedInstanceGroupIds") }),
        ),
        _ => {}
    }
    let types = values("selectedInstanceTypes");
    if !types.is_empty() {
        conditions.push(json!({ "type": "instanceTypeIn", "values": types }));
    }
    conditions
}

/// `setContextPreset`.
pub fn set_context_preset(mut rule: Rule, preset: &str) -> Rule {
    rule.insert("preset".into(), json!(preset));
    if preset == "inSelectedGroupInstances" {
        let kept: Vec<Value> = string_array(&rule, "selectedInstanceTypes")
            .into_iter()
            .filter(|t| t.starts_with("group"))
            .map(Value::from)
            .collect();
        rule.insert("selectedInstanceTypes".into(), Value::Array(kept));
    }
    rule
}

/// `createContextRule`.
pub fn create_context_rule(label: &str) -> Rule {
    let mut rule = base_rule("context", "context", 400, label);
    rule.insert("preset".into(), json!("alone"));
    rule.insert("selectedGroups".into(), json!([]));
    rule.insert("selectedInstanceGroupIds".into(), json!([]));
    rule.insert(
        "selectedInstanceTypes".into(),
        json!(["public", "friends+"]),
    );
    rule.insert("selectedWorldGroups".into(), json!([]));
    rule.insert("specificFriendIds".into(), json!([]));
    rule.insert("friendCountValue".into(), json!(1));
    rule.insert("playerCountValue".into(), json!(1));
    rule.insert("actions".into(), json!({ "status": "join me" }));
    let conditions = build_context_conditions(&rule);
    rule.insert("conditions".into(), Value::Array(conditions));
    rule
}

fn as_rule(value: &Value) -> Rule {
    value.as_object().cloned().unwrap_or_default()
}

fn id_or(source: &Rule, prefix: &str) -> String {
    match source.get("id") {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        Some(Value::Number(n)) if n.as_f64() != Some(0.) => n.to_string(),
        Some(Value::Bool(true)) => "true".into(),
        _ => rule_id(prefix),
    }
}

/// `normalizeContextRule`.
pub fn normalize_context_rule(rule: &Value) -> Rule {
    let mut source = as_rule(rule);
    let id = id_or(&source, "context");
    source.insert("id".into(), json!(id));
    source.insert("domain".into(), json!("context"));
    let preset = match source.get("preset") {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        _ => "alone".into(),
    };
    source.insert("preset".into(), json!(preset));
    for key in [
        "selectedGroups",
        "selectedInstanceGroupIds",
        "selectedInstanceTypes",
        "selectedWorldGroups",
        "specificFriendIds",
    ] {
        let list: Vec<Value> = string_array(&source, key)
            .into_iter()
            .map(Value::from)
            .collect();
        source.insert(key.into(), Value::Array(list));
    }
    for key in ["friendCountValue", "playerCountValue"] {
        let n = number_or(source.get(key), 1.);
        source.insert(key.into(), number_value(n));
    }
    let actions = source.get("actions").map(as_rule).unwrap_or_default();
    source.insert("actions".into(), Value::Object(actions));
    let conditions = build_context_conditions(&source);
    source.insert("conditions".into(), Value::Array(conditions));
    source
}

/// `normalizeTimeRule`.
pub fn normalize_time_rule(rule: &Value) -> Rule {
    let mut source = as_rule(rule);
    let id = id_or(&source, "time");
    let conditions: Vec<Value> = source
        .get("conditions")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|c| {
                    let mut c = as_rule(c);
                    let type_ = match c.get("type") {
                        Some(Value::String(s)) => s.clone(),
                        Some(Value::Number(n)) => n.to_string(),
                        _ => String::new(),
                    };
                    c.insert("type".into(), json!(type_));
                    Value::Object(c)
                })
                .collect()
        })
        .unwrap_or_default();
    source.insert("id".into(), json!(id));
    source.insert("domain".into(), json!("time"));
    source.insert("conditions".into(), Value::Array(conditions));
    let actions = source.get("actions").map(as_rule).unwrap_or_default();
    source.insert("actions".into(), Value::Object(actions));
    source
}

/// `updateRule`: only the rule with that id goes through `updater`.
pub fn update_rule(rules: &[Rule], id: &str, updater: impl FnOnce(Rule) -> Rule) -> Vec<Rule> {
    let mut updater = Some(updater);
    rules
        .iter()
        .map(|rule| {
            if rule.get("id").and_then(Value::as_str) != Some(id) {
                return rule.clone();
            }
            match updater.take() {
                Some(f) => f(rule.clone()),
                None => rule.clone(),
            }
        })
        .collect()
}

// ------------------------------------------------------------------ invite

/// `normalizeAutoAcceptValue` for the stored string.
pub fn normalize_auto_accept_value(value: &str) -> &'static str {
    match value {
        "true" | "All Favorites" => "All Favorites",
        "Selected Favorites" => "Selected Favorites",
        _ => "Off",
    }
}

/// `normalizeAutoAcceptMode`.
pub fn normalize_auto_accept_mode(value: &str) -> &'static str {
    if value == "Selected Favorites" {
        "Selected Favorites"
    } else {
        "All Favorites"
    }
}

/// `parseJsonArray` for a stored string.
pub fn parse_json_array(value: &str) -> Vec<String> {
    if value.trim().is_empty() {
        return Vec::new();
    }
    match serde_json::from_str::<Value>(value) {
        Ok(Value::Array(list)) => list
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

/// `updateArrayValue`: a set add or remove, keeping the order.
pub fn update_array_value(values: &[String], value: &str, checked: bool) -> Vec<String> {
    let mut next: Vec<String> = Vec::new();
    for v in values {
        if !next.contains(v) {
            next.push(v.clone());
        }
    }
    if checked {
        if !next.iter().any(|v| v == value) {
            next.push(value.to_string());
        }
    } else {
        next.retain(|v| v != value);
    }
    next
}

/// `formatSelectedFriendLabels`.
pub fn format_selected_labels(labels: &[String], empty_label: &str) -> String {
    if labels.is_empty() {
        return empty_label.to_string();
    }
    let visible = labels
        .iter()
        .take(2)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if labels.len() <= 2 {
        visible
    } else {
        format!("{visible} +{}", labels.len() - 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(value: Value) -> Rule {
        as_rule(&value)
    }

    fn key_tr(key: &str) -> String {
        key.to_string()
    }

    #[test]
    fn priorities_map_to_buckets() {
        assert_eq!(priority_value_from_number(700., "medium"), "high");
        assert_eq!(priority_value_from_number(600., "medium"), "high");
        assert_eq!(priority_value_from_number(599., "medium"), "medium");
        assert_eq!(priority_value_from_number(300., "medium"), "medium");
        assert_eq!(priority_value_from_number(299., "medium"), "low");
        assert_eq!(
            priority_value_from_number(js_number(Some(&json!("100"))), "medium"),
            "low"
        );
    }

    #[test]
    fn priority_fallbacks_for_non_finite_values() {
        assert_eq!(
            priority_value_from_number(js_number(Some(&json!("bad"))), "medium"),
            "medium"
        );
        assert_eq!(priority_value_from_number(js_number(None), "low"), "low");
        assert_eq!(priority_value_from_number(f64::INFINITY, "high"), "high");
    }

    #[test]
    fn priority_label_keys_use_the_bucket_fallback() {
        assert_eq!(
            priority_label_key_from_number(700., "medium"),
            "view.tools.social_automation.priority_high"
        );
        assert_eq!(
            priority_label_key_from_number(400., "medium"),
            "view.tools.social_automation.priority_medium"
        );
        assert_eq!(
            priority_label_key_from_number(100., "medium"),
            "view.tools.social_automation.priority_low"
        );
        assert_eq!(
            priority_label_key_from_number(f64::NAN, "low"),
            "view.tools.social_automation.priority_low"
        );
        assert_eq!(
            priority_label_key_from_number(f64::NAN, "unknown"),
            "view.tools.social_automation.priority_medium"
        );
    }

    #[test]
    fn priority_values_map_back_to_numbers() {
        assert_eq!(priority_number_from_value(Some("high"), 400), 700);
        assert_eq!(priority_number_from_value(Some("medium"), 400), 400);
        assert_eq!(priority_number_from_value(Some("low"), 400), 100);
        assert_eq!(priority_number_from_value(Some("unknown"), 400), 400);
        assert_eq!(priority_number_from_value(None, 123), 123);
    }

    #[test]
    fn time_rules_keep_future_fields() {
        let input = json!({
            "id": "time-rule",
            "domain": "time",
            "futureRuleField": { "enabled": true },
            "conditions": [{
                "type": "timeWindow", "start": "21:00", "end": "02:00",
                "days": [1, 2], "futureConditionField": "keep"
            }],
            "actions": { "status": "join me", "futureActionField": 7 }
        });
        assert_eq!(normalize_time_rule(&input), rule(input));
    }

    #[test]
    fn presets_derive_conditions_from_the_editor_fields() {
        let cases: Vec<(&str, Value, Value)> = vec![
            ("alone", json!({}), json!({ "type": "isAlone" })),
            ("withAnyone", json!({}), json!({ "type": "withCompany" })),
            (
                "withAnyFriend",
                json!({}),
                json!({ "type": "hasAnyFriend" }),
            ),
            (
                "friendCountAtLeast",
                json!({ "friendCountValue": 3 }),
                json!({ "type": "friendCount", "op": ">=", "value": 3 }),
            ),
            (
                "playerCountAtLeast",
                json!({ "playerCountValue": 8 }),
                json!({ "type": "playerCount", "op": ">=", "value": 8 }),
            ),
            (
                "withSelectedGroups",
                json!({ "selectedGroups": ["group:grp_a", "local:1"] }),
                json!({ "type": "hasFriendInGroups", "values": ["group:grp_a", "local:1"] }),
            ),
            (
                "withSelectedFriend",
                json!({ "specificFriendIds": ["usr_a"] }),
                json!({ "type": "hasSpecificFriend", "values": ["usr_a"] }),
            ),
            (
                "inFavoriteWorlds",
                json!({ "selectedWorldGroups": ["group_1"] }),
                json!({ "type": "worldInFavoriteGroups", "values": ["group_1"] }),
            ),
            (
                "inSelectedGroupInstances",
                json!({ "selectedInstanceGroupIds": ["grp_a"] }),
                json!({ "type": "instanceGroupIn", "values": ["grp_a"] }),
            ),
        ];
        for (preset, patch, expected) in cases {
            let mut r =
                rule(json!({ "id": "context-rule", "domain": "context", "preset": preset }));
            r.extend(as_rule(&patch));
            assert_eq!(
                build_context_conditions(&r),
                vec![json!({ "type": "isGameRunning" }), expected],
                "{preset}"
            );
        }
    }

    #[test]
    fn instance_types_are_an_extra_condition() {
        let r = rule(json!({
            "id": "context-rule", "domain": "context", "preset": "alone",
            "selectedInstanceTypes": ["public", "groupPlus"]
        }));
        assert_eq!(
            build_context_conditions(&r),
            vec![
                json!({ "type": "isGameRunning" }),
                json!({ "type": "isAlone" }),
                json!({ "type": "instanceTypeIn", "values": ["public", "groupPlus"] }),
            ]
        );
    }

    #[test]
    fn the_group_instance_preset_keeps_only_group_types() {
        let base = create_context_rule("Context");
        let mut with_types = base.clone();
        with_types.insert(
            "selectedInstanceTypes".into(),
            json!(["public", "groupPlus"]),
        );
        let grouped = set_context_preset(with_types, "inSelectedGroupInstances");
        assert_eq!(
            string_array(&grouped, "selectedInstanceTypes"),
            vec!["groupPlus".to_string()]
        );
        let anyone = set_context_preset(base, "withAnyone");
        assert_eq!(
            string_array(&anyone, "selectedInstanceTypes"),
            vec!["public".to_string(), "friends+".to_string()]
        );
    }

    #[test]
    fn stale_conditions_are_rebuilt_from_the_preset_fields() {
        let out = normalize_context_rule(&json!({
            "id": "persisted-rule", "domain": "context", "preset": "friendCountAtLeast",
            "friendCountValue": "4", "selectedInstanceTypes": ["friends+"],
            "conditions": [{ "type": "isAlone" }, { "type": "playerCount", "op": ">=", "value": 99 }],
            "actions": { "status": "ask me" }
        }));
        assert_eq!(out["id"], "persisted-rule");
        assert_eq!(out["friendCountValue"], 4);
        assert_eq!(
            out["conditions"],
            json!([
                { "type": "isGameRunning" },
                { "type": "friendCount", "op": ">=", "value": 4 },
                { "type": "instanceTypeIn", "values": ["friends+"] }
            ])
        );
        assert_eq!(out["actions"], json!({ "status": "ask me" }));
    }

    #[test]
    fn new_and_malformed_rules_get_safe_defaults() {
        let context = create_context_rule("Context");
        assert_eq!(context["enabled"], true);
        assert_eq!(context["domain"], "context");
        assert_eq!(context["priority"], 400);
        assert_eq!(context["label"], "Context");
        assert_eq!(context["preset"], "alone");
        assert_eq!(
            context["selectedInstanceTypes"],
            json!(["public", "friends+"])
        );
        assert_eq!(context["friendCountValue"], 1);
        assert_eq!(context["playerCountValue"], 1);
        assert_eq!(
            context["conditions"],
            json!([
                { "type": "isGameRunning" },
                { "type": "isAlone" },
                { "type": "instanceTypeIn", "values": ["public", "friends+"] }
            ])
        );
        assert_eq!(context["actions"], json!({ "status": "join me" }));

        let malformed = normalize_context_rule(&json!({
            "id": "malformed-rule", "preset": "playerCountAtLeast",
            "playerCountValue": 0, "selectedGroups": "not-an-array", "actions": null
        }));
        assert_eq!(malformed["playerCountValue"], 1);
        assert_eq!(malformed["selectedGroups"], json!([]));
        assert_eq!(
            malformed["conditions"],
            json!([
                { "type": "isGameRunning" },
                { "type": "playerCount", "op": ">=", "value": 1 }
            ])
        );
        assert_eq!(malformed["actions"], json!({}));

        let time = create_time_rule("Night");
        assert_eq!(time["enabled"], true);
        assert_eq!(time["domain"], "time");
        assert_eq!(time["priority"], 700);
        assert_eq!(time["label"], "Night");
        assert_eq!(time["restorePreviousState"], true);
        assert_eq!(
            time["conditions"],
            json!([{ "type": "timeWindow", "start": "21:00", "end": "02:00", "days": [] }])
        );
        assert_eq!(time["actions"], json!({}));
    }

    #[test]
    fn the_summary_lists_the_pronouns_action() {
        let r = rule(json!({
            "id": "cast-name",
            "actions": { "statusDescription": "", "pronouns": "" }
        }));
        assert_eq!(
            rule_action_summary(&r, &key_tr),
            "view.tools.social_automation.signature / view.tools.social_automation.pronouns"
        );
    }

    #[test]
    fn actions_gates_and_updates_touch_only_what_they_name() {
        let first = rule(json!({
            "id": "first",
            "conditions": [{ "type": "isAlone" }],
            "actions": { "status": "active", "statusDescription": "Busy" }
        }));
        let second = rule(json!({ "id": "second", "actions": {} }));

        let with_action = update_rule_action(first.clone(), &[("status", json!("ask me"))]);
        assert_eq!(
            with_action["actions"],
            json!({ "status": "ask me", "statusDescription": "Busy" })
        );
        assert_eq!(
            remove_rule_action(with_action, "statusDescription")["actions"],
            json!({ "status": "ask me" })
        );

        let gated = set_game_running_condition(first.clone(), true);
        assert!(has_game_running_condition(&gated));
        assert_eq!(
            set_game_running_condition(gated, false)["conditions"],
            json!([{ "type": "isAlone" }])
        );

        let updated = update_rule(&[first, second.clone()], "first", |mut r| {
            r.insert("enabled".into(), json!(false));
            r
        });
        assert_eq!(updated[0]["id"], "first");
        assert_eq!(updated[0]["enabled"], false);
        assert_eq!(updated[1], second);
    }

    #[test]
    fn time_windows_lead_the_conditions() {
        let r = update_time_window(
            set_game_running_condition(create_time_rule(""), true),
            |w| {
                w.start = "08:30".into();
                w.days = vec![1, 5];
            },
        );
        assert_eq!(
            r["conditions"],
            json!([
                { "type": "timeWindow", "start": "08:30", "end": "02:00", "days": [1, 5] },
                { "type": "isGameRunning" }
            ])
        );
        assert_eq!(
            days_summary(&[], &key_tr),
            "view.tools.social_automation.every_day"
        );
        assert_eq!(
            days_summary(&[5, 1], &key_tr),
            "common.days.monday, common.days.friday"
        );
    }

    #[test]
    fn invite_settings_normalize() {
        assert_eq!(normalize_auto_accept_value("true"), "All Favorites");
        assert_eq!(
            normalize_auto_accept_value("Selected Favorites"),
            "Selected Favorites"
        );
        assert_eq!(normalize_auto_accept_value("nope"), "Off");
        assert_eq!(normalize_auto_accept_mode("Off"), "All Favorites");
        assert_eq!(parse_json_array("[\"a\", 1, \"b\"]"), vec!["a", "b"]);
        assert!(parse_json_array("not json").is_empty());
        assert_eq!(
            update_array_value(&["a".into(), "b".into()], "c", true),
            vec!["a", "b", "c"]
        );
        assert_eq!(
            update_array_value(&["a".into(), "b".into()], "a", false),
            vec!["b"]
        );
    }

    #[test]
    fn instance_options_prefix_the_group_label() {
        let tr = |key: &str| match key {
            "dialog.new_instance.access_type_group" => "Group".to_string(),
            "dialog.new_instance.group_access_type_plus" => "Group+".to_string(),
            "dialog.new_instance.group_access_type_members" => "Members".to_string(),
            "dialog.new_instance.access_type_public" => "Public".to_string(),
            other => other.to_string(),
        };
        let options = create_instance_options(&["public", "groupPlus", "groupOnly"], &tr);
        assert_eq!(options[0].1, "Public");
        assert_eq!(options[1].1, "Group+");
        assert_eq!(options[2].1, "Group Members");
    }

    #[test]
    fn selected_labels_collapse_after_two() {
        let l: Vec<String> = ["a", "b", "c", "d"].iter().map(|s| s.to_string()).collect();
        assert_eq!(format_selected_labels(&[], "Friend"), "Friend");
        assert_eq!(format_selected_labels(&l[..2], "Friend"), "a, b");
        assert_eq!(format_selected_labels(&l, "Friend"), "a, b +2");
    }
}
