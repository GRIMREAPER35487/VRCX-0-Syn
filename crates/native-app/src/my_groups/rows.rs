//! The data half of the My Groups page: `groupIdForRow` and
//! `sortUserGroupRows` (`userDialogGroupRows.ts`), `myGroupsRows.ts`,
//! `useMyGroupsPageState`'s `matchesSearch` and section layouts,
//! `useMyGroupsSectionPreferences`' keys, `myGroupsOrder.ts` and
//! `myGroupsBatchProgress.ts`.

use std::cmp::Ordering;

use serde_json::Value;

use crate::confusables::to_search_key;
use crate::entity::json::{first_text_of as first_text, text_of as text};

/// `GroupMemberVisibility`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Visible,
    Friends,
    Hidden,
}

impl Visibility {
    pub const ALL: [Visibility; 3] = [Visibility::Visible, Visibility::Friends, Visibility::Hidden];

    /// `memberVisibility(group)`: anything but friends and hidden is visible.
    pub fn of(value: &str) -> Self {
        match value {
            "friends" => Visibility::Friends,
            "hidden" => Visibility::Hidden,
            _ => Visibility::Visible,
        }
    }

    /// `visibilityLabelKeys`.
    pub fn label_key(self) -> &'static str {
        match self {
            Visibility::Visible => "dialog.group.actions.visibility_everyone",
            Visibility::Friends => "dialog.group.actions.visibility_friends",
            Visibility::Hidden => "dialog.group.actions.visibility_hidden",
        }
    }
}

/// One of the user's groups (`GroupProfileRecord` as the page reads it).
#[derive(Clone, Debug, PartialEq)]
pub struct GroupRow {
    /// `groupIdForRow(group)`.
    pub id: String,
    pub name: String,
    pub short_code: String,
    pub discriminator: String,
    pub member_count: Option<i64>,
    pub icon_url: String,
    pub banner_url: String,
    pub owner_id: String,
    pub visibility: Visibility,
}

/// `groupIdForRow`.
pub fn group_id_for_row(source: &Value) -> String {
    let nested = source.get("group");
    let nested = |key: &str| nested.and_then(|n| n.get(key));
    let explicit = first_text(&[
        source.get("groupId"),
        source.get("group_id"),
        nested("id"),
        nested("groupId"),
        nested("group_id"),
    ]);
    if !explicit.is_empty() {
        return explicit;
    }
    let direct = text(source.get("id"));
    if direct.starts_with("grp_") {
        direct
    } else {
        String::new()
    }
}

impl GroupRow {
    /// A row of `appVrchatGroupUserGroupsGet`, already shaped by the host.
    pub fn from_value(row: &Value) -> Option<GroupRow> {
        if !row.is_object() {
            return None;
        }
        let member_count = match row.get("memberCount") {
            Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
            _ => None,
        };
        let visibility = first_text(&[
            row.get("memberVisibility"),
            row.get("member_visibility"),
            row.pointer("/myMember/visibility"),
            row.pointer("/my_member/visibility"),
        ]);
        Some(GroupRow {
            id: group_id_for_row(row),
            name: text(row.get("name")),
            short_code: text(row.get("shortCode")),
            discriminator: text(row.get("discriminator")),
            member_count,
            icon_url: text(row.get("iconUrl")),
            banner_url: text(row.get("bannerUrl")),
            owner_id: text(row.get("ownerId")),
            visibility: Visibility::of(&visibility),
        })
    }

    /// `group.name || groupId`.
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }

    /// `shortCode` and `.discriminator`.
    pub fn code(&self) -> String {
        if self.short_code.is_empty() {
            String::new()
        } else if self.discriminator.is_empty() {
            self.short_code.clone()
        } else {
            format!("{}.{}", self.short_code, self.discriminator)
        }
    }
}

/// `isOwnGroup`.
pub fn is_own_group(group: &GroupRow, current_user_id: &str) -> bool {
    !group.owner_id.is_empty() && group.owner_id == current_user_id
}

