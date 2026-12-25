//! `UserDialogGroupsTab` (`UserDialogGroupsTab.tsx`), `UserGroupCard`
//! (`UserDialogGroupCard.tsx`) and the group rows of `userDialogGroupRows.ts`
//! (`normalizeUserGroupMembershipRows`, `sortUserGroupRows`,
//! `splitUserGroups`). The data is `groupProfileRepository.getUserGroups`.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Context, ElementId, Entity, FontWeight, SharedString,
    Subscription, Window,
};
use gpui_component::input::InputState;
use serde_json::{json, Map, Value};
use vrcx_0_application::social::VrchatGroupUserGroupsInput;
use vrcx_0_host_desktop::vrchat_registry::get_group_order;
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::entity_dialog::{entity_blank, entity_dialog_tab_content};
use vrcx_0_native_kit::i18n::{t, t_count};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::page::toolbar_icon_button;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, text_features, theme};

use super::worlds_tab::{
    child_id, count_of, entity_list_state, filter_rows, first_array, response_json, row_id,
    row_image, search_header, search_input, sort_select, Status,
};
use super::{s, UserDialog};
use crate::dialogs::group::{cached, windowed_grid};
use crate::entity::actions::open_group;
use crate::entity::json::text_of;
use crate::entity::user::hex;
use crate::revisions::{Seen, Topic};
use crate::session::Session;

// ------------------------------------------------------------ Rows

fn path<'a>(row: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = row;
    for part in path.split('.') {
        cur = cur.get(part)?;
    }
    Some(cur)
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::String(t)) => !t.is_empty(),
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.),
        _ => true,
    }
}

/// `firstText`: the first path holding text.
fn first_text(row: &Value, paths: &[&str]) -> String {
    paths
        .iter()
        .map(|p| text_of(path(row, p)))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

/// `normalizedBoolean` of the first non-null value among `paths` (`??`).
fn nn_bool(row: &Value, paths: &[&str]) -> bool {
    let value = paths
        .iter()
        .filter_map(|p| path(row, p))
        .find(|v| !v.is_null());
    match value {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.),
        Some(Value::String(v)) => {
            let v = v.trim().to_lowercase();
            !matches!(v.as_str(), "" | "false" | "0" | "no")
        }
        Some(_) => true,
        None => false,
    }
}

/// `groupIdForRow`.
fn group_id_for_row(row: &Value) -> String {
    let explicit = first_text(
        row,
        &[
            "groupId",
            "group_id",
            "group.id",
            "group.groupId",
            "group.group_id",
        ],
    );
    if !explicit.is_empty() {
        return explicit;
    }
    let direct = first_text(row, &["id"]);
    if direct.starts_with("grp_") {
        direct
    } else {
        String::new()
    }
}

fn is_mutual_group(row: &Value) -> bool {
    nn_bool(
        row,
        &[
            "mutualGroup",
            "mutual_group",
            "isMutualGroup",
            "is_mutual_group",
            "isMutual",
            "is_mutual",
            "mutualMembership",
            "mutual_membership",
            "sharedGroup",
            "shared_group",
            "isSharedGroup",
            "is_shared_group",
            "membership.mutual",
            "membership.isMutual",
            "membership.is_mutual",
            "myMember.mutual",
            "myMember.isMutual",
            "myMember.is_mutual",
            "my_member.mutual",
            "my_member.isMutual",
            "my_member.is_mutual",
            "mutual",
            "shared",
        ],
    )
}

