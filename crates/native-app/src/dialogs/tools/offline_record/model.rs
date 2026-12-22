//! The offline record dialog's model: `offlineRecordModel.ts` (the setup step,
//! the recorder update notice) and the health and error mapping of
//! `offlineRecordService.ts`, over the probe the backend returns
//! (`FeedLoggerProbe`, `FeedLoggerStatus`).

use serde::Deserialize;
use serde_json::Value;

/// `SETUP_STEPS`.
pub const SETUP_STEPS: u8 = 4;

const RECORDER_DOWNLOAD_URL: &str = "https://github.com/Map1en/VRCX-0/releases/latest/download/";
const WINDOWS_RECORDER_FILES: [&str; 1] = ["vrcx-0-logger_windows_x86_64.exe"];
const LINUX_RECORDER_FILES: [&str; 2] =
    ["vrcx-0-logger_linux_x86_64", "vrcx-0-logger_linux_aarch64"];

const GUIDE_BASE_URL: &str = "https://github.com/GRIMREAPER35487/VRCX-0-Syn/blob/master/guides/";

/// `offlineRecordGuideUrl`.
pub fn guide_url(language: &str) -> String {
    let file = match language {
        "zh-CN" => "recorder.zh-CN.md",
        "zh-TW" => "recorder.zh-Hant.md",
        "ja" => "recorder.ja-JP.md",
        "ko" => "recorder.ko-KR.md",
        _ => "recorder.md",
    };
    format!("{GUIDE_BASE_URL}{file}")
}

/// `FeedLoggerSession`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Session {
    #[default]
    NoCredentials,
    LoggingIn,
    Recording,
    Reconnecting,
    AwaitingTwoFactor {
        methods: Vec<String>,
    },
    LoginFailed {
        reason: String,
    },
}

/// `FeedLoggerDeviceLogin`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum DeviceLogin {
    #[serde(rename_all = "camelCase")]
    Waiting {
        verification_url: String,
        expires_at: i64,
    },
    Expired,
    Failed {
        reason: String,
    },
}

/// `FeedLoggerUpdateCheck`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheck {
    pub latest_version: String,
    pub update_available: bool,
    #[serde(default)]
    pub checked_at: i64,
}

/// `FeedLoggerStatus`: what the connected recorder reports.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Status {
    pub logger_version: String,
    pub protocol_version: u32,
    pub started_at: i64,
    pub server_time: i64,
    pub session: Session,
    pub account_id: Option<String>,
    pub password_saved: bool,
    pub last_error: Option<String>,
    pub storage_error: Option<String>,
    pub unsynced_frames: u64,
    pub oldest_unsynced_at: Option<i64>,
    pub newest_unsynced_at: Option<i64>,
    pub last_pull_at: Option<i64>,
    pub database_bytes: u64,
    pub available_bytes: Option<u64>,
    pub dropped_unsynced_frames: u64,
    pub dropped_after_password_change: u64,
    pub webhook_configured: bool,
    pub webhook_target: Option<String>,
    /// `discord` or `text`.
    pub webhook_format: Option<String>,
    pub last_webhook_at: Option<i64>,
    pub last_webhook_ok: Option<bool>,
    pub device_login: Option<DeviceLogin>,
    pub update_check: Option<UpdateCheck>,
    pub distribution: Option<String>,
}

/// `FeedLoggerProbe`.
#[derive(Clone, Debug, PartialEq)]
pub enum Probe {
    NotConfigured,
    Unreachable(String),
    Unauthorized,
    ClientTooOld,
    LoggerTooOld,
    BetaRecorder,
    BadResponse(String),
    Connected(Box<Status>),
}

impl Probe {
    /// Reads a probe from its JSON (`{ state, ... }`).
    pub fn parse(value: &Value) -> Option<Self> {
        let message = || {
            value
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        Some(match value.get("state")?.as_str()? {
            "notConfigured" => Self::NotConfigured,
            "unreachable" => Self::Unreachable(message()),
            "unauthorized" => Self::Unauthorized,
            "clientTooOld" => Self::ClientTooOld,
            "loggerTooOld" => Self::LoggerTooOld,
            "betaRecorder" => Self::BetaRecorder,
            "badResponse" => Self::BadResponse(message()),
            "connected" => Self::Connected(Box::new(
                serde_json::from_value(value.get("status")?.clone()).ok()?,
            )),
            _ => return None,
        })
    }

    pub fn status(&self) -> Option<&Status> {
        match self {
            Self::Connected(status) => Some(status),
            _ => None,
        }
    }
}

/// `RecorderUpdate`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecorderUpdate {
    Legacy,
    UpToDate,
    AvailableDocker {
        version: String,
    },
    AvailableDownload {
        version: String,
        /// File name and URL.
        downloads: Vec<(String, String)>,
    },
}

