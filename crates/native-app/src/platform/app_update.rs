//! The app update state: `updateLoop` of `runtimeStore.ts` (the update
//! slice), `src/services/update-service/*` (`appUpdateSnapshot.ts`,
//! `downloadInstall.ts`), `updateInstallService.ts`,
//! `backgroundMaintenanceUpdateService.ts` and `UpdateAvailableToastHost.tsx`.
//!
//! The runtime reports `appUpdateStatus` (a check result),
//! `appUpdateDownloadProgress` and `appUpdateInstalled`; [`on_event`] folds
//! them into the [`AppUpdate`] global the title bar's update button and the
//! updater dialog read, shows the update toast, and runs the registry backup
//! maintenance after a status event (`runForegroundUpdateRegistryBackupMaintenance`).
//! The commands (`appAppUpdateCheckRun`, `appAppUpdateReleaseGet`,
//! `appAppUpdateInstallConfirm`) are [`check_now`], [`release_for_channel`]
//! and [`confirm_install`].

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use gpui::{App, Entity, Global};
use serde_json::Value;
use vrcx_0_application::profile::AppUpdateChannel;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::panels::{ToastKind, ToastOptions, ToastPosition};

use crate::backend::Backend;
use crate::dialogs::system::changelog_model::{
    format_release_display_version, release_channel_for_version, ReleaseChannel,
};
use crate::entity::actions::EntityActions;
use crate::entity::AppSession;
use crate::session::Session;

/// `formatReleaseDisplayVersion(version) || version`.
fn display_version_or_raw(version: String) -> String {
    let formatted = format_release_display_version(&version);
    if formatted.is_empty() {
        version
    } else {
        formatted
    }
}

/// `isUpdateCheckDisabledBuild`: `VRCX_0_DISABLE_UPDATE_CHECK=1` at build
/// time. (The native build only ever installs a native release: see
/// [`crate::platform::updater::native_target`].) The runtime's
/// `app_update_check_disabled` option and the settings manifest's
/// `UpdateCheckDisabledBuild` requirement read this one value.
pub fn update_check_disabled() -> bool {
    option_env!("VRCX_0_DISABLE_UPDATE_CHECK") == Some("1")
}

/// `VRCX_0_BUILD_LABEL`, as `getVrcxBuildLabel` normalises it.
pub fn build_label() -> String {
    option_env!("VRCX_0_BUILD_LABEL")
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

/// `isPreviewBuildLabel`: the `preview` and `test` builds.
pub fn is_preview_build_label(label: &str) -> bool {
    matches!(label.trim().to_lowercase().as_str(), "preview" | "test")
}

/// `getPreviewStableReleaseUpdateMode().enabled`.
pub fn preview_stable_release_update_mode() -> bool {
    is_preview_build_label(&build_label())
}

/// `links.releases`.
const LINK_RELEASES: &str = "https://github.com/GRIMREAPER35487/VRCX-0-Syn/releases";
/// `UPDATE_AVAILABLE_TOAST_ID`.
pub const UPDATE_AVAILABLE_TOAST_ID: &str = "vrcx-update-available";
/// `UPDATE_READY_TOAST_DURATION_MS`.
const UPDATE_READY_TOAST_DURATION: Duration = Duration::from_millis(4000);
/// `AUTO_DOWNLOAD_UI_DELAY_MS`: 30 minutes.
const AUTO_DOWNLOAD_UI_DELAY: Duration = Duration::from_secs(30 * 60);

// ---------------------------------------------------------------- State

/// `AppUpdateReleaseSnapshot` with the display fields
/// `toUpdaterReleaseSnapshot` adds (`title`, `currentVersion`,
/// `latestVersion`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub display_name: String,
    pub tag_name: String,
    pub html_url: String,
    pub published_at: String,
    pub body: String,
    pub canonical_version: String,
    pub display_version: String,
    pub channel: ReleaseChannel,
    pub manifest_url: String,
    pub target: String,
    /// `updaterType === 'tauri'` (otherwise `manual`).
    pub tauri: bool,
    pub title: String,
    pub current_version: String,
    pub latest_version: String,
}

