//! `openGroupDialog`: the group dialog (`DialogHost` with
//! `GroupDialogContent`, `GroupDialogTabbedView`): the header rail
//! (`GroupDialogHeaderSection`, [`header`]), the tab strip
//! (`getGroupDialogTabs`), the Overview tab (`GroupDialogTabPanels`,
//! [`info_tab`]) and the JSON tab. The outward actions behind the header
//! (`useGroupDialogState`) live in [`actions`].
//!
//! It opens on the app's dialog stack ([`super::host`]), under the app's
//! alert dialogs and over the page.
//!
//! Tabs: Instances, Events, Posts, Members, Photos, Instance History and
//! Store each live in their own `*_tab.rs`. The editors the header and tabs
//! open are [`event_editor`] (over [`event_form`]), [`post_editor`] and
//! [`roles_dialog`] (over [`role_rules`]); the two editors share
//! [`gallery_field`]; the gallery editor behind the Photos tab is
//! [`gallery_editor`].
//!
//! The profile editor ([`profile_edit`], `GroupProfileEditDialog`) and the
//! banner and icon panel ([`profile_media`], `ProfileMediaPanel`) are the
//! header menu's. The moderation link closes the dialog and opens the group
//! moderation page; the page has no route parameter here, so it opens on
//! its own group picker. A seeded group (`seedData`) is [`open_seeded`].

mod actions;
mod event_editor;
mod event_form;
mod events_tab;
mod gallery_editor;
mod gallery_field;
mod header;
mod history_tab;
mod info_tab;
mod instances;
mod instances_tab;
mod limits;
mod members_tab;
mod photos_tab;
mod post_editor;
mod posts_tab;
mod profile_edit;
mod profile_media;
mod role_rules;
mod roles_dialog;
mod store_tab;

use std::collections::HashSet;
use std::future::Future;
use std::sync::Mutex;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, Subscription, Window};
use serde_json::Value;
use vrcx_0_application::social::VrchatGroupProfileInput;
use vrcx_0_contracts::browse_history::BrowseHistoryEntityKind;
use vrcx_0_contracts::game_log::GameLogPreviousInstanceGroupOutput;
use vrcx_0_native_kit::components::{icon, spinner};
use vrcx_0_native_kit::entity_dialog::{
    entity_dialog_scaffold, entity_dialog_tab_content, EntityDialogTabs,
    EntityDialogTwoColumnLayout, EntityRawJson,
};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::theme;

use crate::entity::hover_card::AppSession;
pub(super) use crate::entity::json::{response_json, s, strings};
use crate::revisions::{Seen, Topic};
use crate::session::Session;
/// The windowed tile grid and cache the user dialog's Mutual tab shares.
pub(crate) use members_tab::{cached, windowed_grid, windowed_rows};

/// The group dialog's id on the dialog stack. A newer `openGroupDialog`
/// replaces the open one (the web keeps a breadcrumb trail).
pub(super) const DIALOG_ID: &str = "group-dialog";

/// `lastGroupDialogTab`: the tab a new dialog opens on.
pub(crate) static LAST_TAB: Mutex<String> = Mutex::new(String::new());

/// `openGroupDialog({ groupId, title })`.
pub fn open(target: (String, String), window: &mut Window, cx: &mut App) {
    open_seeded(target, None, window, cx);
}

/// `openGroupDialog({ groupId, title, seedData })`: `seed` (a group record
/// at hand) shows while the remote one loads and stays when the refresh
/// fails.
pub fn open_seeded(
    (group_id, title): (String, String),
    seed: Option<Value>,
    window: &mut Window,
    cx: &mut App,
) {
    let id = group_id.trim().to_string();
    if id.is_empty() {
        return;
    }
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    // `openEntityDialog`: the same group again keeps the open dialog, raised
    // if covered.
    if super::host::is_open(DIALOG_ID, cx)
        && cx
            .try_global::<ActiveGroup>()
            .is_some_and(|active| active.0 == id)
    {
        super::host::raise(DIALOG_ID, window, cx);
        return;
    }
    let seed = seed.filter(Value::is_object);
    let active = id.clone();
    let history_title = if title.trim() == id {
        ""
    } else {
        title.as_str()
    };
    crate::browse_history::record(
        &session,
        BrowseHistoryEntityKind::Group,
        &id,
        history_title,
        history_image(seed.as_ref()),
        true,
        cx,
    );
    let view = cx.new(|cx| {
        let mut dialog = GroupDialog::new(id, title, session, cx);
        dialog.group = seed.clone();
        dialog.seed = seed;
        dialog
    });
    super::host::open(
        DIALOG_ID,
        view,
        super::host::DialogSpec::panel(
            super::host::entity_dialog_width,
            super::host::entity_dialog_height,
        ),
        window,
        cx,
    );
    cx.set_global(ActiveGroup(active));
}