/// `matchesSearch`: the trimmed query in the name or the short code.
pub fn matches_search(group: &GroupRow, query: &str) -> bool {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return true;
    }
    to_search_key(&group.name).contains(&to_search_key(&needle))
        || group.short_code.to_lowercase().contains(&needle)
}

/// `UserDialogGroupSort`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Alphabetical,
    Members,
    InGame,
}

impl Sort {
    pub const ALL: [Sort; 3] = [Sort::Alphabetical, Sort::Members, Sort::InGame];

    /// `userDialogGroupSortingOptions`' `name`.
    pub fn label_key(self) -> &'static str {
        match self {
            Sort::Alphabetical => "dialog.user.groups.sorting.alphabetical",
            Sort::Members => "dialog.user.groups.sorting.members",
            Sort::InGame => "dialog.user.groups.sorting.in_game",
        }
    }
}

/// `compareByName` (`localeCompare`, approximated case-insensitively with
/// lowercase first on a tie). Rows without a name compare equal.
fn compare_name(a: &GroupRow, b: &GroupRow) -> Ordering {
    if a.name.is_empty() && b.name.is_empty() {
        return Ordering::Equal;
    }
    a.name
        .to_lowercase()
        .cmp(&b.name.to_lowercase())
        .then_with(|| b.name.cmp(&a.name))
}

/// `compareByMemberCount`.
fn compare_members(a: &GroupRow, b: &GroupRow) -> Ordering {
    match (a.member_count, b.member_count) {
        (Some(a), Some(b)) => a.cmp(&b),
        _ => Ordering::Equal,
    }
}

/// `sortUserGroupRows`.
pub fn sort_rows(rows: &[GroupRow], sort: Sort, order: &[String]) -> Vec<GroupRow> {
    let rank = |row: &GroupRow| {
        order
            .iter()
            .position(|id| *id == row.id)
            .unwrap_or(usize::MAX)
    };
    let mut out = rows.to_vec();
    out.sort_by(|a, b| {
        let first = match sort {
            Sort::Alphabetical => compare_name(a, b),
            Sort::Members => compare_members(a, b),
            Sort::InGame => rank(a).cmp(&rank(b)).then_with(|| compare_name(a, b)),
        };
        first.then_with(|| compare_name(a, b))
    });
    out
}

/// `MyGroupsSectionKey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionKey {
    Own,
    Joined,
    Visible,
    Friends,
    Hidden,
    Pending,
    Blocked,
}

impl SectionKey {
    pub const ALL: [SectionKey; 7] = [
        SectionKey::Own,
        SectionKey::Joined,
        SectionKey::Visible,
        SectionKey::Friends,
        SectionKey::Hidden,
        SectionKey::Pending,
        SectionKey::Blocked,
    ];

    pub fn index(self) -> usize {
        match self {
            SectionKey::Own => 0,
            SectionKey::Joined => 1,
            SectionKey::Visible => 2,
            SectionKey::Friends => 3,
            SectionKey::Hidden => 4,
            SectionKey::Pending => 5,
            SectionKey::Blocked => 6,
        }
    }

    /// `sectionToggleKeys`.
    pub fn config_key(self) -> &'static str {
        match self {
            SectionKey::Own => "VRCX_MyGroupsOwnSectionOpen",
            SectionKey::Joined => "VRCX_MyGroupsJoinedSectionOpen",
            SectionKey::Visible => "VRCX_MyGroupsVisibleSectionOpen",
            SectionKey::Friends => "VRCX_MyGroupsFriendsSectionOpen",
            SectionKey::Hidden => "VRCX_MyGroupsHiddenSectionOpen",
            SectionKey::Pending => "VRCX_MyGroupsPendingSectionOpen",
            SectionKey::Blocked => "VRCX_MyGroupsBlockedSectionOpen",
        }
    }

    /// `sectionDefaults`.
    pub fn default_open(self) -> bool {
        !matches!(self, SectionKey::Blocked)
    }

    /// `sectionTitles`' key.
    pub fn title_key(self) -> &'static str {
        match self {
            SectionKey::Own => "view.my_groups.section_own",
            SectionKey::Joined => "view.my_groups.section_joined",
            SectionKey::Visible => "view.my_groups.section_visible",
            SectionKey::Friends => "view.my_groups.section_friends",
            SectionKey::Hidden => "view.my_groups.section_hidden",
            SectionKey::Pending => "view.my_groups.section_pending",
            SectionKey::Blocked => "view.my_groups.section_blocked",
        }
    }
}

