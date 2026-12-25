//! `FavoriteActionMenu` (`components/favorites/FavoriteActionMenu.tsx`):
//! the star menu the user, world and avatar dialogs share. It lists the
//! VRChat favourite groups and the local favourite groups with the entity's
//! current membership, and adds, moves or removes it.
//!
//! One [`FavoriteMenu`] per dialog: create it with [`FavoriteMenu::new`],
//! point it at the open entity with [`FavoriteMenu::set_target`], and either
//! draw it (it renders the trigger as `FavoriteActionMenu`,
//! `FavoriteBadgeMenu` or the icon-only button) or put
//! [`FavoriteMenu::sub_entry`] into another menu (`FavoriteActionSub`).
//!
//! The store behind it ([`FavoriteStore`], the web's `favoriteStore`) is one
//! shared entity: the remote groups and records come from the runtime's
//! favourites baseline (read once, then patched by this menu's own changes,
//! as the web patches from the favourite events), and the local groups from
//! the local database (re-read after every local change, as
//! `useLocalWorldFavorites` does).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{div, prelude::*, App, Context, ElementId, Entity, Global, SharedString, Window};
use serde_json::{json, Map, Value};
use vrcx_0_application::favorites::{FavoriteRemoteAddInput, FavoriteRemoteDeleteInput};
use vrcx_0_contracts::VrchatFavoriteType;
use vrcx_0_core::FavoriteEntityKind;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::{DropdownMenu, MenuEntry, MenuItem, SubMenu};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use super::actions::EntityActions;
use super::compare::normalize_entity_id as norm;
use super::format::number_or_zero as number;
use super::hover_card::AppSession;
use super::modal::{prompt, Prompt};
use crate::entity::json::response_json;
use crate::session::Session;

type Host = Arc<DesktopRuntimeHostState>;

/// `DEFAULT_LOCAL_GROUP_NAME`.
const DEFAULT_LOCAL_GROUP_NAME: &str = "Favorites";
/// `unwrapVrchatFavoriteResponse`'s fallback message.
const REQUEST_FAILED: &str = "VRChat favorite request failed";

/// `FavoriteKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FavoriteKind {
    Friend,
    Avatar,
    World,
}

impl FavoriteKind {
    fn index(self) -> usize {
        match self {
            Self::Friend => 0,
            Self::Avatar => 1,
            Self::World => 2,
        }
    }

    fn entity_kind(self) -> FavoriteEntityKind {
        match self {
            Self::Friend => FavoriteEntityKind::Friend,
            Self::Avatar => FavoriteEntityKind::Avatar,
            Self::World => FavoriteEntityKind::World,
        }
    }

    /// The baseline's group list for this kind (`resolveGroups`).
    fn groups_key(self) -> &'static str {
        match self {
            Self::Friend => "favoriteFriendGroups",
            Self::Avatar => "favoriteAvatarGroups",
            Self::World => "favoriteWorldGroups",
        }
    }
}

/// How the menu's trigger looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FavoriteMenuStyle {
    /// `FavoriteActionMenu`: the labelled button.
    Button,
    /// `FavoriteActionMenu iconOnly`.
    IconButton,
    /// `FavoriteBadgeMenu`: shown only while favourited.
    Badge,
}

// ---------------------------------------------------------------- Helpers

fn field(value: &Value, key: &str) -> String {
    value.get(key).map(norm).unwrap_or_default()
}

/// `formatGroupLabel`.
fn format_group_label(group: &Value) -> String {
    let count = number(group.get("count")) as i64;
    let capacity = number(group.get("capacity")) as i64;
    let suffix = if capacity > 0 {
        format!(" ({count}/{capacity})")
    } else if count != 0 {
        format!(" ({count})")
    } else {
        String::new()
    };
    let name = ["displayName", "name", "key"]
        .iter()
        .map(|k| field(group, k))
        .find(|v| !v.is_empty())
        .unwrap_or_default();
    format!("{name}{suffix}")
}

/// `resolveFavoriteAddType`.
fn favorite_add_type(group: &Value, fallback: FavoriteKind) -> VrchatFavoriteType {
    match group.get("type").and_then(Value::as_str) {
        Some("friend") => VrchatFavoriteType::Friend,
        Some("avatar") => VrchatFavoriteType::Avatar,
        Some("world") => VrchatFavoriteType::World,
        Some("vrcPlusWorld") => VrchatFavoriteType::VrcPlusWorld,
        _ => match fallback {
            FavoriteKind::Friend => VrchatFavoriteType::Friend,
            FavoriteKind::Avatar => VrchatFavoriteType::Avatar,
            FavoriteKind::World => VrchatFavoriteType::World,
        },
    }
}

