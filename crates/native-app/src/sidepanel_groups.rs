//! The side panel's Groups tab (`GroupsSidebar`,
//! `src/components/sidebar/GroupsSidebar.tsx`): the signed-in user's saved
//! group collections, then the other active group instances, each group a
//! collapsible header over its instances. Clicking a group or an instance
//! opens the group dialog; right click offers the launch modes and a self
//! invite.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription,
    Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, tab_stop_with, Ring};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::{EntityAvatar, EntityKind};
use vrcx_0_native_kit::overlay::{ContextMenu, MenuEntry, MenuItem};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::sidebar_list::{
    sidebar_collection_row, sidebar_message, sidebar_section_label, sidebar_skeleton,
    sidebar_spacer, SidebarList, SkeletonShape,
};
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};
use vrcx_0_native_kit::virtual_list::VirtualListState;

use crate::entity::actions;
use crate::entity::friend_actions::can_invite_self;
use crate::entity::user::image_url;
use crate::revisions::{Seen, Topic};
use crate::roster::{locale_compare, Place};
use crate::session::Session;
use crate::sidepanel::location_line;

/// A saved group collection (`SavedGroupFavoritesSnapshot.collections`).
#[derive(Clone, Debug, PartialEq)]
pub struct SavedCollection {
    pub id: String,
    pub name: String,
    pub group_ids: Vec<String>,
}

/// `GroupSidebarRow`.
#[derive(Clone, Debug, PartialEq)]
enum GRow {
    Section(String),
    Collection {
        name: String,
        count: usize,
    },
    Header {
        key: String,
        group_id: String,
        name: String,
        count: usize,
        collapsed: bool,
    },
    Instance {
        key: String,
        instance: Rc<Value>,
    },
    Message(String),
    Skeleton(usize),
    Footer,
}

impl GRow {
    fn key(&self) -> SharedString {
        match self {
            GRow::Section(title) => format!("section:{title}"),
            GRow::Collection { name, .. } => format!("collection:{name}"),
            GRow::Header { key, .. } | GRow::Instance { key, .. } => key.clone(),
            GRow::Message(text) => format!("message:{text}"),
            GRow::Skeleton(i) => format!("skeleton:{i}"),
            GRow::Footer => "footer".into(),
        }
        .into()
    }
}

// ----------------------------------------------------- Instance records

/// JS truthiness of a record field.
fn truthy(v: Option<&Value>) -> bool {
    v.is_some_and(crate::entity::json::truthy)
}

/// The first non-blank string at any of `pointers`.
fn first_text<'a>(v: &'a Value, pointers: &[&str]) -> Option<&'a str> {
    pointers
        .iter()
        .filter_map(|p| v.pointer(p).and_then(Value::as_str))
        .map(str::trim)
        .find(|s| !s.is_empty())
}

/// `firstKnownNumber`.
fn first_number(v: &Value, pointers: &[&str]) -> Option<f64> {
    pointers.iter().find_map(|p| match v.pointer(p) {
        Some(Value::Number(n)) => n.as_f64().filter(|n| n.is_finite()),
        Some(Value::String(s)) if !s.trim().is_empty() => {
            s.trim().parse::<f64>().ok().filter(|n| n.is_finite())
        }
        _ => None,
    })
}

/// `groupInstanceLocation`.
pub(crate) fn instance_location(v: &Value) -> String {
    if let Some(location) = first_text(v, &["/location", "/instance/location"]) {
        return location.to_string();
    }
    let world = first_text(v, &["/worldId", "/instance/worldId"]).unwrap_or("");
    let instance = first_text(v, &["/instanceId", "/instance/instanceId"]).unwrap_or("");
    if !world.is_empty() && !instance.is_empty() {
        format!("{world}:{instance}")
    } else {
        instance.to_string()
    }
}

/// `groupInstanceGroupId`.
#[allow(clippy::let_and_return)]
fn instance_group_id(v: &Value) -> String {
    let parsed = Place::parse(&instance_location(v)).group_id;
    const POINTERS: [&str; 12] = [
        "/group/groupId",
        "/group/id",
        "/instance/group/groupId",
        "/instance/group/id",
        "/groupId",
        "/group_id",
        "/instance/groupId",
        "/instance/group_id",
        "/ownerId",
        "/owner_id",
        "/instance/ownerId",
        "/instance/owner_id",
    ];
    // Bound first: the tail expression would outlive `parsed`.
    let id = POINTERS
        .iter()
        .filter_map(|p| first_text(v, &[*p]))
        .chain(Some(parsed.trim()))
        .find(|id| id.starts_with("grp_"))
        .unwrap_or("")
        .to_string();
    id
}

