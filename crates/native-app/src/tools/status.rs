//! The status summaries of the tool cards (`useToolStatusSummaries.ts`):
//! what [`gather`] reads from the backend, how [`build`] turns it into
//! labels, toggles and sub-rows, and the offline record health
//! (`resolveOfflineRecordHealth`).

use std::collections::HashMap;

use serde_json::Value;
use vrcx_0_contracts::{resolve_config_key, ConfigWriteEntry};
use vrcx_0_host_desktop::host_capabilities::{require_host_capability_supported, HostCapability};

use crate::backend::Backend;

/// `ToolStatusSummary['tone']`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Active,
    Neutral,
    Warning,
}

impl Tone {
    fn from_active(active: bool) -> Self {
        if active {
            Self::Active
        } else {
            Self::Neutral
        }
    }
}

/// The two presence rule lists (`PresenceAutomationRuleKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleKind {
    Time,
    Context,
}

impl RuleKind {
    /// `presenceRuleConfigKeys`.
    fn config_key(self) -> &'static str {
        match self {
            Self::Time => "presenceAutomationTimeRules",
            Self::Context => "presenceAutomationContextRules",
        }
    }
}

/// What a `setEnabled` does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToggleAction {
    PresenceRule { kind: RuleKind, rule_id: String },
    InviteRequests,
    AppLauncher,
    AppLauncherEntry(String),
    ProfileBackup,
}

impl ToggleAction {
    /// The config key the toggle writes past the session, if any.
    pub fn config_key(&self) -> Option<&'static str> {
        match self {
            Self::PresenceRule { kind, .. } => Some(kind.config_key()),
            Self::InviteRequests => Some("autoAcceptInviteRequests"),
            Self::AppLauncher | Self::AppLauncherEntry(_) | Self::ProfileBackup => None,
        }
    }
}

/// `ToolStatusSummary['toggle']`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toggle {
    pub enabled: bool,
    pub action: ToggleAction,
}

/// `ToolStatusItem`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub label: String,
    pub description: String,
    pub enabled: bool,
    pub action: ToggleAction,
}

/// `ToolStatusSummary`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub label: String,
    pub tone: Tone,
    pub toggle: Option<Toggle>,
    pub items: Vec<Item>,
}

impl Summary {
    fn plain(label: String, tone: Tone) -> Self {
        Self {
            label,
            tone,
            toggle: None,
            items: Vec::new(),
        }
    }
}

/// The summaries by tool key.
pub type Summaries = HashMap<String, Summary>;

/// One app launcher entry as the summary reads it.
#[derive(Clone, Debug, Default)]
pub struct LauncherEntry {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// `all`, `desktop` or `vr`.
    pub scope: String,
}

#[derive(Clone, Debug, Default)]
pub struct Launcher {
    pub enabled: bool,
    pub entries: Vec<LauncherEntry>,
}

/// `ProfileBackupSettings`, the part the card reads.
#[derive(Clone, Debug, Default)]
pub struct Backup {
    pub auto_enabled: bool,
    pub auto_target_dir: String,
    pub last_auto_at: Option<String>,
}

/// Everything `loadToolStatusSummaries` reads (`None`: the read failed).
#[derive(Clone, Debug, Default)]
pub struct Raw {
    pub time_rules: Option<Vec<Value>>,
    pub context_rules: Option<Vec<Value>>,
    pub invite_mode: Option<String>,
    pub endpoints: Option<usize>,
    pub launcher: Option<Launcher>,
    pub backup: Option<Backup>,
    /// `useOfflineRecordStore.health`.
    pub offline_probe: Option<Value>,
}

/// The translation the builders need: key, plural count, parameters.
pub type Translate<'a> = &'a dyn Fn(&str, Option<i64>, &[(&str, String)]) -> String;

// ----------------------------------------------------------------- rules