fn group_owner_id(row: &Value) -> String {
    let paths = [
        "ownerId",
        "owner_id",
        "ownerUserId",
        "owner_user_id",
        "ownerUserID",
        "owner_userID",
        "creatorId",
        "creator_id",
        "creatorUserId",
        "creator_user_id",
    ];
    let direct = first_text(row, &paths);
    if !direct.is_empty() {
        return direct;
    }
    if let Some(Value::String(o)) = row.get("owner") {
        if !o.trim().is_empty() {
            return o.trim().to_string();
        }
    }
    let owner = first_text(
        row,
        &["owner.id", "owner.userId", "owner.user_id", "owner.userID"],
    );
    if !owner.is_empty() {
        return owner;
    }
    for key in ["creator", "createdBy", "created_by"] {
        if !truthy(row.get(key)) {
            continue;
        }
        if let Some(Value::String(c)) = row.get(key) {
            if !c.trim().is_empty() {
                return c.trim().to_string();
            }
        }
        let base = key.to_string();
        let found = first_text(
            row,
            &[
                &format!("{base}.id"),
                &format!("{base}.userId"),
                &format!("{base}.user_id"),
                &format!("{base}.userID"),
            ],
        );
        // `group.creator || group.createdBy || …`: only the first truthy.
        return found;
    }
    String::new()
}

fn role_name_contains_owner(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Array(items)) => items.iter().any(|i| role_name_contains_owner(Some(i))),
        Some(Value::Object(_)) => {
            let v = value.unwrap();
            let name = ["name", "displayName", "roleName", "role_name", "id"]
                .iter()
                .filter_map(|k| v.get(*k))
                .find(|n| truthy(Some(n)));
            role_name_contains_owner(name)
        }
        Some(Value::String(v)) => v.to_lowercase().contains("owner"),
        Some(_) => false,
    }
}

/// `isOwnedGroupForUser`.
fn is_owned_group(row: &Value, user_id: &str) -> bool {
    if user_id.is_empty() {
        return false;
    }
    let owner = group_owner_id(row);
    if !owner.is_empty() && owner == user_id {
        return true;
    }
    let member_user = first_text(
        row,
        &[
            "userId",
            "user_id",
            "memberUserId",
            "member_user_id",
            "myMember.userId",
            "myMember.user_id",
            "myMember.userID",
            "my_member.userId",
            "my_member.user_id",
            "my_member.userID",
        ],
    );
    let status = first_text(
        row,
        &[
            "membershipStatus",
            "membership_status",
            "memberStatus",
            "member_status",
            "membership.status",
            "membership.role",
            "member.role",
            "myMember.role",
            "my_member.role",
            "roleName",
            "role_name",
            "role",
            "relationship",
        ],
    )
    .to_lowercase();
    let same_user = member_user == user_id || member_user.is_empty();
    if same_user && (status == "owner" || status == "owned" || status.contains("owner")) {
        return true;
    }
    same_user
        && (nn_bool(row, &["isOwner", "is_owner", "owned"])
            || [
                "membership.roles",
                "member.roles",
                "userRoles",
                "user_roles",
                "userRoleNames",
                "user_role_names",
                "myMember.roles",
                "my_member.roles",
            ]
            .iter()
            .any(|p| role_name_contains_owner(path(row, p))))
}