/// `isOpenGroupInstance`.
fn is_open(v: &Value) -> bool {
    v.pointer("/active") != Some(&Value::Bool(false))
        && v.pointer("/instance/active") != Some(&Value::Bool(false))
        && !truthy(v.pointer("/closedAt"))
        && !truthy(v.pointer("/instance/closedAt"))
}

/// `isAgeGatedInstance`.
fn is_age_gated(v: &Value) -> bool {
    truthy(v.pointer("/ageGate"))
        || truthy(v.pointer("/instance/ageGate"))
        || instance_location(v).contains("~ageGate")
}

/// `resolveGroupName`.
fn group_name(v: Option<&Value>, group_id: &str) -> String {
    let from_record = v.and_then(|v| {
        first_text(
            v,
            &["/group/name", "/instance/group/name", "/groupName", "/name"],
        )
    });
    from_record
        .or(Some(group_id).filter(|id| !id.is_empty()))
        .unwrap_or("Group")
        .to_string()
}

/// The group's name by the first of its instances.
fn first_name(rows: &[Rc<Value>], group_id: &str) -> String {
    group_name(rows.first().map(|v| &**v), group_id)
}

/// `resolveGroupIconUrl`.
fn group_icon(v: &Value) -> String {
    let group = if truthy(v.pointer("/group")) {
        Some("/group")
    } else if truthy(v.pointer("/instance/group")) {
        Some("/instance/group")
    } else {
        None
    };
    let mut pointers: Vec<String> = group.map_or_else(Vec::new, |group| {
        [
            "iconUrl",
            "icon",
            "thumbnailUrl",
            "thumbnailImageUrl",
            "imageUrl",
            "image_url",
            "bannerUrl",
            "bannerImageUrl",
        ]
        .iter()
        .map(|k| format!("{group}/{k}"))
        .collect()
    });
    for prefix in ["", "/instance"] {
        for k in [
            "groupIconUrl",
            "groupIcon",
            "groupThumbnailUrl",
            "groupThumbnailImageUrl",
            "iconUrl",
            "icon",
            "thumbnailUrl",
            "thumbnailImageUrl",
            "imageUrl",
        ] {
            pointers.push(format!("{prefix}/{k}"));
        }
    }
    let refs: Vec<&str> = pointers.iter().map(String::as_str).collect();
    first_text(v, &refs).unwrap_or("").to_string()
}

/// `groupInstances`: instances by group id, in `order`, then by name.
fn grouped(instances: &[&Rc<Value>], order: &[String]) -> Vec<(String, Vec<Rc<Value>>)> {
    let mut groups: Vec<(String, Vec<Rc<Value>>)> = Vec::new();
    for instance in instances {
        let id = instance_group_id(instance);
        if id.is_empty() {
            continue;
        }
        match groups.iter_mut().find(|(g, _)| *g == id) {
            Some((_, list)) => list.push((*instance).clone()),
            None => groups.push((id, vec![(*instance).clone()])),
        }
    }
    groups.sort_by(|(a, a_rows), (b, b_rows)| {
        let (ia, ib) = (
            order.iter().position(|g| g == a),
            order.iter().position(|g| g == b),
        );
        match (ia, ib) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => {
                let (an, bn) = (first_name(a_rows, a), first_name(b_rows, b));
                locale_compare(&an, &bn).then_with(|| a.cmp(b))
            }
        }
    });
    groups
}

// -------------------------------------------------------------- Actions