/// The id of the group dialog opened last.
struct ActiveGroup(String);

impl gpui::Global for ActiveGroup {}

// ------------------------------------------------------------ Helpers

/// The group's image in the browse history.
fn history_image(group: Option<&Value>) -> &str {
    match s(group, "iconUrl") {
        "" => s(group, "bannerUrl"),
        icon => icon,
    }
}

pub(super) fn b(v: Option<&Value>, k: &str) -> bool {
    v.and_then(|v| v.get(k))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// A number or a numeric string, else 0 (`parseInteger`).
pub(super) fn num(v: Option<&Value>, k: &str) -> i64 {
    match v.and_then(|v| v.get(k)) {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
    .unwrap_or(0)
}

/// `groupProfileRepository.fetchGroupProfile({ groupId, includeRoles })`:
/// `appVrchatGroupGet`, already shaped by the host.
pub(super) async fn fetch_group(
    h: std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>,
    id: String,
) -> Result<Value, String> {
    let input = VrchatGroupProfileInput {
        group_id: id,
        include_roles: true,
    };
    let response = h.groups().get(input).await.map_err(|e| e.to_string())?;
    response_json(&response, "VRChat group request failed")
}

/// `normalizeProfileLanguageRows`: the language keys of `$languages` then
/// `languages`, strings or objects, without repeats.
pub(super) fn language_keys(group: &Value) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for field in ["$languages", "languages"] {
        let Some(entries) = group.get(field).and_then(Value::as_array) else {
            continue;
        };
        for entry in entries {
            let raw = match entry {
                Value::String(text) => text.as_str(),
                Value::Object(_) => ["key", "id", "value", "label", "name"]
                    .into_iter()
                    .map(|k| s(Some(entry), k))
                    .find(|v| !v.is_empty())
                    .unwrap_or(""),
                _ => "",
            };
            let key = raw.trim().to_lowercase();
            let key = key.strip_prefix("language_").unwrap_or(&key).to_string();
            if !key.is_empty() && !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys
}

/// `groupValueLabel`: `dialog.group.values.<kind>.<value>`, else the value.
pub(super) fn value_label(kind: &str, value: &str, cx: &App) -> String {
    if value.is_empty() {
        return String::new();
    }
    let key = format!("dialog.group.values.{kind}.{value}");
    let label = t(&key, cx).to_string();
    if label == key {
        value.to_string()
    } else {
        label
    }
}

// ------------------------------------------------------------ State

/// `loadStatus`.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Load {
    Running,
    Ready,
    Error,
}

/// A saved group collection (`SavedGroupFavoritesSnapshot.collections`).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Collection {
    pub id: String,
    pub name: String,
    pub group_ids: Vec<String>,
}

/// `buildGroupDialogViewState` and the permissions `GroupDialogTabbedView`
/// derives from the group.
pub(super) struct View {
    pub member_status: String,
    pub is_member: bool,
    pub is_owner: bool,
    pub can_join: bool,
    pub can_leave: bool,
    pub can_delete: bool,
    pub is_blocked: bool,
    pub is_representing: bool,
    pub is_subscribed: bool,
    pub member_visibility: String,
    pub join_state: String,
    pub owner_display_name: String,
    pub can_manage_posts: bool,
    pub can_invite: bool,
    pub can_manage_calendar: bool,
    pub can_manage_roles: bool,
    pub can_moderate: bool,
    pub can_edit_profile: bool,
    pub can_set_visibility: bool,
}

/// `GROUP_JOIN_STATES`.
fn is_join_state(value: &str) -> bool {
    matches!(value, "open" | "request" | "invite" | "closed")
}

/// `GROUP_MODERATION_TAB_PERMISSIONS`, every permission once.
const MODERATION_PERMISSIONS: [&str; 6] = [
    "group-members-manage",
    "group-members-remove",
    "group-bans-manage",
    "group-roles-assign",
    "group-invites-manage",
    "group-audit-view",
];

/// Runs `f` on the backend, then `done` on the dialog `D` (if it is still
/// open). Shared by the group and world dialogs' `run`.
pub(crate) fn run_on_backend<D, T, F, Fut>(
    session: &Entity<Session>,
    cx: &mut Context<D>,
    f: F,
    done: impl FnOnce(&mut D, T, &mut Context<D>) + 'static,
) where
    D: 'static,
    T: Send + 'static,
    F: FnOnce(std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>) -> Fut
        + Send
        + 'static,
    Fut: Future<Output = T> + Send + 'static,
{
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    cx.spawn(async move |this, cx| {
        let Some(out) = backend.call_async(f).await else {
            return;
        };
        let _ = this.update(cx, |d, cx| done(d, out, cx));
    })
    .detach();
}

/// `GroupDialogContent`'s state (`useGroupDialogState`).
pub struct GroupDialog {
    pub(super) session: Entity<Session>,
    pub(super) group_id: String,
    pub(super) title: String,
    pub(super) group: Option<Value>,
    /// `seedData`: what the dialog falls back to when the remote read fails.
    seed: Option<Value>,
    pub(super) load: Load,
    pub(super) detail: String,
    pub(super) tab: String,
    /// `actionStatus`: `idle` or the running action.
    pub(super) action_status: String,
    pub(super) previous: Vec<GameLogPreviousInstanceGroupOutput>,
    /// Visit records deleted or imported (`previous`).
    game_log_seen: Seen,
    /// The group or your place in it changed on another screen.
    pub(super) groups_seen: Seen,
    /// The saved collections changed on another screen.
    pub(super) saved_seen: Seen,
    /// Images were uploaded or deleted (the banner and icon panel).
    gallery_seen: Seen,
    /// Bumped by each profile read and by each newer record, so an older
    /// reply is dropped.
    pub(super) group_request: u64,
    /// `useGroupOwnerProfile`: the owner's display name, when fetched.
    pub(super) owner_profile_name: String,
    pub(super) saved: Vec<Collection>,
    pub(super) saved_busy: bool,
    /// `ExpandableText`'s expanded sections.
    pub(super) expanded: HashSet<&'static str>,
    members: members_tab::MembersState,
    posts: posts_tab::PostsState,
    events: events_tab::EventsState,
    photos: photos_tab::PhotosState,
    history: history_tab::HistoryState,
    store: store_tab::StoreState,
    instances: instances_tab::InstancesState,
    /// Bumped on every session change, for what is derived from it.
    session_epoch: u64,
    /// `profileMediaOpen`: the banner and icon panel, while it is shown.
    media: Option<profile_media::MediaState>,
    _session: Subscription,
}

impl GroupDialog {
    fn new(
        group_id: String,
        title: String,
        session: Entity<Session>,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cx.observe(&session, |d, _, cx| {
            d.session_epoch += 1;
            cx.notify();
        });
        let tab = LAST_TAB
            .lock()
            .map(|t| t.clone())
            .ok()
            .filter(|last| !last.is_empty())
            .unwrap_or_else(|| "overview".to_string());
        let mut this = Self {
            session,
            group_id,
            title: title.trim().to_string(),
            group: None,
            seed: None,
            load: Load::Running,
            detail: String::new(),
            tab,
            action_status: "idle".into(),
            previous: Vec::new(),
            game_log_seen: Seen::new(Topic::GameLog),
            groups_seen: Seen::new(Topic::Groups),
            saved_seen: Seen::new(Topic::SavedGroups),
            gallery_seen: Seen::new(Topic::Gallery),
            group_request: 0,
            owner_profile_name: String::new(),
            saved: Vec::new(),
            saved_busy: false,
            expanded: HashSet::new(),
            members: Default::default(),
            posts: Default::default(),
            events: Default::default(),
            photos: Default::default(),
            history: Default::default(),
            store: Default::default(),
            instances: Default::default(),
            session_epoch: 0,
            media: None,
            _session: sub,
        };
        this.load_all(cx);
        this
    }

    pub(super) fn busy(&self) -> bool {
        self.action_status != "idle"
    }

    pub(super) fn current_user_id(&self, cx: &App) -> String {
        self.session.read(cx).user_id.to_string()
    }

    /// Runs `f` on the backend, then `done` here (if the dialog is still
    /// open).
    pub(super) fn run<T, F, Fut>(
        &self,
        cx: &mut Context<Self>,
        f: F,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) where
        T: Send + 'static,
        F: FnOnce(std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>) -> Fut
            + Send
            + 'static,
        Fut: Future<Output = T> + Send + 'static,
    {
        run_on_backend(&self.session, cx, f, done);
    }

    /// The first load: `useGroupDialogState`'s profile and previous
    /// instances effects, plus the saved collections.
    fn load_all(&mut self, cx: &mut Context<Self>) {
        self.load_group(cx);
        self.load_previous(cx);
        actions::load_saved(self, cx);
        // The Overview's announcement is the latest post.
        self.reload_posts(cx);
    }

    /// A change made here succeeded: the other screens read it again, and
    /// this dialog loads what it needs itself.
    pub(super) fn announce(&mut self, cx: &mut Context<Self>) {
        crate::revisions::bump(Topic::Groups, cx);
        self.groups_seen.mark();
    }

    /// Reads the tabs already loaded again, keeping what they show.
    pub(super) fn reload_tabs(&mut self, cx: &mut Context<Self>) {
        self.reload_loaded_posts(cx);
        self.reload_loaded_events(cx);
        members_tab::reload_loaded(self, cx);
        self.reload_loaded_photos(cx);
    }

    /// Like [`Self::run`] for a change: `done` runs even if the dialog was
    /// closed meanwhile, so the change is still announced.
    pub(super) fn run_change<T, F, Fut>(
        &self,
        cx: &mut Context<Self>,
        f: F,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) where
        T: Send + 'static,
        F: FnOnce(std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>) -> Fut
            + Send
            + 'static,
        Fut: Future<Output = T> + Send + 'static,
    {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let this = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(out) = backend.call_async(f).await else {
                return;
            };
            cx.update(|cx| this.update(cx, |d, cx| done(d, out, cx)));
        })
        .detach();
    }

    /// `gameLogRepository.getPreviousInstancesByGroupId`.
    fn load_previous(&mut self, cx: &mut Context<Self>) {
        let id = self.group_id.clone();
        self.run(
            cx,
            move |h| async move {
                h.local_data()
                    .previous_instances_by_group_id(id)
                    .unwrap_or_default()
            },
            |d, rows, cx| {
                if let Some(view) = &d.history.view {
                    view.update(cx, |view, cx| view.set_visits(rows.clone(), cx));
                }
                d.previous = rows;
                cx.notify();
            },
        );
    }

    /// A failed refresh with a seed: the seed stays, with the reason.
    fn keep_seed(&mut self, error: String, cx: &mut Context<Self>) {
        self.group = self.seed.clone();
        self.load = Load::Ready;
        self.detail = if error.trim().is_empty() {
            t(
                "dialog.group.error.failed_to_refresh_the_remote_group_snapshot",
                cx,
            )
            .to_string()
        } else {
            error
        };
        self.after_group(cx);
    }

    /// `groupProfileRepository.getGroupProfile({ groupId, dialog: true })`.
    fn load_group(&mut self, cx: &mut Context<Self>) {
        let id = self.group_id.clone();
        let wanted = id.clone();
        self.group_request += 1;
        let request = self.group_request;
        self.run(
            cx,
            move |h| fetch_group(h, id),
            move |d, result: Result<Value, String>, cx| {
                if d.group_id != wanted || d.group_request != request {
                    return;
                }
                // A failed refresh keeps the record shown.
                let shown = d.load == Load::Ready && d.group.is_some();
                match result {
                    Ok(group) if group.is_object() => {
                        d.group = Some(group);
                        d.load = Load::Ready;
                        d.detail.clear();
                        members_tab::reload_after_role_change(d, cx);
                        d.after_group(cx);
                    }
                    _ if shown => members_tab::reload_after_role_change(d, cx),
                    Ok(_) if d.seed.is_none() => d.load = Load::Error,
                    Ok(_) => d.keep_seed(String::new(), cx),
                    Err(e) if d.seed.is_some() => d.keep_seed(e, cx),
                    Err(e) => {
                        d.load = Load::Error;
                        d.detail = if e.trim().is_empty() {
                            t("dialog.group.error.failed_to_load_the_group_profile", cx).to_string()
                        } else {
                            e
                        };
                    }
                }
                cx.notify();
            },
        );
    }

    /// `useGroupOwnerProfile`: the owner's profile, only when neither the
    /// group nor the friends roster names the owner.
    pub(super) fn after_group(&mut self, cx: &mut Context<Self>) {
        self.note_group(cx);
        members_tab::sync_staff(self, cx);
        let group = self.group.as_ref();
        let owner_id = s(group, "ownerId").to_string();
        let known = !s(group, "ownerDisplayName").is_empty()
            || self
                .session
                .read(cx)
                .roster
                .friends
                .get(&owner_id)
                .is_some_and(|f| !f.display_name.is_empty());
        if owner_id.is_empty() || known {
            return;
        }
        let wanted = owner_id.clone();
        self.run(
            cx,
            move |h| async move {
                let response = h
                    .get_user_via_cache(owner_id, false, true, Some(false))
                    .await
                    .ok()?;
                let json = serde_json::from_str::<Value>(&response.data).ok()?;
                ["displayName", "username", "name"]
                    .into_iter()
                    .map(|k| s(Some(&json), k).to_string())
                    .find(|v| !v.is_empty())
            },
            move |d, name, cx| {
                if s(d.group.as_ref(), "ownerId") == wanted {
                    d.owner_profile_name = name.unwrap_or_default();
                    cx.notify();
                }
            },
        );
    }

    /// A group profile arrived: its name replaces the cached one (a rename),
    /// and the browse history takes its name and image.
    pub(super) fn note_group(&self, cx: &mut Context<Self>) {
        let group = self.group.as_ref();
        let name = s(group, "name");
        if s(group, "id").is_empty() || name.is_empty() {
            return;
        }
        let names = self.session.read(cx).names.clone();
        names.set_group(&self.group_id, name, cx);
        crate::browse_history::record(
            &self.session,
            BrowseHistoryEntityKind::Group,
            &self.group_id,
            name,
            history_image(group),
            false,
            cx,
        );
    }

    /// `buildGroupDialogViewState` plus the permission flags of
    /// `GroupDialogTabbedView`.
    pub(super) fn view(&self, cx: &App) -> View {
        let group = self.group.as_ref();
        let my_member = group.and_then(|g| g.get("myMember"));
        let current = self.current_user_id(cx);
        let member_status = {
            let own = s(my_member, "membershipStatus");
            if own.is_empty() {
                s(group, "membershipStatus")
            } else {
                own
            }
            .to_lowercase()
        };
        let is_member = member_status == "member";
        let owner_id = s(group, "ownerId");
        let is_owner = !current.is_empty() && owner_id == current;
        let join_state = s(group, "joinState").to_lowercase();
        let visibility = s(my_member, "visibility");
        let owner_display_name = {
            let nested = s(
                group.and_then(|g| g.get("owner")).filter(|o| o.is_object()),
                "displayName",
            );
            let session = self.session.read(cx);
            let friend = session
                .roster
                .friends
                .get(owner_id)
                .map_or("", |f| f.display_name.as_str());
            crate::entity::json::first_text([
                s(group, "ownerDisplayName"),
                s(group, "ownerName"),
                nested,
                &self.owner_profile_name,
                friend,
                owner_id,
            ])
        };
        let member_count = num(group, "memberCount");
        let has =
            |permission: &str| crate::entity::instance::has_group_permission(group, permission);
        let manage_data = has("group-data-manage");
        View {
            can_join: !is_member
                && member_status != "requested"
                && member_status != "userblocked"
                && (join_state == "open" || join_state == "request" || member_status == "invited"),
            can_leave: is_member && !is_owner,
            can_delete: is_member && is_owner && member_count <= 1,
            is_blocked: member_status == "userblocked",
            is_representing: b(my_member, "isRepresenting"),
            is_subscribed: b(my_member, "isSubscribedToAnnouncements"),
            member_visibility: if visibility.is_empty() {
                "visible".to_string()
            } else {
                visibility.to_string()
            },
            can_manage_posts: is_owner || has("group-announcement-manage"),
            can_invite: is_owner || has("group-invites-manage"),
            can_manage_calendar: is_owner || has("group-calendar-manage"),
            can_manage_roles: has("group-roles-manage") || has("group-default-role-manage"),
            can_moderate: MODERATION_PERMISSIONS.iter().any(|p| has(p)),
            can_edit_profile: is_join_state(&join_state) && (is_owner || manage_data),
            can_set_visibility: s(group, "privacy") == "default",
            member_status,
            is_member,
            is_owner,
            join_state,
            owner_display_name,
        }
    }

    pub(super) fn set_tab(&mut self, tab: &str, cx: &mut Context<Self>) {
        let tab = resolve_tab(&self.tabs(cx), tab, "overview");
        // Opening a tab that failed to load tries it again.
        self.retry_failed_tab(&tab);
        if let Ok(mut last) = LAST_TAB.lock() {
            *last = tab.clone();
        }
        self.tab = tab;
        cx.notify();
    }

    fn retry_failed_tab(&mut self, tab: &str) {
        match tab {
            "posts" => self.retry_posts(),
            "events" => self.retry_events(),
            "store" => self.retry_store(),
            _ => {}
        }
    }

    /// `getGroupDialogTabs`: value, label key (the Instances tab needs the
    /// active group instances, which this dialog does not load).
    fn tabs(&self, cx: &App) -> Vec<(&'static str, &'static str)> {
        let mut tabs = vec![("overview", "dialog.group.overview.header")];
        if self.active_instance_count(cx) > 0 {
            tabs.push(("instances", "dialog.group.info.instances"));
        }
        tabs.extend([
            ("events", "dialog.group.events.header"),
            ("posts", "dialog.group.posts.header"),
            ("members", "dialog.group.members.header"),
            ("photos", "dialog.group.gallery.header"),
            ("instance-history", "dialog.previous_instances.header"),
        ]);
        if !s(self.group.as_ref(), "storeId").is_empty() {
            tabs.push(("store", "economy.store_header"));
        }
        tabs.push(("json", "dialog.group.json.header"));
        tabs
    }

    fn tab_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        match self.tab.as_str() {
            "overview" => info_tab::info_tab(self, &this, window, cx),
            "instances" => instances_tab::instances_tab(self, &this, window, cx),
            "members" => members_tab::members_tab(self, &this, window, cx),
            "posts" => posts_tab::posts_tab(self, &this, window, cx),
            "events" => events_tab::events_tab(self, &this, window, cx),
            "photos" => photos_tab::photos_tab(self, &this, window, cx),
            "instance-history" => history_tab::history_tab(self, &this, window, cx),
            "store" => store_tab::store_tab(self, &this, window, cx),
            "json" => entity_dialog_tab_content("group-dialog-json", window, cx)
                .child(EntityRawJson::new(
                    "group-dialog-raw-json",
                    crate::entity::json::format_json_vars(
                        &self.group.clone().unwrap_or(Value::Null),
                    ),
                ))
                .into_any_element(),
            // `set_tab` only keeps the tabs `tabs` lists; anything else is the
            // overview.
            _ => info_tab::info_tab(self, &this, window, cx),
        }
    }

    /// `GroupDialogEmptyState`, or the dialog.
    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        if self.group.is_none() {
            let content = if self.load == Load::Running {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(spinner("group-dialog-loading", cx))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(p.get("foreground"))
                            .child(t("dialog.group.loading.loading_group_profile", cx)),
                    )
                    .child(t(
                        "dialog.group.loading.fetching_the_current_vrchat_group_snapshot_for_this_dialog",
                        cx,
                    ))
                    .into_any_element()
            } else {
                let detail = if self.detail.is_empty() {
                    t(
                        "dialog.group.description.group_snapshot_unavailable_description",
                        cx,
                    )
                    .to_string()
                } else {
                    self.detail.clone()
                };
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .child(icon("users-round", 24., p.get("muted-foreground")))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(p.get("foreground"))
                            .child(t("dialog.group.error.group_profile_unavailable", cx)),
                    )
                    .child(detail)
                    .into_any_element()
            };
            return div()
                .flex()
                .flex_1()
                .min_h(px(240.))
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(p.get("muted-foreground"))
                .child(content)
                .into_any_element();
        }
        let this = cx.entity();
        if self.tab == "instances" && self.active_instance_count(cx) == 0 {
            self.tab = "overview".into();
        }
        // A remembered tab this group does not have. `LAST_TAB` is kept for
        // the next one that does.
        if self.load == Load::Ready {
            self.tab = resolve_tab(&self.tabs(cx), &self.tab, "overview");
        }
        let rail = header::header(self, &this, window, cx);
        let mut tabs = EntityDialogTabs::new("group-dialog-tabs", self.tab.clone()).on_change({
            let this = this.clone();
            move |value, _, cx| {
                this.update(cx, |d, cx| d.set_tab(value.as_ref(), cx));
            }
        });
        for (value, key) in self.tabs(cx) {
            tabs = tabs.tab(value, t(key, cx));
        }
        // `canEditProfile && profileMediaOpen` shows the media panel in
        // place of the tab panels.
        let content: AnyElement = if self.media.is_some() && self.view(cx).can_edit_profile {
            profile_media::media_panel(self, &this, window, cx)
        } else {
            let panel = self.tab_panel(window, cx);
            tabs.child(panel).into_any_element()
        };
        entity_dialog_scaffold()
            .gap(px(12.))
            .child(
                EntityDialogTwoColumnLayout::new("group-dialog-layout", rail, content)
                    .rail_width(304.)
                    .rail_max_height(0.5),
            )
            .into_any_element()
    }
}