impl Release {
    /// `toNormalizedReleaseFromSnapshot` + `toUpdaterReleaseSnapshot`.
    pub fn from_json(value: &Value) -> Option<Self> {
        if !value.is_object() {
            return None;
        }
        let s = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let display_name = s("displayName");
        let tag_name = s("tagName");
        let canonical_version = s("canonicalVersion");
        let display_version = s("displayVersion");
        let version = crate::dialogs::system::current_version();
        let formatted_canonical = format_release_display_version(&canonical_version);
        let latest_version = if !display_version.is_empty() {
            display_version.clone()
        } else if !formatted_canonical.is_empty() {
            formatted_canonical
        } else {
            tag_name.clone()
        };
        Some(Self {
            title: if display_name.is_empty() {
                tag_name.clone()
            } else {
                display_name.clone()
            },
            current_version: display_version_or_raw(version),
            latest_version,
            channel: if s("channel") == "beta" {
                ReleaseChannel::Beta
            } else {
                ReleaseChannel::Stable
            },
            tauri: s("updaterType") == "tauri",
            html_url: s("htmlUrl"),
            published_at: s("publishedAt"),
            body: s("body"),
            manifest_url: s("manifestUrl"),
            target: s("target"),
            display_name,
            tag_name,
            canonical_version,
            display_version,
        })
    }

    /// `canInstallUpdateRelease`.
    pub fn can_install(&self) -> bool {
        self.tauri && !self.manifest_url.trim().is_empty() && !self.target.trim().is_empty()
    }

    /// `getLatestUpdaterDisplayVersion` + `formatUpdateVersion`: the version
    /// the toasts show.
    fn toast_version(&self) -> String {
        let version = [
            &self.latest_version,
            &self.display_version,
            &self.canonical_version,
            &self.tag_name,
        ]
        .into_iter()
        .map(|v| v.trim())
        .find(|v| !v.is_empty())
        .unwrap_or("-");
        if version != "-" && version.starts_with(['v', 'V']) {
            version[1..].to_string()
        } else {
            version.to_string()
        }
    }
}

/// `AppUpdateDownloadPhase`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Downloading,
    Downloaded,
    Installing,
    Error,
}

impl Phase {
    fn parse(value: &str) -> Self {
        match value {
            "downloading" => Self::Downloading,
            "downloaded" => Self::Downloaded,
            "installing" => Self::Installing,
            "error" => Self::Error,
            _ => Self::Idle,
        }
    }
}

/// `runtimeStore.updateLoop` (the update fields).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub has_available_update: bool,
    pub last_check_at: Option<String>,
    pub last_check_detail: String,
    pub latest_release: Option<Release>,
    /// `autoDownloadState`.
    pub phase: Phase,
    pub downloaded_version: Option<String>,
    /// `downloadProgress`, 0 to 100.
    pub download_progress: u32,
    pub downloaded_bytes: u64,
    pub auto_download_started_at: Option<String>,
    pub auto_download_ui_visible: bool,
}

impl State {
    /// `shouldShowUpdateUi`.
    pub fn should_show_update_ui(&self) -> bool {
        let Some(release) = self
            .latest_release
            .as_ref()
            .filter(|_| self.has_available_update)
        else {
            return false;
        };
        !release.tauri || self.auto_download_ui_visible
    }

    /// The downloaded version is the latest release's.
    pub fn has_matching_download(&self) -> bool {
        self.latest_release.as_ref().is_some_and(|release| {
            !release.canonical_version.is_empty()
                && self.downloaded_version.as_deref() == Some(release.canonical_version.as_str())
        })
    }
}

#[derive(Default)]
struct Runtime {
    state: State,
    /// Bumped to cancel the pending `autoDownloadUiTimer`.
    timer_epoch: u64,
    timer_active: bool,
    /// `directInstallInFlight`.
    direct_install: bool,
    /// What the update toast shows now, so an unchanged state does not
    /// restart it (the toast host's effect dependencies).
    toast_signature: Option<String>,
}

