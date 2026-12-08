//! The fixture session: a signed-in user with no backend. Without
//! `--fixture`, only the shell's own state is seeded (the user, the nav
//! menu); with `--fixture <dir>`, every `<event>.json` there is replayed
//! through the session's event handler first, in file-name order (the format
//! `VRCX0_NATIVE_DUMP` writes, so a dump of a test account works as is).

use std::path::Path;

use gpui::Context;
use serde_json::Value;
use vrcx_0_native_kit::i18n::t;

use crate::session::Session;

/// The fixture user's id (no real account has it).
pub const USER_ID: &str = "usr_00000000-0000-4000-8000-00000000c0de";

/// Seeds `session` (see the module doc).
pub fn seed(session: &mut Session, fixture: Option<&Path>, cx: &mut Context<Session>) {
    if let Some(dir) = fixture {
        for (name, payload) in events(dir) {
            session.apply_event(&name, &payload);
        }
    }
    if session.user_id.is_empty() {
        session.user_id = USER_ID.into();
    }
    if session.nav.is_empty() {
        let center = session.pref_str("notificationLayout") == "notification-center";
        session.nav = crate::nav::load(
            &session.nav_layout_raw,
            &session.dashboards_raw,
            center,
            |k| t(k, cx).to_string(),
        );
    }
    cx.notify();
}

/// The `<event>.json` files of `dir`, sorted by name.
fn events(dir: &Path) -> Vec<(String, Value)> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|path| {
            let name = path.file_stem()?.to_str()?.to_string();
            let payload = serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
            Some((name, payload))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_read_in_name_order_and_bad_files_skipped() {
        let dir =
            std::env::temp_dir().join(format!("vrcx0-harness-fixture-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("b.json"), r#"{"x":2}"#).unwrap();
        std::fs::write(dir.join("a.json"), r#"{"x":1}"#).unwrap();
        std::fs::write(dir.join("broken.json"), "{").unwrap();
        std::fs::write(dir.join("notes.txt"), "{}").unwrap();
        let read = events(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        let names: Vec<&str> = read.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
    }
}
