//! `--big`: how long the window stands still on a very large account.
//!
//! ```text
//! cargo run -p vrcx-0-persistence --example big_profile -- <dir>
//! vrcx-0-native --harness <out> --big --data-dir <dir> [--only <text>]
//! ```
//!
//! The real backend runs on that made-up profile with its services off and
//! every request sent to a closed port of this computer (checked before the
//! window opens). For each page: opening it until its reads are done,
//! scrolling, then friends moving about (50 events a second). `perf.jsonl`
//! and the printed table hold, per step, the longest time the UI thread did
//! not answer, the CPU time it used, and the slowest backend reads.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gpui::{
    point, prelude::*, px, size, App, AsyncApp, Bounds, Entity, PlatformInput, ScrollDelta,
    ScrollEvent, WindowBounds, WindowHandle, WindowOptions,
};
use gpui_component::Root;
use serde_json::{json, Value};
use vrcx_0_native_kit::{Assets, Mode};

use super::cases::{self, Case};
use super::{fixture, synthetic, Options};
use crate::session::Session;

/// The proxy `big_profile` writes: nothing listens there.
const CLOSED_PORT: &str = "http://127.0.0.1:9";
/// The backend is quiet this long: the page has what it asked for.
const QUIET: Duration = Duration::from_millis(400);
/// A page is given up on after this.
const LONGEST: Duration = Duration::from_secs(40);

/// Pages that read this computer's own files instead of the profile.
const NOT_OURS: &[&str] = &["tool-screenshot-metadata", "tool-vrchat-log"];

#[derive(Default)]
struct Calls {
    /// The calls running now, by number.
    open: std::collections::BTreeMap<u64, String>,
    started: u64,
    last_change: Option<Instant>,
    done: Vec<(String, Duration)>,
    /// How often each place called in this step.
    seen: std::collections::BTreeMap<String, usize>,
}

/// A place that calls more often than this in one step is told apart.
const MANY: usize = 30;

static CALLS: Mutex<Calls> = Mutex::new(Calls {
    open: std::collections::BTreeMap::new(),
    started: 0,
    last_change: None,
    done: Vec::new(),
    seen: std::collections::BTreeMap::new(),
});

fn calls() -> std::sync::MutexGuard<'static, Calls> {
    CALLS.lock().unwrap_or_else(|p| p.into_inner())
}

/// A backend call being timed; ends when dropped.
pub struct Call {
    number: u64,
    repeats: bool,
    start: Instant,
}

impl Call {
    #[track_caller]
    pub fn start() -> Self {
        let from = std::panic::Location::caller();
        let mut calls = calls();
        calls.started += 1;
        let number = calls.started;
        let place = format!("{}:{}", from.file(), from.line());
        let repeats = calls.seen.entry(place.clone()).or_default();
        *repeats += 1;
        // A read on a timer would keep the page from ever being ready.
        let repeats = *repeats > MANY;
        if !repeats {
            calls.last_change = Some(Instant::now());
        }
        calls.open.insert(number, place);
        Self {
            number,
            repeats,
            start: Instant::now(),
        }
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        let mut calls = calls();
        if !self.repeats {
            calls.last_change = Some(Instant::now());
        }
        if let Some(place) = calls.open.remove(&self.number) {
            calls.done.push((place, self.start.elapsed()));
        }
    }
}

/// How long the UI thread kept a timer waiting.
#[derive(Clone, Copy, Default)]
struct Stalls {
    longest: Duration,
    /// The sum of the waits over 50 ms.
    over_50: Duration,
}

static STALLS: Mutex<Stalls> = Mutex::new(Stalls {
    longest: Duration::ZERO,
    over_50: Duration::ZERO,
});

/// Draws a frame as the display would ask for it (on a desktop
/// nobody sees, Windows may not); how long it took.
fn frame(window: WindowHandle<Root>, cx: &mut AsyncApp) {
    let start = Instant::now();
    // Not through the root's handle, which would hold the root while it draws.
    let _ = gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
        window.draw(cx).clear(cx);
    });
    let mut frames = FRAMES.lock().unwrap_or_else(|p| p.into_inner());
    frames.push(start.elapsed());
}

/// Saves the frame last drawn as `<name>.png`.
fn shot(window: WindowHandle<Root>, out: &Path, name: &str, cx: &mut AsyncApp) {
    let image = window.update(cx, |_, window, _| window.render_to_image());
    if let Ok(Ok(image)) = image {
        let _ = image.save(out.join(format!("{}.png", name.replace(':', "_"))));
    }
}

static FRAMES: Mutex<Vec<Duration>> = Mutex::new(Vec::new());

async fn watch(cx: &mut AsyncApp) {
    const TICK: Duration = Duration::from_millis(5);
    loop {
        let start = Instant::now();
        cx.background_executor().timer(TICK).await;
        // A timer wakes up to 16 ms late by itself.
        let late = start.elapsed().saturating_sub(TICK);
        let mut stalls = STALLS.lock().unwrap_or_else(|p| p.into_inner());
        stalls.longest = stalls.longest.max(late);
        if late > Duration::from_millis(50) {
            stalls.over_50 += late;
        }
    }
}

