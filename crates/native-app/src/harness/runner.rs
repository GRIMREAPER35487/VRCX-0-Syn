//! The child process: the app's real window on the fixture session, driven
//! through the selected cases one by one.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use gpui::{
    point, prelude::*, size, App, AsyncApp, Bounds, Entity, TitlebarOptions, Window, WindowBounds,
    WindowHandle, WindowOptions,
};
use gpui_component::Root;
use vrcx_0_native_kit::{Assets, Mode};

use super::cases::{self, Case};
use super::{fixture, progress_path, record, Options, Outcome};
use crate::session::Session;

/// A `--live` run: up to 90 s for sign-in and the roster, then time for the
/// first fetches; each case gets longer for its requests.
const LIVE_WAIT_STEPS: usize = 180;
const LIVE_SETTLE: Duration = Duration::from_secs(5);
const LIVE_CASE_SETTLE: Duration = Duration::from_millis(3500);

/// How long a case gets to settle (pages build, deferred work runs) before
/// its screenshot.
const SETTLE: Duration = Duration::from_millis(700);
/// The first frame: every page entity is built then.
const STARTUP: Duration = Duration::from_millis(2000);

/// The case running now, for the panic hook.
static CURRENT: Mutex<Option<(usize, String)>> = Mutex::new(None);

pub fn run_child(options: Options) -> i32 {
    install_panic_hook(options.out.clone());
    let live = options.live;
    let selected: Vec<(usize, Case)> = cases::selected(options.only.as_deref())
        .into_iter()
        .filter(|(i, case)| *i >= options.from && (!live || cases::live_safe(case)))
        .collect();
    // `--live`: the real backend on the copied profile. No tray, autostart,
    // deep links or single-instance lock (`platform::init` is not called).
    let booted = if live {
        if !super::live_profile_is_a_copy() {
            return 2;
        }
        match crate::backend::Backend::boot() {
            Ok(booted) => Some(booted),
            Err(error) => {
                eprintln!("harness: backend: {error}");
                return 2;
            }
        }
    } else {
        None
    };
    let fixture_dir = options.fixture.clone();
    let out = options.out;
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            vrcx_0_native_kit::init(Mode::Dark, cx);
            let session = match booted {
                Some((backend, events)) => {
                    vrcx_0_native_kit::images::RemoteImages::default()
                        .with_fetch(std::sync::Arc::new(backend.clone()))
                        .with_disk_cache(backend.image_cache_dir.clone())
                        .install(cx);
                    let session = cx.new(|_| Session::default());
                    Session::start(&session, backend.clone(), events, cx);
                    cx.on_app_quit(move |_| {
                        backend.shutdown();
                        async {}
                    })
                    .detach();
                    session
                }
                None => {
                    // No fetcher: remote images stay placeholders (no network).
                    vrcx_0_native_kit::images::RemoteImages::default().install(cx);
                    cx.new(|cx| {
                        let mut session = Session::default();
                        fixture::seed(&mut session, fixture_dir.as_deref(), cx);
                        session
                    })
                }
            };
            // On the harness's own desktop (`own_desktop`), never focused: it
            // runs while the PC is in use. It draws its own scene; nothing
            // reads the screen.
            let bounds = Bounds {
                origin: point(gpui::px(0.), gpui::px(0.)),
                size: size(gpui::px(1550.), gpui::px(910.)),
            };
            let window = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        titlebar: Some(TitlebarOptions {
                            title: Some("VRCX-0 harness".into()),
                            appears_transparent: true,
                            ..Default::default()
                        }),
                        focus: false,
                        show: true,
                        kind: gpui::WindowKind::Normal,
                        is_movable: false,
                        // Draw at full rate while unfocused, so a case's
                        // frame is current when it is captured.
                        inactive_frame_interval: None,
                        ..Default::default()
                    },
                    |window, cx| crate::app_window::build(&session, window, cx),
                )
                .expect("harness window");
            crate::notifications::install(&session, cx);
            cx.spawn(async move |cx| drive(window, session, selected, out, live, cx).await)
                .detach();
        });
    0
}