/// `countPresenceRules`.
pub fn count_presence_rules(rules: Option<&[Value]>) -> (usize, usize) {
    let configured: Vec<&Value> = rules
        .unwrap_or(&[])
        .iter()
        .filter(|rule| rule.is_object())
        .collect();
    let enabled = configured.iter().filter(|rule| rule_enabled(rule)).count();
    (enabled, configured.len())
}

/// `dayOptions`' label keys, Monday first.
const DAY_KEYS: [&str; 7] = [
    "common.days.monday",
    "common.days.tuesday",
    "common.days.wednesday",
    "common.days.thursday",
    "common.days.friday",
    "common.days.saturday",
    "common.days.sunday",
];

/// `daysSummary`.
fn days_summary(days: &[i64], tr: Translate) -> String {
    if days.is_empty() {
        return tr("view.tools.social_automation.every_day", None, &[]);
    }
    DAY_KEYS
        .iter()
        .enumerate()
        .filter(|(index, _)| days.contains(&(*index as i64 + 1)))
        .map(|(_, key)| tr(key, None, &[]))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `getTimeWindow`: the rule's `timeWindow` condition, else the default.
fn time_window(rule: &Value) -> (String, String, Vec<i64>) {
    let found = rule
        .get("conditions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find_map(|condition| {
            let start = condition.get("start")?.as_str()?;
            let end = condition.get("end")?.as_str()?;
            let days = condition
                .get("days")?
                .as_array()?
                .iter()
                .map(Value::as_i64)
                .collect::<Option<Vec<_>>>()?;
            (condition.get("type")?.as_str()? == "timeWindow")
                .then(|| (start.to_string(), end.to_string(), days))
        });
    found.unwrap_or_else(|| ("21:00".into(), "02:00".into(), Vec::new()))
}

/// `contextPresetLabelKeyFromValue`.
fn preset_label_key(preset: &str) -> &'static str {
    match preset {
        "alone" => "view.tools.social_automation.preset_alone",
        "withAnyone" => "view.tools.social_automation.preset_with_anyone",
        "withAnyFriend" => "view.tools.social_automation.preset_with_any_friend",
        "friendCountAtLeast" => "view.tools.social_automation.preset_friend_count_at_least",
        "playerCountAtLeast" => "view.tools.social_automation.preset_player_count_at_least",
        "withSelectedGroups" => "view.tools.social_automation.preset_with_selected_groups",
        "withSelectedFriend" => "view.tools.social_automation.preset_with_selected_friend",
        "inSelectedInstanceTypes" => "view.tools.social_automation.preset_in_selected_room_types",
        "inFavoriteWorlds" => "view.tools.social_automation.preset_in_favorite_worlds",
        "inSelectedGroupInstances" => {
            "view.tools.social_automation.preset_in_selected_group_instances"
        }
        _ => "view.tools.social_automation.preset_custom",
    }
}

fn rule_id(rule: &Value) -> String {
    rule.get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// `ruleTitle`: the rule's label, else the default text.
fn rule_title(rule: &Value, default_key: &str, tr: Translate) -> String {
    match rule.get("label").and_then(Value::as_str) {
        Some(label) if !label.is_empty() => label.to_string(),
        _ => tr(default_key, None, &[]),
    }
}

fn rule_enabled(rule: &Value) -> bool {
    rule.get("enabled") != Some(&Value::Bool(false))
}

/// `timeRuleItems` and `contextRuleItems`.
fn rule_items(kind: RuleKind, rules: Option<&[Value]>, tr: Translate) -> Vec<Item> {
    rules
        .unwrap_or(&[])
        .iter()
        .filter(|rule| rule.is_object())
        .map(|rule| {
            let (label, description) = match kind {
                RuleKind::Time => {
                    let (start, end, days) = time_window(rule);
                    (
                        rule_title(
                            rule,
                            "view.tools.social_automation.schedule_rule_default",
                            tr,
                        ),
                        format!("{start} - {end} / {}", days_summary(&days, tr)),
                    )
                }
                RuleKind::Context => {
                    let preset = rule
                        .get("preset")
                        .and_then(Value::as_str)
                        .filter(|p| !p.is_empty())
                        .unwrap_or("alone");
                    (
                        rule_title(rule, "view.tools.social_automation.room_rule_default", tr),
                        tr(preset_label_key(preset), None, &[]),
                    )
                }
            };
            let id = rule_id(rule);
            Item {
                id: id.clone(),
                label,
                description,
                enabled: rule_enabled(rule),
                action: ToggleAction::PresenceRule { kind, rule_id: id },
            }
        })
        .collect()
}

// ---------------------------------------------------------- offline record

/// `OfflineRecordHealthLevel`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HealthLevel {
    Ok,
    Warning,
    Error,
}