/// `MyGroupsGroupBy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupBy {
    Ownership,
    Visibility,
}

impl GroupBy {
    /// `groupByOptions`, in their order.
    pub const ALL: [GroupBy; 2] = [GroupBy::Ownership, GroupBy::Visibility];

    /// `GROUP_BY_KEY`.
    pub const CONFIG_KEY: &'static str = "VRCX_MyGroupsGroupBy";

    /// The stored value: anything but `visibility` is ownership.
    pub fn from_config(value: &str) -> Self {
        if value == "visibility" {
            GroupBy::Visibility
        } else {
            GroupBy::Ownership
        }
    }

    pub fn value(self) -> &'static str {
        match self {
            GroupBy::Ownership => "ownership",
            GroupBy::Visibility => "visibility",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            GroupBy::Ownership => "view.my_groups.group_by_ownership",
            GroupBy::Visibility => "view.my_groups.group_by_visibility",
        }
    }

    /// `sectionLayouts[groupBy].keys`.
    fn keys(self) -> &'static [SectionKey] {
        match self {
            GroupBy::Ownership => &[SectionKey::Own, SectionKey::Joined],
            GroupBy::Visibility => &[SectionKey::Hidden, SectionKey::Friends, SectionKey::Visible],
        }
    }

    /// `sectionLayouts[groupBy].keyOf`.
    fn key_of(self, group: &GroupRow, current_user_id: &str) -> SectionKey {
        match self {
            GroupBy::Ownership if is_own_group(group, current_user_id) => SectionKey::Own,
            GroupBy::Ownership => SectionKey::Joined,
            GroupBy::Visibility => match group.visibility {
                Visibility::Hidden => SectionKey::Hidden,
                Visibility::Friends => SectionKey::Friends,
                Visibility::Visible => SectionKey::Visible,
            },
        }
    }
}

/// The group sections of `useMyGroupsPageState`: the visible groups split
/// by the layout of `group_by`, each in the visible order, in the layout's
/// section order, empty ones left out.
pub fn group_sections(
    visible: &[GroupRow],
    current_user_id: &str,
    group_by: GroupBy,
) -> Vec<(SectionKey, Vec<GroupRow>)> {
    group_by
        .keys()
        .iter()
        .filter_map(|key| {
            let groups: Vec<GroupRow> = visible
                .iter()
                .filter(|g| group_by.key_of(g, current_user_id) == *key)
                .cloned()
                .collect();
            (!groups.is_empty()).then_some((*key, groups))
        })
        .collect()
}

/// `normalizeGroupOrder`: the stored order's known groups, then the rest.
pub fn normalize_group_order(order: &[String], group_ids: &[String]) -> Vec<String> {
    let valid: std::collections::HashSet<&String> = group_ids.iter().collect();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for id in order {
        if valid.contains(id) && seen.insert(id.clone()) {
            out.push(id.clone());
        }
    }
    for id in group_ids {
        if seen.insert(id.clone()) {
            out.push(id.clone());
        }
    }
    out
}

/// `moveGroupInOrder`: `None` when nothing moves.
pub fn move_group_in_order(
    order: &[String],
    group_id: &str,
    to_index: usize,
) -> Option<Vec<String>> {
    let from = order.iter().position(|id| id == group_id)?;
    if to_index >= order.len() || from == to_index {
        return None;
    }
    let mut next = order.to_vec();
    let moved = next.remove(from);
    next.insert(to_index, moved);
    Some(next)
}

/// `GroupOrderEdge`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
}