#[derive(Default)]
struct AppUpdate(Runtime);

impl Global for AppUpdate {}

/// The update state.
pub fn state(cx: &App) -> State {
    cx.try_global::<AppUpdate>()
        .map(|u| u.0.state.clone())
        .unwrap_or_default()
}

fn with<R>(cx: &mut App, f: impl FnOnce(&mut Runtime) -> R) -> R {
    f(&mut cx.default_global::<AppUpdate>().0)
}

/// After a change: the toast host's effect, then a repaint of the title bar
/// and the updater dialog.
fn changed(cx: &mut App) {
    sync_toast(cx);
    cx.refresh_windows();
}

fn backend(cx: &App) -> Option<Backend> {
    cx.try_global::<AppSession>()
        .and_then(|s| s.0.read(cx).backend.clone())
}

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

// ---------------------------------------------------------------- Commands

/// What a check or a channel lookup answered (`AppUpdateStatusSnapshot`).
#[derive(Clone, Debug)]
pub struct Check {
    pub error: Option<String>,
    pub release: Option<Release>,
    pub has_available_update: bool,
}

/// `commands.appAppUpdateCheckRun`.
pub fn check_now(backend: &Backend) -> impl Future<Output = Result<Check, String>> {
    let call = backend.call_async(|h| async move {
        serde_json::to_value(h.check_for_app_update().await).map_err(|e| e.to_string())
    });
    async move {
        let status = call
            .await
            .ok_or_else(|| "app update check failed".to_string())??;
        Ok(Check {
            error: status
                .get("error")
                .and_then(Value::as_str)
                .map(str::to_string),
            release: status.get("release").and_then(Release::from_json),
            has_available_update: status
                .get("hasAvailableUpdate")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

/// `commands.appAppUpdateReleaseGet(channel)`.
pub fn release_for_channel(
    backend: &Backend,
    channel: ReleaseChannel,
) -> impl Future<Output = Result<Option<Release>, String>> {
    let channel = match channel {
        ReleaseChannel::Stable => AppUpdateChannel::Stable,
        ReleaseChannel::Beta => AppUpdateChannel::Beta,
    };
    let call = backend.call_async(move |h| async move {
        let release = h
            .latest_app_update_release_for_channel(channel)
            .await
            .map_err(|e| e.to_string())?;
        Ok::<_, String>(release.and_then(|r| serde_json::to_value(r).ok()))
    });
    async move {
        let release = call
            .await
            .ok_or_else(|| "app update release lookup failed".to_string())??;
        Ok(release.as_ref().and_then(Release::from_json))
    }
}

/// `confirmInstall(version)` (`commands.appAppUpdateInstallConfirm`): the
/// download and the install, resolved when the installer has run.
pub fn confirm_install(
    backend: &Backend,
    version: String,
) -> impl Future<Output = Result<(), String>> {
    let call = backend.call_async(move |h| async move {
        h.install_app_update(&version)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    });
    async move {
        call.await
            .unwrap_or_else(|| Err("app update install failed".to_string()))
    }
}

/// `restartApplication`: once, however many callers ask.
pub fn restart(cx: &mut App) {
    static RESTARTING: AtomicBool = AtomicBool::new(false);
    if !RESTARTING.swap(true, Ordering::AcqRel) {
        cx.restart();
    }
}

/// How long the "failed to install" toast stays before the restart.
const FAILED_INSTALL_RESTART_DELAY: std::time::Duration = std::time::Duration::from_secs(6);

/// The installer did not start (blocked, or refused by the user) but the
/// runtime was already stopped for it: starts the app again, once the error
/// toast could be read.
pub fn restart_after_failed_install(cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(FAILED_INSTALL_RESTART_DELAY)
            .await;
        cx.update(restart);
    })
    .detach();
}

// ---------------------------------------------------------------- Events

/// The runtime's update events. The session calls this for
/// `appUpdateStatus`, `appUpdateDownloadProgress` and `appUpdateInstalled`
/// (`session` is the session being updated: it is only cloned here).
pub fn on_event(name: &str, payload: &Value, session: &Entity<Session>, cx: &mut App) {
    match name {
        "appUpdateStatus" => {
            apply_status(payload, cx);
            // `runForegroundUpdateRegistryBackupMaintenance`.
            let session = session.clone();
            cx.defer(move |cx| {
                crate::dialogs::system::registry_maintenance::run(&session, "foreground-update", cx)
            });
        }
        "appUpdateDownloadProgress" => on_download_progress(payload, cx),
        "appUpdateInstalled" => on_installed(payload, cx),
        _ => {}
    }
}

/// The startup snapshot (`hydrateBackendRuntimeSnapshot`): the status
/// (`handleAppUpdateStatusEvent`) and the download status
/// (`handleAppUpdateDownloadStatusSnapshot`) of the ancillary runtime
/// snapshot.
pub fn hydrate(ancillary: &Value, cx: &mut App) {
    if let Some(status) = ancillary.get("appUpdateStatus").filter(|v| v.is_object()) {
        apply_status(status, cx);
    }
    if let Some(download) = ancillary
        .get("appUpdateDownloadStatus")
        .filter(|v| v.is_object())
    {
        apply_download_json(download, cx);
    }
}

/// `applyAppUpdateCheckSnapshot`.
fn apply_status(snapshot: &Value, cx: &mut App) {
    if let Some(error) = snapshot.get("error").and_then(Value::as_str) {
        with(cx, |r| {
            r.state.last_check_at = Some(now_iso());
            r.state.last_check_detail = error.to_string();
        });
        cx.refresh_windows();
        return;
    }
    let detail = snapshot
        .get("detail")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let release = snapshot.get("release").and_then(Release::from_json);
    let has = snapshot
        .get("hasAvailableUpdate")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let should_notify = snapshot
        .get("shouldNotify")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    match release {
        Some(release) if has => {
            let detail = if should_notify {
                // `recordAvailableUpdate`.
                let channel = t(
                    if release.channel == ReleaseChannel::Beta {
                        "dialog.vrcx_updater.channel.beta"
                    } else {
                        "dialog.vrcx_updater.channel.stable"
                    },
                    cx,
                );
                t_with(
                    "service.background_maintenance_service.dynamic.version_value_is_available_on_the_value_branch",
                    &[
                        (
                            "value",
                            format_release_display_version(&release.canonical_version),
                        ),
                        ("value2", channel.to_string()),
                    ],
                    cx,
                )
                .to_string()
            } else {
                detail
            };
            set_check_result(true, detail, Some(release), cx);
        }
        _ => set_check_result(false, detail, None, cx),
    }
}

/// `setUpdaterCheckResult`.
fn set_check_result(
    has_available_update: bool,
    detail: String,
    release: Option<Release>,
    cx: &mut App,
) {
    with(cx, |r| {
        let next = release
            .as_ref()
            .map(|r| r.canonical_version.clone())
            .unwrap_or_default();
        let current = r
            .state
            .latest_release
            .as_ref()
            .map(|r| r.canonical_version.clone())
            .unwrap_or_default();
        if !has_available_update || next != current {
            reset_auto_download_ui_delay(r);
        }
        r.state.has_available_update = has_available_update;
        r.state.last_check_at = Some(now_iso());
        r.state.last_check_detail = detail;
        r.state.latest_release = if has_available_update { release } else { None };
    });
    changed(cx);
}

/// `resetAutoDownloadUiDelay`.
fn reset_auto_download_ui_delay(r: &mut Runtime) {
    clear_timer(r);
    r.state.auto_download_started_at = None;
    r.state.auto_download_ui_visible = false;
}

fn clear_timer(r: &mut Runtime) {
    r.timer_epoch += 1;
    r.timer_active = false;
}

/// `handleAppUpdateDownloadProgressEvent`.
fn on_download_progress(payload: &Value, cx: &mut App) {
    let phase = apply_download_json(payload, cx);
    let direct = with(cx, |r| r.direct_install);
    if !direct || phase != Phase::Downloaded {
        return;
    }
    show_toast(
        ToastOptions::new(
            ToastKind::Loading,
            t("message.vrcx_updater.installing_update", cx),
        )
        .key(UPDATE_AVAILABLE_TOAST_ID)
        .timeout(None),
        cx,
    );
}

/// `applyAppUpdateDownloadState` for a progress payload or a status
/// snapshot. Returns the phase.
fn apply_download_json(payload: &Value, cx: &mut App) -> Phase {
    let phase = Phase::parse(payload.get("phase").and_then(Value::as_str).unwrap_or(""));
    let version = payload
        .get("version")
        .and_then(Value::as_str)
        .map(str::to_string);
    let started_at = payload
        .get("startedAt")
        .and_then(Value::as_str)
        .map(str::to_string);
    let bytes = payload
        .get("downloadedBytes")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let percent = payload.get("percent").and_then(Value::as_u64).unwrap_or(0) as u32;
    apply_download_state(phase, version, started_at, bytes, percent, cx);
    phase
}

fn apply_download_state(
    phase: Phase,
    version: Option<String>,
    started_at: Option<String>,
    downloaded_bytes: u64,
    percent: u32,
    cx: &mut App,
) {
    let schedule = with(cx, |r| {
        let s = &mut r.state;
        let starts_new = phase == Phase::Downloading
            && (s.phase != Phase::Downloading
                || s.downloaded_version != version
                || s.auto_download_started_at != started_at);
        let auto_started = if phase == Phase::Downloading {
            if starts_new {
                Some(started_at.clone().unwrap_or_else(now_iso))
            } else {
                s.auto_download_started_at.clone()
            }
        } else {
            None
        };
        let visible = matches!(phase, Phase::Downloaded | Phase::Installing | Phase::Error)
            || s.auto_download_ui_visible;
        s.phase = phase;
        s.downloaded_version = version.clone();
        s.download_progress = percent;
        s.downloaded_bytes = downloaded_bytes;
        s.auto_download_started_at = auto_started.clone();
        s.auto_download_ui_visible = visible;
        if phase == Phase::Downloading && auto_started.is_some() && !visible {
            let timer_active = r.timer_active;
            match (starts_new || !timer_active, version, auto_started) {
                (true, Some(version), Some(started)) => Some((version, started)),
                _ => None,
            }
        } else {
            clear_timer(r);
            None
        }
    });
    if let Some((version, started)) = schedule {
        schedule_ui_delay(version, started, cx);
    }
    changed(cx);
}

/// `scheduleAutoDownloadUi`: the update UI of a background download shows
/// once it has run 30 minutes.
fn schedule_ui_delay(version: String, started_at: String, cx: &mut App) {
    let epoch = with(cx, |r| {
        r.timer_epoch += 1;
        r.timer_active = true;
        r.timer_epoch
    });
    let started_ms = DateTime::parse_from_rfc3339(&started_at)
        .map(|d| d.timestamp_millis())
        .unwrap_or_else(|_| vrcx_0_native_kit::dates::now_ms());
    let remaining = (started_ms + AUTO_DOWNLOAD_UI_DELAY.as_millis() as i64
        - vrcx_0_native_kit::dates::now_ms())
    .max(0) as u64;
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(remaining))
            .await;
        cx.update(|cx| {
            let show = with(cx, |r| {
                if r.timer_epoch != epoch {
                    return false;
                }
                r.timer_active = false;
                let s = &mut r.state;
                if s.phase != Phase::Downloading
                    || s.downloaded_version.as_deref() != Some(version.as_str())
                    || s.auto_download_started_at.as_deref() != Some(started_at.as_str())
                {
                    return false;
                }
                s.auto_download_ui_visible = true;
                true
            });
            if show {
                changed(cx);
            }
        });
    })
    .detach();
}

