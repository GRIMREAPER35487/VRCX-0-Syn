//! The desktop toast notifier (`src-tauri`'s `TauriDesktopNotifier` and
//! `show_actionable_windows_notification`): a Windows toast with the
//! notification's image, the default sound when asked and, when the
//! notification has an action, an `on_activated` that queues it for the
//! window (`notification_activation::queue`).

use vrcx_0_runtime_host_desktop::notification::{DesktopNotificationAction, DesktopNotifier};

/// `tauri.conf.json`'s `identifier`.
#[cfg(windows)]
const APP_ID: &str = "com.vrcx-0.app";

#[derive(Clone, Copy, Default)]
pub struct NativeDesktopNotifier;

impl DesktopNotifier for NativeDesktopNotifier {
    fn show(
        &self,
        title: &str,
        body: Option<&str>,
        image: Option<&str>,
        play_sound: bool,
        attention: bool,
        action: Option<&DesktopNotificationAction>,
    ) -> Result<(), String> {
        #[cfg(windows)]
        {
            if attention {
                super::window_control::flash_taskbar();
            }
            show_windows_toast(title, body, image, play_sound, attention, action.cloned())
        }
        #[cfg(not(windows))]
        {
            let _ = (title, body, image, play_sound, attention, action);
            Ok(())
        }
    }
}

#[cfg(windows)]
fn show_windows_toast(
    title: &str,
    body: Option<&str>,
    image: Option<&str>,
    play_sound: bool,
    attention: bool,
    action: Option<DesktopNotificationAction>,
) -> Result<(), String> {
    use tauri_winrt_notification::{IconCrop, Sound, Toast};

    let app_id = windows_notification_app_id()?;
    // Attention toasts (instance queue ready) get their own sound.
    let sound = if attention {
        Sound::Reminder
    } else {
        Sound::Default
    };
    let mut notification = Toast::new(&app_id)
        .title(title)
        .sound(play_sound.then_some(sound));
    if let Some(action) = action {
        notification = notification.on_activated(move |_| {
            crate::platform::notification_activation::queue(action.clone());
            Ok(())
        });
    }
    if let Some(body) = body {
        notification = notification.text2(body);
    }
    if let Some(image) = image.filter(|value| !value.trim().is_empty()) {
        notification = notification.icon(std::path::Path::new(image), IconCrop::Circular, "");
    }
    notification
        .show()
        .map_err(|error| format!("notification: {error}"))
}

/// Dev builds (run from `target\debug` or `target\release`) have no
/// registered app id, so they borrow PowerShell's.
#[cfg(windows)]
fn windows_notification_app_id() -> Result<String, String> {
    use tauri_winrt_notification::Toast;

    let executable =
        std::env::current_exe().map_err(|error| format!("notification executable: {error}"))?;
    let executable_directory = executable
        .parent()
        .ok_or_else(|| "notification executable directory is unavailable".to_string())?
        .display()
        .to_string()
        .to_ascii_lowercase();
    if executable_directory.ends_with("\\target\\debug")
        || executable_directory.ends_with("\\target\\release")
    {
        return Ok(Toast::POWERSHELL_APP_ID.to_string());
    }
    Ok(APP_ID.to_string())
}