/// `LaunchModeContextMenuGroup`: Open in game, VR and desktop launches.
pub(crate) fn launch_entries(
    location: &str,
    short_name: &str,
    can_use: bool,
    session: &Entity<Session>,
    cx: &App,
) -> Vec<MenuEntry> {
    let mut entries: Vec<MenuEntry> = Vec::new();
    {
        let (l, sh, sess) = (
            location.to_string(),
            short_name.to_string(),
            session.clone(),
        );
        entries.push(
            MenuItem::new(t("dialog.instance.action.open_in_game", cx))
                .icon("gamepad-2")
                .disabled(!can_use)
                .on_select(move |_, cx| actions::open_in_game(&l, &sh, &sess, cx))
                .into(),
        );
    }
    for (desktop, key, glyph) in [
        (false, "dialog.launch.tile.vr", "rectangle-goggles"),
        (true, "dialog.launch.tile.desktop", "monitor"),
    ] {
        let (l, sh) = (location.to_string(), short_name.to_string());
        entries.push(
            MenuItem::new(t(key, cx))
                .icon(glyph)
                .disabled(!can_use)
                .on_select(move |window, cx| {
                    actions::launch((l.clone(), sh.clone(), desktop), window, cx)
                })
                .into(),
        );
    }
    entries.push(MenuEntry::Separator);
    let (l, sh, sess) = (
        location.to_string(),
        short_name.to_string(),
        session.clone(),
    );
    entries.push(
        MenuItem::new(t("dialog.user.info.self_invite_tooltip", cx))
            .disabled(!can_use)
            .on_select(move |_, cx| actions::self_invite(&l, &sh, &sess, cx))
            .into(),
    );
    entries
}

// ------------------------------------------------------------------ View

pub struct GroupsTab {
    session: Entity<Session>,
    filter: Entity<InputState>,
    list: VirtualListState,
    rows: Rc<RefCell<Vec<GRow>>>,
    /// `groupInstances`, as [`GroupsTab::sync_instances`] last copied them.
    instances: Vec<Rc<Value>>,
    collapsed: HashSet<String>,
    saved: Vec<SavedCollection>,
    /// The user the saved collections were requested for.
    saved_for: Option<String>,
    /// [`crate::saved_groups::revision`] they were requested at.
    saved_revision: u64,
    /// Groups joined, left or renamed, and collections edited elsewhere.
    groups_seen: Seen,
    saved_seen: Seen,
    _subs: Vec<Subscription>,
}

