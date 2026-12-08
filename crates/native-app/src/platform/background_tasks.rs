//! The long-running tasks the status bar reports and the critical-task
//! check of the sidebar window mode: the data folder move
//! (`useDataDirMigrationStore`), the profile backup (`useProfileBackupStore`)
//! and the shared world collection import (`useWorldCollectionImportStore`).
//!
//! The web app gets these from events and from the flows that start them.
//! Here one loop reads the runtime's three status snapshots every second
//! (they are plain in-memory reads) and wakes the shell when one changes.

use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use gpui::{App, Entity};
use serde_json::Value;
use vrcx_0_application::collections::SharedCollectionImportState;

use crate::backend::Backend;
use crate::session::Session;

/// How often the snapshots are read.
const POLL: Duration = Duration::from_secs(1);

/// `useDataDirMigrationStore().status`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataDirStatus {
    /// `idle`, `running`, `cancelling`, `completed`, `error`, ...
    pub state: String,
    pub phase: Option<String>,
    pub percent: Option<u64>,
    pub error_code: Option<String>,
}

impl DataDirStatus {
    pub fn from_value(value: &Value) -> Self {
        Self {
            state: value
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("idle")
                .to_string(),
            phase: value
                .get("phase")
                .and_then(Value::as_str)
                .map(str::to_string),
            percent: value.get("percent").and_then(Value::as_u64),
            error_code: value
                .get("error")
                .and_then(|e| e.get("code"))
                .and_then(Value::as_str)
                .map(str::to_string),
        }
    }

    /// The segment's `visible`.
    pub fn visible(&self) -> bool {
        matches!(self.state.as_str(), "running" | "cancelling" | "error")
    }

    /// `running` or `cancelling`: a critical task (`dataDirMigration`).
    pub fn busy(&self) -> bool {
        matches!(self.state.as_str(), "running" | "cancelling")
    }
}

/// `useProfileBackupStore().status`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BackupStatus {
    /// `idle`, `running`, `retryable` or `error`.
    pub state: String,
    /// `manual` or `auto`.
    pub kind: Option<String>,
    pub phase: Option<String>,
    pub percent: Option<u64>,
    pub error_code: Option<String>,
}

impl BackupStatus {
    pub fn from_value(value: &Value) -> Self {
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
        Self {
            state: text("state").unwrap_or_else(|| "idle".into()),
            kind: text("kind"),
            phase: text("phase"),
            percent: value.get("percent").and_then(Value::as_u64),
            error_code: value
                .get("error")
                .and_then(|e| e.get("code"))
                .and_then(Value::as_str)
                .map(str::to_string),
        }
    }

    /// `retryable` or `error`.
    pub fn failed(&self) -> bool {
        matches!(self.state.as_str(), "retryable" | "error")
    }
}

/// `useWorldCollectionImportStore`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CollectionImport {
    pub active: bool,
    pub progress: u32,
    pub total: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub data_dir: DataDirStatus,
    pub backup: BackupStatus,
    pub collection: CollectionImport,
}

static SNAPSHOT: LazyLock<Mutex<Snapshot>> = LazyLock::new(|| Mutex::new(Snapshot::default()));

/// The latest snapshot.
pub fn snapshot() -> Snapshot {
    SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// `isCriticalTaskActive`: a data folder move is running (the database
/// maintenance, upgrade and restore tasks have no native owner that reports
/// here).
pub fn critical_task_active() -> bool {
    SNAPSHOT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .data_dir
        .busy()
}

fn read(host: &vrcx_0_runtime_host_desktop::DesktopRuntimeHostState) -> Snapshot {
    let value = |status: Result<Value, serde_json::Error>| status.unwrap_or(Value::Null);
    let collection = host.shared_collection_import_status();
    Snapshot {
        data_dir: DataDirStatus::from_value(&value(serde_json::to_value(
            host.data_dir().current_status(),
        ))),
        backup: BackupStatus::from_value(&value(serde_json::to_value(
            host.profile_backup().current_status(),
        ))),
        collection: CollectionImport {
            active: matches!(
                collection.status,
                SharedCollectionImportState::Running | SharedCollectionImportState::Cancelling
            ),
            progress: collection.processed,
            total: collection.total,
        },
    }
}

/// How often the offline recorder is probed (`offlineRecordService`).
const PROBE_POLL: Duration = Duration::from_secs(30);

/// The last `FeedLoggerProbe` (`useOfflineRecordStore().health`) as JSON.
static FEED_PROBE: LazyLock<Mutex<Option<Value>>> = LazyLock::new(|| Mutex::new(None));

/// The latest recorder probe, `None` before the first answer.
pub fn feed_probe() -> Option<Value> {
    FEED_PROBE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Starts the loops (`platform::init`).
pub fn start(session: &Entity<Session>, backend: &Backend, cx: &mut App) {
    start_probe(session, backend, cx);
    let session = session.clone();
    let backend = backend.clone();
    cx.spawn(async move |cx| loop {
        if let Some(next) = backend.call(read).await {
            let changed = {
                let mut current = SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner());
                let changed = *current != next;
                if changed {
                    *current = next;
                }
                changed
            };
            if changed {
                cx.update(|cx| session.update(cx, |_, cx| cx.notify()));
            }
        }
        cx.background_executor().timer(POLL).await;
    })
    .detach();
}

/// Probes the recorder every [`PROBE_POLL`] and wakes the shell when the
/// answer changes. The probe is a short request to the paired recorder (it
/// answers `notConfigured` at once when none is set up).
fn start_probe(session: &Entity<Session>, backend: &Backend, cx: &mut App) {
    let session = session.clone();
    let backend = backend.clone();
    cx.spawn(async move |cx| loop {
        let next = backend
            .call_async(|h| async move {
                let probe = h.feed_logger().probe().await.ok()?;
                serde_json::to_value(&probe).ok()
            })
            .await
            .flatten();
        if let Some(next) = next {
            let changed = {
                let mut current = FEED_PROBE.lock().unwrap_or_else(|e| e.into_inner());
                let changed = current.as_ref() != Some(&next);
                if changed {
                    *current = Some(next);
                }
                changed
            };
            if changed {
                cx.update(|cx| session.update(cx, |_, cx| cx.notify()));
            }
        }
        cx.background_executor().timer(PROBE_POLL).await;
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_data_dir_segment_shows_while_moving_or_failed() {
        let running =
            DataDirStatus::from_value(&json!({"state":"running","phase":"copying","percent":40}));
        assert!(running.visible() && running.busy());
        assert_eq!(running.phase.as_deref(), Some("copying"));
        assert_eq!(running.percent, Some(40));
        let error = DataDirStatus::from_value(&json!({"state":"error","error":{"code":"io"}}));
        assert!(error.visible() && !error.busy());
        assert_eq!(error.error_code.as_deref(), Some("io"));
        let done = DataDirStatus::from_value(&json!({"state":"completed"}));
        assert!(!done.visible() && !done.busy());
        assert!(!DataDirStatus::from_value(&Value::Null).visible());
    }

    #[test]
    fn a_backup_failure_is_retryable_or_an_error() {
        let status = BackupStatus::from_value(&json!({"state":"retryable","kind":"auto"}));
        assert!(status.failed());
        assert_eq!(status.kind.as_deref(), Some("auto"));
        assert!(!BackupStatus::from_value(&json!({"state":"running"})).failed());
        assert_eq!(BackupStatus::from_value(&Value::Null).state, "idle");
    }
}