/// `OfflineRecordHealth`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Health {
    pub level: HealthLevel,
    pub message_key: &'static str,
}

fn health(level: HealthLevel, message_key: &'static str) -> Option<Health> {
    Some(Health { level, message_key })
}

/// `resolveOfflineRecordHealth` over a `FeedLoggerProbe` as JSON.
pub fn resolve_offline_record_health(probe: &Value, current_user_id: &str) -> Option<Health> {
    use HealthLevel::{Error, Ok, Warning};
    match probe.get("state").and_then(Value::as_str)? {
        "notConfigured" => return None,
        "unreachable" => return health(Error, "offline_record.health.unreachable"),
        "unauthorized" => return health(Error, "offline_record.health.unauthorized"),
        "clientTooOld" => return health(Error, "offline_record.health.client_too_old"),
        "loggerTooOld" => return health(Error, "offline_record.health.logger_too_old"),
        "badResponse" => return health(Warning, "offline_record.health.bad_response"),
        "betaRecorder" => return health(Error, "offline_record.health.beta_recorder"),
        _ => {}
    }
    let status = probe.get("status")?;
    let session = status
        .get("session")
        .and_then(|s| s.get("state"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let account = status
        .get("accountId")
        .and_then(Value::as_str)
        .unwrap_or("");
    if session != "noCredentials"
        && !account.is_empty()
        && !current_user_id.is_empty()
        && account != current_user_id
    {
        return health(Warning, "offline_record.health.account_mismatch");
    }
    match session {
        "recording" => health(Ok, "offline_record.health.recording"),
        "loggingIn" => health(Warning, "offline_record.health.logging_in"),
        "reconnecting" => health(Warning, "offline_record.health.reconnecting"),
        "awaitingTwoFactor" => health(Error, "offline_record.health.two_factor"),
        "noCredentials" => health(Error, "offline_record.health.no_credentials"),
        "loginFailed" => health(Error, "offline_record.health.login_failed"),
        _ => None,
    }
}

/// `syncRecorderBeforeLeaving`'s shortcut: the recorder is connected and
/// has nothing waiting to be filled in.
pub fn recorder_is_caught_up(probe: Option<&Value>) -> bool {
    probe.is_some_and(|p| {
        p.get("state").and_then(Value::as_str) == Some("connected")
            && p.get("status")
                .and_then(|s| s.get("unsyncedFrames"))
                .and_then(Value::as_i64)
                == Some(0)
    })
}

/// `offlineRecordStatusSummary`.
pub fn offline_record_summary(
    probe: Option<&Value>,
    current_user_id: &str,
    tr: Translate,
) -> Option<Summary> {
    let health = resolve_offline_record_health(probe?, current_user_id)?;
    if health.level != HealthLevel::Ok {
        return Some(Summary::plain(
            tr(health.message_key, None, &[]),
            Tone::Warning,
        ));
    }
    let unsynced = probe
        .filter(|p| p.get("state").and_then(Value::as_str) == Some("connected"))
        .and_then(|p| p.get("status")?.get("unsyncedFrames")?.as_i64())
        .unwrap_or(0);
    let label = if unsynced > 0 {
        tr("offline_record.status_unsynced", Some(unsynced), &[])
    } else {
        tr(health.message_key, None, &[])
    };
    Some(Summary::plain(label, Tone::Active))
}

// ------------------------------------------------------------------ build

/// The tail of `loadToolStatusSummaries`: the summaries of `raw`.
/// `format_date` is `formatDateTime(.., { dateStyle: 'medium', timeStyle:
/// 'short' })`.
pub fn build(raw: &Raw, tr: Translate, format_date: &dyn Fn(&str) -> String) -> Summaries {
    let mut next = Summaries::new();
    for (tool_key, kind, rules) in [
        (
            "presence-schedule",
            RuleKind::Time,
            raw.time_rules.as_deref(),
        ),
        (
            "presence-room-rules",
            RuleKind::Context,
            raw.context_rules.as_deref(),
        ),
    ] {
        let (enabled, total) = count_presence_rules(rules);
        let items = rule_items(kind, rules, tr);
        if enabled > 0 {
            let label = if enabled == total {
                tr("view.tools.status.rules_enabled", Some(enabled as i64), &[])
            } else {
                tr(
                    "view.tools.status.rules_enabled_of_total",
                    None,
                    &[
                        ("enabled", enabled.to_string()),
                        ("total", total.to_string()),
                    ],
                )
            };
            next.insert(
                tool_key.to_string(),
                Summary {
                    label,
                    tone: Tone::Active,
                    toggle: None,
                    items,
                },
            );
        } else if total > 0 {
            next.insert(
                tool_key.to_string(),
                Summary {
                    label: tr(
                        "view.tools.status.rules_configured_off",
                        Some(total as i64),
                        &[],
                    ),
                    tone: Tone::Neutral,
                    toggle: None,
                    items,
                },
            );
        }
    }

    if let Some(mode) = &raw.invite_mode {
        let enabled = mode != "Off";
        next.insert(
            "presence-invite-requests".into(),
            Summary {
                label: String::new(),
                tone: Tone::from_active(enabled),
                toggle: Some(Toggle {
                    enabled,
                    action: ToggleAction::InviteRequests,
                }),
                items: Vec::new(),
            },
        );
    }

    if let Some(launcher) = raw.launcher.as_ref().filter(|l| !l.entries.is_empty()) {
        next.insert(
            "app-launcher".into(),
            Summary {
                label: tr(
                    "view.tools.status.apps_count",
                    Some(launcher.entries.len() as i64),
                    &[],
                ),
                tone: Tone::from_active(launcher.enabled),
                toggle: Some(Toggle {
                    enabled: launcher.enabled,
                    action: ToggleAction::AppLauncher,
                }),
                items: launcher
                    .entries
                    .iter()
                    .map(|entry| Item {
                        id: entry.id.clone(),
                        label: entry.name.clone(),
                        description: tr(
                            &format!("dialog.app_launcher.scope_{}", entry.scope),
                            None,
                            &[],
                        ),
                        enabled: entry.enabled,
                        action: ToggleAction::AppLauncherEntry(entry.id.clone()),
                    })
                    .collect(),
            },
        );
    }

    if let Some(backup) = raw
        .backup
        .as_ref()
        .filter(|b| !b.auto_target_dir.is_empty())
    {
        let label = match backup.last_auto_at.as_deref().filter(|d| !d.is_empty()) {
            Some(at) => tr(
                "view.tools.status.last_backup",
                None,
                &[("date", format_date(at))],
            ),
            None => tr("view.tools.status.automatic_backup", None, &[]),
        };
        next.insert(
            "profile-backup".into(),
            Summary {
                label,
                tone: Tone::from_active(backup.auto_enabled),
                toggle: Some(Toggle {
                    enabled: backup.auto_enabled,
                    action: ToggleAction::ProfileBackup,
                }),
                items: Vec::new(),
            },
        );
    }

    if let Some(count) = raw.endpoints.filter(|count| *count > 0) {
        next.insert(
            "llm-endpoints".into(),
            Summary::plain(
                tr(
                    "view.tools.status.connections_configured",
                    Some(count as i64),
                    &[],
                ),
                Tone::Neutral,
            ),
        );
    }

    next
}

/// The summaries shown: `built` plus the offline record card and the
/// unopened bundles of `inventory` (the `useMemo` of the hook).
pub fn with_live(
    mut built: Summaries,
    offline_probe: Option<&Value>,
    current_user_id: &str,
    unopened_bundles: usize,
    tr: Translate,
) -> Summaries {
    if let Some(summary) = offline_record_summary(offline_probe, current_user_id, tr) {
        built.insert("offline-record".into(), summary);
    }
    if unopened_bundles > 0 {
        built.insert(
            "inventory".into(),
            Summary::plain(
                tr(
                    "view.tools.status.unopened_bundles",
                    Some(unopened_bundles as i64),
                    &[],
                ),
                Tone::Active,
            ),
        );
    }
    built
}

// ----------------------------------------------------------------- backend

fn parse_rules(text: &str) -> Vec<Value> {
    serde_json::from_str::<Vec<Value>>(text).unwrap_or_default()
}

/// Reads what the summaries need from the backend
/// (`loadToolStatusSummaries`' `Promise.all`).
pub async fn gather(backend: Backend) -> Raw {
    let host_read = backend
        .call_async(|h| async move {
            let time = parse_rules(&h.config_string(RuleKind::Time.config_key(), "[]"));
            let context = parse_rules(&h.config_string(RuleKind::Context.config_key(), "[]"));
            let invite = h.config_string("autoAcceptInviteRequests", "Off");
            // `app__app_launcher_snapshot_get` requires both capabilities.
            let launcher = launcher_supported().is_ok().then(|| {
                let snapshot = h.app_launcher_snapshot();
                Launcher {
                    enabled: snapshot.enabled,
                    entries: snapshot
                        .entries
                        .iter()
                        .map(|entry| LauncherEntry {
                            id: entry.id.clone(),
                            name: entry.name.clone(),
                            enabled: entry.enabled,
                            scope: serde_json::to_value(entry.scope)
                                .ok()
                                .and_then(|v| v.as_str().map(String::from))
                                .unwrap_or_else(|| "all".into()),
                        })
                        .collect(),
                }
            });
            let settings = h.profile_backup().settings();
            let backup = Backup {
                auto_enabled: settings.auto_enabled,
                auto_target_dir: settings.auto_target_dir.clone(),
                last_auto_at: settings.last_auto_at.clone(),
            };
            let probe = h
                .feed_logger()
                .probe()
                .await
                .ok()
                .and_then(|probe| serde_json::to_value(&probe).ok());
            (time, context, invite, launcher, backup, probe)
        })
        .await;
    let endpoints =
        crate::dialogs::settings_llm_endpoints::assistant_call(Some(backend), |a| async move {
            a.endpoint_list().map_err(|e| e.to_string())
        })
        .await
        .ok()
        .map(|list| list.len());
    let mut raw = Raw {
        endpoints,
        ..Raw::default()
    };
    if let Some((time, context, invite, launcher, backup, probe)) = host_read {
        raw.time_rules = Some(time);
        raw.context_rules = Some(context);
        raw.invite_mode = Some(invite);
        raw.launcher = launcher;
        raw.backup = Some(backup);
        raw.offline_probe = probe;
    }
    raw
}

/// Serialises the rule list read-modify-write
/// (`PRESENCE_RULES_WRITE`).
static RULES_WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// `setPresenceRuleEnabled`: `app__presence_automation_rule_enabled_set`.
fn set_rule_enabled(
    h: &vrcx_0_runtime_host_desktop::DesktopRuntimeHostState,
    kind: RuleKind,
    rule_id: &str,
    enabled: bool,
) -> Result<(), String> {
    let _write = RULES_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut rules = parse_rules(&h.config_string(kind.config_key(), "[]"));
    for rule in rules
        .iter_mut()
        .filter(|rule| rule.get("id").and_then(Value::as_str) == Some(rule_id))
    {
        if let Some(fields) = rule.as_object_mut() {
            fields.insert("enabled".into(), Value::Bool(enabled));
        }
    }
    let value = serde_json::to_string(&rules).map_err(|e| e.to_string())?;
    h.config_set_values(vec![ConfigWriteEntry {
        key: resolve_config_key(kind.config_key()),
        value,
    }])
    .map_err(|e| e.to_string())
}

/// Runs a toggle that needs no confirmation (everything but
/// [`ToggleAction::ProfileBackup`], which `ToolsPage` handles).
pub async fn set_enabled(
    backend: Backend,
    action: ToggleAction,
    enabled: bool,
) -> Result<(), String> {
    let result = backend
        .call(move |h| match action {
            ToggleAction::PresenceRule { kind, rule_id } => {
                set_rule_enabled(h, kind, &rule_id, enabled)
            }
            ToggleAction::InviteRequests => h
                .config_set_values(vec![ConfigWriteEntry {
                    key: resolve_config_key("autoAcceptInviteRequests"),
                    value: if enabled { "All Favorites" } else { "Off" }.to_string(),
                }])
                .map_err(|e| e.to_string()),
            ToggleAction::AppLauncher => {
                launcher_supported()?;
                h.set_app_launcher_enabled(enabled)
                    .map(drop)
                    .map_err(|e| e.to_string())
            }
            ToggleAction::AppLauncherEntry(id) => {
                launcher_supported()?;
                h.set_app_launcher_entry_enabled(&id, enabled)
                    .map(drop)
                    .map_err(|e| e.to_string())
            }
            ToggleAction::ProfileBackup => Ok(()),
        })
        .await;
    result.unwrap_or_else(|| Err("backend unavailable".into()))
}

/// `requireAppLauncherSupported`.
fn launcher_supported() -> Result<(), String> {
    require_host_capability_supported(HostCapability::GameProcessMonitor)
        .and_then(|_| require_host_capability_supported(HostCapability::GameLaunch))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A translator that shows the key, count and parameters.
    fn tr(key: &str, count: Option<i64>, params: &[(&str, String)]) -> String {
        let mut text = key.to_string();
        if let Some(count) = count {
            text.push_str(&format!("#{count}"));
        }
        for (name, value) in params {
            text.push_str(&format!("|{name}={value}"));
        }
        text
    }

    fn date(value: &str) -> String {
        format!("D({value})")
    }

    fn recorder(session: Value, account: &str, unsynced: i64) -> Value {
        json!({
            "state": "connected",
            "status": {
                "session": session,
                "accountId": account,
                "unsyncedFrames": unsynced
            }
        })
    }

    #[test]
    fn counts_missing_enabled_flags_as_active_and_ignores_invalid_entries() {
        let rules = [
            json!({"id": "first", "enabled": true}),
            json!({"id": "second", "enabled": false}),
            json!({"id": "legacy"}),
            Value::Null,
            json!("invalid"),
        ];
        assert_eq!(count_presence_rules(Some(&rules)), (2, 3));
    }

    #[test]
    fn counts_nothing_when_status_loading_failed() {
        assert_eq!(count_presence_rules(None), (0, 0));
    }

    #[test]
    fn schedule_rules_list_their_window_and_days() {
        let raw = Raw {
            time_rules: Some(vec![
                json!({"id": "morning", "enabled": false}),
                json!({"id": "evening", "enabled": true, "label": "Night", "conditions": [
                    {"type": "timeWindow", "start": "20:00", "end": "23:00", "days": [1, 3]}
                ]}),
            ]),
            ..Raw::default()
        };
        let built = build(&raw, &tr, &date);
        let summary = &built["presence-schedule"];
        assert_eq!(
            summary.label,
            "view.tools.status.rules_enabled_of_total|enabled=1|total=2"
        );
        assert_eq!(summary.tone, Tone::Active);
        assert_eq!(summary.items.len(), 2);
        assert_eq!(
            summary.items[0].label,
            "view.tools.social_automation.schedule_rule_default"
        );
        assert_eq!(
            summary.items[0].description,
            "21:00 - 02:00 / view.tools.social_automation.every_day"
        );
        assert!(!summary.items[0].enabled);
        assert_eq!(summary.items[1].label, "Night");
        assert_eq!(
            summary.items[1].description,
            "20:00 - 23:00 / common.days.monday, common.days.wednesday"
        );
        assert_eq!(
            summary.items[1].action,
            ToggleAction::PresenceRule {
                kind: RuleKind::Time,
                rule_id: "evening".into()
            }
        );
        assert!(!built.contains_key("presence-room-rules"));
    }

    #[test]
    fn all_rules_off_is_neutral_and_all_on_shows_the_count() {
        let off = Raw {
            context_rules: Some(vec![
                json!({"id": "a", "enabled": false, "preset": "withAnyone"}),
            ]),
            ..Raw::default()
        };
        let built = build(&off, &tr, &date);
        let summary = &built["presence-room-rules"];
        assert_eq!(summary.label, "view.tools.status.rules_configured_off#1");
        assert_eq!(summary.tone, Tone::Neutral);
        assert_eq!(
            summary.items[0].description,
            "view.tools.social_automation.preset_with_anyone"
        );

        let on = Raw {
            context_rules: Some(vec![json!({"id": "a", "preset": "unknown"})]),
            ..Raw::default()
        };
        let built = build(&on, &tr, &date);
        assert_eq!(
            built["presence-room-rules"].label,
            "view.tools.status.rules_enabled#1"
        );
        assert_eq!(
            built["presence-room-rules"].items[0].description,
            "view.tools.social_automation.preset_custom"
        );
    }

    #[test]
    fn invite_requests_are_a_label_less_toggle() {
        let raw = Raw {
            invite_mode: Some("All Favorites".into()),
            ..Raw::default()
        };
        let built = build(&raw, &tr, &date);
        let summary = &built["presence-invite-requests"];
        assert_eq!(summary.label, "");
        assert_eq!(summary.tone, Tone::Active);
        assert!(summary.toggle.as_ref().unwrap().enabled);
        let off = Raw {
            invite_mode: Some("Off".into()),
            ..Raw::default()
        };
        assert_eq!(
            build(&off, &tr, &date)["presence-invite-requests"].tone,
            Tone::Neutral
        );
    }

    #[test]
    fn app_launcher_lists_entries_with_their_scope() {
        let raw = Raw {
            launcher: Some(Launcher {
                enabled: true,
                entries: vec![
                    LauncherEntry {
                        id: "obs".into(),
                        name: "obs".into(),
                        enabled: false,
                        scope: "all".into(),
                    },
                    LauncherEntry {
                        id: "discord".into(),
                        name: "discord".into(),
                        enabled: true,
                        scope: "vr".into(),
                    },
                ],
            }),
            ..Raw::default()
        };
        let built = build(&raw, &tr, &date);
        let summary = &built["app-launcher"];
        assert_eq!(summary.label, "view.tools.status.apps_count#2");
        assert_eq!(summary.items[1].description, "dialog.app_launcher.scope_vr");
        assert_eq!(
            summary.items[1].action,
            ToggleAction::AppLauncherEntry("discord".into())
        );
        let empty = Raw {
            launcher: Some(Launcher::default()),
            ..Raw::default()
        };
        assert!(!build(&empty, &tr, &date).contains_key("app-launcher"));
    }

    #[test]
    fn profile_backup_shows_the_last_backup_date_when_a_folder_is_set() {
        let mut backup = Backup {
            auto_enabled: true,
            auto_target_dir: "D:/Backups".into(),
            last_auto_at: None,
        };
        let raw = |backup: &Backup| Raw {
            backup: Some(backup.clone()),
            ..Raw::default()
        };
        let built = build(&raw(&backup), &tr, &date);
        assert_eq!(
            built["profile-backup"].label,
            "view.tools.status.automatic_backup"
        );
        backup.last_auto_at = Some("2026-01-02T03:04:05Z".into());
        backup.auto_enabled = false;
        let built = build(&raw(&backup), &tr, &date);
        assert_eq!(
            built["profile-backup"].label,
            "view.tools.status.last_backup|date=D(2026-01-02T03:04:05Z)"
        );
        assert_eq!(built["profile-backup"].tone, Tone::Neutral);
        backup.auto_target_dir.clear();
        assert!(!build(&raw(&backup), &tr, &date).contains_key("profile-backup"));
    }

    #[test]
    fn llm_endpoints_count_connections() {
        let raw = Raw {
            endpoints: Some(2),
            ..Raw::default()
        };
        assert_eq!(
            build(&raw, &tr, &date)["llm-endpoints"].label,
            "view.tools.status.connections_configured#2"
        );
        let none = Raw {
            endpoints: Some(0),
            ..Raw::default()
        };
        assert!(build(&none, &tr, &date).is_empty());
    }

    #[test]
    fn recorder_card_shows_nothing_until_a_recorder_is_set_up() {
        let probe = json!({"state": "notConfigured"});
        assert_eq!(offline_record_summary(Some(&probe), "usr_self", &tr), None);
        assert_eq!(offline_record_summary(None, "usr_self", &tr), None);
    }

    #[test]
    fn recorder_card_counts_entries_waiting_to_be_filled_in() {
        let waiting = recorder(json!({"state": "recording"}), "usr_self", 42);
        assert_eq!(
            offline_record_summary(Some(&waiting), "usr_self", &tr),
            Some(Summary::plain(
                "offline_record.status_unsynced#42".into(),
                Tone::Active
            ))
        );
        let caught_up = recorder(json!({"state": "recording"}), "usr_self", 0);
        assert_eq!(
            offline_record_summary(Some(&caught_up), "usr_self", &tr),
            Some(Summary::plain(
                "offline_record.health.recording".into(),
                Tone::Active
            ))
        );
    }

    #[test]
    fn recorder_card_shows_the_problem_in_warning_colour() {
        let cases = [
            (
                json!({"state": "unreachable", "message": "timeout"}),
                "offline_record.health.unreachable",
            ),
            (
                recorder(json!({"state": "reconnecting"}), "usr_self", 42),
                "offline_record.health.reconnecting",
            ),
            (
                recorder(json!({"state": "recording"}), "usr_other", 0),
                "offline_record.health.account_mismatch",
            ),
            (
                recorder(
                    json!({"state": "awaitingTwoFactor", "methods": ["totp"]}),
                    "usr_self",
                    0,
                ),
                "offline_record.health.two_factor",
            ),
        ];
        for (probe, message) in cases {
            assert_eq!(
                offline_record_summary(Some(&probe), "usr_self", &tr),
                Some(Summary::plain(message.into(), Tone::Warning)),
                "{message}"
            );
        }
    }

    #[test]
    fn an_account_check_is_skipped_without_credentials_or_a_known_user() {
        let no_credentials = recorder(json!({"state": "noCredentials"}), "usr_other", 0);
        assert_eq!(
            resolve_offline_record_health(&no_credentials, "usr_self")
                .unwrap()
                .message_key,
            "offline_record.health.no_credentials"
        );
        let other = recorder(json!({"state": "recording"}), "usr_other", 0);
        assert_eq!(
            resolve_offline_record_health(&other, "").unwrap().level,
            HealthLevel::Ok
        );
    }

    #[test]
    fn live_cards_join_the_loaded_ones() {
        let probe = recorder(json!({"state": "recording"}), "usr_self", 0);
        let merged = with_live(Summaries::new(), Some(&probe), "usr_self", 3, &tr);
        assert_eq!(
            merged["inventory"],
            Summary::plain("view.tools.status.unopened_bundles#3".into(), Tone::Active)
        );
        assert!(merged.contains_key("offline-record"));
        assert!(with_live(Summaries::new(), None, "usr_self", 0, &tr).is_empty());
    }
}