/// `normalizeUserGroupMembershipRow`.
fn normalize_row(source: &Value) -> Value {
    let nested = source
        .get("group")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let group_id = group_id_for_row(source);
    let current_id = first_text(source, &["id"]);
    let mut member_id = first_text(source, &["$memberId", "memberId", "member_id"]);
    if member_id.is_empty() && !current_id.is_empty() && current_id != group_id {
        member_id = current_id;
    }
    let my_member = ["myMember", "my_member"]
        .iter()
        .filter_map(|k| source.get(*k))
        .find(|v| truthy(Some(v)))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut merged = nested;
    if let Some(obj) = source.as_object() {
        for (k, v) in obj {
            merged.insert(k.clone(), v.clone());
        }
    }
    let merged_value = Value::Object(merged.clone());
    let owner_id = group_owner_id(&merged_value);
    let my_vis = my_member.get("visibility").cloned();
    let pick = |keys: &[&str]| -> Option<Value> {
        keys.iter()
            .filter_map(|k| source.get(*k))
            .find(|v| truthy(Some(v)))
            .cloned()
    };
    let my_bool = |keys: &[&str]| keys.iter().any(|k| truthy(my_member.get(*k)));
    let src_bool = |keys: &[&str]| keys.iter().any(|k| truthy(source.get(*k)));
    let visibility = pick(&["memberVisibility", "member_visibility"])
        .or_else(|| my_vis.clone().filter(|v| truthy(Some(v))))
        .or_else(|| pick(&["visibility"]))
        .unwrap_or_else(|| json!("visible"));
    let my_visibility = my_vis
        .filter(|v| truthy(Some(v)))
        .or_else(|| pick(&["memberVisibility", "member_visibility", "visibility"]))
        .unwrap_or_else(|| json!("visible"));
    let representing = src_bool(&["isRepresenting", "is_representing"])
        || my_bool(&["isRepresenting", "is_representing"]);

    let mut out = merged;
    if !member_id.is_empty() {
        out.insert("$memberId".into(), json!(member_id));
    }
    out.insert("id".into(), json!(group_id));
    out.insert("groupId".into(), json!(group_id));
    out.insert("ownerId".into(), json!(owner_id));
    out.insert("memberVisibility".into(), visibility);
    out.insert("isRepresenting".into(), json!(representing));
    out.insert("mutualGroup".into(), json!(is_mutual_group(&merged_value)));
    let mut member: Map<String, Value> = my_member;
    if !member_id.is_empty() {
        member.insert("id".into(), json!(member_id));
    }
    member.insert("groupId".into(), json!(group_id));
    member.insert("visibility".into(), my_visibility);
    member.insert("isRepresenting".into(), json!(representing));
    out.insert("myMember".into(), Value::Object(member));
    Value::Object(out)
}

/// `compareByName` (`localeCompare`, approximated case-insensitively).
fn compare_name(a: &Value, b: &Value) -> Ordering {
    match (
        a.get("name").and_then(Value::as_str),
        b.get("name").and_then(Value::as_str),
    ) {
        (Some(a), Some(b)) => a
            .to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| b.cmp(a)),
        _ => Ordering::Equal,
    }
}

