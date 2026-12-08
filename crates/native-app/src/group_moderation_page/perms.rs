//! `groupDialogUtils.ts`'s moderation permissions: `hasGroupPermission`,
//! `groupModerationTabPermissions`, `hasAnyGroupModerationPermission` and
//! `getGroupRoleNameMap`.

use serde_json::Value;

/// `GroupModerationTabValue`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Members,
    Bans,
    Invites,
    Requests,
    Blocked,
    Logs,
}

impl Tab {
    pub const ALL: [Tab; 6] = [
        Tab::Members,
        Tab::Bans,
        Tab::Invites,
        Tab::Requests,
        Tab::Blocked,
        Tab::Logs,
    ];

    /// `GROUP_MODERATION_TAB_PERMISSIONS`.
    pub fn permissions(self) -> &'static [&'static str] {
        match self {
            Tab::Members => &[
                "group-members-manage",
                "group-members-remove",
                "group-bans-manage",
                "group-roles-assign",
            ],
            Tab::Bans => &["group-bans-manage"],
            Tab::Invites => &["group-invites-manage"],
            Tab::Requests => &["group-members-manage"],
            Tab::Blocked => &["group-bans-manage"],
            Tab::Logs => &["group-audit-view"],
        }
    }

    /// `GROUP_MODERATION_TAB_LABELS`.
    pub fn label_key(self) -> &'static str {
        match self {
            Tab::Members => "dialog.group_member_moderation.members",
            Tab::Bans => "dialog.group_member_moderation.bans",
            Tab::Invites => "dialog.group_member_moderation.invites",
            Tab::Requests => "dialog.group_member_moderation.join_requests",
            Tab::Blocked => "dialog.group_member_moderation.blocked_requests",
            Tab::Logs => "dialog.group_member_moderation.logs",
        }
    }

    /// The tab's value (`GroupModerationTabValue`), used in file names and
    /// action keys.
    pub fn value(self) -> &'static str {
        match self {
            Tab::Members => "members",
            Tab::Bans => "bans",
            Tab::Invites => "invites",
            Tab::Requests => "requests",
            Tab::Blocked => "blocked",
            Tab::Logs => "logs",
        }
    }
}