/// `remoteFavoriteTag`.
fn remote_tag(record: &Value) -> String {
    record
        .get("tags")
        .and_then(Value::as_array)
        .and_then(|tags| tags.first())
        .map(norm)
        .unwrap_or_default()
}

/// `resolveRemoteFavoriteGroup`: the index of the record's group.
fn resolve_remote_group(record: &Value, groups: &[Value]) -> Option<usize> {
    let ty = field(record, "type");
    let tag = remote_tag(record);
    let mut candidates: HashSet<String> = HashSet::new();
    candidates.insert(field(record, "$groupKey"));
    if tag.contains(':') {
        candidates.insert(tag.clone());
    }
    if !ty.is_empty() && !tag.is_empty() {
        candidates.insert(format!("{ty}:{tag}"));
    }
    candidates.remove("");
    groups
        .iter()
        .position(|g| candidates.contains(&field(g, "key")))
}

/// `toast.add({ type, title, description })`.
fn toast(kind: ToastKind, title: impl Into<SharedString>, description: Option<&str>, cx: &mut App) {
    if let Some(toaster) = cx
        .try_global::<EntityActions>()
        .and_then(|a| a.toaster.clone())
    {
        let title = title.into();
        toaster.update(cx, |t, cx| {
            t.add(kind, title, description, cx);
        });
    }
}

/// `error.message`, else the translated fallback.
fn error_title(message: &str, fallback_key: &str, cx: &App) -> SharedString {
    if message.trim().is_empty() {
        t(fallback_key, cx)
    } else {
        message.to_string().into()
    }
}

// ---------------------------------------------------------------- Store

/// One kind's local favourite groups and their members
/// (`LocalWorldFavoritesSnapshot`).
#[derive(Clone, Default)]
struct LocalSet {
    groups: Vec<(i64, String)>,
    /// Group id to member ids.
    members: HashMap<i64, Vec<String>>,
    ready: bool,
}

impl LocalSet {
    /// `hasLocalFavorite`.
    fn has(&self, group_id: i64, entity_id: &str) -> bool {
        self.members
            .get(&group_id)
            .is_some_and(|m| m.iter().any(|v| v == entity_id))
    }

    /// `localGroupLabel`.
    fn label(&self, group_id: i64, name: &str) -> String {
        format!(
            "{name} ({})",
            self.members.get(&group_id).map_or(0, Vec::len)
        )
    }
}

/// `loadLocalWorldFavoritesSnapshot` for any kind: the local database's
/// groups and rows as group members.
fn load_local(h: &DesktopRuntimeHostState, kind: FavoriteKind) -> Result<LocalSet, String> {
    let snapshot = h
        .local_data()
        .favorite_snapshot(kind.entity_kind())
        .map_err(|e| e.to_string())?;
    let mut members: HashMap<i64, Vec<String>> =
        snapshot.groups.iter().map(|g| (g.id, Vec::new())).collect();
    for row in &snapshot.favorites {
        let id = match kind {
            FavoriteKind::Friend => row.user_id.as_deref(),
            FavoriteKind::Avatar => row.avatar_id.as_deref(),
            FavoriteKind::World => row.world_id.as_deref(),
        }
        .unwrap_or("")
        .trim()
        .to_string();
        if let Some(ids) = members.get_mut(&row.group_id) {
            if !id.is_empty() && !ids.contains(&id) {
                ids.insert(0, id);
            }
        }
    }
    Ok(LocalSet {
        groups: snapshot
            .groups
            .iter()
            .map(|g| (g.id, g.name.clone()))
            .collect(),
        members,
        ready: true,
    })
}

/// `favoriteStore`: the remote favourites and the local groups per kind.
#[derive(Default)]
pub struct FavoriteStore {
    remote_loading: bool,
    remote_ready: bool,
    /// `Session::favorites_revision` the remote part was read at.
    revision: u64,
    /// `Session::favorites_revision` each kind's local groups were read at.
    local_revision: [u64; 3],
    /// `remoteFavoritesById`.
    remote: Map<String, Value>,
    /// `favoriteFriendGroups`, `favoriteAvatarGroups`, `favoriteWorldGroups`.
    groups: [Vec<Value>; 3],
    local: [LocalSet; 3],
}

struct StoreHandle(Entity<FavoriteStore>);
impl Global for StoreHandle {}

fn store(cx: &mut App) -> Entity<FavoriteStore> {
    if let Some(handle) = cx.try_global::<StoreHandle>() {
        return handle.0.clone();
    }
    let entity = cx.new(|_| FavoriteStore::default());
    cx.set_global(StoreHandle(entity.clone()));
    entity
}

