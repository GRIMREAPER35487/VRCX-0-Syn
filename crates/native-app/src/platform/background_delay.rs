//! The background mode delay: `src-tauri/src/bootstrap/background_delay.rs`.
//!
//! Hiding the window to the tray with `backgroundModeEnabled` set does not
//! start background mode at once when `backgroundModeDelayEnabled` is on: the
//! window hides, a timer runs for `backgroundModeDelayMinutes`, and only then,
//! if nothing has happened since, the backend switches to background mode.
//!
//! Tauri keeps a generation counter plus a oneshot cancel channel; here a
//! GPUI timer task checks the counter when it wakes instead. Every
//! [`arm`] bumps the counter (so the previous timer is stale) and
//! [`cancel`] bumps it too.
//!
//! Cancel points, as in Tauri:
//! - `start_background_mode_for_current_session` -> `tray::start_background_then`
//! - `present_main_window` -> `window_control::reveal`

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui::App;
use vrcx_0_application_core::{BackendRuntimeMode, BackendRuntimePhase};
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use super::{refresh_tray, tray, window_control, Ctx};

/// `DEFAULT_DELAY_MINUTES`.
const DEFAULT_DELAY_MINUTES: u64 = 60;
/// `MIN_DELAY_MINUTES`.
const MIN_DELAY_MINUTES: u64 = 10;
/// `MAX_DELAY_MINUTES`.
const MAX_DELAY_MINUTES: u64 = 600;

/// `AppState::background_delay_generation`.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// `cancel_background_delay`: any armed timer becomes stale.
pub fn cancel() {
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

/// `claim_background_delay_generation`: only the newest timer claims, once.
fn claim_in(counter: &AtomicU64, generation: u64) -> bool {
    counter
        .compare_exchange(
            generation,
            generation + 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_ok()
}

/// `resolve_delay_minutes`: `None` when the delay is off, else the setting
/// (default 60) clamped to 10..=600.
pub fn resolve_delay_minutes(enabled: bool, raw: Option<&str>) -> Option<u64> {
    if !enabled {
        return None;
    }
    let minutes = raw
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(DEFAULT_DELAY_MINUTES);
    Some(minutes.clamp(MIN_DELAY_MINUTES, MAX_DELAY_MINUTES))
}

/// `delay_minutes_setting`.
fn delay_minutes_setting(h: &DesktopRuntimeHostState) -> Option<u64> {
    let enabled = h.config_bool("backgroundModeDelayEnabled", false);
    if !enabled {
        return None;
    }
    let raw = h.config_string("backgroundModeDelayMinutes", "60");
    resolve_delay_minutes(true, Some(&raw))
}

/// `background_delay_ready`: the window is hidden and the backend is running
/// in the foreground.
fn delay_ready(window_hidden: bool, mode: BackendRuntimeMode, phase: BackendRuntimePhase) -> bool {
    window_hidden && mode == BackendRuntimeMode::Foreground && phase == BackendRuntimePhase::Running
}

/// `hide_to_tray_with_background_policy` (the window is already hidden):
/// with `backgroundModeEnabled` (not asked for when `require_enabled` is
/// false, the autostart path which already checked it) arm the delay when it
/// is on, else start background mode now; without it only the tray refreshes.
pub fn apply_hide_policy(ctx: &Ctx, cx: &mut App, require_enabled: bool) {
    let next = ctx.clone();
    tray::call_then(
        ctx,
        cx,
        move |h| {
            (
                !require_enabled || h.config_bool("backgroundModeEnabled", false),
                delay_minutes_setting(h),
            )
        },
        move |(background, minutes), cx| match (background, minutes) {
            (false, _) => refresh_tray(&next, cx),
            (true, Some(minutes)) => arm(&next, cx, minutes),
            (true, None) => tray::start_background(&next, cx),
        },
    );
}

/// `arm_background_delay` + its spawned task.
fn arm(ctx: &Ctx, cx: &mut App, minutes: u64) {
    let generation = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    let ctx = ctx.clone();
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_secs(minutes * 60))
            .await;
        if GENERATION.load(Ordering::Acquire) != generation {
            return;
        }
        let runtime = ctx
            .backend
            .call(|h| {
                let snapshot = h.backend_runtime_snapshot();
                (snapshot.mode, snapshot.phase)
            })
            .await;
        cx.update(|cx| {
            if !claim_in(&GENERATION, generation) {
                return;
            }
            let Some((mode, phase)) = runtime else {
                return;
            };
            if !delay_ready(!window_control::is_visible(), mode, phase) {
                return;
            }
            start_after_delay(&ctx, cx);
        });
    })
    .detach();
}

/// `start_background_mode_after_delay`: start background mode; when it did
/// not take, bring the foreground window back
/// (`restore_foreground_window_from_background_mode`).
fn start_after_delay(ctx: &Ctx, cx: &mut App) {
    let window = ctx.window;
    tray::start_background_reporting(ctx, cx, move |result, cx| {
        if matches!(result, Ok(false)) {
            window_control::reveal(window, cx);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_minutes_respect_enabled_default_and_clamp() {
        assert_eq!(resolve_delay_minutes(false, Some("30")), None);
        assert_eq!(resolve_delay_minutes(true, None), Some(60));
        assert_eq!(resolve_delay_minutes(true, Some("not-a-number")), Some(60));
        assert_eq!(resolve_delay_minutes(true, Some("5")), Some(10));
        assert_eq!(resolve_delay_minutes(true, Some("9999")), Some(600));
        assert_eq!(resolve_delay_minutes(true, Some("120")), Some(120));
    }

    #[test]
    fn only_the_current_timer_claims_once() {
        let counter = AtomicU64::new(7);
        assert!(claim_in(&counter, 7));
        assert_eq!(counter.load(Ordering::Acquire), 8);
        assert!(!claim_in(&counter, 7));
        counter.fetch_add(1, Ordering::AcqRel);
        assert!(!claim_in(&counter, 8));
    }

    #[test]
    fn ready_needs_a_hidden_window_and_the_foreground_runtime() {
        use BackendRuntimeMode::{Background, Foreground};
        use BackendRuntimePhase::Running;
        assert!(delay_ready(true, Foreground, Running));
        assert!(!delay_ready(false, Foreground, Running));
        assert!(!delay_ready(true, Background, Running));
    }
}