/// `resolveRecorderUpdate`.
pub fn resolve_recorder_update(status: &Status) -> Option<RecorderUpdate> {
    let Some(distribution) = status.distribution.as_deref() else {
        return Some(RecorderUpdate::Legacy);
    };
    let check = status.update_check.as_ref()?;
    if !check.update_available {
        return Some(RecorderUpdate::UpToDate);
    }
    if distribution == "docker" {
        return Some(RecorderUpdate::AvailableDocker {
            version: check.latest_version.clone(),
        });
    }
    let files: &[&str] = if distribution == "windows" {
        &WINDOWS_RECORDER_FILES
    } else {
        &LINUX_RECORDER_FILES
    };
    Some(RecorderUpdate::AvailableDownload {
        version: check.latest_version.clone(),
        downloads: files
            .iter()
            .map(|file| {
                (
                    (*file).to_string(),
                    format!("{RECORDER_DOWNLOAD_URL}{file}"),
                )
            })
            .collect(),
    })
}

/// `isAutomaticBackupReady`: backups on and a folder chosen.
pub fn is_automatic_backup_ready(auto_enabled: bool, target_dir: &str) -> bool {
    auto_enabled && !target_dir.is_empty()
}

/// `resolveSetupStep`: `settings` is the recorder address (`None` while
/// the settings are not loaded), `address` whether one is saved.
pub fn resolve_setup_step(
    settings_loaded: bool,
    address_saved: bool,
    backup_ready: bool,
    status: Option<&Status>,
) -> Option<u8> {
    if settings_loaded && !address_saved {
        return Some(if backup_ready { 2 } else { 1 });
    }
    match status.map(|s| &s.session) {
        Some(Session::NoCredentials)
        | Some(Session::LoginFailed { .. })
        | Some(Session::AwaitingTwoFactor { .. }) => Some(4),
        _ => None,
    }
}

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

/// `resolveOfflineRecordHealth`.
pub fn resolve_health(probe: Option<&Probe>, current_user_id: &str) -> Option<Health> {
    use HealthLevel::{Error, Ok, Warning};
    let status = match probe? {
        Probe::NotConfigured => return None,
        Probe::Unreachable(_) => return health(Error, "offline_record.health.unreachable"),
        Probe::Unauthorized => return health(Error, "offline_record.health.unauthorized"),
        Probe::ClientTooOld => return health(Error, "offline_record.health.client_too_old"),
        Probe::LoggerTooOld => return health(Error, "offline_record.health.logger_too_old"),
        Probe::BadResponse(_) => return health(Warning, "offline_record.health.bad_response"),
        Probe::BetaRecorder => return health(Error, "offline_record.health.beta_recorder"),
        Probe::Connected(status) => status,
    };
    if status.session != Session::NoCredentials
        && !current_user_id.is_empty()
        && status
            .account_id
            .as_deref()
            .is_some_and(|id| !id.is_empty() && id != current_user_id)
    {
        return health(Warning, "offline_record.health.account_mismatch");
    }
    match status.session {
        Session::Recording => health(Ok, "offline_record.health.recording"),
        Session::LoggingIn => health(Warning, "offline_record.health.logging_in"),
        Session::Reconnecting => health(Warning, "offline_record.health.reconnecting"),
        Session::AwaitingTwoFactor { .. } => health(Error, "offline_record.health.two_factor"),
        Session::NoCredentials => health(Error, "offline_record.health.no_credentials"),
        Session::LoginFailed { .. } => health(Error, "offline_record.health.login_failed"),
    }
}

/// Orders the status reads: an answer is taken only if nothing newer was.
#[derive(Default)]
pub struct ProbeOrder {
    issued: u64,
    applied: u64,
}

impl ProbeOrder {
    /// A read starting now.
    pub fn start(&mut self) -> u64 {
        self.issued += 1;
        self.issued
    }

