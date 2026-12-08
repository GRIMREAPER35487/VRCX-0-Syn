//! The global tray shortcut: `trayShortcutService.ts` / `useTrayShortcut.ts`
//! and `src-tauri`'s `bootstrap/tray_shortcut.rs`, over
//! `vrcx_0_runtime_host_desktop::tray_shortcut::TrayShortcutRuntime`.
//!
//! Tauri registers the key with `tauri-plugin-global-shortcut`; here a thread
//! with its own message loop owns a `RegisterHotKey` registration (a hot key
//! belongs to the thread that registered it) and posts
//! [`PlatformEvent::TrayShortcut`] when it fires. Recording uses the host's
//! low-level keyboard hook (`shortcut_recorder`) on the UI thread: the
//! recorded key waits in [`take_recorded`] for the settings dialog to poll.
//!
//! The binding is stored in the backend storage as `VRCX_TrayShortcut`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use gpui::{App, Entity};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::{ToastKind, ToastOptions};
use vrcx_0_runtime_host_desktop::tray_shortcut::{
    tray_shortcut_window_action, TrayShortcutBinding, TrayShortcutError, TrayShortcutRegistrar,
    TrayShortcutRuntime, TrayShortcutSnapshot, TrayShortcutUpdate, TrayShortcutWindowAction,
    TrayShortcutWindowState,
};

use super::{sidebar_mode, window_control, Ctx, PlatformEvent};
use crate::backend::Backend;
use crate::session::Session;

const STORAGE_KEY: &str = "VRCX_TrayShortcut";

/// `None` until [`init`] has read the stored binding (`snapshot: null`).
static STATE: LazyLock<Mutex<Option<TrayShortcutRuntime>>> = LazyLock::new(|| Mutex::new(None));
/// `Shared::recording`: the settings dialog is recording a new key.
static RECORDING: AtomicBool = AtomicBool::new(false);
/// `Shared::startup_notice_pending`.
static STARTUP_NOTICE: AtomicBool = AtomicBool::new(false);
/// The newest key the recorder caught (`trayShortcutRecorded`).
static RECORDED: Mutex<Option<TrayShortcutBinding>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<TrayShortcutRuntime>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// `virtual_key` of the host's recorder: `KeyA`, `Digit1`, `F1`..`F24`.
pub fn virtual_key(code: &str) -> Option<u32> {
    if let Some(key) = code.strip_prefix("Key") {
        if key.len() == 1 && key.as_bytes()[0].is_ascii_uppercase() {
            return Some(u32::from(key.as_bytes()[0]));
        }
    }
    if let Some(key) = code.strip_prefix("Digit") {
        if key.len() == 1 && key.as_bytes()[0].is_ascii_digit() {
            return Some(u32::from(key.as_bytes()[0]));
        }
    }
    code.strip_prefix('F')
        .and_then(|key| key.parse::<u32>().ok())
        .filter(|key| (1..=24).contains(key))
        .map(|key| 0x70 + key - 1)
}

/// `trayShortcutKeys`: the labels of a binding, `Ctrl`, `Alt`, `Shift`, then
/// the key without its `Key` / `Digit` prefix.
pub fn shortcut_keys(binding: &TrayShortcutBinding) -> Vec<String> {
    let mut keys = Vec::new();
    if binding.control {
        keys.push("Ctrl".to_string());
    }
    if binding.alt {
        keys.push("Alt".to_string());
    }
    if binding.shift {
        keys.push("Shift".to_string());
    }
    let key = binding
        .key
        .strip_prefix("Key")
        .or_else(|| binding.key.strip_prefix("Digit"))
        .unwrap_or(&binding.key);
    keys.push(key.to_string());
    keys
}

/// `formatKeyboardShortcut`: the keys joined with `+`.
pub fn format_shortcut(binding: &TrayShortcutBinding) -> String {
    shortcut_keys(binding).join("+")
}

#[cfg(windows)]
mod native {
    use std::collections::VecDeque;
    use std::sync::mpsc::{channel, Sender};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::Duration;