/// `moveGroupToEdge`.
pub fn move_group_to_edge(order: &[String], group_id: &str, edge: Edge) -> Option<Vec<String>> {
    let to = match edge {
        Edge::Top => 0,
        Edge::Bottom => order.len().checked_sub(1)?,
    };
    move_group_in_order(order, group_id, to)
}

/// `resolveMyGroupsBatchProgress`: the progress a runtime event reports
/// for the signed-in account's batch. `previous` stands for the web's
/// `previousEventCount`: the event that was there before the batch began,
/// which is not progress of this one.
pub fn resolve_batch_progress(
    busy: bool,
    current_endpoint: &str,
    current_user_id: &str,
    event: Option<&Value>,
    previous: Option<&Value>,
) -> Option<(u32, u32)> {
    let payload = event?;
    if !busy || previous == Some(payload) {
        return None;
    }
    let owner = payload.get("ownerUserId")?.as_str()?;
    let endpoint = payload.get("endpoint")?.as_str()?;
    let completed = payload.get("completed")?.as_u64()?;
    let total = payload.get("total")?.as_u64()?;
    if owner != current_user_id || endpoint != current_endpoint {
        return None;
    }
    Some((completed as u32, total as u32))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn row(id: &str, name: &str, members: Option<i64>, owner: &str) -> GroupRow {
        GroupRow {
            id: id.into(),
            name: name.into(),
            short_code: String::new(),
            discriminator: String::new(),
            member_count: members,
            icon_url: String::new(),
            banner_url: String::new(),
            owner_id: owner.into(),
            visibility: Visibility::Visible,
        }
    }

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn order_keeps_known_groups_then_appends_the_rest() {
        let order = ids(&["b", "x", "b", "a"]);
        let groups = ids(&["a", "b", "c"]);
        assert_eq!(
            normalize_group_order(&order, &groups),
            ids(&["b", "a", "c"])
        );
        assert_eq!(normalize_group_order(&[], &groups), groups);
    }

    #[test]
    fn moving_in_the_order() {
        let order = ids(&["a", "b", "c"]);
        assert_eq!(
            move_group_in_order(&order, "a", 2),
            Some(ids(&["b", "c", "a"]))
        );
        assert_eq!(
            move_group_in_order(&order, "c", 0),
            Some(ids(&["c", "a", "b"]))
        );
        assert_eq!(move_group_in_order(&order, "b", 1), None);
        assert_eq!(move_group_in_order(&order, "z", 1), None);
        assert_eq!(move_group_in_order(&order, "a", 3), None);
    }

    #[test]
    fn group_id_prefers_the_explicit_id() {
        assert_eq!(
            group_id_for_row(&json!({"groupId": "grp_1", "id": "gmem_9"})),
            "grp_1"
        );
        assert_eq!(
            group_id_for_row(&json!({"group": {"id": "grp_2"}})),
            "grp_2"
        );
        assert_eq!(group_id_for_row(&json!({"id": "grp_3"})), "grp_3");
        assert_eq!(group_id_for_row(&json!({"id": "gmem_3"})), "");
    }

    #[test]
    fn rows_read_the_visibility_and_code() {
        let row = GroupRow::from_value(&json!({
            "id": "grp_1", "groupId": "grp_1", "name": " Fun ", "shortCode": "FUN",
            "discriminator": "1234", "memberCount": 12, "ownerId": "usr_me",
            "myMember": {"visibility": "friends"}
        }))
        .unwrap();
        assert_eq!(row.name, "Fun");
        assert_eq!(row.code(), "FUN.1234");
        assert_eq!(row.member_count, Some(12));
        assert_eq!(row.visibility, Visibility::Friends);
        assert!(is_own_group(&row, "usr_me"));
        assert!(!is_own_group(&row, "usr_other"));
        assert_eq!(Visibility::of("anything"), Visibility::Visible);
    }

    #[test]
    fn search_matches_name_and_short_code() {
        let mut g = row("grp_1", "Night Owls", None, "");
        g.short_code = "OWL".into();
        assert!(matches_search(&g, ""));
        assert!(matches_search(&g, "  "));
        assert!(matches_search(&g, " night "));
        assert!(matches_search(&g, "owl"));
        assert!(!matches_search(&g, "day"));
    }

    #[test]
    fn sorting_by_name_members_and_in_game_order() {
        let rows = vec![
            row("grp_c", "Cats", Some(5), ""),
            row("grp_a", "apples", Some(50), ""),
            row("grp_b", "Bees", Some(20), ""),
        ];
        let names = |v: Vec<GroupRow>| v.into_iter().map(|g| g.id).collect::<Vec<_>>();
        assert_eq!(
            names(sort_rows(&rows, Sort::Alphabetical, &[])),
            ids(&["grp_a", "grp_b", "grp_c"])
        );
        assert_eq!(
            names(sort_rows(&rows, Sort::Members, &[])),
            ids(&["grp_c", "grp_b", "grp_a"])
        );
        let order = ids(&["grp_c", "grp_a"]);
        assert_eq!(
            names(sort_rows(&rows, Sort::InGame, &order)),
            ids(&["grp_c", "grp_a", "grp_b"])
        );
    }

    #[test]
    fn sections_split_own_from_joined() {
        let rows = vec![
            row("grp_a", "A", None, "usr_me"),
            row("grp_b", "B", None, "usr_x"),
        ];
        let sections = group_sections(&rows, "usr_me", GroupBy::Ownership);
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].0, SectionKey::Own);
        assert_eq!(sections[1].1[0].id, "grp_b");
        let only_joined = group_sections(&rows[1..], "usr_me", GroupBy::Ownership);
        assert_eq!(only_joined.len(), 1);
        assert_eq!(only_joined[0].0, SectionKey::Joined);
    }

    #[test]
    fn sections_by_visibility_put_hidden_first() {
        let mut hidden = row("grp_h", "H", None, "");
        hidden.visibility = Visibility::Hidden;
        let mut friends = row("grp_f", "F", None, "");
        friends.visibility = Visibility::Friends;
        let rows = vec![row("grp_v", "V", None, ""), friends, hidden];
        let keys: Vec<SectionKey> = group_sections(&rows, "", GroupBy::Visibility)
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        assert_eq!(
            keys,
            vec![SectionKey::Hidden, SectionKey::Friends, SectionKey::Visible]
        );
        assert_eq!(GroupBy::from_config("visibility"), GroupBy::Visibility);
        assert_eq!(GroupBy::from_config("junk"), GroupBy::Ownership);
    }

    #[test]
    fn moving_to_an_edge() {
        let order = ids(&["a", "b", "c"]);
        assert_eq!(
            move_group_to_edge(&order, "c", Edge::Top),
            Some(ids(&["c", "a", "b"]))
        );
        assert_eq!(
            move_group_to_edge(&order, "a", Edge::Bottom),
            Some(ids(&["b", "c", "a"]))
        );
        assert_eq!(move_group_to_edge(&order, "a", Edge::Top), None);
        assert_eq!(move_group_to_edge(&[], "a", Edge::Bottom), None);
    }

    #[test]
    fn batch_progress_needs_a_new_event_for_this_account() {
        let event = json!({"ownerUserId": "usr_me", "endpoint": "e", "completed": 2, "total": 5});
        let old = json!({"ownerUserId": "usr_me", "endpoint": "e", "completed": 1, "total": 5});
        assert_eq!(
            resolve_batch_progress(true, "e", "usr_me", Some(&event), Some(&old)),
            Some((2, 5))
        );
        assert_eq!(
            resolve_batch_progress(true, "e", "usr_me", Some(&event), Some(&event)),
            None
        );
        assert_eq!(
            resolve_batch_progress(false, "e", "usr_me", Some(&event), None),
            None
        );
        assert_eq!(
            resolve_batch_progress(true, "e", "usr_other", Some(&event), None),
            None
        );
        assert_eq!(
            resolve_batch_progress(true, "other", "usr_me", Some(&event), None),
            None
        );
        assert_eq!(
            resolve_batch_progress(true, "e", "usr_me", Some(&json!({"completed": 1})), None),
            None
        );
    }
}
