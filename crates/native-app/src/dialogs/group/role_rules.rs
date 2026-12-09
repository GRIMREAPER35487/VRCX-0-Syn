//! `groupRoleRules.ts`: who may edit, delete, reorder or take which group
//! role, the role form and its request body. No UI here;
//! [`super::roles_dialog`] draws it. Roles are the API's JSON records.

use serde_json::Value;
use vrcx_0_contracts::vrchat_requests::GroupRoleMutation;

pub const GROUP_ROLE_NAME_MAX: usize = 64;
pub const GROUP_ROLE_DESCRIPTION_MAX: usize = 512;

/// `GroupPermissionDefinition`.
#[derive(Clone, Debug, PartialEq)]
pub struct PermissionDefinition {
    pub name: String,
    pub display_name: String,
    pub help: String,
    pub is_management_permission: bool,
    pub allowed_to_add: bool,
}

/// `GroupRoleForm`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoleForm {
    pub name: String,
    pub description: String,
    pub is_self_assignable: bool,
    pub is_added_on_join: bool,
    pub requires_two_factor: bool,
    pub requires_purchase: bool,
    pub permissions: Vec<String>,
}

/// `GroupRoleViewer`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Viewer {
    pub can_manage: bool,
    pub can_manage_default_role: bool,
    pub can_assign_roles: bool,
    pub my_role_ids: Vec<String>,
    pub is_member: bool,
}

/// `GroupRoleEditability`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Editability {
    pub read_only: bool,
    pub details_read_only: bool,
    pub flags_read_only: bool,
    pub permissions_read_only: bool,
}

/// `stringList`: the string items of an array.
pub fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn text<'a>(role: &'a Value, key: &str) -> &'a str {
    role.get(key).and_then(Value::as_str).unwrap_or("")
}

fn flag(role: &Value, key: &str) -> bool {
    role.get(key).and_then(Value::as_bool) == Some(true)
}

pub fn role_id(role: &Value) -> &str {
    text(role, "id")
}

fn role_order(role: &Value) -> f64 {
    role.get("order").and_then(Value::as_f64).unwrap_or(0.)
}

/// `sortGroupRoles`: by `order`, stable.
pub fn sort_group_roles(roles: &[Value]) -> Vec<Value> {
    let mut sorted = roles.to_vec();
    sorted.sort_by(|a, b| role_order(a).total_cmp(&role_order(b)));
    sorted
}

/// `isOwnerRole`.
pub fn is_owner_role(role: &Value) -> bool {
    role.get("permissions")
        .and_then(Value::as_array)
        .is_some_and(|rows| rows.iter().any(|p| p.as_str() == Some("*")))
}

/// `isDefaultRole`.
pub fn is_default_role(role: &Value) -> bool {
    flag(role, "defaultRole")
}

/// `myHighestRoleOrder`: the lowest `order` among the viewer's roles
/// (`Infinity` for none).
pub fn my_highest_role_order(roles: &[Value], my_role_ids: &[String]) -> f64 {
    roles
        .iter()
        .filter(|r| {
            let id = role_id(r);
            !id.is_empty() && my_role_ids.iter().any(|m| m == id)
        })
        .map(role_order)
        .fold(f64::INFINITY, f64::min)
}

/// `canModifyRole`.
pub fn can_modify_role(role: &Value, roles: &[Value], viewer: &Viewer) -> bool {
    if is_default_role(role) {
        return true;
    }
    if is_owner_role(role) {
        let id = role_id(role);
        return !id.is_empty() && viewer.my_role_ids.iter().any(|m| m == id);
    }
    role_order(role) > my_highest_role_order(roles, &viewer.my_role_ids)
}

/// `isLockedRole`.
pub fn is_locked_role(role: &Value, roles: &[Value], viewer: &Viewer) -> bool {
    is_default_role(role) || is_owner_role(role) || !can_modify_role(role, roles, viewer)
}

/// `groupRoleEditability`: `role` is `None` for a new role.
pub fn group_role_editability(
    role: Option<&Value>,
    roles: &[Value],
    viewer: &Viewer,
) -> Editability {
    let is_default = role.is_some_and(is_default_role);
    let is_owner = role.is_some_and(is_owner_role);
    let read_only = (if is_default {
        !viewer.can_manage_default_role
    } else {
        !viewer.can_manage
    }) || role.is_some_and(|r| !can_modify_role(r, roles, viewer));
    let details_read_only = read_only || is_default;
    Editability {
        read_only,
        details_read_only,
        flags_read_only: details_read_only || is_owner,
        permissions_read_only: read_only || is_owner,
    }
}