impl FavoriteStore {
    /// `remoteFavoritesByObjectId[id]`.
    fn remote_favorite(&self, entity_id: &str) -> Option<&Value> {
        self.remote
            .values()
            .find(|r| field(r, "favoriteId") == entity_id)
    }

    /// `setFavoritesSnapshot`: the remote part of the baseline.
    fn apply_snapshot(&mut self, snapshot: &Value) {
        self.remote = snapshot
            .get("remoteFavoritesById")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for kind in [
            FavoriteKind::Friend,
            FavoriteKind::Avatar,
            FavoriteKind::World,
        ] {
            self.groups[kind.index()] = snapshot
                .get(kind.groups_key())
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
        }
        self.remote_ready = true;
    }

    /// `recomputeGroupCounts`.
    fn recompute_counts(&mut self) {
        let mut counts: HashMap<String, i64> = HashMap::new();
        for record in self.remote.values() {
            let key = field(record, "$groupKey");
            if !key.is_empty() {
                *counts.entry(key).or_default() += 1;
            }
        }
        for groups in &mut self.groups {
            for group in groups.iter_mut() {
                let count = counts.get(&field(group, "key")).copied().unwrap_or(0);
                if let Some(o) = group.as_object_mut() {
                    o.insert("count".into(), json!(count));
                }
            }
        }
    }

    /// `removeRemoteFavorite`.
    fn remove_remote(&mut self, object_id: &str) {
        let Some(record_id) = self
            .remote_favorite(object_id)
            .map(|r| field(r, "id"))
            .filter(|id| !id.is_empty())
        else {
            return;
        };
        self.remote.remove(&record_id);
        self.recompute_counts();
    }

    /// `addRemoteFavorite`.
    fn add_remote(&mut self, json: &Value) {
        let mut record = json.as_object().cloned().unwrap_or_default();
        let id = record.get("id").map(norm).unwrap_or_default();
        let favorite_id = record.get("favoriteId").map(norm).unwrap_or_default();
        if id.is_empty() || favorite_id.is_empty() {
            return;
        }
        let tags: Vec<Value> = record
            .get("tags")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|v| json!(norm(v))).collect())
            .unwrap_or_default();
        let ty = record.get("type").map(norm).unwrap_or_default();
        let tag = tags.first().map(norm).unwrap_or_else(|| "undefined".into());
        record.insert("tags".into(), Value::Array(tags));
        record.insert("$groupKey".into(), json!(format!("{ty}:{tag}")));
        if let Some(previous) = self
            .remote_favorite(&favorite_id)
            .map(|r| field(r, "id"))
            .filter(|p| !p.is_empty() && *p != id)
        {
            self.remote.remove(&previous);
        }
        self.remote.insert(id, Value::Object(record));
        self.recompute_counts();
    }
}

/// Reads the favourites baseline (`authenticatedRuntimePhase
/// .favoritesBaseline.snapshot`), and again after each `favoritesChanged`
/// or new baseline (`Session::favorites_revision`): the session's patched
/// copy, else the runtime's cached one.
fn ensure_remote(store: &Entity<FavoriteStore>, cx: &mut App) {
    let Some(session) = session(cx) else {
        return;
    };
    let revision = session.read(cx).favorites_revision;
    {
        let s = store.read(cx);
        if s.remote_loading || (s.remote_ready && s.revision == revision) {
            return;
        }
    }
    if let Some(snapshot) = session.read(cx).favorites_snapshot() {
        store.update(cx, |s, cx| {
            s.apply_snapshot(&snapshot);
            s.revision = revision;
            cx.notify();
        });
        return;
    }
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    store.update(cx, |s, _| s.remote_loading = true);
    let store = store.clone();
    cx.spawn(async move |cx| {
        let snapshot = backend
            .call(|h| {
                serde_json::to_value(h.backend_runtime_combined_snapshot())
                    .ok()?
                    .pointer("/authenticatedRuntimePhase/favoritesBaseline/snapshot")
                    .cloned()
            })
            .await
            .flatten()
            .filter(Value::is_object);
        store.update(cx, |s, cx| {
            s.remote_loading = false;
            if let Some(snapshot) = snapshot {
                s.apply_snapshot(&snapshot);
                s.revision = revision;
            }
            cx.notify();
        });
    })
    .detach();
}

fn session(cx: &App) -> Option<Entity<Session>> {
    cx.try_global::<AppSession>().map(|s| s.0.clone())
}