    /// Whether the read's answer is still the newest.
    pub fn accept(&mut self, ticket: u64) -> bool {
        let newer = ticket > self.applied;
        if newer {
            self.applied = ticket;
        }
        newer
    }

    /// A status known as of now: every read still running is stale.
    pub fn supersede(&mut self) {
        self.applied = self.start();
    }
}

/// `ERROR_KEYS[code]` of `offlineRecordErrorMessage`.
pub fn error_key(code: &str) -> Option<&'static str> {
    Some(match code {
        "notConfigured" => "offline_record.error.not_configured",
        "notSignedIn" => "offline_record.error.not_signed_in",
        "syncInProgress" => "offline_record.error.sync_in_progress",
        "notPresent" => "offline_record.error.not_present",
        "noSavedCredentials" => "offline_record.error.no_saved_credentials",
        "loggerTooOld" => "offline_record.health.logger_too_old",
        "betaRecorder" => "offline_record.health.beta_recorder",
        "backupRequired" => "offline_record.error.backup_required",
        "accountMismatch" => "offline_record.error.account_mismatch",
        "invalidAddress" => "offline_record.error.invalid_address",
        "invalidPassword" => "offline_record.error.invalid_password",
        "unreachable" => "offline_record.health.unreachable",
        "unauthorized" => "offline_record.health.unauthorized",
        "clientTooOld" => "offline_record.health.client_too_old",
        "rejected" => "offline_record.error.rejected",
        "badResponse" => "offline_record.health.bad_response",
        "storage" => "offline_record.error.storage",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn status(overrides: Value) -> Status {
        let mut base = json!({
            "loggerVersion": "2.31.0",
            "protocolVersion": 1,
            "session": { "state": "recording" },
            "accountId": "usr_self",
            "webhookConfigured": false
        });
        if let (Some(base), Some(extra)) = (base.as_object_mut(), overrides.as_object()) {
            base.extend(extra.clone());
        }
        serde_json::from_value(base).unwrap()
    }

    #[test]
    fn a_late_status_does_not_replace_a_newer_one() {
        let mut order = ProbeOrder::default();
        let (first, second) = (order.start(), order.start());
        assert!(order.accept(second));
        assert!(!order.accept(first));
        let third = order.start();
        order.supersede();
        assert!(!order.accept(third));
        let fourth = order.start();
        assert!(order.accept(fourth));
    }

    #[test]
    fn automatic_backups_count_only_when_on_with_a_folder() {
        assert!(is_automatic_backup_ready(true, "D:/Backups"));
        assert!(!is_automatic_backup_ready(false, "D:/Backups"));
        assert!(!is_automatic_backup_ready(true, ""));
    }

    #[test]
    fn setup_starts_at_backups_then_the_address_while_no_recorder_is_saved() {
        assert_eq!(resolve_setup_step(true, false, false, None), Some(1));
        assert_eq!(resolve_setup_step(true, false, true, None), Some(2));
    }

    #[test]
    fn setup_returns_to_the_vrchat_login_step_while_the_recorder_needs_one() {
        for session in [
            json!({ "state": "noCredentials" }),
            json!({ "state": "loginFailed", "reason": "bad password" }),
            json!({ "state": "awaitingTwoFactor", "methods": ["totp"] }),
        ] {
            let status = status(json!({ "session": session }));
            assert_eq!(resolve_setup_step(true, true, true, Some(&status)), Some(4));
        }
    }

    #[test]
    fn setup_ends_once_the_recorder_is_recording_or_cannot_report() {
        for session in ["recording", "loggingIn", "reconnecting"] {
            let status = status(json!({ "session": { "state": session } }));
            assert_eq!(resolve_setup_step(true, true, true, Some(&status)), None);
        }
        assert_eq!(resolve_setup_step(true, true, false, None), None);
    }

    #[test]
    fn a_recorder_before_update_checks_asks_for_one_update() {
        assert_eq!(
            resolve_recorder_update(&status(json!({}))),
            Some(RecorderUpdate::Legacy)
        );
    }

    #[test]
    fn nothing_shows_while_the_recorder_has_not_managed_to_check() {
        assert_eq!(
            resolve_recorder_update(&status(json!({ "distribution": "docker" }))),
            None
        );
    }

    fn newer() -> Value {
        json!({ "latestVersion": "2.40.0", "updateAvailable": true, "checkedAt": 100 })
    }

    #[test]
    fn an_up_to_date_recorder_says_so() {
        let mut check = newer();
        check["updateAvailable"] = json!(false);
        assert_eq!(
            resolve_recorder_update(&status(
                json!({ "distribution": "binary", "updateCheck": check })
            )),
            Some(RecorderUpdate::UpToDate)
        );
    }

    #[test]
    fn docker_users_pull_the_image_again() {
        assert_eq!(
            resolve_recorder_update(&status(
                json!({ "distribution": "docker", "updateCheck": newer() })
            )),
            Some(RecorderUpdate::AvailableDocker {
                version: "2.40.0".into()
            })
        );
    }

    #[test]
    fn windows_users_get_the_permanent_exe_download() {
        assert_eq!(
            resolve_recorder_update(&status(
                json!({ "distribution": "windows", "updateCheck": newer() })
            )),
            Some(RecorderUpdate::AvailableDownload {
                version: "2.40.0".into(),
                downloads: vec![(
                    "vrcx-0-logger_windows_x86_64.exe".into(),
                    "https://github.com/Map1en/VRCX-0/releases/latest/download/vrcx-0-logger_windows_x86_64.exe".into()
                )]
            })
        );
    }

    #[test]
    fn linux_recorders_link_both_downloads() {
        for distribution in ["binary", "snap"] {
            let update = resolve_recorder_update(&status(
                json!({ "distribution": distribution, "updateCheck": newer() }),
            ));
            let Some(RecorderUpdate::AvailableDownload { downloads, .. }) = update else {
                panic!("expected downloads");
            };
            assert_eq!(
                downloads.into_iter().map(|d| d.1).collect::<Vec<_>>(),
                [
                    "https://github.com/Map1en/VRCX-0/releases/latest/download/vrcx-0-logger_linux_x86_64",
                    "https://github.com/Map1en/VRCX-0/releases/latest/download/vrcx-0-logger_linux_aarch64"
                ]
            );
        }
    }

    #[test]
    fn the_probe_reads_from_the_backend_json() {
        let value = json!({
            "state": "connected",
            "status": { "loggerVersion": "2.31.0", "session": { "state": "recording" } }
        });
        let probe = Probe::parse(&value).unwrap();
        assert_eq!(probe.status().unwrap().logger_version, "2.31.0");
        assert_eq!(
            Probe::parse(&json!({ "state": "unreachable", "message": "down" })),
            Some(Probe::Unreachable("down".into()))
        );
        assert_eq!(
            Probe::parse(&json!({ "state": "notConfigured" })),
            Some(Probe::NotConfigured)
        );
    }

    #[test]
    fn health_follows_the_session_and_the_account() {
        let recording = Probe::Connected(Box::new(status(json!({}))));
        assert_eq!(
            resolve_health(Some(&recording), "usr_self").unwrap().level,
            HealthLevel::Ok
        );
        assert_eq!(
            resolve_health(Some(&recording), "usr_other")
                .unwrap()
                .message_key,
            "offline_record.health.account_mismatch"
        );
        let no_login = Probe::Connected(Box::new(status(json!({
            "session": { "state": "noCredentials" }, "accountId": "usr_other"
        }))));
        assert_eq!(
            resolve_health(Some(&no_login), "usr_self")
                .unwrap()
                .message_key,
            "offline_record.health.no_credentials"
        );
        assert_eq!(resolve_health(Some(&Probe::NotConfigured), ""), None);
        assert_eq!(resolve_health(None, ""), None);
        assert_eq!(
            resolve_health(Some(&Probe::Unauthorized), "")
                .unwrap()
                .level,
            HealthLevel::Error
        );
    }

    #[test]
    fn errors_map_to_their_message_keys() {
        assert_eq!(
            error_key("invalidAddress"),
            Some("offline_record.error.invalid_address")
        );
        assert_eq!(
            error_key("unreachable"),
            Some("offline_record.health.unreachable")
        );
        assert_eq!(error_key("nope"), None);
    }

    #[test]
    fn the_guide_follows_the_interface_language() {
        assert!(guide_url("ja").ends_with("recorder.ja-JP.md"));
        assert!(guide_url("zh-TW").ends_with("recorder.zh-Hant.md"));
        assert!(guide_url("en").ends_with("recorder.md"));
    }
}