fn compare_members(a: &Value, b: &Value) -> Ordering {
    match (
        a.get("memberCount").and_then(Value::as_f64),
        b.get("memberCount").and_then(Value::as_f64),
    ) {
        (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(Ordering::Equal),
        _ => Ordering::Equal,
    }
}

/// `userDialogGroupSortingOptions`: label key.
const GROUP_SORTS: [&str; 3] = [
    "dialog.user.groups.sorting.alphabetical",
    "dialog.user.groups.sorting.members",
    "dialog.user.groups.sorting.in_game",
];

/// `sortUserGroupRows`.
fn sort_rows(rows: &[Value], sort: usize, order: &[String]) -> Vec<Value> {
    let rank = |row: &Value| {
        let id = group_id_for_row(row);
        order.iter().position(|o| *o == id).unwrap_or(usize::MAX)
    };
    let mut out = rows.to_vec();
    out.sort_by(|a, b| {
        let first = match sort {
            1 => compare_members(a, b),
            2 => rank(a).cmp(&rank(b)).then_with(|| compare_name(a, b)),
            _ => compare_name(a, b),
        };
        if first != Ordering::Equal {
            first
        } else {
            compare_name(a, b)
        }
    });
    out
}

#[derive(Default)]
struct Sections {
    own: Rc<Vec<Value>>,
    mutual: Rc<Vec<Value>>,
    remaining: Rc<Vec<Value>>,
}

/// `splitUserGroups`.
fn split_groups(rows: &[Value], user_id: &str, is_me: bool) -> Sections {
    let (mut own, mut mutuals, mut remaining) = (Vec::new(), Vec::new(), Vec::new());
    for row in rows {
        let owned = is_owned_group(row, user_id);
        let mutual = !is_me && is_mutual_group(row);
        if owned {
            own.push(row.clone());
        }
        if mutual {
            mutuals.push(row.clone());
        }
        if !owned && !mutual {
            remaining.push(row.clone());
        }
    }
    Sections {
        own: own.into(),
        mutual: mutuals.into(),
        remaining: remaining.into(),
    }
}

/// What the tab shows of its rows, kept until one of [`ShownKey`] changes.
struct Shown {
    total: usize,
    /// The rows the query matches, each with whether it is owned and mutual.
    filtered: Rc<Vec<(Value, (bool, bool))>>,
    sections: Sections,
}

/// [`GroupsTab::revision`], whether the loaded rows show, sort and query.
type ShownKey = (u64, bool, usize, String);

impl Shown {
    fn new(
        raw: &[Value],
        order: &[String],
        sort: usize,
        query: &str,
        user_id: &str,
        is_me: bool,
    ) -> Self {
        let rows: Vec<Value> = raw.iter().map(normalize_row).collect();
        let sorted = sort_rows(&rows, sort, order);
        let sections = split_groups(&sorted, user_id, is_me);
        let ids =
            |rows: &[Value]| -> HashSet<String> { rows.iter().map(group_id_for_row).collect() };
        let (own, mutual) = (ids(&sections.own), ids(&sections.mutual));
        let filtered = filter_rows(&sorted, query)
            .into_iter()
            .map(|row| {
                let id = group_id_for_row(&row);
                (row, (own.contains(&id), mutual.contains(&id)))
            })
            .collect();
        Self {
            total: rows.len(),
            filtered: Rc::new(filtered),
            sections,
        }
    }
}

/// `formatCountText`.
fn count_text(count: usize, max: f64) -> String {
    if max > 0. {
        format!("{count}/{}", max as i64)
    } else {
        count.to_string()
    }
}

/// `groupDisplayName`: the first name that is not a group id.
fn group_label(row: &Value) -> String {
    let candidates = [
        "displayName",
        "display_name",
        "name",
        "groupName",
        "group_name",
        "shortCode",
        "group.displayName",
        "group.display_name",
        "group.name",
    ];
    let texts: Vec<String> = candidates
        .iter()
        .map(|p| first_text(row, &[p]))
        .filter(|v| !v.is_empty())
        .collect();
    texts
        .iter()
        .find(|v| !v.starts_with("grp_"))
        .or(texts.first())
        .cloned()
        .unwrap_or_else(|| "Group".into())
}

// ------------------------------------------------------------ Card

fn marker(id: ElementId, name: &str, color: gpui::Hsla, label: SharedString) -> AnyElement {
    hint_tooltip(id, icon(name, 14., color), label).into_any_element()
}

/// `UserGroupCard`.
fn group_card(
    scope: &str,
    index: usize,
    row: &Value,
    markers: Option<(bool, bool)>,
    endpoint: &str,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let image = row_image(row, endpoint);
    let label = group_label(row);
    let visibility = first_text(
        row,
        &[
            "memberVisibility",
            "member_visibility",
            "myMember.visibility",
            "my_member.visibility",
        ],
    );
    let visibility = if visibility.is_empty() {
        "visible".to_string()
    } else {
        visibility
    };
    let representing = truthy(row.get("isRepresenting")) || truthy(row.get("is_representing"));
    let members = count_of(
        row,
        &[
            "memberCount",
            "member_count",
            "membershipCount",
            "membership_count",
        ],
    ) as i64;
    let (owner, mutual) = markers.unwrap_or((false, false));
    let mid = |n: usize| ElementId::Name(format!("{scope}-marker-{index}-{n}").into());

    let mut name_row = div()
        .flex()
        .items_center()
        .min_w_0()
        .gap(px(4.))
        .line_height(px(20.))
        .font_weight(FontWeight::MEDIUM)
        .child(div().min_w_0().truncate().child(label));
    if owner {
        name_row = name_row.child(marker(
            mid(0),
            "crown",
            hex("#fbbf24").unwrap_or(muted),
            t("dialog.group.label.owner_2", cx),
        ));
    }
    if mutual {
        name_row = name_row.child(marker(
            mid(1),
            "link-2",
            muted,
            t("dialog.user.groups.mutual_groups", cx),
        ));
    }
    if representing {
        name_row = name_row.child(marker(
            mid(2),
            "tag",
            muted,
            t("dialog.group.members.representing", cx),
        ));
    }
    if visibility == "friends" {
        name_row = name_row.child(marker(
            mid(3),
            "users",
            muted,
            t("dialog.user.label.visibility_friends", cx),
        ));
    } else if visibility == "hidden" {
        name_row = name_row.child(marker(
            mid(3),
            "eye-off",
            muted,
            t("dialog.user.label.visibility_hidden", cx),
        ));
    }
    let count_label = t_count(
        "host.tools_dialogs.group_moderation.member_count",
        members,
        &[("count", members.to_string())],
        cx,
    );
    let count = hint_tooltip(
        mid(4),
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .text_color(muted)
            .font_features(text_features(&["tnum"]))
            .child(icon("user-round", 12., muted))
            .child(members.to_string()),
        count_label,
    );
    let avatar = div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .size(px(36.))
        .rounded(radius_md())
        .bg(p.get("muted"))
        .child(
            RemoteImage::new(image)
                .size_hint(36.)
                .fallback(icon("users-round", 16., muted))
                .rounded(6.),
        );
    let (id, title) = (row_id(row), s(Some(row), "name").to_string());
    div()
        .id(ElementId::Name(format!("{scope}-card-{index}").into()))
        .flex()
        .items_center()
        .w_full()
        .min_w_0()
        .gap(px(10.))
        .p(px(6.))
        .rounded(radius_lg())
        .text_size(px(text::SM))
        .text_color(p.get("foreground"))
        .cursor_pointer()
        .hover(move |s| s.bg(p.get("state-hover-surface")))
        .on_click(move |_, window, cx| {
            if !id.is_empty() {
                open_group((id.clone(), title.clone()), window, cx);
            }
        })
        .child(avatar)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(name_row)
                .child(count),
        )
        .into_any_element()
}