/// `persistWorldDetails` / `persistAvatarDetails`: the entity into the
/// favourite cache (errors are only logged on the web).
async fn persist_details(h: &Host, kind: FavoriteKind, entity: &Option<Value>, entity_id: &str) {
    let (cache_kind, Some(entity)) = (
        match kind {
            FavoriteKind::World => "world",
            FavoriteKind::Avatar => "avatar",
            FavoriteKind::Friend => return,
        },
        entity.as_ref().filter(|e| e.is_object()),
    ) else {
        return;
    };
    let Ok(input) = serde_json::from_value(json!({
        "kind": cache_kind,
        "entity": entity,
        "fallbackEntityId": entity_id,
    })) else {
        return;
    };
    let _ = h.persist_favorite_cache_snapshot(input).await;
}

// ---------------------------------------------------------------- Menu

/// What `setRemoteFavoriteGroup` did.
enum RemoteOutcome {
    Removed,
    Added(Value),
    /// The move failed; `restored` is the put-back record.
    MoveFailed {
        message: String,
        restored: Option<Value>,
    },
    /// `removed`: the old favourite was already deleted.
    Failed {
        message: String,
        removed: bool,
    },
}

/// `useFavoriteMenu`'s state plus the trigger of one of the three menus.
pub struct FavoriteMenu {
    id: SharedString,
    style: FavoriteMenuStyle,
    kind: FavoriteKind,
    entity_id: String,
    entity: Option<Value>,
    label: String,
    local_only: bool,
    /// `actionStatus`: `None` is idle.
    action: Option<&'static str>,
    store: Entity<FavoriteStore>,
    /// `Session::favorites_revision` this menu last followed.
    followed_revision: u64,
}

impl FavoriteMenu {
    /// `kind`, `label` and `localOnly` are `FavoriteActionMenu`'s props; point
    /// it at an entity with [`Self::set_target`].
    pub fn new(
        id: impl Into<SharedString>,
        style: FavoriteMenuStyle,
        kind: FavoriteKind,
        label: impl Into<String>,
        local_only: bool,
        cx: &mut App,
    ) -> Entity<Self> {
        let store = store(cx);
        let menu = cx.new(|cx| {
            cx.observe(&store, |_, _, cx| cx.notify()).detach();
            // An open menu follows changes made on other screens.
            if let Some(session) = session(cx) {
                cx.observe(&session, |menu: &mut Self, _, cx| menu.follow_favorites(cx))
                    .detach();
            }
            Self {
                id: id.into(),
                style,
                kind,
                entity_id: String::new(),
                entity: None,
                label: label.into(),
                local_only,
                action: None,
                store: store.clone(),
                followed_revision: 0,
            }
        });
        ensure_remote(&store, cx);
        menu
    }

    /// `entityId` / `entity`: the open entity (a profile for the cache
    /// writes; `None` when not loaded yet).
    pub fn set_target(this: &Entity<Self>, entity_id: &str, entity: Option<Value>, cx: &mut App) {
        let entity_id = entity_id.trim().to_string();
        let changed = this.update(cx, |m, cx| {
            let changed = m.entity_id != entity_id;
            m.entity_id = entity_id.clone();
            m.entity = entity;
            cx.notify();
            changed
        });
        let (kind, store) = {
            let m = this.read(cx);
            (m.kind, m.store.clone())
        };
        ensure_remote(&store, cx);
        // Again after a favourites change elsewhere (a renamed local group).
        let revision = session(cx).map_or(0, |s| s.read(cx).favorites_revision);
        let stale = store.read(cx).local_revision[kind.index()] != revision;
        if !entity_id.is_empty() && (changed || stale) {
            store.update(cx, |s, _| s.local_revision[kind.index()] = revision);
            reload_local(&store, kind, cx);
        }
    }

    /// Reads both parts again after `favorites_revision` moved (the menus of
    /// one kind share the store, so only the first one reads).
    fn follow_favorites(&mut self, cx: &mut Context<Self>) {
        if self.entity_id.is_empty() {
            return;
        }
        let revision = session(cx).map_or(0, |s| s.read(cx).favorites_revision);
        if std::mem::replace(&mut self.followed_revision, revision) == revision {
            return;
        }
        let (kind, store) = (self.kind, self.store.clone());
        ensure_remote(&store, cx);
        if store.read(cx).local_revision[kind.index()] != revision {
            store.update(cx, |s, _| s.local_revision[kind.index()] = revision);
            reload_local(&store, kind, cx);
        }
    }

    /// `localOnly` (`!isFriend` in the user dialog).
    pub fn set_local_only(this: &Entity<Self>, local_only: bool, cx: &mut App) {
        this.update(cx, |m, cx| {
            if m.local_only != local_only {
                m.local_only = local_only;
                cx.notify();
            }
        });
    }

    fn busy(&self) -> bool {
        self.action.is_some()
    }

