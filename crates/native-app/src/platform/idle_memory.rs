//! `app__set_window_idle`: while the app is idle
//! ([`vrcx_0_native_kit::idle`]) the process gives its working set back to
//! Windows, as WebView2's `MemoryUsageTargetLevel = Low` does for the web
//! build. Pages come back on use, so the first interaction after a long idle
//! may lag briefly. Data keeps flowing; what it touches is paged back in, so
//! the trim repeats while the app stays idle.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui::App;

/// Lets the still frame (loops stopped) draw before the first trim.
const SETTLE: Duration = Duration::from_secs(2);
/// How often the trim repeats while idle.
const RETRIM: Duration = Duration::from_secs(60);

/// Bumped on every change: a trim loop from an earlier idle period stops.
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn install(cx: &mut App) {
    vrcx_0_native_kit::idle::observe(cx, |idle, cx| {
        let generation = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
        if !idle {
            return;
        }
        cx.spawn(async move |cx| {
            let mut wait = SETTLE;
            loop {
                cx.background_executor().timer(wait).await;
                if GENERATION.load(Ordering::Acquire) != generation {
                    break;
                }
                trim_working_set();
                wait = RETRIM;
            }
        })
        .detach();
    });
}

#[cfg(windows)]
fn trim_working_set() {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    // SAFETY: the pseudo handle of this process; (usize::MAX, usize::MAX)
    // asks Windows to remove as many pages as it can from the working set.
    unsafe {
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

#[cfg(not(windows))]
fn trim_working_set() {}