// ------------------------------------------------------------ Tab

/// `GROUPS` of the VRChat config's `constants`.
#[derive(Clone, Copy, Default)]
struct Limits {
    owned: f64,
    joined: f64,
    joined_plus: f64,
}

pub(super) struct GroupsTab {
    session: Entity<Session>,
    user_id: String,
    is_me: bool,
    search: Entity<InputState>,
    query: String,
    sort: usize,
    status: Status,
    rows: Vec<Value>,
    /// The profile's own groups, until the first load lands.
    fallback: Vec<Value>,
    loaded: bool,
    /// Bumped when `rows`, `fallback` or `order` changes.
    revision: u64,
    shown: Option<(ShownKey, Rc<Shown>)>,
    /// Your in-game group order; empty for anyone else.
    order: Vec<String>,
    limits: Limits,
    generation: u64,
    /// Groups changed: a join or leave, a kick or ban, representing one.
    groups_seen: Seen,
    _subs: Vec<Subscription>,
}

impl GroupsTab {
    fn new(
        session: Entity<Session>,
        user_id: String,
        is_me: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = t("dialog.user.action.search_groups", cx).to_string();
        let (search, sub) = search_input(&placeholder, window, cx, |this: &mut Self, q| {
            this.query = q;
        });
        let mut this = Self {
            session,
            user_id,
            is_me,
            search,
            query: String::new(),
            // `useState(isCurrentUser ? 'inGame' : 'alphabetical')`.
            sort: if is_me { 2 } else { 0 },
            status: Status::Idle,
            rows: Vec::new(),
            fallback: Vec::new(),
            loaded: false,
            revision: 0,
            shown: None,
            order: Vec::new(),
            limits: Limits::default(),
            generation: 0,
            groups_seen: Seen::new(Topic::Groups),
            _subs: vec![sub],
        };
        this.load(cx);
        if is_me {
            this.load_limits(cx);
        }
        this
    }