    use vrcx_0_host_desktop::shortcut_recorder::{
        self, ProbeError, MOD_ALT, MOD_CONTROL, MOD_SHIFT,
    };
    use windows_sys::Win32::Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, WPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_APP, WM_HOTKEY,
    };

    use super::{virtual_key, TrayShortcutBinding, TrayShortcutError};

    const WM_JOBS: u32 = WM_APP + 1;

    enum Op {
        Register { modifiers: u32, key: u32, id: i32 },
        Unregister { id: i32 },
    }

    struct Job {
        op: Op,
        reply: Sender<Result<(), TrayShortcutError>>,
    }

    struct Thread {
        id: u32,
        jobs: Arc<Mutex<VecDeque<Job>>>,
    }

    static THREAD: OnceLock<Option<Thread>> = OnceLock::new();

    pub fn modifiers(binding: &TrayShortcutBinding) -> u32 {
        let mut modifiers = 0;
        for (enabled, modifier) in [
            (binding.control, MOD_CONTROL),
            (binding.alt, MOD_ALT),
            (binding.shift, MOD_SHIFT),
        ] {
            if enabled {
                modifiers |= modifier;
            }
        }
        modifiers
    }

    /// A registration id unique to the binding (`0..0xBFFF` is the app range).
    fn hotkey_id(modifiers: u32, key: u32) -> i32 {
        (((modifiers & 0xf) << 8) | (key & 0xff)) as i32
    }

    fn run(jobs: Arc<Mutex<VecDeque<Job>>>, ready: Sender<u32>) {
        // SAFETY: a message loop on this thread; `PeekMessageW` creates its
        // queue before the id is published.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
            let _ = ready.send(GetCurrentThreadId());
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                match message.message {
                    WM_HOTKEY => super::on_hotkey(),
                    WM_JOBS => loop {
                        let job = jobs.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                        let Some(job) = job else { break };
                        let result = match job.op {
                            Op::Register { modifiers, key, id } => {
                                if RegisterHotKey(
                                    std::ptr::null_mut(),
                                    id,
                                    modifiers | MOD_NOREPEAT,
                                    key,
                                ) == 0
                                {
                                    let error = std::io::Error::last_os_error();
                                    Err(
                                        if error.raw_os_error()
                                            == Some(ERROR_HOTKEY_ALREADY_REGISTERED as i32)
                                        {
                                            TrayShortcutError::InUse
                                        } else {
                                            tracing::warn!(%error, "failed to register the global tray shortcut");
                                            TrayShortcutError::Unavailable
                                        },
                                    )
                                } else {
                                    Ok(())
                                }
                            }
                            Op::Unregister { id } => {
                                if UnregisterHotKey(std::ptr::null_mut(), id) == 0 {
                                    tracing::warn!(
                                        error = %std::io::Error::last_os_error(),
                                        "failed to unregister the global tray shortcut"
                                    );
                                    Err(TrayShortcutError::Unavailable)
                                } else {
                                    Ok(())
                                }
                            }
                        };
                        let _ = job.reply.send(result);
                    },
                    _ => {}
                }
            }
        }
    }

    fn thread() -> Option<&'static Thread> {
        THREAD
            .get_or_init(|| {
                let jobs = Arc::new(Mutex::new(VecDeque::new()));
                let (ready, id) = channel();
                let thread_jobs = jobs.clone();
                std::thread::Builder::new()
                    .name("vrcx-0-tray-shortcut".into())
                    .spawn(move || run(thread_jobs, ready))
                    .ok()?;
                let id = id.recv_timeout(Duration::from_secs(2)).ok()?;
                Some(Thread { id, jobs })
            })
            .as_ref()
    }

    fn submit(op: Op) -> Result<(), TrayShortcutError> {
        let thread = thread().ok_or(TrayShortcutError::Unavailable)?;
        let (reply, result) = channel();
        thread
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(Job { op, reply });
        // SAFETY: posts to the live hot key thread's queue.
        if unsafe { PostThreadMessageW(thread.id, WM_JOBS, 0 as WPARAM, 0) } == 0 {
            return Err(TrayShortcutError::Unavailable);
        }
        result
            .recv_timeout(Duration::from_secs(2))
            .unwrap_or(Err(TrayShortcutError::Unavailable))
    }

    pub fn register(binding: &TrayShortcutBinding) -> Result<(), TrayShortcutError> {
        let key = virtual_key(&binding.key).ok_or(TrayShortcutError::Invalid)?;
        let modifiers = modifiers(binding);
        submit(Op::Register {
            modifiers,
            key,
            id: hotkey_id(modifiers, key),
        })
    }

    pub fn unregister(binding: &TrayShortcutBinding) -> Result<(), TrayShortcutError> {
        let key = virtual_key(&binding.key).ok_or(TrayShortcutError::Invalid)?;
        submit(Op::Unregister {
            id: hotkey_id(modifiers(binding), key),
        })
    }

    pub fn check(binding: &TrayShortcutBinding) -> Result<(), TrayShortcutError> {
        virtual_key(&binding.key).ok_or(TrayShortcutError::Invalid)?;
        shortcut_recorder::check(&binding.key, modifiers(binding)).map_err(|error| match error {
            ProbeError::InUse => TrayShortcutError::InUse,
            ProbeError::Unavailable(error) => {
                tracing::warn!(%error, "failed to check the global tray shortcut");
                TrayShortcutError::Unavailable
            }
        })
    }

    /// Starts the recording hook on this (the UI) thread.
    pub fn start_recording(window: isize) -> Result<(), String> {
        shortcut_recorder::start(window, |key| {
            let Some(code) = shortcut_recorder::code_name(key.virtual_key) else {
                return;
            };
            let binding = TrayShortcutBinding {
                key: code,
                control: key.modifiers & MOD_CONTROL != 0,
                alt: key.modifiers & MOD_ALT != 0,
                shift: key.modifiers & MOD_SHIFT != 0,
            };
            *super::RECORDED.lock().unwrap_or_else(|e| e.into_inner()) = Some(binding);
        })
    }

    pub fn stop_recording() {
        shortcut_recorder::stop();
    }
}