/// `handleAppUpdateInstalledEvent`: the state resets, the ready toast shows
/// and the app restarts.
fn on_installed(payload: &Value, cx: &mut App) {
    with(cx, |r| {
        clear_timer(r);
        r.state = State::default();
        r.toast_signature = None;
    });
    let version = payload
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let display = display_version_or_raw(version);
    show_toast(
        ToastOptions::new(
            ToastKind::Success,
            t_with(
                "dialog.vrcx_updater.ready_for_update",
                &[("value", display)],
                cx,
            ),
        )
        .key(UPDATE_AVAILABLE_TOAST_ID)
        .timeout(Some(UPDATE_READY_TOAST_DURATION)),
        cx,
    );
    cx.refresh_windows();
    restart(cx);
}

// ---------------------------------------------------------------- Install

/// `resetAutoDownloadInstallState`.
fn reset_install_state(cx: &mut App) {
    with(cx, |r| {
        r.state.phase = Phase::Idle;
        r.state.downloaded_version = None;
        r.state.download_progress = 0;
        r.state.downloaded_bytes = 0;
    });
    changed(cx);
}

/// `installUpdateRelease`: downloads and installs `release` from the update
/// toast or the title bar button; the runtime's installed event restarts the
/// app.
pub fn install_release(release: Option<Release>, cx: &mut App) {
    if with(cx, |r| r.direct_install) {
        return;
    }
    let Some(release) = release.filter(Release::can_install) else {
        show_toast(
            ToastOptions::new(
                ToastKind::Error,
                t("message.vrcx_updater.no_downloadable_releases_found", cx),
            )
            .key(UPDATE_AVAILABLE_TOAST_ID)
            .close_button(),
            cx,
        );
        return;
    };
    dismiss_toast(cx);
    let Some(backend) = backend(cx) else {
        return;
    };
    with(cx, |r| r.direct_install = true);
    cx.spawn(async move |cx| {
        let result = confirm_install(&backend, release.canonical_version.clone()).await;
        cx.update(|cx| {
            with(cx, |r| r.direct_install = false);
            if let Err(error) = result {
                reset_install_state(cx);
                let fallback = t("message.vrcx_updater.failed_install", cx);
                show_toast(
                    ToastOptions::new(ToastKind::Error, user_facing_error(&error, &fallback))
                        .key(UPDATE_AVAILABLE_TOAST_ID)
                        .timeout(None)
                        .close_button(),
                    cx,
                );
            }
        });
    })
    .detach();
}

