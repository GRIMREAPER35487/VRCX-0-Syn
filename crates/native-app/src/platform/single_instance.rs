//! One running copy (`src-tauri/src/single_instance_gate.rs` and
//! `tauri-plugin-single-instance`).
//!
//! The mutex is `backend::single_instance` (the one VRCX-0 uses). A second
//! launch hands its arguments to the running copy as a `WM_COPYDATA` message
//! to the same hidden window the Tauri plugin creates (same class and
//! title, same message id, same `cwd|arg0|arg1` payload), so either app can
//! wake the other, then exits. The running copy turns the message into a
//! [`PlatformEvent::Forwarded`](super::PlatformEvent::Forwarded).

use std::any::Any;
use std::cell::RefCell;

/// `SINGLE_INSTANCE_HANDOFF_RETRIES` / `_INTERVAL`: a restart waits for the
/// old copy to let go.
#[cfg(windows)]
const HANDOFF_RETRIES: usize = 15;
#[cfg(windows)]
const HANDOFF_INTERVAL: std::time::Duration = std::time::Duration::from_millis(200);

/// The plugin's window class, window name and `WM_COPYDATA` message id.
#[cfg(windows)]
const CLASS_NAME: &str = "com.vrcx-0.app-sic";
#[cfg(windows)]
const WINDOW_NAME: &str = "com.vrcx-0.app-siw";
#[cfg(windows)]
const COPYDATA_ID: usize = 1542;

thread_local! {
    /// The mutex guard, held for the process; [`release`] drops it.
    static GUARD: RefCell<Option<Box<dyn Any>>> = const { RefCell::new(None) };
}

/// What a forwarded launch carried: the arguments after `cwd|exe`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forwarded {
    pub cwd: String,
    pub args: Vec<String>,
}

/// Parses the plugin's payload: `cwd|arg0|arg1|...` and a NUL.
pub fn parse_forwarded(data: &str) -> Forwarded {
    let data = data.trim_end_matches('\0');
    let mut parts = data.split('|');
    let cwd = parts.next().unwrap_or_default().to_string();
    // arg0 is the executable.
    let args = parts.skip(1).map(str::to_string).collect();
    Forwarded { cwd, args }
}

/// The payload a second launch sends.
pub fn forward_payload(cwd: &str, args: &[String]) -> String {
    format!("{cwd}|{}\0", args.join("|"))
}

/// Takes the single-instance mutex, or hands this launch to the running copy
/// and returns `None`. Keep the returned guard for the process.
pub fn acquire() -> Option<()> {
    use crate::backend::single_instance;

    #[cfg(windows)]
    {
        use vrcx_0_runtime_host_desktop::single_instance::{
            acquire_or_notify_with_retry, AcquireAttempt,
        };
        let guard = acquire_or_notify_with_retry(
            HANDOFF_RETRIES,
            || match single_instance() {
                Some(guard) => AcquireAttempt::Acquired(Box::new(guard) as Box<dyn Any>),
                None => AcquireAttempt::Contended,
            },
            notify_running_instance,
            || std::thread::sleep(HANDOFF_INTERVAL),
        )?;
        GUARD.with(|slot| *slot.borrow_mut() = Some(guard));
        Some(())
    }
    #[cfg(not(windows))]
    {
        let guard = single_instance()?;
        GUARD.with(|slot| *slot.borrow_mut() = Some(Box::new(guard) as Box<dyn Any>));
        Some(())
    }
}

/// Lets go of the mutex and the wake window, for a restart that starts the
/// new copy before this one has exited (call on the UI thread, before
/// spawning). Not called until the title bar's Restart item is wired to it.
#[allow(dead_code)]
pub fn release() {
    #[cfg(windows)]
    imp::destroy_receiver();
    GUARD.with(|slot| slot.borrow_mut().take());
}

/// Creates the window second launches message. Call once on the UI thread
/// (GPUI's message loop delivers the messages).
pub fn start_receiver() -> bool {
    #[cfg(windows)]
    {
        imp::create_receiver()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
fn notify_running_instance() -> bool {
    imp::notify()
}

#[cfg(windows)]
mod imp {
    use std::cell::Cell;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowW, RegisterClassW, SendMessageW,
        UnregisterClassW, WM_COPYDATA, WNDCLASSW, WS_EX_TOOLWINDOW,
    };

    use super::{forward_payload, parse_forwarded, CLASS_NAME, COPYDATA_ID, WINDOW_NAME};
    use crate::platform::{post, PlatformEvent};

    thread_local! {
        static RECEIVER: Cell<isize> = const { Cell::new(0) };
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// `notify_tauri_single_instance_window`.
    pub fn notify() -> bool {
        let class = wide(CLASS_NAME);
        let name = wide(WINDOW_NAME);
        let hwnd = unsafe { FindWindowW(class.as_ptr(), name.as_ptr()) };
        if hwnd.is_null() {
            return false;
        }
        let cwd = std::env::current_dir().unwrap_or_default();
        let args: Vec<String> = std::env::args().collect();
        let data = forward_payload(cwd.to_str().unwrap_or_default(), &args);
        let bytes = data.as_bytes();
        let copy = COPYDATASTRUCT {
            dwData: COPYDATA_ID,
            cbData: bytes.len() as u32,
            lpData: bytes.as_ptr() as *mut _,
        };
        unsafe {
            SendMessageW(hwnd, WM_COPYDATA, 0, &copy as *const _ as LPARAM);
        }
        true
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_COPYDATA && lparam != 0 {
            let copy = unsafe { &*(lparam as *const COPYDATASTRUCT) };
            if copy.dwData == COPYDATA_ID && !copy.lpData.is_null() {
                let bytes = unsafe {
                    std::slice::from_raw_parts(copy.lpData as *const u8, copy.cbData as usize)
                };
                let forwarded = parse_forwarded(&String::from_utf8_lossy(bytes));
                post(PlatformEvent::Forwarded(forwarded.args));
            }
            return 1;
        }
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    pub fn create_receiver() -> bool {
        let class = wide(CLASS_NAME);
        let name = wide(WINDOW_NAME);
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let class_def = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(window_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: instance,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
            };
            RegisterClassW(&class_def);
            // A hidden top-level window: `FindWindowW` does not see
            // message-only ones.
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.as_ptr(),
                name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                tracing::warn!("failed to create the single instance window");
                return false;
            }
            RECEIVER.with(|slot| slot.set(hwnd as isize));
        }
        true
    }

    pub fn destroy_receiver() {
        let raw = RECEIVER.with(|slot| slot.replace(0));
        if raw != 0 {
            let class = wide(CLASS_NAME);
            unsafe {
                DestroyWindow(raw as HWND);
                UnregisterClassW(class.as_ptr(), GetModuleHandleW(std::ptr::null()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_round_trips_without_the_executable() {
        let args = vec![
            r"C:\app\vrcx-0-native.exe".to_string(),
            "--autostart".to_string(),
            "vrcx-0://world/open?id=wrld_1".to_string(),
        ];
        let payload = forward_payload(r"C:\work", &args);
        assert!(payload.ends_with('\0'));
        let forwarded = parse_forwarded(&payload);
        assert_eq!(forwarded.cwd, r"C:\work");
        assert_eq!(
            forwarded.args,
            vec![
                "--autostart".to_string(),
                "vrcx-0://world/open?id=wrld_1".to_string()
            ]
        );
    }

    #[test]
    fn a_bare_launch_forwards_no_arguments() {
        let forwarded = parse_forwarded("C:\\work|C:\\app\\vrcx-0.exe\0");
        assert!(forwarded.args.is_empty());
    }
}