#[cfg(not(windows))]
mod native {
    use super::{TrayShortcutBinding, TrayShortcutError};

    pub fn register(_: &TrayShortcutBinding) -> Result<(), TrayShortcutError> {
        Err(TrayShortcutError::Unsupported)
    }
    pub fn unregister(_: &TrayShortcutBinding) -> Result<(), TrayShortcutError> {
        Err(TrayShortcutError::Unsupported)
    }
    pub fn check(_: &TrayShortcutBinding) -> Result<(), TrayShortcutError> {
        Err(TrayShortcutError::Unsupported)
    }
    pub fn start_recording(_: isize) -> Result<(), String> {
        Err("Global shortcuts are not supported on this platform.".into())
    }
    pub fn stop_recording() {}
}

/// The `Registrar` of the Tauri side, over [`native`].
struct Registrar;

impl TrayShortcutRegistrar for Registrar {
    fn register(&self, binding: &TrayShortcutBinding) -> Result<(), TrayShortcutError> {
        native::register(binding)
    }

    fn unregister(&self, binding: &TrayShortcutBinding) -> Result<(), TrayShortcutError> {
        native::unregister(binding)
    }

    fn check(&self, binding: &TrayShortcutBinding) -> Result<(), TrayShortcutError> {
        native::check(binding)
    }
}

/// The hot key fired (on the hot key thread).
fn on_hotkey() {
    if RECORDING.load(Ordering::Acquire) {
        return;
    }
    super::post(PlatformEvent::TrayShortcut);
}

/// `toggle_main_window_from_shortcut`.
pub fn toggle_window(ctx: &Ctx, cx: &mut App) {
    if RECORDING.load(Ordering::Acquire) {
        return;
    }
    let window = TrayShortcutWindowState {
        visible: window_control::is_visible(),
        minimized: window_control::is_minimized(),
        focused: window_control::is_focused(),
        edge_hidden: sidebar_mode::is_edge_hidden(),
    };
    match tray_shortcut_window_action(Some(window)) {
        TrayShortcutWindowAction::Show => window_control::reveal(ctx.window, cx),
        TrayShortcutWindowAction::Hide => {
            // `hide_to_tray_with_background_policy`.
            window_control::hide();
            super::post(PlatformEvent::HiddenToTray);
        }
    }
}

/// `appGetTrayShortcut`: `None` until the stored binding is loaded.
pub fn snapshot() -> Option<TrayShortcutSnapshot> {
    state().as_ref().map(TrayShortcutRuntime::snapshot)
}

/// `appCheckTrayShortcut`: why `binding` cannot be used, if it cannot.
pub fn check(binding: &TrayShortcutBinding) -> Option<TrayShortcutError> {
    let state = state();
    let Some(runtime) = state.as_ref() else {
        return Some(TrayShortcutError::Unsupported);
    };
    runtime.check(binding, &Registrar).err()
}

/// `appSetTrayShortcut`: registers (or, with `None`, clears) the shortcut and
/// stores it.
pub fn configure(binding: Option<TrayShortcutBinding>, backend: &Backend) -> TrayShortcutUpdate {
    let mut state = state();
    let Some(runtime) = state.as_mut() else {
        return TrayShortcutUpdate::Failed {
            error: TrayShortcutError::Unsupported,
            snapshot: TrayShortcutRuntime::new(None, false).snapshot(),
        };
    };
    match runtime.configure(binding, &Registrar) {
        Ok(snapshot) => {
            match &snapshot.binding {
                Some(binding) => {
                    if let Ok(json) = serde_json::to_string(binding) {
                        backend.fire(move |h| h.storage_set(STORAGE_KEY.into(), json));
                    }
                }
                None => {
                    backend.fire(|h| {
                        h.storage_remove(STORAGE_KEY);
                    });
                }
            }
            STARTUP_NOTICE.store(false, Ordering::Release);
            TrayShortcutUpdate::Saved { snapshot }
        }
        Err(error) => TrayShortcutUpdate::Failed {
            error,
            snapshot: runtime.snapshot(),
        },
    }
}