impl GroupsTab {
    pub fn new(
        session: Entity<Session>,
        filter: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subs = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe_in(&filter, window, |_, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        Self {
            session,
            filter,
            list: VirtualListState::new(49.),
            rows: Rc::default(),
            instances: Vec::new(),
            collapsed: HashSet::new(),
            saved: Vec::new(),
            saved_for: None,
            saved_revision: crate::saved_groups::revision(),
            groups_seen: Seen::new(Topic::Groups),
            saved_seen: Seen::new(Topic::SavedGroups),
            _subs: subs,
        }
    }

    /// `loadSavedGroups`: the collections from the local store; the group
    /// names come from the cached profiles (`names`).
    pub fn load_saved(&mut self, cx: &mut Context<Self>) {
        let (backend, user) = {
            let s = self.session.read(cx);
            (s.backend.clone(), s.user_id.to_string())
        };
        if user.is_empty() {
            self.saved.clear();
            self.saved_for = None;
            return;
        }
        let Some(backend) = backend else {
            return;
        };
        let requested = user.clone();
        self.saved_for = Some(user);
        self.saved_revision = crate::saved_groups::revision();
        cx.spawn(async move |this, cx| {
            let loaded = backend
                .call(|h| {
                    h.local_data()
                        .saved_group_favorites_snapshot()
                        .ok()
                        .map(|snapshot| {
                            snapshot
                                .collections
                                .into_iter()
                                .map(|c| SavedCollection {
                                    id: c.id,
                                    name: c.name,
                                    group_ids: c.group_ids,
                                })
                                .collect::<Vec<_>>()
                        })
                })
                .await
                .flatten();
            if let Some(saved) = loaded {
                let _ = this.update(cx, |tab, cx| {
                    // An account switch since the request.
                    if requested != tab.session.read(cx).user_id.as_ref() {
                        return;
                    }
                    tab.saved = saved;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn toggle_group(&mut self, group_id: &str, cx: &mut Context<Self>) {
        if !self.collapsed.remove(group_id) {
            self.collapsed.insert(group_id.to_string());
        }
        cx.notify();
    }

    /// Copies the session's instances when they differ from the copies the
    /// rows share: a frame then only compares them.
    fn sync_instances(&mut self, cx: &App) {
        let latest = &self.session.read(cx).group_instances;
        let same = latest.len() == self.instances.len()
            && latest.iter().zip(&self.instances).all(|(a, b)| *a == **b);
        if !same {
            self.instances = latest.iter().cloned().map(Rc::new).collect();
        }
    }

    /// `virtualRows`.
    fn build_rows(&mut self, query: &str, cx: &mut Context<Self>) -> Vec<GRow> {
        self.sync_instances(cx);
        let query = crate::roster::normalize_query(query);
        let session = self.session.clone();
        let (order, status, error, age_visible) = {
            let s = session.read(cx);
            (
                s.group_order.clone(),
                s.group_instances_status.clone(),
                s.group_instances_error.clone(),
                s.pref_bool("isAgeGatedInstancesVisible", true),
            )
        };
        let visible: Vec<&Rc<Value>> = self
            .instances
            .iter()
            .filter(|i| is_open(i) && (age_visible || !is_age_gated(i)))
            .collect();
        let groups = grouped(&visible, &order);
        let by_id: HashMap<&str, &Vec<Rc<Value>>> = groups
            .iter()
            .map(|(id, rows)| (id.as_str(), rows))
            .collect();
        let saved_ids: HashSet<&str> = self
            .saved
            .iter()
            .flat_map(|c| c.group_ids.iter().map(String::as_str))
            .collect();
        let names = session.read(cx).names.clone();
        let saved_name = |id: &str, cx: &mut Context<Self>| -> String {
            names
                .group(id, &session, cx)
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| {
                    let rows = by_id.get(id).map(|rows| rows.as_slice());
                    first_name(rows.unwrap_or_default(), id)
                })
        };
        let matches = |name: &str| {
            query.is_empty() || crate::confusables::to_search_key(name).contains(&query)
        };

        let mut collections = Vec::new();
        for collection in &self.saved {
            let ids: Vec<(String, String)> = collection
                .group_ids
                .iter()
                .map(|id| (id.clone(), saved_name(id, cx)))
                .filter(|(_, name)| matches(name))
                .collect();
            if query.is_empty() || !ids.is_empty() {
                collections.push((collection, ids));
            }
        }
        let others: Vec<&(String, Vec<Rc<Value>>)> = groups
            .iter()
            .filter(|(id, rows)| !saved_ids.contains(id.as_str()) && matches(&first_name(rows, id)))
            .collect();

        if !query.is_empty() && collections.is_empty() && others.is_empty() {
            return vec![
                GRow::Message(t("side_panel.filter_no_results", cx).to_string()),
                GRow::Footer,
            ];
        }

        let mut rows = Vec::new();
        if !collections.is_empty() {
            rows.push(GRow::Section(
                t("saved_group_favorites.sidebar_saved", cx).to_string(),
            ));
            for (collection, ids) in &collections {
                rows.push(GRow::Collection {
                    name: collection.name.clone(),
                    count: ids.len(),
                });
                for (group_id, name) in ids {
                    let list = by_id.get(group_id.as_str());
                    let collapsed = self.collapsed.contains(group_id);
                    rows.push(GRow::Header {
                        key: format!("saved-group:{}:{group_id}", collection.id),
                        group_id: group_id.clone(),
                        name: name.clone(),
                        count: list.map_or(0, |l| l.len()),
                        collapsed,
                    });
                    if !collapsed {
                        for (i, instance) in list.into_iter().flat_map(|l| l.iter()).enumerate() {
                            rows.push(GRow::Instance {
                                key: format!(
                                    "saved-group:{group_id}:{}:{i}",
                                    instance_location(instance)
                                ),
                                instance: instance.clone(),
                            });
                        }
                    }
                }
            }
        }
        rows.push(GRow::Section(
            t("saved_group_favorites.sidebar_other", cx).to_string(),
        ));
        for (group_id, list) in &others {
            let collapsed = self.collapsed.contains(group_id);
            rows.push(GRow::Header {
                key: format!("group:{group_id}"),
                group_id: group_id.clone(),
                name: first_name(list, group_id),
                count: list.len(),
                collapsed,
            });
            if !collapsed {
                for (i, instance) in list.iter().enumerate() {
                    rows.push(GRow::Instance {
                        key: format!("group:{group_id}:{}:{i}", instance_location(instance)),
                        instance: instance.clone(),
                    });
                }
            }
        }
        if others.is_empty() {
            if status == "error" {
                let text = if error.is_empty() {
                    t("saved_group_favorites.sidebar_failed", cx).to_string()
                } else {
                    error
                };
                rows.push(GRow::Message(text));
            } else if status == "ready" {
                rows.push(GRow::Message(
                    t("saved_group_favorites.sidebar_no_active", cx).to_string(),
                ));
            } else if query.is_empty() {
                rows.extend((0..4).map(GRow::Skeleton));
            }
        }
        rows.push(GRow::Footer);
        rows
    }
}

/// `GroupHeaderRow`: a ghost `sm` button, the name and count, with a
/// chevron that turns when the group is collapsed.
#[allow(clippy::too_many_arguments)]
fn header_row(
    key: &str,
    group_id: &str,
    name: &str,
    count: usize,
    collapsed: bool,
    tab: &gpui::WeakEntity<GroupsTab>,
    focus: gpui::FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let hover = p.get("state-hover-surface");
    let (tab, gid, title) = (tab.clone(), group_id.to_string(), name.to_string());
    let label = format!("{name} - {count}");
    let open_group: vrcx_0_native_kit::components::Activate = {
        let (tab, gid, title) = (tab, gid, title);
        Rc::new(move |window, cx| {
            if count == 0 {
                actions::open_group((gid.clone(), title.clone()), window, cx);
            } else {
                let _ = tab.update(cx, |t, cx| t.toggle_group(&gid, cx));
            }
        })
    };
    let el = div()
        .id(SharedString::from(format!("group-header-{key}")))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.))
        .w_full()
        .h(px(32.))
        .px(px(10.))
        .rounded(radius_md())
        .cursor_pointer()
        .text_size(px(text::SM))
        .font_weight(FontWeight::MEDIUM)
        .hover(move |s| s.bg(hover))
        .child(div().flex_1().min_w(px(0.)).truncate().child(label))
        .when(count > 0, |el| {
            el.child(icon(
                if collapsed {
                    "chevron-right"
                } else {
                    "chevron-down"
                },
                16.,
                p.get("foreground"),
            ))
        })
        .on_click({
            let open_group = open_group.clone();
            move |_, window, cx| open_group(window, cx)
        });
    tab_stop_with(
        el,
        focus,
        Ring::standard(&p),
        radius_md(),
        Some(open_group),
        window,
    )
    .into_any_element()
}

/// `GroupInstanceRow`: the group icon, the name with `(users/capacity)`,
/// and the location; right click for the launch modes and self invite.
fn instance_row(
    key: &str,
    instance: &Rc<Value>,
    focus: gpui::FocusHandle,
    session: &Entity<Session>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let hover = p.get("state-hover-surface");
    let group_id = instance_group_id(instance);
    let name = group_name(Some(instance), &group_id);
    let location = instance_location(instance);
    let endpoint = session.read(cx).endpoint.clone();
    let icon_url = {
        let raw = group_icon(instance);
        if raw.is_empty() {
            String::new()
        } else {
            image_url(&raw, 128, &endpoint)
        }
    };
    let users = first_number(
        instance,
        &[
            "/userCount",
            "/n_users",
            "/instance/userCount",
            "/instance/n_users",
        ],
    );
    let capacity = first_number(instance, &["/capacity", "/instance/capacity"]);
    let place = Place::parse(&location);
    let closed =
        truthy(instance.pointer("/instance/closedAt")) || truthy(instance.pointer("/closedAt"));
    let can_use = {
        let s = session.read(cx);
        place.is_real_instance
            && !place.world_id.is_empty()
            && !place.instance_id.is_empty()
            && !closed
            && can_invite_self(
                &location,
                &s.user_id,
                |id| s.roster.friends.contains_key(id),
                std::slice::from_ref(
                    instance
                        .get("instance")
                        .filter(|v| v.is_object())
                        .unwrap_or(instance),
                ),
            )
    };
    let counts = (users.is_some() || capacity.is_some()).then(|| {
        let n = |v: Option<f64>| v.map_or("?".to_string(), |v| format!("{v}"));
        format!(" ({}/{})", n(users), n(capacity))
    });
    let subline: AnyElement = if location.is_empty() {
        div().truncate().child(group_id.clone()).into_any_element()
    } else {
        location_line(&location, "", session, cx)
    };
    let open: vrcx_0_native_kit::components::Activate = {
        let (gid, title) = (group_id, name.clone());
        let instance = instance.clone();
        Rc::new(move |window, cx| {
            // `seedData: instance?.group || instance`.
            let seed = instance
                .get("group")
                .filter(|g| g.is_object())
                .unwrap_or(&instance)
                .clone();
            crate::dialogs::group::open_seeded((gid.clone(), title.clone()), Some(seed), window, cx)
        })
    };
    let row = div()
        .id(SharedString::from(format!("group-instance-{key}")))
        .flex()
        .items_center()
        .gap(px(8.))
        .w_full()
        .p(px(6.))
        .rounded(radius_lg())
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(EntityAvatar::new(EntityKind::Group, icon_url))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .child(
                    div()
                        .flex()
                        .text_size(px(text::SM))
                        .line_height(px(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(div().min_w(px(0.)).truncate().child(name))
                        .when_some(counts, |el, counts| {
                            el.child(
                                div()
                                    .flex_none()
                                    .ml(px(4.))
                                    .font_weight(FontWeight::NORMAL)
                                    .child(counts),
                            )
                        }),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .text_color(p.get("muted-foreground"))
                        .child(subline),
                ),
        )
        .on_click({
            let open = open.clone();
            move |_, window, cx| open(window, cx)
        });
    let row = tab_stop_with(
        row,
        focus,
        Ring::standard(&p),
        radius_lg(),
        Some(open),
        window,
    );
    let (sess, short) = (session.clone(), place.short_name);
    ContextMenu::deferred(
        SharedString::from(format!("group-instance-menu-{key}")),
        row,
        move |_, cx| launch_entries(&location, &short, can_use, &sess, cx),
    )
    .width(208.)
    .into_any_element()
}

impl Render for GroupsTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // `loadSavedGroups` follows the signed-in user and the changes made
        // in the group dialog and the Saved Groups page.
        let user = self.session.read(cx).user_id.to_string();
        // Both, so each is marked as read.
        let changed = self.groups_seen.changed() | self.saved_seen.changed();
        if changed
            || self.saved_for.as_deref() != Some(user.as_str())
            || self.saved_revision != crate::saved_groups::revision()
        {
            self.load_saved(cx);
        }
        let query = self.filter.read(cx).value().to_string();
        let rows = self.build_rows(&query, cx);
        if *self.rows.borrow() != rows {
            let keys = rows.iter().map(GRow::key).collect();
            *self.rows.borrow_mut() = rows;
            self.list.set_rows(keys, "groups");
        }

        let (rows, session, tab, list_state) = (
            self.rows.clone(),
            self.session.clone(),
            cx.entity().downgrade(),
            self.list.clone(),
        );
        SidebarList::new("groups-list", &self.list, move |ix, window, cx| {
            let Some(row) = rows.borrow().get(ix).cloned() else {
                return div().into_any_element();
            };
            match row {
                GRow::Section(title) => sidebar_section_label(&title, cx).into_any_element(),
                GRow::Collection { name, count } => {
                    sidebar_collection_row(name, count, cx).into_any_element()
                }
                GRow::Header {
                    key,
                    group_id,
                    name,
                    count,
                    collapsed,
                } => {
                    let focus = list_state.row_focus(&key, cx);
                    header_row(
                        &key, &group_id, &name, count, collapsed, &tab, focus, window, cx,
                    )
                }
                GRow::Instance { key, instance } => {
                    let focus = list_state.row_focus(&key, cx);
                    instance_row(&key, &instance, focus, &session, window, cx)
                }
                GRow::Message(text) => sidebar_message(text, cx).into_any_element(),
                GRow::Skeleton(i) => {
                    sidebar_skeleton(("group-skeleton", i), SkeletonShape::Entity, cx)
                        .into_any_element()
                }
                GRow::Footer => sidebar_spacer().into_any_element(),
            }
        })
        .padding(4., 6., 10.)
    }
}
