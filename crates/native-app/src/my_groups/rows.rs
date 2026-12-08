//! The data half of the My Groups page: `groupIdForRow` and
//! `sortUserGroupRows` (`userDialogGroupRows.ts`), `useMyGroupsPageState`'s
//! `isOwnGroup`, `matchesSearch` and sections, `myGroupsOrder.ts` and
//! `myGroupsBatchProgress.ts`.

use std::cmp::Ordering;

use serde_json::Value;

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

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn first_text(candidates: &[Option<&Value>]) -> String {
    candidates
        .iter()
        .map(|v| text(*v))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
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
    if query.is_empty() {
        return true;
    }
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return true;
    }
    group.name.to_lowercase().contains(&needle) || group.short_code.to_lowercase().contains(&needle)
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
    Pending,
    Blocked,
}

impl SectionKey {
    pub const ALL: [SectionKey; 4] = [
        SectionKey::Own,
        SectionKey::Joined,
        SectionKey::Pending,
        SectionKey::Blocked,
    ];

    pub fn index(self) -> usize {
        match self {
            SectionKey::Own => 0,
            SectionKey::Joined => 1,
            SectionKey::Pending => 2,
            SectionKey::Blocked => 3,
        }
    }

    /// `sectionToggleKeys`.
    pub fn config_key(self) -> &'static str {
        match self {
            SectionKey::Own => "VRCX_MyGroupsOwnSectionOpen",
            SectionKey::Joined => "VRCX_MyGroupsJoinedSectionOpen",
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
            SectionKey::Pending => "view.my_groups.section_pending",
            SectionKey::Blocked => "view.my_groups.section_blocked",
        }
    }
}

/// The own and joined sections of `useMyGroupsPageState`: the groups the
/// user owns and the rest, each in the visible order, empty ones left out.
pub fn split_sections(
    visible: &[GroupRow],
    current_user_id: &str,
) -> Vec<(SectionKey, Vec<GroupRow>)> {
    let (own, joined): (Vec<GroupRow>, Vec<GroupRow>) = visible
        .iter()
        .cloned()
        .partition(|g| is_own_group(g, current_user_id));
    [(SectionKey::Own, own), (SectionKey::Joined, joined)]
        .into_iter()
        .filter(|(_, groups)| !groups.is_empty())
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
        let sections = split_sections(&rows, "usr_me");
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].0, SectionKey::Own);
        assert_eq!(sections[1].1[0].id, "grp_b");
        let only_joined = split_sections(&rows[1..], "usr_me");
        assert_eq!(only_joined.len(), 1);
        assert_eq!(only_joined[0].0, SectionKey::Joined);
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