    fn remote_favorite<'a>(&self, store: &'a FavoriteStore) -> Option<&'a Value> {
        store.remote_favorite(&self.entity_id)
    }

    /// Whether it is in any local group.
    fn local_active(&self, store: &FavoriteStore) -> bool {
        let local = &store.local[self.kind.index()];
        local
            .groups
            .iter()
            .any(|(id, _)| local.has(*id, &self.entity_id))
    }

    /// `favorited`.
    pub fn favorited(&self, cx: &App) -> bool {
        let store = self.store.read(cx);
        self.remote_favorite(store).is_some() || self.local_active(store)
    }

    /// `triggerLabel`.
    fn trigger_label(&self, cx: &App) -> SharedString {
        if self.favorited(cx) {
            t("view.favorite.label.favorited", cx)
        } else if !self.label.is_empty() {
            self.label.clone().into()
        } else {
            t("view.favorite.label.favorite", cx)
        }
    }

    /// `favoriteGroupNames`.
    fn group_names(&self, cx: &App) -> Vec<String> {
        let store = self.store.read(cx);
        let mut names = Vec::new();
        if let Some(record) = self.remote_favorite(store) {
            let groups = &store.groups[self.kind.index()];
            if let Some(group) = resolve_remote_group(record, groups).map(|i| &groups[i]) {
                let name = field(group, "displayName");
                names.push(if name.is_empty() {
                    field(group, "name")
                } else {
                    name
                });
            }
        }
        let local = &store.local[self.kind.index()];
        names.extend(
            local
                .groups
                .iter()
                .filter(|(id, _)| local.has(*id, &self.entity_id))
                .map(|(_, name)| name.clone()),
        );
        names
    }

    /// The menu rows (`items`).
    fn entries(&self, this: &Entity<Self>, cx: &App) -> Vec<MenuEntry> {
        let store = self.store.read(cx);
        let groups = &store.groups[self.kind.index()];
        let local = &store.local[self.kind.index()];
        let remote = self.remote_favorite(store);
        let remote_group = remote.and_then(|r| resolve_remote_group(r, groups));
        let busy = self.busy();
        let mut entries: Vec<MenuEntry> = Vec::new();

        if !self.local_only || remote.is_some() {
            entries.push(MenuEntry::Label(t(
                "view.favorite.label.vrchat_favorites",
                cx,
            )));
            if let (Some(record), None) = (remote, remote_group) {
                let key = field(record, "$groupKey");
                let label = [key, remote_tag(record)]
                    .into_iter()
                    .find(|v| !v.is_empty())
                    .unwrap_or_else(|| "Current group".into());
                let this = this.clone();
                entries.push(
                    MenuItem::new(label)
                        .checked(true)
                        .keep_open()
                        .disabled(busy)
                        .on_select(move |_, cx| set_remote_group(&this, None, cx))
                        .into(),
                );
            }
            if !groups.is_empty() {
                for (index, group) in groups.iter().enumerate() {
                    let is_current = remote_group == Some(index);
                    let capacity = number(group.get("capacity"));
                    let is_full = capacity > 0. && number(group.get("count")) >= capacity;
                    let this = this.clone();
                    let group = group.clone();
                    entries.push(
                        MenuItem::new(format_group_label(&group))
                            .checked(is_current)
                            .keep_open()
                            .disabled((is_full && !is_current) || busy)
                            .on_select(move |_, cx| {
                                let next = (!is_current).then(|| group.clone());
                                set_remote_group(&this, next, cx)
                            })
                            .into(),
                    );
                }
            } else if remote.is_none() {
                entries.push(
                    MenuItem::new(t("view.favorite.empty.no_favorite_groups_loaded", cx))
                        .disabled(true)
                        .into(),
                );
            }
            entries.push(MenuEntry::Separator);
        }

        entries.push(MenuEntry::Label(if self.kind == FavoriteKind::Avatar {
            t("dialog.favorite.local_avatar_favorites", cx)
        } else {
            t("dialog.favorite.local_favorites", cx)
        }));
        if !local.groups.is_empty() {
            for (group_id, name) in &local.groups {
                let group_id = *group_id;
                let is_local = local.has(group_id, &self.entity_id);
                let this = this.clone();
                entries.push(
                    MenuItem::new(local.label(group_id, name))
                        .checked(is_local)
                        .keep_open()
                        .disabled(busy)
                        .on_select(move |_, cx| {
                            if is_local {
                                remove_local(&this, group_id, cx)
                            } else {
                                add_local(&this, group_id, cx)
                            }
                        })
                        .into(),
                );
            }
        } else if local.ready {
            let this = this.clone();
            entries.push(
                MenuItem::new(format!("{DEFAULT_LOCAL_GROUP_NAME} (0)"))
                    .checked(false)
                    .keep_open()
                    .disabled(busy)
                    .on_select(move |_, cx| {
                        create_local_group_with_entity(&this, DEFAULT_LOCAL_GROUP_NAME.into(), cx)
                    })
                    .into(),
            );
        } else {
            entries.push(
                MenuItem::new(t("view.favorite.empty.no_local_favorite_groups_loaded", cx))
                    .disabled(true)
                    .into(),
            );
        }
        entries.push(MenuEntry::Separator);
        {
            let this = this.clone();
            entries.push(
                MenuItem::new(t("view.favorite.worlds.new_group", cx))
                    .icon("plus")
                    .disabled(busy)
                    .on_select(move |window, cx| create_local_group_and_add(&this, window, cx))
                    .into(),
            );
        }
        entries
    }

    /// `FavoriteActionSub`: the "Favorite" row with the menu beside it. `None`
    /// without an entity id.
    pub fn sub_entry(this: &Entity<Self>, cx: &App) -> Option<MenuEntry> {
        let m = this.read(cx);
        if m.entity_id.is_empty() {
            return None;
        }
        let entries = m.entries(this, cx);
        Some(MenuEntry::Sub(
            SubMenu::new(m.trigger_label(cx), entries)
                .icon("star")
                .disabled(m.busy())
                .width(256.),
        ))
    }
}

