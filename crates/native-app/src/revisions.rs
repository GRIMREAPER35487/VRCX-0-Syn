//! Change signals between screens. The web's pages and dialogs load again
//! when they are mounted; the native ones stay alive, so whatever changes
//! shared data bumps its [`Topic`] and every view that keeps a copy checks
//! its [`Seen`] when it is drawn. [`ConfigSeen`] does the same for saved
//! settings that several views read (a page and its dashboard panel).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};

use gpui::App;
use vrcx_0_contracts::resolve_config_key;

/// Data that is changed in one place and copied in others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    /// Your avatars: edited, deleted, uploaded.
    Avatars,
    /// Your worlds: edited, published, deleted.
    Worlds,
    /// Blocks, mutes and the other player moderations.
    Moderation,
    /// User memos and VRChat notes.
    Notes,
    /// Notifications: seen, cleared or deleted.
    Notifications,
    /// Game log records: deleted or imported.
    GameLog,
    /// Friend log records: deleted.
    FriendLog,
    /// The avatar search providers.
    AvatarProviders,
    /// The saved LLM endpoints.
    LlmEndpoints,
    /// What the Tools page's status cards show.
    ToolsStatus,
    /// The gallery's uploaded images.
    Gallery,
}

const TOPICS: usize = Topic::Gallery as usize + 1;

static TOPIC_REVISIONS: [AtomicU64; TOPICS] = [const { AtomicU64::new(0) }; TOPICS];

/// The revision of every config or storage key written so far.
static KEY_REVISIONS: LazyLock<Mutex<HashMap<String, u64>>> = LazyLock::new(Mutex::default);

fn topic_revision(topic: Topic) -> u64 {
    TOPIC_REVISIONS[topic as usize].load(Ordering::Acquire)
}

/// `topic` changed: views holding a copy load it again when next drawn.
/// Call it after the change succeeded, never while drawing.
pub fn bump(topic: Topic, cx: &mut App) {
    TOPIC_REVISIONS[topic as usize].fetch_add(1, Ordering::AcqRel);
    cx.refresh_windows();
}

/// The revision of a topic a view's copy was read at.
#[derive(Debug)]
pub struct Seen {
    topic: Topic,
    revision: u64,
}

impl Seen {
    pub fn new(topic: Topic) -> Self {
        Self {
            topic,
            revision: topic_revision(topic),
        }
    }

    /// Whether the topic changed since the last call (or [`Self::mark`]).
    pub fn changed(&mut self) -> bool {
        let revision = topic_revision(self.topic);
        std::mem::replace(&mut self.revision, revision) != revision
    }

    /// The view already shows the current state (it made the change).
    pub fn mark(&mut self) {
        self.revision = topic_revision(self.topic);
    }
}

fn bump_key(key: String) {
    *KEY_REVISIONS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(key)
        .or_default() += 1;
}

/// A config key was written (`Session::set_config` calls this).
pub fn config_written(key: &str) {
    bump_key(resolve_config_key(key));
}

fn storage_id(key: &str) -> String {
    format!("storage:{key}")
}

/// A storage key was written (`TableStore` calls this).
pub fn storage_written(key: &str) {
    bump_key(storage_id(key));
}

/// The saved settings a view read, to read them again when another view
/// wrote one. A view that writes one of them calls [`Self::mark`] right
/// after, so it does not read back what it already shows.
#[derive(Debug, Default)]
pub struct ConfigSeen {
    keys: Vec<String>,
    revision: u64,
}

impl ConfigSeen {
    pub fn new(keys: &[&str]) -> Self {
        let mut seen = Self {
            keys: keys.iter().map(|key| resolve_config_key(key)).collect(),
            revision: 0,
        };
        seen.mark();
        seen
    }

    /// Also watches a storage key.
    pub fn storage(mut self, key: &str) -> Self {
        self.keys.push(storage_id(key));
        self.mark();
        self
    }

    fn current(&self) -> u64 {
        let revisions = KEY_REVISIONS.lock().unwrap_or_else(PoisonError::into_inner);
        self.keys.iter().filter_map(|key| revisions.get(key)).sum()
    }

    /// Whether one of the keys was written since the last call (or
    /// [`Self::mark`]).
    pub fn changed(&mut self) -> bool {
        let revision = self.current();
        std::mem::replace(&mut self.revision, revision) != revision
    }

    pub fn mark(&mut self) {
        self.revision = self.current();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_sees_only_the_writes_of_others() {
        let mut page = ConfigSeen::new(&["revisions_test_a", "revisions_test_b"]);
        let mut panel = ConfigSeen::new(&["revisions_test_a"]);
        assert!(!page.changed());
        config_written("revisions_test_a");
        page.mark();
        assert!(!page.changed());
        assert!(panel.changed());
        assert!(!panel.changed());
        config_written("revisions_test_b");
        assert!(page.changed());
        assert!(!panel.changed());
    }

    #[test]
    fn storage_keys_are_not_config_keys() {
        let mut table = ConfigSeen::default().storage("revisions_test_table");
        config_written("revisions_test_table");
        assert!(!table.changed());
        storage_written("revisions_test_table");
        assert!(table.changed());
    }
}