/// CPU time of the calling thread.
#[cfg(windows)]
fn thread_cpu() -> Duration {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    unsafe {
        GetThreadTimes(
            GetCurrentThread(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        );
    }
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}

#[cfg(not(windows))]
fn thread_cpu() -> Duration {
    Duration::ZERO
}

struct Step {
    start: Instant,
    cpu: Duration,
}

impl Step {
    /// Call on the UI thread.
    fn start() -> Self {
        *STALLS.lock().unwrap_or_else(|p| p.into_inner()) = Stalls::default();
        FRAMES.lock().unwrap_or_else(|p| p.into_inner()).clear();
        let mut calls = calls();
        calls.done.clear();
        calls.seen.clear();
        drop(calls);
        super::sampler::clear();
        Self {
            start: Instant::now(),
            cpu: thread_cpu(),
        }
    }

    fn end(self, page: &str, step: &str, ready: Option<Duration>, out: &Path) {
        super::sampler::step(&format!("{page} {step}"), out);
        let stalls = *STALLS.lock().unwrap_or_else(|p| p.into_inner());
        let mut slow = std::mem::take(&mut calls().done);
        let mut many = calls().seen.clone();
        many.retain(|_, count| *count > 5);
        slow.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
        slow.retain(|(_, time)| *time >= Duration::from_millis(50));
        let ms = |d: Duration| d.as_millis() as u64;
        let mut frames = std::mem::take(&mut *FRAMES.lock().unwrap_or_else(|p| p.into_inner()));
        frames.sort();
        let tenths = |d: Duration| d.as_micros() as f64 / 1000.;
        let middle = frames.get(frames.len() / 2).copied().unwrap_or_default();
        let worst = frames.last().copied().unwrap_or_default();
        let line = json!({
            "page": page, "step": step,
            "stall_ms": ms(stalls.longest), "stalled_ms": ms(stalls.over_50),
            "frame_ms": tenths(middle), "worst_frame_ms": tenths(worst),
            "cpu_ms": ms(thread_cpu() - self.cpu), "ms": ms(self.start.elapsed()),
            "ready_ms": ready.map(ms),
            "many_calls": many,
            "slow_calls": slow.iter().take(80)
                .map(|(place, time)| json!([place, ms(*time)])).collect::<Vec<_>>(),
        });
        println!(
            "{page:<28} {step:<7} stall {:>6} ms  stalled {:>6} ms  cpu {:>6} ms  \
             frame {:>6.1} / {:>6.1} ms  ready {}",
            line["stall_ms"],
            line["stalled_ms"],
            line["cpu_ms"],
            tenths(middle),
            tenths(worst),
            line["ready_ms"],
        );
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(out.join("perf.jsonl"))
        {
            let _ = writeln!(file, "{line}");
        }
    }
}

/// Waits until the backend has been quiet; how long the calls took.
async fn settle(start: Instant, window: WindowHandle<Root>, cx: &mut AsyncApp) -> Option<Duration> {
    let mut ready = None;
    while start.elapsed() < LONGEST {
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
        frame(window, cx);
        let (open, last) = {
            let calls = calls();
            (calls.open.len(), calls.last_change)
        };
        let last = last.unwrap_or(start).max(start);
        if open == 0 && last.elapsed() >= QUIET {
            ready = Some(last - start);
            break;
        }
    }
    if ready.is_none() {
        eprintln!("harness: still running: {:?}", calls().open.values());
    }
    ready
}

pub fn run(options: Options) -> i32 {
    if !super::live_profile_is_a_copy() {
        return 2;
    }
    let roster: Vec<Value> = match options
        .data_dir
        .as_ref()
        .and_then(|dir| std::fs::read(dir.join("roster.json")).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    {
        Some(roster) => roster,
        None => {
            eprintln!("harness: --big needs a --data-dir written by the big_profile example");
            return 2;
        }
    };
    if let Err(error) = std::fs::create_dir_all(&options.out) {
        eprintln!("harness: {}: {error}", options.out.display());
        return 2;
    }
    let _ = std::fs::remove_file(options.out.join("perf.jsonl"));
    let (backend, events) = match crate::backend::Backend::boot_data_only() {
        Ok(booted) => booted,
        Err(error) => {
            eprintln!("harness: backend: {error}");
            return 2;
        }
    };
    let cases: Vec<Case> = cases::selected(options.only.as_deref())
        .into_iter()
        .map(|(_, case)| case)
        .filter(|case| match case {
            Case::Route(route) => !NOT_OURS.contains(route),
            Case::Dialog(name, _) => [
                "user:info",
                "user:self",
                "world:visit-history",
                "avatar:info",
            ]
            .contains(name),
            Case::NotificationCenter => true,
            _ => false,
        })
        .collect();
    if options.profile {
        let _ = std::fs::remove_file(options.out.join("profile.txt"));
        super::sampler::start();
    }
    let out = options.out;
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            vrcx_0_native_kit::init(Mode::Dark, cx);
            vrcx_0_native_kit::images::RemoteImages::default().install(cx);
            let session = cx.new(|_| Session::default());
            Session::start(&session, backend.clone(), events, cx);
            let window = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds {
                            origin: point(px(0.), px(0.)),
                            size: size(px(1550.), px(910.)),
                        })),
                        focus: false,
                        show: true,
                        kind: gpui::WindowKind::Normal,
                        is_movable: false,
                        inactive_frame_interval: None,
                        ..Default::default()
                    },
                    |window, cx| crate::app_window::build(&session, window, cx),
                )
                .expect("harness window");
            crate::notifications::install(&session, cx);
            cx.spawn(async move |cx| watch(cx).await).detach();
            cx.spawn(async move |cx| {
                let code = drive(window, session, backend, roster, cases, out, cx).await;
                std::process::exit(code);
            })
            .detach();
        });
    0
}