impl gpui::Render for FavoriteMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let favorited = self.favorited(cx);
        if self.entity_id.is_empty() || (self.style == FavoriteMenuStyle::Badge && !favorited) {
            return div().into_any_element();
        }
        let remote_favorited = self.remote_favorite(self.store.read(cx)).is_some();
        let label = self.trigger_label(cx);
        let this = cx.entity();
        let entries = self.entries(&this, cx);
        let id: ElementId = self.id.clone().into();
        let trigger = match self.style {
            FavoriteMenuStyle::IconButton => Button::new((id.clone(), "trigger"), "")
                .size(ButtonSize::Icon)
                .geometry(36., 0., 6.)
                .variant(ButtonVariant::Outline)
                .icon("star")
                .title(label),
            FavoriteMenuStyle::Button => Button::new((id.clone(), "trigger"), label.clone())
                .size(ButtonSize::Sm)
                .variant(if remote_favorited {
                    ButtonVariant::Default
                } else {
                    ButtonVariant::Outline
                })
                .icon("star")
                .title(label),
            FavoriteMenuStyle::Badge => Button::new((id.clone(), "trigger"), label)
                .size(ButtonSize::Xs)
                .variant(ButtonVariant::Ghost)
                .icon("star")
                .title(self.group_names(cx).join(", ")),
        }
        .disabled(self.busy())
        .loading(self.busy());
        DropdownMenu::new(id, trigger)
            .width(256.)
            .entries(entries)
            .into_any_element()
    }
}

// ---------------------------------------------------------------- Actions

/// Re-reads the local groups of `kind` (`useLocalWorldFavorites.reload`).
fn reload_local(store: &Entity<FavoriteStore>, kind: FavoriteKind, cx: &mut App) {
    let Some(backend) = session(cx).and_then(|s| s.read(cx).backend.clone()) else {
        return;
    };
    let store = store.clone();
    cx.spawn(async move |cx| {
        let loaded = backend
            .call(move |h| load_local(h, kind))
            .await
            .and_then(Result::ok);
        store.update(cx, |s, cx| {
            s.local[kind.index()] = loaded.unwrap_or_default();
            cx.notify();
        });
    })
    .detach();
}

/// Sets `actionStatus` when idle.
fn begin(this: &Entity<FavoriteMenu>, status: &'static str, cx: &mut App) -> bool {
    this.update(cx, |m, cx| {
        if m.entity_id.is_empty() || m.busy() {
            return false;
        }
        m.action = Some(status);
        cx.notify();
        true
    })
}

fn end(this: &Entity<FavoriteMenu>, cx: &mut gpui::AsyncApp) {
    this.update(cx, |m, cx| {
        m.action = None;
        cx.notify();
    });
}

/// What the actions need from the menu.
struct Target {
    kind: FavoriteKind,
    entity_id: String,
    entity: Option<Value>,
    store: Entity<FavoriteStore>,
    backend: crate::backend::Backend,
}

fn target(this: &Entity<FavoriteMenu>, cx: &App) -> Option<Target> {
    let m = this.read(cx);
    let backend = session(cx)?.read(cx).backend.clone()?;
    Some(Target {
        kind: m.kind,
        entity_id: m.entity_id.clone(),
        entity: m.entity.clone(),
        store: m.store.clone(),
        backend,
    })
}