/// `resolveGroupDialogTab` / `resolveWorldDialogTab`: `preferred` if the
/// strip lists it, else `fallback`.
pub(crate) fn resolve_tab(tabs: &[(&str, &str)], preferred: &str, fallback: &str) -> String {
    if tabs.iter().any(|(v, _)| *v == preferred) {
        preferred.to_string()
    } else {
        fallback.to_string()
    }
}

impl Render for GroupDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.game_log_seen.changed() {
            self.load_previous(cx);
        }
        if self.saved_seen.changed() {
            actions::load_saved(self, cx);
        }
        if self.gallery_seen.changed() {
            self.reload_media(cx);
        }
        if self.groups_seen.changed() {
            self.load_group(cx);
            self.reload_tabs(cx);
        }
        self.body(window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_tab_the_strip_lacks_falls_back() {
        let tabs = [("overview", ""), ("store", "")];
        assert_eq!(resolve_tab(&tabs, "store", "overview"), "store");
        assert_eq!(resolve_tab(&tabs[..1], "store", "overview"), "overview");
    }

    #[test]
    fn language_keys_dedupe_and_strip_prefix() {
        let group = json!({ "languages": ["language_eng", "JPN", {"key": "eng"}, ""] });
        assert_eq!(language_keys(&group), vec!["eng", "jpn"]);
    }

    #[test]
    fn counts_parse_numbers_and_strings() {
        let group = json!({ "a": 5, "b": "7", "c": "x" });
        assert_eq!(num(Some(&group), "a"), 5);
        assert_eq!(num(Some(&group), "b"), 7);
        assert_eq!(num(Some(&group), "c"), 0);
    }
}