/// `canToggleOwnRole`.
pub fn can_toggle_own_role(role: &Value, roles: &[Value], viewer: &Viewer) -> bool {
    if !viewer.is_member || is_default_role(role) || is_owner_role(role) {
        return false;
    }
    flag(role, "isSelfAssignable")
        || (viewer.can_assign_roles
            && role_order(role) > my_highest_role_order(roles, &viewer.my_role_ids))
}

/// `groupRoleForm`.
pub fn group_role_form(role: Option<&Value>) -> RoleForm {
    let Some(role) = role else {
        return RoleForm::default();
    };
    RoleForm {
        name: text(role, "name").to_string(),
        description: text(role, "description").to_string(),
        is_self_assignable: flag(role, "isSelfAssignable"),
        is_added_on_join: flag(role, "isAddedOnJoin"),
        requires_two_factor: flag(role, "requiresTwoFactor"),
        requires_purchase: flag(role, "requiresPurchase"),
        permissions: string_list(role.get("permissions")),
    }
}

/// `groupRoleMutation`: only the parts the viewer may change.
pub fn group_role_mutation(form: &RoleForm, editability: &Editability) -> GroupRoleMutation {
    let mut mutation = GroupRoleMutation::default();
    if !editability.details_read_only {
        mutation.name = Some(form.name.trim().to_string());
        mutation.description = Some(form.description.trim().to_string());
        mutation.requires_two_factor = Some(form.requires_two_factor);
    }
    if !editability.flags_read_only {
        mutation.is_self_assignable = Some(form.is_self_assignable);
        mutation.is_added_on_join = Some(form.is_added_on_join);
        mutation.requires_purchase = Some(form.requires_purchase);
    }
    if !editability.permissions_read_only {
        mutation.permissions = Some(
            form.permissions
                .iter()
                .filter(|p| *p != "*")
                .cloned()
                .collect(),
        );
    }
    mutation
}

/// `groupPermissionDefinitions`: the API's permission list without `*`.
pub fn group_permission_definitions(value: &Value) -> Vec<PermissionDefinition> {
    value
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter(|p| p.is_object())
                .map(|p| PermissionDefinition {
                    name: text(p, "name").to_string(),
                    display_name: text(p, "displayName").to_string(),
                    help: text(p, "help").to_string(),
                    is_management_permission: flag(p, "isManagementPermission"),
                    allowed_to_add: flag(p, "allowedToAdd"),
                })
                .filter(|p| !p.name.is_empty() && p.name != "*")
                .collect()
        })
        .unwrap_or_default()
}

/// `viewOnlyPermissionDefinitions`: the permissions the roles use, sorted,
/// none addable.
pub fn view_only_permission_definitions(roles: &[Value]) -> Vec<PermissionDefinition> {
    let mut names: Vec<String> = roles
        .iter()
        .flat_map(|r| string_list(r.get("permissions")))
        .filter(|n| n != "*")
        .collect();
    names.sort();
    names.dedup();
    names
        .into_iter()
        .map(|name| PermissionDefinition {
            display_name: name.clone(),
            name,
            help: String::new(),
            is_management_permission: false,
            allowed_to_add: false,
        })
        .collect()
}