/// `setRemoteFavoriteGroup(group | null)`: delete the current favourite,
/// then add to `group`; a failed move puts it back.
fn set_remote_group(this: &Entity<FavoriteMenu>, group: Option<Value>, cx: &mut App) {
    let Some(target) = target(this, cx) else {
        return;
    };
    if !begin(this, "favorite", cx) {
        return;
    }
    let (remote, remote_group) = {
        let store = target.store.read(cx);
        let remote = store.remote_favorite(&target.entity_id).cloned();
        let groups = &store.groups[target.kind.index()];
        let remote_group = remote
            .as_ref()
            .and_then(|r| resolve_remote_group(r, groups))
            .map(|i| groups[i].clone());
        (remote, remote_group)
    };
    let adding = group.is_some();
    let Target {
        kind,
        entity_id,
        entity,
        store,
        backend,
    } = target;
    let this = this.clone();
    cx.spawn(async move |cx| {
        let id = entity_id.clone();
        let outcome = backend
            .call_async(move |h| async move {
                let add = |group: &Value| {
                    let h = h.clone();
                    let input = FavoriteRemoteAddInput {
                        kind: favorite_add_type(group, kind),
                        entity_id: id.clone(),
                        tags: field(group, "name"),
                    };
                    async move {
                        let response = h
                            .favorite_add_remote(input)
                            .await
                            .map_err(|e| e.to_string())?;
                        response_json(&response, REQUEST_FAILED)
                    }
                };
                if remote.is_some() {
                    let deleted = match h
                        .favorite_delete_remote(FavoriteRemoteDeleteInput {
                            object_id: id.clone(),
                        })
                        .await
                    {
                        Ok(response) => response_json(&response, REQUEST_FAILED).map(|_| ()),
                        Err(e) => Err(e.to_string()),
                    };
                    if let Err(message) = deleted {
                        return RemoteOutcome::Failed {
                            message,
                            removed: false,
                        };
                    }
                }
                let Some(group) = group else {
                    return RemoteOutcome::Removed;
                };
                match add(&group).await {
                    Ok(json) => {
                        persist_details(&h, kind, &entity, &id).await;
                        RemoteOutcome::Added(json)
                    }
                    Err(message) => {
                        let Some(previous) = remote_group.filter(|_| remote.is_some()) else {
                            return RemoteOutcome::Failed {
                                message,
                                removed: remote.is_some(),
                            };
                        };
                        RemoteOutcome::MoveFailed {
                            message,
                            restored: add(&previous).await.ok(),
                        }
                    }
                }
            })
            .await
            .unwrap_or(RemoteOutcome::Failed {
                message: "runtime stopped".into(),
                removed: false,
            });
        store.update(cx, |s, cx| {
            match &outcome {
                RemoteOutcome::Removed => s.remove_remote(&entity_id),
                RemoteOutcome::Added(json) => s.add_remote(json),
                RemoteOutcome::MoveFailed { restored, .. } => match restored {
                    Some(json) => s.add_remote(json),
                    None => s.remove_remote(&entity_id),
                },
                RemoteOutcome::Failed { removed, .. } => {
                    if *removed {
                        s.remove_remote(&entity_id);
                    }
                }
            }
            cx.notify();
        });
        cx.update(|cx| match outcome {
            RemoteOutcome::Added(_) => toast(
                ToastKind::Success,
                t("view.favorite.label.favorite_added", cx),
                None,
                cx,
            ),
            RemoteOutcome::Removed => toast(
                ToastKind::Success,
                t("view.favorite.success.favorite_removed", cx),
                None,
                cx,
            ),
            RemoteOutcome::MoveFailed { message, restored } => {
                let title = error_title(
                    &message,
                    "component.favorite_action_menu.toast.failed_to_add_favorite",
                    cx,
                );
                let description = t(
                    if restored.is_some() {
                        "component.favorite_action_menu.toast.move_failed_restored"
                    } else {
                        "component.favorite_action_menu.toast.move_failed_not_restored"
                    },
                    cx,
                );
                toast(ToastKind::Error, title, Some(&description), cx);
            }
            RemoteOutcome::Failed { message, .. } => {
                let key = if adding {
                    "component.favorite_action_menu.toast.failed_to_add_favorite"
                } else {
                    "component.favorite_action_menu.toast.failed_to_remove_favorite"
                };
                toast(ToastKind::Error, error_title(&message, key, cx), None, cx);
            }
        });
        end(&this, cx);
    })
    .detach();
}

