//! The process's launch arguments: the autostart flag (`state.rs`'s
//! `launched_from_autostart`) and the `vrcx-0://` links the OS passed as
//! arguments (what `tauri-plugin-deep-link`'s `get_current` returns on
//! Windows and Linux).

use std::sync::OnceLock;

/// The flag `tauri_plugin_autostart` puts on the startup entry.
pub const AUTOSTART_ARG: &str = "--autostart";
/// The URL scheme (`plugins.deep-link.desktop.schemes`).
pub const SCHEME: &str = "vrcx-0";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchArgs {
    /// Started by the system startup entry (`--autostart`).
    pub autostart: bool,
    /// Every argument that is a `vrcx-0:` link, in order.
    pub urls: Vec<String>,
}

/// Whether `arg` is a `vrcx-0:` URL.
pub fn is_deep_link_arg(arg: &str) -> bool {
    let arg = arg.trim();
    arg.len() > SCHEME.len()
        && arg.as_bytes()[..SCHEME.len()].eq_ignore_ascii_case(SCHEME.as_bytes())
        && arg.as_bytes()[SCHEME.len()] == b':'
}

impl LaunchArgs {
    /// The arguments after the executable path.
    pub fn parse<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut launch = Self::default();
        for arg in args {
            let arg = arg.as_ref();
            if arg == AUTOSTART_ARG {
                launch.autostart = true;
            } else if is_deep_link_arg(arg) {
                launch.urls.push(arg.trim().to_string());
            }
        }
        launch
    }

    /// This process's arguments.
    pub fn from_env() -> Self {
        Self::parse(std::env::args().skip(1))
    }
}

static LAUNCH: OnceLock<LaunchArgs> = OnceLock::new();

/// Remembers the launch arguments for the process (call once, early).
pub fn set(args: LaunchArgs) {
    let _ = LAUNCH.set(args);
}

/// The launch arguments set by [`set`] (empty before it).
pub fn get() -> LaunchArgs {
    LAUNCH.get().cloned().unwrap_or_default()
}

/// `std::env::args().any(|arg| arg == "--autostart")`: what
/// `DesktopRuntimeHostOptions::launched_from_autostart` takes (`backend.rs`
/// still passes `false`).
#[allow(dead_code)]
pub fn launched_from_autostart() -> bool {
    LAUNCH
        .get()
        .map(|launch| launch.autostart)
        .unwrap_or_else(|| LaunchArgs::from_env().autostart)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autostart_flag_and_links_are_picked_out() {
        let launch = LaunchArgs::parse([
            "--autostart",
            "vrcx-0://world/open?id=wrld_1",
            "--other",
            "  VRCX-0://avatar/open?id=avtr_1 ",
        ]);
        assert!(launch.autostart);
        assert_eq!(
            launch.urls,
            vec![
                "vrcx-0://world/open?id=wrld_1".to_string(),
                "VRCX-0://avatar/open?id=avtr_1".to_string()
            ]
        );
    }

    #[test]
    fn plain_launch_has_neither() {
        let launch = LaunchArgs::parse(["--other", "vrcx-1://x", "vrcx-0"]);
        assert_eq!(launch, LaunchArgs::default());
    }
}
