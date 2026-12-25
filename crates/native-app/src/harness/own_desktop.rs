//! Keeps the harness off the user's screen. A position outside the monitors
//! does not: the window library moves such a window to the middle of the main
//! one. So the harness runs on a Windows desktop of its own that is never
//! switched to, and ends if a window of it shows up on the user's anyway.

#[cfg(windows)]
pub fn enter() -> Result<(), String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::System::StationsAndDesktops::{
        CloseDesktop, CreateDesktopW, EnumDesktopWindows, OpenInputDesktop, SetThreadDesktop,
        DESKTOP_ENUMERATE, DESKTOP_READOBJECTS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindowVisible};

    /// `GENERIC_ALL`.
    const EVERYTHING: u32 = 0x1000_0000;

    unsafe extern "system" fn ours(window: HWND, found: LPARAM) -> i32 {
        let mut process = 0;
        unsafe {
            GetWindowThreadProcessId(window, &mut process);
            if process == std::process::id() && IsWindowVisible(window) != 0 {
                *(found as *mut bool) = true;
                return 0;
            }
        }
        1
    }

    let name: Vec<u16> = format!("vrcx0-harness-{}", std::process::id())
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // The handle stays open: the desktop lasts as long as the process.
    let desktop =
        unsafe { CreateDesktopW(name.as_ptr(), null(), null_mut(), 0, EVERYTHING, null()) };
    if desktop.is_null() || unsafe { SetThreadDesktop(desktop) } == 0 {
        return Err(format!(
            "no desktop of its own to run on: {}",
            std::io::Error::last_os_error()
        ));
    }
    std::thread::spawn(|| loop {
        let mut found = false;
        unsafe {
            let shown = OpenInputDesktop(0, 0, DESKTOP_ENUMERATE | DESKTOP_READOBJECTS);
            if !shown.is_null() {
                EnumDesktopWindows(shown, Some(ours), &raw mut found as LPARAM);
                CloseDesktop(shown);
            }
        }
        if found {
            eprintln!("harness: a window reached the screen; stopping");
            std::process::exit(3);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    });
    Ok(())
}

#[cfg(not(windows))]
pub fn enter() -> Result<(), String> {
    Ok(())
}