/// Runs a local change on the backend, stores the re-read groups, toasts
/// `success_key` or the error, and goes idle.
fn run_local<F, Fut>(
    this: &Entity<FavoriteMenu>,
    work: F,
    success_key: &'static str,
    failure_key: &'static str,
    cx: &mut App,
) where
    F: FnOnce(Host, FavoriteKind, String, Option<Value>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<LocalSet, String>> + Send + 'static,
{
    let Some(target) = target(this, cx) else {
        return;
    };
    let Target {
        kind,
        entity_id,
        entity,
        store,
        backend,
    } = target;
    let this = this.clone();
    cx.spawn(async move |cx| {
        let result = backend
            .call_async(move |h| work(h, kind, entity_id, entity))
            .await
            .unwrap_or_else(|| Err("runtime stopped".into()));
        if let Ok(local) = &result {
            store.update(cx, |s, cx| {
                s.local[kind.index()] = local.clone();
                cx.notify();
            });
        }
        cx.update(|cx| match result {
            Ok(_) => toast(ToastKind::Success, t(success_key, cx), None, cx),
            Err(message) => toast(
                ToastKind::Error,
                error_title(&message, failure_key, cx),
                None,
                cx,
            ),
        });
        end(&this, cx);
    })
    .detach();
}

/// `addLocalFavoriteToGroup(groupId)`.
fn add_local(this: &Entity<FavoriteMenu>, group_id: i64, cx: &mut App) {
    if !begin(this, "local-favorite", cx) {
        return;
    }
    run_local(
        this,
        move |h, kind, id, entity| async move {
            persist_details(&h, kind, &entity, &id).await;
            h.local_data()
                .favorite_add_local(kind.entity_kind(), id, group_id)
                .map_err(|e| e.to_string())?;
            load_local(&h, kind)
        },
        "view.favorite.label.local_favorite_added",
        "component.favorite_action_menu.toast.failed_to_add_local_favorite",
        cx,
    );
}

/// `removeLocalFavoriteFromGroup(groupId)`.
fn remove_local(this: &Entity<FavoriteMenu>, group_id: i64, cx: &mut App) {
    if !begin(this, "local-favorite", cx) {
        return;
    }
    run_local(
        this,
        move |h, kind, id, _| async move {
            h.local_data()
                .favorite_remove_local(kind.entity_kind(), id, group_id)
                .map_err(|e| e.to_string())?;
            load_local(&h, kind)
        },
        "view.favorite.success.local_favorite_removed",
        "component.favorite_action_menu.toast.failed_to_remove_local_favorite",
        cx,
    );
}

/// `createLocalFavoriteGroupWithEntity(groupName)`: a new local group, then
/// the entity in it.
fn create_local_group_with_entity(this: &Entity<FavoriteMenu>, name: String, cx: &mut App) {
    if !begin(this, "local-favorite", cx) {
        return;
    }
    run_local(
        this,
        move |h, kind, id, entity| async move {
            persist_details(&h, kind, &entity, &id).await;
            let group = h
                .favorite_local_group_create(kind.entity_kind(), name)
                .map_err(|e| e.to_string())?;
            h.local_data()
                .favorite_add_local(kind.entity_kind(), id, group.id)
                .map_err(|e| e.to_string())?;
            load_local(&h, kind)
        },
        "view.favorite.label.local_favorite_added",
        "view.favorites.toast.failed_to_create_local_favorite_group",
        cx,
    );
}

/// `createLocalFavoriteGroupAndAdd()`: ask for the name first.
fn create_local_group_and_add(this: &Entity<FavoriteMenu>, window: &mut Window, cx: &mut App) {
    {
        let m = this.read(cx);
        if m.entity_id.is_empty() || m.busy() {
            return;
        }
    }
    let options = Prompt {
        title: t("view.favorite.worlds.new_group", cx).to_string(),
        description: t("view.favorites.modal.enter_the_new_local_group_name", cx).to_string(),
        input_value: String::new(),
        confirm_text: t("common.actions.confirm", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
    };
    let this = this.clone();
    prompt(
        options,
        move |value, _, cx| {
            // `pattern: /\S+/`.
            let Some(name) = value
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
            else {
                return;
            };
            let exists = {
                let m = this.read(cx);
                let store = m.store.read(cx);
                store.local[m.kind.index()]
                    .groups
                    .iter()
                    .any(|(_, n)| *n == name)
            };
            if exists {
                let text = t_with(
                    "view.favorites.dynamic.local_group_value_already_exists",
                    &[("value", name)],
                    cx,
                );
                return toast(ToastKind::Error, text, None, cx);
            }
            create_local_group_with_entity(&this, name, cx);
        },
        window,
        cx,
    );
}
