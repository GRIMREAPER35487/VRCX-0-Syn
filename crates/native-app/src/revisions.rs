//! Change signals between screens. The web's pages and dialogs load again
//! when they are mounted; the native ones stay alive, so whatever changes
//! shared data bumps its [`Topic`] and every view that keeps a copy checks
//! its [`Seen`] when it is drawn. [`ConfigSeen`] does the same for saved
//! settings that several views read (a page and its dashboard panel), and
//! [`Visit`] tells a page that it was opened again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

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
    /// The uploaded images: gallery, icons, emoji, stickers and prints.
    Gallery,
    /// A group's own data or your place in it: joined, left, edited, roles,
    /// posts, galleries, events.
    Groups,
    /// The saved (local) groups and their collections.
    SavedGroups,
    /// Memos on worlds and avatars, and world ratings.
    EntityMemos,
    /// Your inventory: consumed, renamed, equipped.
    Inventory,
    /// The invite message templates.
    InviteMessages,
    /// The mutual friends graph's snapshot.
    MutualGraph,
    /// The screenshot library: files, favorites, metadata.
    Screenshots,
}

const TOPICS: usize = Topic::Screenshots as usize + 1;

static TOPIC_REVISIONS: [AtomicU64; TOPICS] = [const { AtomicU64::new(0) }; TOPICS];

/// The revision of every config or storage key written so far.
static KEY_REVISIONS: LazyLock<Mutex<HashMap<String, u64>>> = LazyLock::new(Mutex::default);

/// The group members whose place in a group changed, `(group, user)`, with
/// the number of the change. A roster too large to read again as a whole
/// reads only these.
#[derive(Default)]
struct MemberChanges {
    latest: u64,
    by_member: HashMap<(String, String), u64>,
}

static MEMBER_CHANGES: LazyLock<Mutex<MemberChanges>> = LazyLock::new(Mutex::default);

fn member_changes() -> std::sync::MutexGuard<'static, MemberChanges> {
    MEMBER_CHANGES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// These members' roles changed, or they left, were kicked or banned. Call it
/// right before the [`bump`] of [`Topic::Groups`].
pub fn note_members<S: Into<String>>(group_id: &str, user_ids: impl IntoIterator<Item = S>) {
    let mut changes = member_changes();
    changes.latest += 1;
    let latest = changes.latest;
    for user_id in user_ids {
        changes
            .by_member
            .insert((group_id.to_string(), user_id.into()), latest);
    }
}

/// The member changes a view has seen.
#[derive(Debug)]
pub struct MembersSeen(u64);

impl MembersSeen {
    pub fn new() -> Self {
        Self(member_changes().latest)
    }

    /// The members changed since the last call.
    pub fn take(&mut self) -> Vec<(String, String)> {
        let changes = member_changes();
        let since = std::mem::replace(&mut self.0, changes.latest);
        if since == changes.latest {
            return Vec::new();
        }
        changes
            .by_member
            .iter()
            .filter(|(_, change)| **change > since)
            .map(|(member, _)| member.clone())
            .collect()
    }
}

/// The current revision of a topic, for a copy kept outside the views.
pub fn revision(topic: Topic) -> u64 {
    topic_revision(topic)
}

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

/// How many times the routed page changed.
static ROUTE_VISITS: AtomicU64 = AtomicU64::new(0);

/// The shell opened another page (it calls this right before drawing it).
pub fn route_changed() {
    ROUTE_VISITS.fetch_add(1, Ordering::AcqRel);
}

/// How many times the shell opened another page.
pub fn route_visits() -> u64 {
    ROUTE_VISITS.load(Ordering::Acquire)
}

/// Whether a routed page was opened again. The web loads a page's data each
/// time it is mounted; the native pages live as long as the window, so one
/// that shows data VRChat (or another program) can change asks this in
/// `render` and loads again.
#[derive(Debug)]
pub struct Visit {
    visit: Option<u64>,
    loaded: Instant,
    min_age: Duration,
}

impl Visit {
    /// `min_age`: how old the data must be to load again.
    pub fn new(min_age: Duration) -> Self {
        Self {
            visit: None,
            loaded: Instant::now(),
            min_age,
        }
    }

    /// [`Self::new`] for a page that loads when it is built, which is at
    /// startup: its first open can already find old data.
    pub fn preloaded(min_age: Duration) -> Self {
        Self {
            visit: Some(ROUTE_VISITS.load(Ordering::Acquire)),
            ..Self::new(min_age)
        }
    }

    /// Whether the page was left and opened again since the last call, with
    /// data at least `min_age` old. Call it from the routed page's `render`
    /// only (a page is not drawn while another one is open).
    pub fn reopened(&mut self) -> bool {
        self.reopened_at(ROUTE_VISITS.load(Ordering::Acquire), Instant::now())
    }

    fn reopened_at(&mut self, visit: u64, now: Instant) -> bool {
        let before = self.visit.replace(visit);
        if before.is_none() {
            // The first open: the page loads by itself.
            self.loaded = now;
            return false;
        }
        if before == Some(visit) || now.duration_since(self.loaded) < self.min_age {
            return false;
        }
        self.loaded = now;
        true
    }

    /// The page loaded its data for another reason.
    pub fn mark(&mut self) {
        self.loaded = Instant::now();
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
    fn a_page_reloads_when_opened_again_with_old_data() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let mut page = Visit::new(Duration::from_secs(30));
        assert!(!page.reopened_at(1, at(0)), "the first open");
        assert!(!page.reopened_at(1, at(100)), "still open");
        assert!(page.reopened_at(3, at(101)), "opened again");
        assert!(!page.reopened_at(3, at(102)));
        assert!(!page.reopened_at(5, at(110)), "still fresh");
        assert!(page.reopened_at(7, at(140)));

        let mut built_at_startup = Visit {
            visit: Some(0),
            loaded: start,
            min_age: Duration::from_secs(30),
        };
        assert!(built_at_startup.reopened_at(1, at(300)));
    }

    #[test]
    fn member_changes_are_told_once_and_by_member() {
        let mine = |mut list: Vec<(String, String)>| {
            // Other tests may note members too.
            list.retain(|(group, _)| group == "grp_revisions_test");
            list.sort();
            list.into_iter().map(|(_, user)| user).collect::<Vec<_>>()
        };
        note_members("grp_revisions_test", ["usr_before"]);
        let mut seen = MembersSeen::new();
        assert!(mine(seen.take()).is_empty());
        note_members("grp_revisions_test", ["usr_b", "usr_a"]);
        note_members("grp_revisions_test", ["usr_a"]);
        assert_eq!(mine(seen.take()), ["usr_a", "usr_b"]);
        assert!(mine(seen.take()).is_empty());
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