/// `openOrInstallLatestAvailableUpdate`: install the latest release when the
/// updater can, else open its page.
pub fn open_or_install_latest(cx: &mut App) {
    let release = state(cx).latest_release;
    if release.as_ref().is_some_and(Release::can_install) {
        install_release(release, cx);
        return;
    }
    cx.open_url(
        release
            .as_ref()
            .map(|r| r.html_url.as_str())
            .filter(|url| !url.is_empty())
            .unwrap_or(LINK_RELEASES),
    );
}

// ---------------------------------------------------------------- Toast

fn toaster(cx: &App) -> Option<Entity<vrcx_0_native_kit::panels::Toaster>> {
    cx.try_global::<EntityActions>()
        .and_then(|actions| actions.toaster.clone())
}

/// Every updater toast is `position: 'bottom-right'` in
/// `UpdateAvailableToastHost` and `updateInstallService`.
fn show_toast(options: ToastOptions, cx: &mut App) {
    let options = options.position(ToastPosition::BottomRight);
    if let Some(toaster) = toaster(cx) {
        toaster.update(cx, |toaster, cx| {
            toaster.show(options, cx);
        });
    }
}

fn dismiss_toast(cx: &mut App) {
    if let Some(toaster) = toaster(cx) {
        toaster.update(cx, |toaster, cx| {
            toaster.dismiss_key(UPDATE_AVAILABLE_TOAST_ID, cx)
        });
    }
}