/// `appSetTrayShortcutRecording`: starts or stops catching keys. Recording
/// only starts while the main window is focused. Returns whether it is on.
pub fn set_recording(requested: bool) -> Result<bool, String> {
    let handle = window_control::raw_handle();
    let recording = requested && window_control::is_focused() && handle.is_some();
    if !recording {
        native::stop_recording();
    }
    RECORDING.store(false, Ordering::Release);
    if recording {
        if let Some(handle) = handle {
            native::start_recording(handle)?;
        }
    }
    RECORDING.store(recording, Ordering::Release);
    Ok(recording)
}

/// The key caught since the last call (`trayShortcutRecorded`).
pub fn take_recorded() -> Option<TrayShortcutBinding> {
    RECORDED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// `appTakeTrayShortcutStartupFailure`.
pub fn take_startup_failure() -> bool {
    STARTUP_NOTICE.swap(false, Ordering::AcqRel)
}

/// `TrayShortcutRuntime::new` + the stored binding (`setup`), then
/// `useTrayShortcut`'s one error toast with its Settings button.
pub fn init(session: &Entity<Session>, backend: &Backend, cx: &mut App) {
    let session = session.clone();
    let backend = backend.clone();
    cx.spawn(async move |cx| {
        let stored = backend
            .call(|h| h.storage_get(STORAGE_KEY))
            .await
            .flatten()
            .and_then(|raw| {
                serde_json::from_str::<TrayShortcutBinding>(&raw)
                    .map_err(|error| {
                        tracing::warn!(%error, "failed to read the saved global tray shortcut");
                    })
                    .ok()
            });
        let mut runtime = TrayShortcutRuntime::new(stored.clone(), cfg!(windows));
        let failed = stored.is_some() && runtime.configure(stored, &Registrar).is_err();
        *state() = Some(runtime);
        STARTUP_NOTICE.store(failed, Ordering::Release);
        if !cfg!(windows) {
            return;
        }
        // `useTrayShortcut`: once the session is ready.
        loop {
            if cx.update(|cx| session.read(cx).ready()) {
                if take_startup_failure() {
                    cx.update(show_startup_failure);
                }
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
        }
    })
    .detach();
}

/// The `tray-shortcut-unavailable` toast.
fn show_startup_failure(cx: &mut App) {
    let toaster = cx
        .try_global::<crate::entity::actions::EntityActions>()
        .and_then(|actions| actions.toaster.clone());
    let Some(toaster) = toaster else {
        return;
    };
    let options = ToastOptions::new(ToastKind::Error, t("shortcuts.tray.startup_failed", cx))
        .key("tray-shortcut-unavailable")
        .action(t("app_menu.settings", cx), |window, cx| {
            let handle = window.window_handle();
            sidebar_mode::run_after_restoring_normal(cx, move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    crate::route_params::navigate_with("settings", &[("tab", "system")], window, cx)
                });
            });
        });
    toaster.update(cx, |toaster, cx| {
        toaster.show(options, cx);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(control: bool, alt: bool, shift: bool, key: &str) -> TrayShortcutBinding {
        TrayShortcutBinding {
            control,
            alt,
            shift,
            key: key.into(),
        }
    }

    #[test]
    fn key_codes_map_to_virtual_keys() {
        assert_eq!(virtual_key("KeyA"), Some(0x41));
        assert_eq!(virtual_key("KeyZ"), Some(0x5a));
        assert_eq!(virtual_key("Digit0"), Some(0x30));
        assert_eq!(virtual_key("Digit9"), Some(0x39));
        assert_eq!(virtual_key("F1"), Some(0x70));
        assert_eq!(virtual_key("F24"), Some(0x87));
        assert_eq!(virtual_key("F25"), None);
        assert_eq!(virtual_key("Keya"), None);
        assert_eq!(virtual_key("KeyAB"), None);
        assert_eq!(virtual_key("Space"), None);
    }

    #[test]
    fn keys_are_labelled_like_the_web_dialog() {
        assert_eq!(
            shortcut_keys(&binding(true, true, false, "KeyV")),
            vec!["Ctrl", "Alt", "V"]
        );
        assert_eq!(
            shortcut_keys(&binding(false, true, true, "Digit5")),
            vec!["Alt", "Shift", "5"]
        );
        assert_eq!(
            shortcut_keys(&binding(true, false, false, "F7")),
            vec!["Ctrl", "F7"]
        );
        assert_eq!(
            format_shortcut(&binding(true, false, true, "KeyM")),
            "Ctrl+Shift+M"
        );
    }

    #[test]
    fn the_binding_is_stored_in_the_web_format() {
        let json = serde_json::to_string(&binding(true, true, false, "KeyV")).unwrap();
        assert_eq!(
            json,
            r#"{"control":true,"alt":true,"shift":false,"key":"KeyV"}"#
        );
        assert_eq!(
            serde_json::from_str::<TrayShortcutBinding>(&json).unwrap(),
            binding(true, true, false, "KeyV")
        );
    }
}