fn strings(value: Option<&Value>) -> Vec<&str> {
    value
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

/// `hasGroupPermission(group, permission)`: the member's own permissions
/// or those of their roles.
pub fn has_group_permission(group: &Value, permission: &str) -> bool {
    let my_member = group.get("myMember").filter(|m| m.is_object());
    let direct = strings(my_member.and_then(|m| m.get("permissions")));
    if direct.iter().any(|p| *p == "*" || *p == permission) {
        return true;
    }
    let role_ids = strings(my_member.and_then(|m| m.get("roleIds")));
    group
        .get("roles")
        .and_then(Value::as_array)
        .map(|roles| {
            roles
                .iter()
                .filter(|role| {
                    role.get("id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| role_ids.contains(&id))
                })
                .any(|role| {
                    strings(role.get("permissions"))
                        .iter()
                        .any(|p| *p == "*" || *p == permission)
                })
        })
        .unwrap_or(false)
}

/// `hasGroupModerationPermission`.
pub fn has_group_moderation_permission(group: &Value) -> bool {
    Tab::ALL
        .iter()
        .flat_map(|tab| tab.permissions())
        .any(|permission| has_group_permission(group, permission))
}

/// `hasAnyGroupModerationPermission`.
pub fn has_any_moderation_permission(permissions: &[String]) -> bool {
    if permissions.iter().any(|p| p == "*") {
        return true;
    }
    Tab::ALL
        .iter()
        .flat_map(|tab| tab.permissions())
        .any(|permission| permissions.iter().any(|p| p == permission))
}

/// `getGroupRoleNameMap`, in the group's role order.
pub fn role_names(group: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for role in group
        .get("roles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(id) = role
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let name = role
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Role")
            .to_string();
        match out.iter_mut().find(|(existing, _)| existing == id) {
            Some(entry) => entry.1 = name,
            None => out.push((id.to_string(), name)),
        }
    }
    out
}

/// One tab of `getGroupModerationTabs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabInfo {
    pub tab: Tab,
    pub disabled: bool,
}

/// `getGroupModerationTabs(t, group)`.
pub fn tabs_for(group: Option<&Value>) -> Vec<TabInfo> {
    Tab::ALL
        .iter()
        .map(|tab| TabInfo {
            tab: *tab,
            disabled: group.is_some_and(|group| {
                let permissions = tab.permissions();
                !permissions.is_empty()
                    && !permissions.iter().any(|p| has_group_permission(group, p))
            }),
        })
        .collect()
}

/// `resolveGroupModerationActiveTab`: the tab when enabled, else the first
/// enabled one, else none.
pub fn resolve_active_tab(active: Tab, tabs: &[TabInfo]) -> Option<Tab> {
    match tabs.iter().find(|t| t.tab == active) {
        Some(t) if !t.disabled => Some(t.tab),
        _ => tabs.iter().find(|t| !t.disabled).map(|t| t.tab),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn group() -> Value {
        json!({
            "roles": [
                {"id": "grol_1", "name": "Mod", "permissions": ["group-bans-manage"]},
                {"id": "grol_2", "name": "", "permissions": []},
                {"id": "grol_3", "name": "Admin", "permissions": ["*"]}
            ],
            "myMember": {"roleIds": ["grol_1"], "permissions": ["group-audit-view"]}
        })
    }

    #[test]
    fn permissions_come_from_the_member_or_their_roles() {
        let group = group();
        assert!(has_group_permission(&group, "group-audit-view"));
        assert!(has_group_permission(&group, "group-bans-manage"));
        assert!(!has_group_permission(&group, "group-invites-manage"));
        let admin =
            json!({"roles": [{"id": "r", "permissions": ["*"]}], "myMember": {"roleIds": ["r"]}});
        assert!(has_group_permission(&admin, "anything"));
        let star = json!({"myMember": {"permissions": ["*"]}});
        assert!(has_group_permission(&star, "anything"));
        assert!(!has_group_permission(&json!({}), "x"));
    }

    #[test]
    fn tabs_disable_without_permission() {
        let tabs = tabs_for(Some(&group()));
        let enabled: Vec<_> = tabs.iter().filter(|t| !t.disabled).map(|t| t.tab).collect();
        assert_eq!(enabled, [Tab::Members, Tab::Bans, Tab::Blocked, Tab::Logs]);
        assert!(tabs_for(None).iter().all(|t| !t.disabled));
    }

    #[test]
    fn active_tab_falls_back_to_the_first_enabled() {
        let tabs = tabs_for(Some(&group()));
        assert_eq!(resolve_active_tab(Tab::Bans, &tabs), Some(Tab::Bans));
        assert_eq!(resolve_active_tab(Tab::Invites, &tabs), Some(Tab::Members));
        let none = tabs_for(Some(&json!({"myMember": {}})));
        assert_eq!(resolve_active_tab(Tab::Members, &none), None);
    }

    #[test]
    fn overview_permissions() {
        assert!(has_any_moderation_permission(&["*".to_string()]));
        assert!(has_any_moderation_permission(&[
            "group-audit-view".to_string()
        ]));
        assert!(!has_any_moderation_permission(&[
            "group-posts-manage".to_string()
        ]));
        assert!(!has_any_moderation_permission(&[]));
        assert!(has_group_moderation_permission(&group()));
    }

    #[test]
    fn role_names_default_and_dedupe() {
        let names = role_names(&group());
        assert_eq!(names[0], ("grol_1".to_string(), "Mod".to_string()));
        assert_eq!(names[1], ("grol_2".to_string(), "Role".to_string()));
        assert_eq!(names.len(), 3);
    }
}