/// The main window was built again (background mode destroyed it, and its
/// toasts): shows the update toast in the new one.
pub fn show_toast_again(cx: &mut App) {
    with(cx, |r| r.toast_signature = None);
    sync_toast(cx);
}

/// `UpdateAvailableToastHost`: the update toast while the update UI shows
/// (`showUpdateAvailableToast`, or `showUpdateReadyToast` once the
/// download is in), closed otherwise.
fn sync_toast(cx: &mut App) {
    let state = state(cx);
    let release = state
        .latest_release
        .clone()
        .filter(|_| state.should_show_update_ui());
    let Some(release) = release else {
        if with(cx, |r| r.toast_signature.take()).is_some() {
            dismiss_toast(cx);
        }
        return;
    };
    let ready = state.phase == Phase::Downloaded && state.has_matching_download();
    let signature = format!(
        "{}|{:?}|{:?}",
        release.canonical_version, state.phase, state.downloaded_version
    );
    if with(cx, |r| {
        let same = r.toast_signature.as_deref() == Some(signature.as_str());
        r.toast_signature = Some(signature);
        same
    }) {
        return;
    }
    let version = release.toast_version();
    let options = if ready {
        ToastOptions::new(
            ToastKind::Success,
            t_with(
                "dialog.vrcx_updater.ready_for_update",
                &[("value", version)],
                cx,
            ),
        )
    } else {
        ToastOptions::new(
            ToastKind::Info,
            t(
                "service.background_maintenance.label.vrcx_update_available",
                cx,
            ),
        )
        .description(version)
    };
    show_toast(
        options
            .key(UPDATE_AVAILABLE_TOAST_ID)
            .timeout(None)
            .action(t("nav_menu.update", cx), |_, cx| open_or_install_latest(cx))
            .close_button(),
        cx,
    );
}