/// `planGroupRoleReorder`: the `order` each moved role takes when `active`
/// is dropped on `over`, or `None` when nothing moves or a locked role
/// would.
pub fn plan_group_role_reorder(
    sorted_roles: &[Value],
    section_role_ids: &[String],
    active_id: &str,
    over_id: &str,
    viewer: &Viewer,
) -> Option<Vec<(String, i64)>> {
    let from = section_role_ids.iter().position(|id| id == active_id)?;
    let to = section_role_ids.iter().position(|id| id == over_id)?;
    if from == to {
        return None;
    }
    let mut next = section_role_ids.to_vec();
    let moved = next.remove(from);
    next.insert(to, moved);
    let mut cursor = 0;
    let reordered: Vec<&Value> = sorted_roles
        .iter()
        .map(|role| {
            let id = role_id(role);
            if !id.is_empty() && section_role_ids.iter().any(|s| s == id) {
                let replacement = sorted_roles
                    .iter()
                    .find(|r| role_id(r) == next[cursor])
                    .unwrap_or(role);
                cursor += 1;
                replacement
            } else {
                role
            }
        })
        .collect();
    let locked_moved = reordered.iter().enumerate().any(|(index, role)| {
        role_id(role) != role_id(&sorted_roles[index]) && is_locked_role(role, sorted_roles, viewer)
    });
    if locked_moved {
        return None;
    }
    Some(
        reordered
            .iter()
            .enumerate()
            .filter(|(index, role)| {
                !role_id(role).is_empty() && role_id(role) != role_id(&sorted_roles[*index])
            })
            .map(|(index, role)| {
                (
                    role_id(role).to_string(),
                    role_order(&sorted_roles[index]) as i64,
                )
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn roles() -> Vec<Value> {
        vec![
            json!({"id": "grol_owner", "order": 0, "permissions": ["*"]}),
            json!({"id": "grol_admin", "order": 1, "isManagementRole": true,
                   "permissions": ["group-roles-manage"]}),
            json!({"id": "grol_mod", "order": 2, "isManagementRole": true,
                   "permissions": ["group-members-manage"]}),
            json!({"id": "grol_fan", "order": 3, "isSelfAssignable": true}),
            json!({"id": "grol_guest", "order": 4}),
            json!({"id": "grol_member", "order": 5, "defaultRole": true}),
        ]
    }

    fn role(id: &str) -> Value {
        roles().into_iter().find(|r| role_id(r) == id).unwrap()
    }

    fn admin() -> Viewer {
        Viewer {
            can_manage: true,
            can_manage_default_role: true,
            can_assign_roles: true,
            my_role_ids: vec!["grol_admin".into()],
            is_member: true,
        }
    }

    #[test]
    fn only_lets_managers_edit_roles_ranked_below_their_own() {
        let all = roles();
        let edit = |id: &str, viewer: &Viewer| {
            group_role_editability(Some(&role(id)), &all, viewer).read_only
        };
        assert!(!edit("grol_mod", &admin()));
        assert!(edit("grol_admin", &admin()));
        assert!(edit("grol_owner", &admin()));
        assert!(edit(
            "grol_mod",
            &Viewer {
                can_manage: false,
                ..admin()
            }
        ));
    }

    #[test]
    fn limits_the_default_role_to_permission_changes() {
        let all = roles();
        let member = role("grol_member");
        let editability = group_role_editability(Some(&member), &all, &admin());
        assert_eq!(
            editability,
            Editability {
                read_only: false,
                details_read_only: true,
                flags_read_only: true,
                permissions_read_only: false,
            }
        );
        let form = RoleForm {
            permissions: vec!["group-galleries-manage".into()],
            ..group_role_form(Some(&member))
        };
        assert_eq!(
            group_role_mutation(&form, &editability),
            GroupRoleMutation {
                permissions: Some(vec!["group-galleries-manage".into()]),
                ..Default::default()
            }
        );
    }

    #[test]
    fn sends_trimmed_details_flags_and_permissions_for_an_editable_role() {
        let all = roles();
        let guest = role("grol_guest");
        let form = RoleForm {
            name: " Guests ".into(),
            description: " Visitors ".into(),
            is_added_on_join: true,
            permissions: vec!["*".into(), "group-instance-join".into()],
            ..group_role_form(Some(&guest))
        };
        assert_eq!(
            group_role_mutation(&form, &group_role_editability(Some(&guest), &all, &admin())),
            GroupRoleMutation {
                name: Some("Guests".into()),
                description: Some("Visitors".into()),
                requires_two_factor: Some(false),
                is_self_assignable: Some(false),
                is_added_on_join: Some(true),
                requires_purchase: Some(false),
                permissions: Some(vec!["group-instance-join".into()]),
                order: None,
            }
        );
    }

    #[test]
    fn offers_self_assignment_for_self_assignable_or_assignable_lower_roles() {
        let all = roles();
        let plain = Viewer {
            can_manage: false,
            can_manage_default_role: false,
            can_assign_roles: false,
            my_role_ids: Vec::new(),
            is_member: true,
        };
        assert!(can_toggle_own_role(&role("grol_fan"), &all, &plain));
        assert!(!can_toggle_own_role(&role("grol_guest"), &all, &plain));
        assert!(can_toggle_own_role(&role("grol_guest"), &all, &admin()));
        assert!(!can_toggle_own_role(&role("grol_member"), &all, &admin()));
        assert!(!can_toggle_own_role(
            &role("grol_fan"),
            &all,
            &Viewer {
                is_member: false,
                ..plain
            }
        ));
    }

    #[test]
    fn swaps_orders_inside_a_section_and_refuses_to_move_locked_roles() {
        let all = roles();
        let section: Vec<String> = ["grol_fan", "grol_guest", "grol_member"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            plan_group_role_reorder(&all, &section, "grol_guest", "grol_fan", &admin()),
            Some(vec![("grol_guest".into(), 3), ("grol_fan".into(), 4)])
        );
        assert_eq!(
            plan_group_role_reorder(&all, &section, "grol_member", "grol_fan", &admin()),
            None
        );
    }

    #[test]
    fn view_only_permissions_are_sorted_and_unique() {
        let defs = view_only_permission_definitions(&roles());
        let names: Vec<_> = defs.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["group-members-manage", "group-roles-manage"]);
        assert!(defs.iter().all(|d| !d.allowed_to_add));
    }
}
