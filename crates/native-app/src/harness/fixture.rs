//! The fixture session: a signed-in user with no backend. Without
//! `--fixture`, the made-up data of [`super::synthetic`] is replayed (a
//! roster, feed, notifications, game log, groups); with `--fixture <dir>`, every `<event>.json` there is replayed
//! through the session's event handler first, in file-name order (the format
//! `VRCX0_NATIVE_DUMP` writes, so a dump of a test account works as is).

use std::path::Path;

use gpui::Context;
use serde_json::Value;
use vrcx_0_native_kit::i18n::t;

use crate::session::Session;

/// The fixture user's id (no real account has it).
pub const USER_ID: &str = "usr_00000000-0000-4000-8000-00000000c0de";
/// A friend of the fixture user, online in [`INSTANCE`].
pub const FRIEND_ID: &str = "usr_00000000-0000-4000-8000-00000000f001";
/// A world the fixture records use.
pub const WORLD_ID: &str = "wrld_00000000-0000-4000-8000-00000000a001";
/// An instance of [`WORLD_ID`].
pub const INSTANCE: &str = "wrld_00000000-0000-4000-8000-00000000a001:12345~friends(usr_00000000-0000-4000-8000-00000000c0de)~region(us)";
/// An avatar the fixture records use.
pub const AVATAR_ID: &str = "avtr_00000000-0000-4000-8000-00000000b001";
/// A group the fixture user belongs to.
pub const GROUP_ID: &str = "grp_00000000-0000-4000-8000-00000000d001";

/// The ids the cases open: the fixture's, or the signed-in account's in a
/// `--live` run.
#[derive(Clone, Debug)]
pub struct Ids {
    pub user: String,
    pub friend: String,
    pub world: String,
    pub instance: String,
    pub avatar: String,
    pub group: String,
}

static LIVE: std::sync::Mutex<Option<Ids>> = std::sync::Mutex::new(None);

/// The live ids once set, else the fixture's.
pub fn ids() -> Ids {
    LIVE.lock()
        .ok()
        .and_then(|l| l.clone())
        .unwrap_or_else(|| Ids {
            user: USER_ID.into(),
            friend: FRIEND_ID.into(),
            world: WORLD_ID.into(),
            instance: INSTANCE.into(),
            avatar: AVATAR_ID.into(),
            group: GROUP_ID.into(),
        })
}

/// A `--live` run: the cases open the account's own records.
pub fn set_live(ids: Ids) {
    if let Ok(mut live) = LIVE.lock() {
        *live = Some(ids);
    }
}

pub fn is_live() -> bool {
    LIVE.lock().is_ok_and(|l| l.is_some())
}

/// Seeds `session` (see the module doc).
pub fn seed(session: &mut Session, fixture: Option<&Path>, cx: &mut Context<Session>) {
    match fixture {
        Some(dir) => {
            for (name, payload) in events(dir) {
                session.apply_event(&name, &payload);
            }
        }
        None => {
            for (name, payload) in super::synthetic::events() {
                session.apply_event(&name, &payload);
            }
            super::synthetic::seed_state(session);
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