/// The channel of the running build (`releaseChannelForVersion(VERSION) ??
/// 'stable'`).
pub fn current_channel() -> ReleaseChannel {
    release_channel_for_version(&crate::dialogs::system::current_version())
        .unwrap_or(ReleaseChannel::Stable)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn release(tauri: bool) -> Release {
        Release::from_json(&json!({
            "displayName": "VRCX-0 1.2.3",
            "tagName": "v1.2.3",
            "htmlUrl": "https://example.test/r",
            "publishedAt": "2026-01-02T03:04:05Z",
            "body": "",
            "canonicalVersion": "1.2.3",
            "displayVersion": "1.2.3",
            "channel": "stable",
            "manifestUrl": "https://example.test/latest.json",
            "target": "windows-x86_64",
            "updaterType": if tauri { "tauri" } else { "manual" },
        }))
        .unwrap()
    }

    #[test]
    fn manual_updates_show_the_ui_at_once() {
        let state = State {
            has_available_update: true,
            latest_release: Some(release(false)),
            ..State::default()
        };
        assert!(state.should_show_update_ui());
    }

    #[test]
    fn background_downloads_wait_for_the_ui_delay() {
        let mut state = State {
            has_available_update: true,
            latest_release: Some(release(true)),
            ..State::default()
        };
        assert!(!state.should_show_update_ui());
        state.auto_download_ui_visible = true;
        assert!(state.should_show_update_ui());
        state.has_available_update = false;
        assert!(!state.should_show_update_ui());
    }

    #[test]
    fn a_release_installs_only_with_a_manifest_and_target() {
        assert!(release(true).can_install());
        assert!(!release(false).can_install());
    }

    #[test]
    fn toast_version_drops_the_leading_v() {
        let mut r = release(true);
        r.latest_version = "v2.0.0".into();
        assert_eq!(r.toast_version(), "2.0.0");
    }

    #[test]
    fn preview_labels() {
        assert!(is_preview_build_label(" Preview "));
        assert!(is_preview_build_label("test"));
        assert!(!is_preview_build_label(""));
    }
}
