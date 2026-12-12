//! The startup failure UI. The web runtime shows `common.error.runtime_bootstrap_failed`
//! and, for a database error, the SQLite error dialog
//! (`initializeReactRuntime`'s catch: `showSQLiteErrorDialog`). The native
//! runtime fails before the window exists (`Backend::boot`), so the failure
//! is a system message box with the same texts, then the process exits.

use vrcx_0_native_kit::i18n::Translations;

use super::sqlite_error::Category;

/// The title and body of the failure for a boot error: the SQLite dialog's
/// own texts for a database error, with the error under them.
pub fn texts(error: &str, language: &str) -> (String, String) {
    let table = Translations::new(language);
    let text = |key: &str| table.text(key, None, &[]);
    match Category::of_message(error) {
        Some(category) => (
            text(category.title_key()),
            format!(
                "{}\n\n{}\n\n{error}",
                text("common.error.runtime_bootstrap_failed"),
                text(category.description_key())
            ),
        ),
        None => (
            text("common.error.runtime_bootstrap_failed"),
            error.to_string(),
        ),
    }
}

/// Shows the failure in a system message box and returns when it is closed.
/// Always prints the error too. `main` calls it where `Backend::boot` fails.
pub fn show(error: &str) {
    eprintln!("VRCX-0 native could not start: {error}");
    let language = vrcx_0_runtime_host_desktop::system_language();
    let (title, body) = texts(error, &language);
    message_box(&title, &body);
}

#[cfg(windows)]
fn message_box(title: &str, body: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() };
    let (title, body) = (wide(title), wide(body));
    // SAFETY: both buffers are NUL-terminated and outlive the call; no owner
    // window.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            body.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(not(windows))]
fn message_box(_title: &str, _body: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_error_uses_the_sqlite_texts() {
        let (title, body) = texts("Database error: database disk image is malformed", "en");
        assert_eq!(title, "Database read error");
        assert!(body.contains("back up your data now"));
        assert!(body.contains("couldn't finish starting up"));
        assert!(body.contains("malformed"));
    }

    #[test]
    fn another_error_uses_the_bootstrap_failure_title() {
        let (title, body) = texts("data directory: denied", "en");
        assert_eq!(title, "VRCX-0 couldn't finish starting up");
        assert_eq!(body, "data directory: denied");
    }
}