/// Records the panicking case, then ends the process (the supervisor starts
/// a new child after it).
fn install_panic_hook(out: PathBuf) {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        let current = CURRENT.lock().ok().and_then(|c| c.clone());
        if let Some((index, name)) = current {
            let message = match info.payload().downcast_ref::<&str>() {
                Some(text) => text.to_string(),
                None => info
                    .payload()
                    .downcast_ref::<String>()
                    .cloned()
                    .unwrap_or_else(|| "panic".into()),
            };
            let location = info
                .location()
                .map(|l| format!(" at {}:{}", l.file(), l.line()))
                .unwrap_or_default();
            record(
                &out,
                &Outcome {
                    index,
                    name,
                    status: "panic".into(),
                    message: format!("{message}{location}"),
                    screenshot: String::new(),
                },
            );
        }
        std::process::exit(101);
    }));
}

async fn drive(
    window: WindowHandle<Root>,
    session: Entity<Session>,
    cases: Vec<(usize, Case)>,
    out: PathBuf,
    live: bool,
    cx: &mut AsyncApp,
) {
    cx.background_executor().timer(STARTUP).await;
    if live {
        // Signed in with the roster loaded, or give up waiting and shoot
        // whatever shows.
        for _ in 0..LIVE_WAIT_STEPS {
            let ready = cx.update(|cx| {
                let s = session.read(cx);
                !s.user_id.is_empty() && s.roster.loaded
            });
            if ready {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
        }
        cx.background_executor().timer(LIVE_SETTLE).await;
        let mut ids = cx.update(|cx| live_ids(session.read(cx)));
        // The group order only fills when a group has instances open: ask
        // for the account's groups (`My Groups`' own request) instead.
        if ids.group == fixture::GROUP_ID {
            if let Some(group) = first_group(&session, &ids.user, cx).await {
                ids.group = group;
            }
        }
        eprintln!("harness: live ids {ids:?}");
        fixture::set_live(ids);
    } else {
        // The lock host exists after the first frame; the fixture has no
        // backend to report its state.
        cx.update(|cx| crate::privacy_lock::harness_unlock(fixture::USER_ID, cx));
    }
    for (index, case) in cases {
        let name = case.name();
        if let Ok(mut current) = CURRENT.lock() {
            *current = Some((index, name.clone()));
        }
        let _ = std::fs::write(progress_path(&out), index.to_string());
        let _ = window.update(cx, |_, window, cx| apply(&case, &session, window, cx));
        cx.background_executor()
            .timer(if live { LIVE_CASE_SETTLE } else { SETTLE })
            .await;
        let _ = window.update(cx, |_, window, _| window.refresh());
        cx.background_executor()
            .timer(Duration::from_millis(200))
            .await;
        let shot = window
            .update(cx, |_, window, _| window.render_to_image())
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
        let (screenshot, message) = match shot {
            Ok(image) => {
                let file = screenshot_name(index, &name);
                match image.save(out.join(&file)) {
                    Ok(()) => (file, String::new()),
                    Err(error) => (String::new(), format!("screenshot not saved: {error}")),
                }
            }
            Err(error) => (String::new(), format!("no screenshot: {error}")),
        };
        record(
            &out,
            &Outcome {
                index,
                name,
                status: "ok".into(),
                message,
                screenshot,
            },
        );
        let _ = window.update(cx, |_, window, cx| reset(&session, live, window, cx));
        cx.background_executor()
            .timer(Duration::from_millis(150))
            .await;
    }
    if let Ok(mut current) = CURRENT.lock() {
        *current = None;
    }
    cx.update(|cx| cx.quit());
}

/// `NNN-<case>.png`, the case name made file-safe.
fn screenshot_name(index: usize, name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{index:03}-{safe}.png")
}

pub(super) fn apply(case: &Case, session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let navigate = |route: &str, window: &mut Window, cx: &mut App| {
        crate::entity::actions::navigate(route.to_string(), window, cx)
    };
    match *case {
        Case::Route(route) => navigate(route, window, cx),
        Case::SettingsTab(tab) => {
            crate::route_params::navigate_with("settings", &[("tab", tab)], window, cx)
        }
        Case::Login => session.update(cx, |s, cx| {
            s.user_id = Default::default();
            cx.notify();
        }),
        Case::NotificationCenter => {
            navigate("feed", window, cx);
            crate::notifications::set_open(true, cx);
        }
        Case::Dialog(_, open) => {
            navigate("feed", window, cx);
            open(session, window, cx);
        }
        Case::Zoomed(route, level) => {
            session.update(cx, |s, cx| {
                s.zoom_level = level.to_string();
                cx.notify();
            });
            navigate(route, window, cx);
        }
    }
    window.refresh();
}

/// Back to the feed, signed in, at 100%, with nothing open.
pub(super) fn reset(session: &Entity<Session>, live: bool, window: &mut Window, cx: &mut App) {
    crate::dialogs::host::close_all(window, cx);
    crate::dialogs::shortcuts::close(window, cx);
    crate::notifications::set_open(false, cx);
    session.update(cx, |s, cx| {
        if !live {
            s.user_id = fixture::USER_ID.into();
        }
        s.zoom_level = String::new();
        cx.notify();
    });
    if !live {
        crate::privacy_lock::harness_unlock(fixture::USER_ID, cx);
    }
    crate::entity::actions::navigate("feed".to_string(), window, cx);
    window.refresh();
}

/// The first group the account belongs to (`/users/{id}/groups`).
async fn first_group(
    session: &Entity<Session>,
    user_id: &str,
    cx: &mut AsyncApp,
) -> Option<String> {
    let backend = cx.update(|cx| session.read(cx).backend.clone())?;
    let user_id = user_id.to_string();
    let rows = backend
        .call_async(move |h| async move {
            let response = h
                .groups()
                .user_groups(vrcx_0_application::social::VrchatGroupUserGroupsInput { user_id })
                .await
                .ok()?;
            crate::entity::json::response_json(&response, "").ok()
        })
        .await
        .flatten()?;
    rows.as_array()?.iter().find_map(|row| {
        ["groupId", "id"].iter().find_map(|key| {
            row.get(*key)
                .and_then(serde_json::Value::as_str)
                .filter(|id| id.starts_with("grp_"))
                .map(String::from)
        })
    })
}

/// The account's own records for a `--live` run: a friend in a real
/// instance (else any friend), that world and instance (else the home
/// world), the current avatar and the first group. A missing one keeps the
/// fixture id, whose dialog then shows its not-found state.
fn live_ids(s: &Session) -> fixture::Ids {
    let fallback = fixture::ids();
    let text = |v: &serde_json::Value, key: &str| {
        v.get(key)
            .and_then(serde_json::Value::as_str)
            .filter(|t| !t.is_empty())
            .map(String::from)
    };
    let mut friends: Vec<&crate::roster::Friend> = s.roster.friends.values().collect();
    friends.sort_by(|a, b| a.id.cmp(&b.id));
    let in_instance = friends.iter().copied().find(|f| {
        f.presence
            .location
            .as_ref()
            .is_some_and(|p| p.is_real_instance && !p.world_id.is_empty())
    });
    let place = in_instance.and_then(|f| f.presence.location.as_ref());
    let friend = in_instance
        .or(friends.first().copied())
        .map_or(fallback.friend, |f| f.id.clone());
    let home_world = text(&s.current_user, "homeLocation")
        .filter(|w| w.starts_with("wrld_"))
        .map(|w| w.split(':').next().unwrap_or_default().to_string());
    let world = place
        .map(|p| p.world_id.clone())
        .or(home_world)
        .unwrap_or(fallback.world);
    let instance = place
        .map(|p| p.tag.clone())
        .filter(|t| t.contains(':'))
        .unwrap_or_else(|| format!("{world}:12345"));
    fixture::Ids {
        user: if s.user_id.is_empty() {
            fallback.user
        } else {
            s.user_id.to_string()
        },
        friend,
        world,
        instance,
        avatar: text(&s.current_user, "currentAvatar").unwrap_or(fallback.avatar),
        group: s.group_order.first().cloned().unwrap_or(fallback.group),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshot_names_are_file_safe() {
        assert_eq!(screenshot_name(7, "route:feed"), "007-route_feed.png");
        assert_eq!(
            screenshot_name(120, "zoom150:settings"),
            "120-zoom150_settings.png"
        );
    }
}