async fn drive(
    window: WindowHandle<Root>,
    session: Entity<Session>,
    backend: crate::backend::Backend,
    roster: Vec<Value>,
    cases: Vec<Case>,
    out: std::path::PathBuf,
    cx: &mut AsyncApp,
) -> i32 {
    let proxy = backend.call(|h| h.proxy_url().map(str::to_string)).await;
    if proxy.flatten().as_deref() != Some(CLOSED_PORT) {
        eprintln!("harness: the profile's proxy is not {CLOSED_PORT}; stopping");
        return 2;
    }
    settle(Instant::now(), window, cx).await;
    let (user, friends) = (
        synthetic::big_user(&roster),
        synthetic::big_friends(&roster),
    );
    let signed_in = backend
        .call_async(move |h| async move {
            h.harness_sign_in(
                user,
                synthetic::BIG_ENDPOINT,
                synthetic::BIG_WEBSOCKET,
                friends,
            )
            .map_err(|error| error.to_string())
        })
        .await;
    if !matches!(signed_in, Some(Ok(()))) {
        eprintln!("harness: sign-in: {signed_in:?}");
        return 2;
    }
    let step = Step::start();
    session.update(cx, |s, cx| {
        for (name, payload) in synthetic::big_events(&roster) {
            s.apply_event(&name, &payload);
        }
        synthetic::seed_state(s);
        cx.notify();
    });
    cx.update(|cx| crate::privacy_lock::harness_unlock(fixture::USER_ID, cx));
    let ready = settle(step.start, window, cx).await;
    step.end("sign-in", "open", ready, &out);

    for case in cases {
        let name = case.name();
        let step = Step::start();
        let _ = window.update(cx, |_, window, cx| {
            super::runner::apply(&case, &session, window, cx)
        });
        let ready = settle(step.start, window, cx).await;
        step.end(&name, "open", ready, &out);
        shot(window, &out, &name, cx);

        // Drawing every part each frame first, then as the app scrolls.
        for (all, kind) in [(true, "scroll-all"), (false, "scroll")] {
            crate::shell::part::DRAW_ALL.store(all, std::sync::atomic::Ordering::Relaxed);
            let step = Step::start();
            for i in 0..40 {
                let _ = window.update(cx, |_, window, cx| {
                    let event = ScrollEvent {
                        position: point(px(800.), px(500.)),
                        // A mouse wheel's, four notches at once: down, up past
                        // the start, and down a little, which leaves the
                        // graph half zoomed.
                        delta: ScrollDelta::Lines(point(
                            0.,
                            if (12..34).contains(&i) { 12. } else { -12. },
                        )),
                        ..Default::default()
                    };
                    window.dispatch_event(PlatformInput::Scroll(event), cx);
                });
                frame(window, cx);
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
            }
            step.end(&name, kind, None, &out);
        }
        // The last frame, with the parts a scroll keeps.
        shot(window, &out, &format!("{name}_scrolled"), cx);

        // What comes back once the scroll ends.
        let step = Step::start();
        for _ in 0..30 {
            frame(window, cx);
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
        }
        step.end(&name, "rest", None, &out);
        shot(window, &out, &format!("{name}_rest"), cx);

        let step = Step::start();
        for i in 0..100 {
            session.update(cx, |s, cx| {
                let (name, payload) = synthetic::big_move(&roster, i);
                s.apply_event(&name, &payload);
                cx.notify();
            });
            frame(window, cx);
            cx.background_executor()
                .timer(Duration::from_millis(20))
                .await;
        }
        step.end(&name, "moves", None, &out);
        let _ = window.update(cx, |_, window, cx| {
            super::runner::reset(&session, false, window, cx)
        });
        settle(Instant::now(), window, cx).await;
    }
    0
}