    /// `vrchatConfigConstants.GROUPS`.
    fn load_limits(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let config = backend
                .call_async(|h| async move {
                    let r = h.vrchat_config().get().await.ok()?;
                    serde_json::from_str::<Value>(&r.data).ok()
                })
                .await
                .flatten();
            let Some(groups) = config.and_then(|c| path(&c, "constants.GROUPS").cloned()) else {
                return;
            };
            let num = |k: &str| groups.get(k).and_then(Value::as_f64).unwrap_or(0.);
            let limits = Limits {
                owned: num("MAX_OWNED"),
                joined: num("MAX_JOINED"),
                joined_plus: num("MAX_JOINED_PLUS"),
            };
            let _ = this.update(cx, |tab, cx| {
                tab.limits = limits;
                cx.notify();
            });
        })
        .detach();
    }

    /// `loadTab('groups', { force: true })`.
    fn load(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.status = Status::Error("not signed in".into());
            return;
        };
        self.status = Status::Running;
        cx.notify();
        let user_id = self.user_id.clone();
        let order_of = self.is_me.then(|| user_id.clone());
        cx.spawn(async move |this, cx| {
            // A read that fails keeps the order shown.
            let order = match order_of {
                Some(id) => backend
                    .call(move |_| get_group_order(&id).ok())
                    .await
                    .flatten(),
                None => None,
            };
            let result = backend
                .call_async(move |h| async move {
                    let response = h
                        .groups()
                        .user_groups(VrchatGroupUserGroupsInput { user_id })
                        .await
                        .map_err(|e| e.to_string())?;
                    let json = response_json(&response, "groups")?;
                    Ok::<Vec<Value>, String>(
                        json.as_array()
                            .map(|rows| rows.iter().filter(|r| r.is_object()).cloned().collect())
                            .unwrap_or_default(),
                    )
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |tab, cx| {
                if tab.generation != generation {
                    return;
                }
                tab.revision += 1;
                if let Some(order) = order {
                    tab.order = order;
                }
                match result {
                    Ok(rows) => {
                        tab.rows = rows;
                        tab.loaded = true;
                        tab.status = Status::Ready;
                    }
                    // A reload that fails keeps the groups shown.
                    Err(_) if tab.loaded => tab.status = Status::Ready,
                    Err(e) => tab.status = Status::Error(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn section(
        &self,
        id: &'static str,
        title: SharedString,
        rows: &Rc<Vec<Value>>,
        count: Option<String>,
        endpoint: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if rows.is_empty() {
            return None;
        }
        let p = theme(cx).palette().clone();
        let grid = {
            let (rows, endpoint) = (rows.clone(), endpoint.to_string());
            windowed_grid(
                child_id(id, "grid"),
                rows.len(),
                Rc::default(),
                move |i, _, cx| group_card(id, i, &rows[i], None, &endpoint, cx),
                window,
                cx,
            )
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(text::SM))
                                .line_height(px(text::SM_LINE))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(
                            div()
                                .mt(px(vrcx_0_native_kit::theme::baseline_margins(
                                    &[(text::SM, text::SM_LINE), (text::XS, text::XS_LINE)],
                                    cx,
                                )[1]))
                                .text_size(px(text::XS))
                                .line_height(px(text::XS_LINE))
                                .text_color(p.get("content-tertiary"))
                                .child(count.unwrap_or_else(|| rows.len().to_string())),
                        ),
                )
                .child(grid)
                .into_any_element(),
        )
    }
}

impl Render for GroupsTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let running = self.status == Status::Running;
        let error = match &self.status {
            Status::Error(e) => e.clone(),
            _ => String::new(),
        };
        // `effectiveGroupSort`: the in-game order is only yours.
        let sort = if !self.is_me && self.sort == 2 {
            0
        } else {
            self.sort
        };
        let own_rows = self.loaded || self.status == Status::Ready;
        let mut slot = self.shown.take();
        let shown = cached(
            &mut slot,
            (self.revision, own_rows, sort, self.query.clone()),
            |(_, _, sort, query)| {
                let raw = if own_rows { &self.rows } else { &self.fallback };
                Shown::new(raw, &self.order, *sort, query, &self.user_id, self.is_me)
            },
        );
        self.shown = slot;
        let (filtered, sections) = (&shown.filtered, &shown.sections);
        let searching = !self.query.trim().is_empty();
        let endpoint = self.session.read(cx).endpoint.clone();

        let option_count = if self.is_me { 3 } else { 2 };
        let labels: Vec<SharedString> = GROUP_SORTS[..option_count]
            .iter()
            .map(|k| t(k, cx))
            .collect();
        let select = sort_select(
            "user-groups-sort",
            labels,
            sort.min(option_count - 1),
            running,
            {
                let this = this.clone();
                move |i, _, cx| {
                    this.update(cx, |tab, cx| {
                        tab.sort = i;
                        cx.notify();
                    })
                }
            },
        );
        let mut actions = Vec::new();
        if self.is_me {
            actions.push(
                toolbar_icon_button(
                    "user-groups-manage",
                    "settings-2",
                    t("dialog.user.groups.manage", cx),
                    false,
                    false,
                    false,
                    // `closeDialog(); navigate('/tools/my-groups')`.
                    |_, window, cx| {
                        crate::dialogs::host::close(super::DIALOG_ID, window, cx);
                        crate::entity::actions::navigate("tool-my-groups".to_string(), window, cx);
                    },
                )
                .into_any_element(),
            );
        }
        let header = search_header(
            "user-groups",
            vec![select],
            shown.total,
            filtered.len(),
            &self.query,
            &self.search,
            running,
            move |_, cx| this.update(cx, |tab, cx| tab.load(cx)),
            actions,
            cx,
        );

        let body: AnyElement = if (running && shown.total == 0) || !error.is_empty() {
            let title = t("dialog.user.empty.no_groups", cx);
            entity_list_state(
                "user-groups-state",
                &title,
                running && error.is_empty(),
                &error,
                cx,
            )
        } else if searching {
            if filtered.is_empty() {
                let title = t("dialog.user.empty.no_groups", cx);
                entity_list_state("user-groups-state", &title, false, "", cx)
            } else {
                let (rows, endpoint) = (filtered.clone(), endpoint.clone());
                windowed_grid(
                    child_id("user-groups-search", "grid"),
                    rows.len(),
                    Rc::default(),
                    move |i, _, cx| {
                        let (row, marks) = &rows[i];
                        group_card("user-groups-search", i, row, Some(*marks), &endpoint, cx)
                    },
                    window,
                    cx,
                )
            }
        } else if !sections.own.is_empty()
            || !sections.mutual.is_empty()
            || !sections.remaining.is_empty()
        {
            let limits = self.limits;
            let supporter = {
                let user = &self.session.read(cx).current_user;
                truthy(user.get("$isVRCPlus"))
                    || user
                        .get("tags")
                        .and_then(Value::as_array)
                        .is_some_and(|t| t.iter().any(|v| v.as_str() == Some("system_supporter")))
            };
            let own_count = count_text(
                sections.own.len(),
                if self.is_me { limits.owned } else { 0. },
            );
            let remaining_count = count_text(
                sections.remaining.len(),
                if !self.is_me {
                    0.
                } else if supporter {
                    limits.joined_plus
                } else {
                    limits.joined
                },
            );
            let parts = [
                self.section(
                    "user-groups-own",
                    t("dialog.user.groups.own_groups", cx),
                    &sections.own,
                    Some(own_count),
                    &endpoint,
                    window,
                    cx,
                ),
                self.section(
                    "user-groups-mutual",
                    t("dialog.user.groups.mutual_groups", cx),
                    &sections.mutual,
                    None,
                    &endpoint,
                    window,
                    cx,
                ),
                self.section(
                    "user-groups-rest",
                    t("dialog.user.groups.groups", cx),
                    &sections.remaining,
                    Some(remaining_count),
                    &endpoint,
                    window,
                    cx,
                ),
            ];
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .children(parts.into_iter().flatten())
                .into_any_element()
        } else {
            entity_blank(None, cx).into_any_element()
        };

        entity_dialog_tab_content("user-dialog-groups", window, cx)
            .max_h(px(800.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(header)
            .child(body)
    }
}

/// `UserDialogGroupsTab` for the dialog's user.
pub(super) fn groups_tab(
    d: &mut UserDialog,
    window: &mut Window,
    cx: &mut Context<UserDialog>,
) -> AnyElement {
    let tab = match d.tab_views.groups.clone() {
        Some(tab) => tab,
        None => {
            let (session, user_id, is_me) =
                (d.session.clone(), d.user_id.clone(), d.is_current_user(cx));
            let tab = cx.new(|cx| GroupsTab::new(session, user_id, is_me, window, cx));
            d.tab_views.groups = Some(tab.clone());
            tab
        }
    };
    // `profile` stands in until the first load lands.
    let fallback = (!tab.read(cx).loaded).then(|| {
        d.profile
            .as_ref()
            .map(|p| first_array(p, &["groups", "groupMemberships", "$groups"]))
            .unwrap_or_default()
    });
    tab.update(cx, |tab, cx| {
        if let Some(fallback) = fallback.filter(|f| *f != tab.fallback) {
            tab.fallback = fallback;
            tab.revision += 1;
        }
        // Groups changed since the list was read: yours, or this user's
        // (kicked or banned from here).
        if tab.groups_seen.changed() {
            tab.load(cx);
        }
    });
    tab.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_game_sort_follows_the_stored_order_then_names() {
        let rows = vec![
            json!({ "groupId": "grp_a", "name": "Alpha" }),
            json!({ "groupId": "grp_b", "name": "Beta" }),
            json!({ "groupId": "grp_c", "name": "Cat" }),
        ];
        let order = ["grp_c".to_string(), "grp_b".to_string()];
        let ids: Vec<String> = sort_rows(&rows, 2, &order)
            .iter()
            .map(group_id_for_row)
            .collect();
        assert_eq!(ids, ["grp_c", "grp_b", "grp_a"]);
    }

    #[test]
    fn shown_rows_are_split_matched_and_marked() {
        let raw = [
            json!({ "groupId": "grp_b", "name": "Beta", "ownerId": "usr_x" }),
            json!({ "groupId": "grp_a", "name": "Alpha", "mutualGroup": true }),
            json!({ "groupId": "grp_c", "name": "Cat" }),
        ];
        let ids = |rows: &[Value]| -> Vec<String> { rows.iter().map(group_id_for_row).collect() };
        let shown = Shown::new(&raw, &[], 0, "a", "usr_x", false);
        assert_eq!(shown.total, 3);
        assert_eq!(ids(&shown.sections.own), ["grp_b"]);
        assert_eq!(ids(&shown.sections.mutual), ["grp_a"]);
        assert_eq!(ids(&shown.sections.remaining), ["grp_c"]);
        let marks: Vec<(bool, bool)> = shown.filtered.iter().map(|(_, m)| *m).collect();
        assert_eq!(marks, [(false, true), (true, false), (false, false)]);
        assert!(Shown::new(&raw, &[], 0, "zzz", "usr_x", false)
            .filtered
            .is_empty());
    }
}
