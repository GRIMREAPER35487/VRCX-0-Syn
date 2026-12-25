//! `GroupRolesDialog`: the group's roles (a list in two sections and an
//! editor beside it, over [`super::role_rules`]). Creating, saving,
//! reordering, deleting (behind a confirm) and adding or removing your own
//! role each call the group API only on their click. The web list reorders
//! by dragging; here each unlocked row has move up / move down buttons that
//! run the same `planGroupRoleReorder` plan.

use std::future::Future;
use std::sync::Arc;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Window};
use gpui_component::input::{InputState, TextareaState};
use serde_json::{json, Value};
use vrcx_0_application::social::{
    VrchatGroupIdInput, VrchatGroupMemberRoleInput, VrchatGroupRoleCreateInput,
    VrchatGroupRoleInput, VrchatGroupRoleUpdateInput,
};
use vrcx_0_native_kit::components::{spinner_sized, Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::forms::{field, field_description, field_row, label};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, text_area, textarea_state, TextInput};
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_md, text, text_features, theme};
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use super::limits::{fetch_config, group_config_limits, input_max_length, textarea_max_length};
use super::role_rules::*;
use super::{response_json, s, GroupDialog};
use crate::dialogs::chrome::width_5xl;
use crate::entity::actions::toast;
use crate::entity::instance::has_group_permission;
use crate::entity::json::flag;
use crate::entity::modal::{confirm, Confirm};

const DIALOG_ID: &str = "group-roles";
const I18N: &str = "dialog.group_roles";
const NEW_ROLE: &str = "__new__";

/// The dialog opens for a member (the header's Roles entry).
pub(super) fn open(group: &Entity<GroupDialog>, window: &mut Window, cx: &mut App) {
    let group = group.clone();
    let state = cx.new(|cx| RolesDialog::new(group, window, cx));
    super::super::host::open(
        DIALOG_ID,
        state,
        super::super::host::DialogSpec::popover(width_5xl),
        window,
        cx,
    );
}

struct RolesDialog {
    group: Entity<GroupDialog>,
    roles: Vec<Value>,
    permissions: Vec<PermissionDefinition>,
    my_role_ids: Vec<String>,
    loading: bool,
    saving: bool,
    selected: String,
    form: RoleForm,
    name: Entity<InputState>,
    description: Entity<TextareaState>,
    can_manage: bool,
    can_manage_default: bool,
    can_assign: bool,
    is_member: bool,
    group_name: String,
    request: u64,
    /// `groupConfigLimits(...).roles`.
    max_roles: usize,
}

impl RolesDialog {
    fn new(group: Entity<GroupDialog>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (can_manage, can_manage_default, can_assign, is_member, my_role_ids, group_name) = {
            let g = group.read(cx).group.clone();
            let g = g.as_ref();
            let my_member = g.and_then(|g| g.get("myMember"));
            (
                has_group_permission(g, "group-roles-manage"),
                has_group_permission(g, "group-default-role-manage"),
                has_group_permission(g, "group-roles-assign"),
                s(my_member, "membershipStatus") == "member",
                string_list(my_member.and_then(|m| m.get("roleIds"))),
                s(g, "name").to_string(),
            )
        };
        let name = input_state("", "", window, cx);
        cx.observe(&name, |_, _, cx| cx.notify()).detach();
        let description = textarea_state("", window, cx);
        cx.observe(&description, |_, _, cx| cx.notify()).detach();
        input_max_length(&name, GROUP_ROLE_NAME_MAX, window, cx).detach();
        textarea_max_length(&description, GROUP_ROLE_DESCRIPTION_MAX, window, cx).detach();
        let mut this = Self {
            group,
            roles: Vec::new(),
            permissions: Vec::new(),
            my_role_ids,
            loading: false,
            saving: false,
            selected: String::new(),
            form: RoleForm::default(),
            name,
            description,
            can_manage,
            can_manage_default,
            can_assign,
            is_member,
            group_name,
            request: 0,
            max_roles: group_config_limits(None).roles,
        };
        this.load_limits(cx);
        this.load(cx);
        this
    }

    /// The role limit from the VRChat config.
    fn load_limits(&mut self, cx: &mut Context<Self>) {
        let backend = self.group.read(cx).session.read(cx).backend.clone();
        let Some(backend) = backend.filter(|_| self.can_manage) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let config = backend.call_async(fetch_config).await.flatten();
            let _ = this.update(cx, |d, cx| {
                d.max_roles = group_config_limits(config.as_ref()).roles;
                cx.notify();
            });
        })
        .detach();
    }

    fn can_edit_roles(&self) -> bool {
        self.can_manage || self.can_manage_default
    }

    fn viewer(&self) -> Viewer {
        Viewer {
            can_manage: self.can_manage,
            can_manage_default_role: self.can_manage_default,
            can_assign_roles: self.can_assign,
            my_role_ids: self.my_role_ids.clone(),
            is_member: self.is_member,
        }
    }

    fn selected_role(&self, sorted: &[Value]) -> Option<Value> {
        if self.selected.is_empty() || self.selected == NEW_ROLE {
            return None;
        }
        sorted.iter().find(|r| role_id(r) == self.selected).cloned()
    }

    /// `load`: the roles and permissions (edit rights), else the group's.
    fn load(&mut self, cx: &mut Context<Self>) {
        let (backend, group_id) = {
            let g = self.group.read(cx);
            (g.session.read(cx).backend.clone(), g.group_id.clone())
        };
        if group_id.is_empty() {
            return;
        }
        if !self.can_edit_roles() {
            let roles = object_rows(
                self.group
                    .read(cx)
                    .group
                    .as_ref()
                    .and_then(|g| g.get("roles")),
            );
            self.permissions = view_only_permission_definitions(&roles);
            self.roles = roles;
            cx.notify();
            return;
        }
        let Some(backend) = backend else { return };
        self.request += 1;
        let request = self.request;
        self.loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let input = |id: &str| -> Result<VrchatGroupIdInput, String> {
                        serde_json::from_value(json!({ "groupId": id })).map_err(|e| e.to_string())
                    };
                    let roles = h
                        .groups()
                        .roles(input(&group_id)?)
                        .await
                        .map_err(|e| e.to_string())?;
                    let permissions = h
                        .groups()
                        .permissions(input(&group_id)?)
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok::<_, String>((response_json(&roles, "")?, response_json(&permissions, "")?))
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |d, cx| {
                if d.request != request {
                    return;
                }
                d.loading = false;
                match result {
                    Ok((roles, permissions)) => {
                        d.roles = object_rows(Some(&roles));
                        d.permissions = group_permission_definitions(&permissions);
                    }
                    Err(message) => {
                        let fallback = t(&format!("{I18N}.load_failed"), cx);
                        toast(ToastKind::Error, user_facing_error(&message, &fallback), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `selectRole`.
    fn select(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = id.to_string();
        let sorted = sort_group_roles(&self.roles);
        let role = self.selected_role(&sorted);
        self.form = group_role_form(role.as_ref());
        let (name, description) = (self.form.name.clone(), self.form.description.clone());
        self.name
            .update(cx, |st, cx| st.set_value(name, window, cx));
        self.description
            .update(cx, |st, cx| st.set_value(description, window, cx));
        cx.notify();
    }

    /// `runMutation`: runs `job`, reloads, and refreshes the group; toasts
    /// `success_key`, or on failure `failure_key`.
    fn mutate<Fut>(
        &mut self,
        failure_key: &'static str,
        success_key: Option<&'static str>,
        job: impl FnOnce(Arc<DesktopRuntimeHostState>) -> Fut + Send + 'static,
        done: impl FnOnce(&mut Self, Value, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) where
        Fut: Future<Output = Result<Value, String>> + Send + 'static,
    {
        let Some(backend) = self.group.read(cx).session.read(cx).backend.clone() else {
            return;
        };
        self.saving = true;
        cx.notify();
        let group = self.group.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(job)
                .await
                .unwrap_or_else(|| Err(String::new()));
            // Announced and toasted even if the dialog was closed meanwhile.
            // A failed job may have changed some roles, so the group is read
            // again either way.
            cx.update(|cx| {
                group.update(cx, |g, cx| {
                    // Your own roles are edited here too.
                    let me = g.current_user_id(cx);
                    crate::revisions::note_members(&g.group_id, [me]);
                    g.announce(cx);
                    // Members reread once the group has its new roles.
                    super::members_tab::roles_changed(g);
                    g.load_group(cx);
                });
                match &result {
                    Ok(_) => {
                        if let Some(key) = success_key {
                            toast(ToastKind::Success, t(&format!("{I18N}.{key}"), cx), cx);
                        }
                    }
                    Err(message) => {
                        let fallback = t(&format!("{I18N}.{failure_key}"), cx);
                        toast(ToastKind::Error, user_facing_error(message, &fallback), cx);
                    }
                }
            });
            let _ = this.update(cx, |d, cx| {
                d.saving = false;
                if let Ok(json) = result {
                    done(d, json, cx);
                }
                d.load(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn group_id(&self, cx: &App) -> String {
        self.group.read(cx).group_id.clone()
    }

    /// `saveRole`.
    fn save(&mut self, cx: &mut Context<Self>) {
        let sorted = sort_group_roles(&self.roles);
        let selected = self.selected_role(&sorted);
        let editability = group_role_editability(selected.as_ref(), &sorted, &self.viewer());
        let mut form = self.form.clone();
        form.name = self.name.read(cx).value().to_string();
        form.description = self.description.read(cx).value().to_string();
        if editability.read_only || self.saving || form.name.trim().is_empty() {
            return;
        }
        let params =
            serde_json::to_value(group_role_mutation(&form, &editability)).unwrap_or(Value::Null);
        let group_id = self.group_id(cx);
        let creating = self.selected == NEW_ROLE;
        let role = self.selected.clone();
        self.mutate(
            "save_failed",
            Some("saved"),
            move |h| async move {
                let response = if creating {
                    let input: VrchatGroupRoleCreateInput =
                        serde_json::from_value(json!({ "groupId": group_id, "params": params }))
                            .map_err(|e| e.to_string())?;
                    h.groups().create_role(input).await
                } else {
                    let input: VrchatGroupRoleUpdateInput = serde_json::from_value(
                        json!({ "groupId": group_id, "roleId": role, "params": params }),
                    )
                    .map_err(|e| e.to_string())?;
                    h.groups().update_role(input).await
                }
                .map_err(|e| e.to_string())?;
                response_json(&response, "")
            },
            move |d, json, _| {
                if creating {
                    let created = json.get("id").and_then(Value::as_str).unwrap_or("");
                    d.selected = created.to_string();
                }
            },
            cx,
        );
    }

    /// `deleteRole`: confirms first.
    fn delete(&mut self, role: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let id = role_id(role).to_string();
        if id.is_empty() {
            return;
        }
        let name = s(Some(role), "name");
        let options = Confirm {
            details: String::new(),
            title: t(&format!("{I18N}.delete_confirm"), cx).to_string(),
            description: if name.is_empty() {
                id.clone()
            } else {
                name.to_string()
            },
            confirm_text: t("common.actions.delete", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let this = cx.entity();
        confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                this.update(cx, |d, cx| {
                    let group_id = d.group_id(cx);
                    let role = id.clone();
                    let was_selected = d.selected == id;
                    d.mutate(
                        "delete_failed",
                        Some("deleted"),
                        move |h| async move {
                            let input: VrchatGroupRoleInput = serde_json::from_value(
                                json!({ "groupId": group_id, "roleId": role }),
                            )
                            .map_err(|e| e.to_string())?;
                            let response = h
                                .groups()
                                .delete_role(input)
                                .await
                                .map_err(|e| e.to_string())?;
                            response_json(&response, "")
                        },
                        move |d, _, _| {
                            if was_selected {
                                d.selected.clear();
                                d.form = RoleForm::default();
                            }
                        },
                        cx,
                    );
                });
            },
            window,
            cx,
        );
    }

    /// `toggleOwnRole`.
    fn toggle_own(&mut self, role: &Value, cx: &mut Context<Self>) {
        let id = role_id(role).to_string();
        let user_id = self.group.read(cx).current_user_id(cx);
        if id.is_empty() || user_id.is_empty() {
            return;
        }
        let assigned = self.my_role_ids.contains(&id);
        let group_id = self.group_id(cx);
        let ids = self.my_role_ids.clone();
        let role = id.clone();
        let success_key = if assigned {
            "self_role_removed"
        } else {
            "self_role_added"
        };
        self.mutate(
            "self_role_failed",
            Some(success_key),
            move |h| async move {
                let input: VrchatGroupMemberRoleInput = serde_json::from_value(
                    json!({ "groupId": group_id, "userId": user_id, "roleId": role }),
                )
                .map_err(|e| e.to_string())?;
                let response = if assigned {
                    h.groups().remove_member_role(input).await
                } else {
                    h.groups().add_member_role(input).await
                }
                .map_err(|e| e.to_string())?;
                response_json(&response, "")
            },
            move |d, json, _| {
                d.my_role_ids = if json.is_array() {
                    string_list(Some(&json))
                } else if assigned {
                    ids.iter().filter(|r| **r != id).cloned().collect()
                } else {
                    let mut next = ids.clone();
                    next.push(id.clone());
                    next
                };
            },
            cx,
        );
    }

    /// The drag end of the web list: moves `active` over `over`.
    fn reorder(
        &mut self,
        section: Vec<String>,
        active: String,
        over: String,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        let sorted = sort_group_roles(&self.roles);
        let Some(updates) =
            plan_group_role_reorder(&sorted, &section, &active, &over, &self.viewer())
        else {
            return;
        };
        if updates.is_empty() {
            return;
        }
        let group_id = self.group_id(cx);
        self.mutate(
            "save_failed",
            None,
            move |h| async move {
                for (role, order) in updates {
                    let input: VrchatGroupRoleUpdateInput = serde_json::from_value(json!({
                        "groupId": group_id,
                        "roleId": role,
                        "params": { "order": order },
                    }))
                    .map_err(|e| e.to_string())?;
                    let response = h
                        .groups()
                        .update_role(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "")?;
                }
                Ok(Value::Null)
            },
            |_, _, _| {},
            cx,
        );
    }
}

/// The object entries of a JSON array.
fn object_rows(value: Option<&Value>) -> Vec<Value> {
    value
        .and_then(Value::as_array)
        .map(|a| a.iter().filter(|r| r.is_object()).cloned().collect())
        .unwrap_or_default()
}

impl Render for RolesDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let sorted = sort_group_roles(&self.roles);
        let viewer = self.viewer();
        let saving = self.saving;
        let loading = self.loading;
        let (management, members): (Vec<&Value>, Vec<&Value>) =
            sorted.iter().partition(|r| flag(r, "isManagementRole"));
        let selected_role = self.selected_role(&sorted);
        let creating = self.selected == NEW_ROLE;
        let editability = group_role_editability(selected_role.as_ref(), &sorted, &viewer);
        let form_read_only = editability.read_only || saving;
        let can_save = !form_read_only && !self.name.read(cx).value().trim().is_empty();
        let tr = |key: &str, cx: &App| t(&format!("{I18N}.{key}"), cx);
        let height = (css(window.viewport_size().height) * 0.8).min(768.) - 80.;

        // The list.
        let section = |title: SharedString, rows: &[&Value], id: &'static str, cx: &App| {
            if rows.is_empty() {
                return None;
            }
            let ids: Vec<String> = rows.iter().map(|r| role_id(r).to_string()).collect();
            let items = rows.iter().enumerate().map(|(i, role)| {
                let rid = role_id(role).to_string();
                let locked = is_locked_role(role, &sorted, &viewer);
                let movable = self.can_manage && !locked && !saving;
                let selected = rid == self.selected;
                let badges: Vec<SharedString> = [
                    (self.my_role_ids.contains(&rid), "assigned_to_you"),
                    (is_default_role(role), "default_role"),
                    (flag(role, "isSelfAssignable"), "self_assignable"),
                    (flag(role, "isAddedOnJoin"), "added_on_join"),
                    (flag(role, "requiresTwoFactor"), "requires_two_factor"),
                    (flag(role, "requiresPurchase"), "requires_purchase"),
                ]
                .into_iter()
                .filter(|(on, _)| *on)
                .map(|(_, key)| tr(key, cx))
                .collect();
                let name = {
                    let n = s(Some(role), "name");
                    if n.is_empty() {
                        rid.clone()
                    } else {
                        n.to_string()
                    }
                };
                let select_this = this.clone();
                let select_id = rid.clone();
                let main = div()
                    .id((id, i))
                    .min_w(px(0.))
                    .flex_1()
                    .cursor_pointer()
                    .on_click(move |_, window, cx| {
                        let id = select_id.clone();
                        select_this.update(cx, |d, cx| d.select(&id, window, cx))
                    })
                    .child(
                        div()
                            .truncate()
                            .text_size(px(text::SM))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(name),
                    )
                    .when(!badges.is_empty(), |el| {
                        el.child(div().mt(px(4.)).flex().flex_wrap().gap(px(4.)).children(
                            badges.into_iter().map(|b| {
                                div()
                                    .h(px(16.))
                                    .px(px(4.))
                                    .flex()
                                    .items_center()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(p.get("border"))
                                    .text_size(px(10.))
                                    .child(b)
                            }),
                        ))
                    });
                let mut controls = div().flex().flex_none().items_center();
                if movable {
                    let (up_this, up_ids, up_active, up_over) = (
                        this.clone(),
                        ids.clone(),
                        rid.clone(),
                        (i > 0).then(|| ids[i - 1].clone()),
                    );
                    let (down_this, down_ids, down_active, down_over) =
                        (this.clone(), ids.clone(), rid, ids.get(i + 1).cloned());
                    controls = controls
                        .child(
                            Button::new((id, 1000 + i), "")
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::IconXs)
                                .icon("chevron-up")
                                .disabled(up_over.is_none())
                                .on_click(move |_, _, cx| {
                                    if let Some(over) = up_over.clone() {
                                        let (ids, active) = (up_ids.clone(), up_active.clone());
                                        up_this.update(cx, |d, cx| d.reorder(ids, active, over, cx))
                                    }
                                }),
                        )
                        .child(
                            Button::new((id, 2000 + i), "")
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::IconXs)
                                .icon("chevron-down")
                                .disabled(down_over.is_none())
                                .on_click(move |_, _, cx| {
                                    if let Some(over) = down_over.clone() {
                                        let (ids, active) = (down_ids.clone(), down_active.clone());
                                        down_this
                                            .update(cx, |d, cx| d.reorder(ids, active, over, cx))
                                    }
                                }),
                        );
                    let (delete_this, delete_role) = (this.clone(), (*role).clone());
                    controls = controls.child(hint_tooltip(
                        (id, 3000 + i),
                        Button::new((id, 4000 + i), "")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::IconXs)
                            .icon("trash-2")
                            .on_click(move |_, window, cx| {
                                let role = delete_role.clone();
                                delete_this.update(cx, |d, cx| d.delete(&role, window, cx))
                            }),
                        tr("delete", cx),
                    ));
                }
                div()
                    .flex()
                    .items_start()
                    .gap(px(4.))
                    .px(px(4.))
                    .py(px(6.))
                    .rounded(radius_md())
                    .when(selected, |el| el.bg(p.get("accent")))
                    .when(!selected, |el| el.hover(|s| s.bg(p.alpha("muted", 60.))))
                    .child(main)
                    .child(controls)
            });
            Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .px(px(4.))
                            .pt(px(8.))
                            .pb(px(4.))
                            .text_size(px(text::XS))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(p.get("muted-foreground"))
                            .child(title),
                    )
                    .children(items),
            )
        };
        let list_body: AnyElement = if sorted.is_empty() {
            div()
                .p(px(8.))
                .text_size(px(text::SM))
                .text_color(p.get("muted-foreground"))
                .child(if loading {
                    t("common.loading", cx)
                } else {
                    tr("no_roles", cx)
                })
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .children(section(
                    tr("management_roles", cx),
                    &management,
                    "group-roles-m",
                    cx,
                ))
                .children(section(
                    tr("member_roles", cx),
                    &members,
                    "group-roles-r",
                    cx,
                ))
                .into_any_element()
        };
        let refresh_this = this.clone();
        let new_this = this.clone();
        let toolbar = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .when(self.can_manage, |el| {
                el.child(
                    Button::new("group-roles-new", tr("new_role", cx))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .icon("plus")
                        .disabled(loading || saving || self.roles.len() >= self.max_roles)
                        .on_click(move |_, window, cx| {
                            new_this.update(cx, |d, cx| d.select(NEW_ROLE, window, cx))
                        }),
                )
                .child(
                    div()
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .font_features(text_features(&["tnum"]))
                        .child(format!("{}/{}", self.roles.len(), self.max_roles)),
                )
            })
            .child(div().ml_auto().child(hint_tooltip(
                "group-roles-refresh-tip",
                if loading {
                    div()
                        .size(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(spinner_sized("group-roles-spin", 16., p.get("foreground")))
                        .into_any_element()
                } else {
                    Button::new("group-roles-refresh", "")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::IconSm)
                        .icon("refresh-cw")
                        .disabled(saving)
                        .on_click(move |_, _, cx| refresh_this.update(cx, |d, cx| d.load(cx)))
                        .into_any_element()
                },
                t("common.actions.refresh", cx),
            )));
        let list = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(288.))
            .h_full()
            .min_h(px(0.))
            .gap(px(8.))
            .pr(px(12.))
            .border_r_1()
            .border_color(p.get("border"))
            .child(toolbar)
            .child(
                div()
                    .id("group-roles-list")
                    .flex_1()
                    .min_h(px(0.))
                    .smooth_scroll_y(window, cx)
                    .child(list_body),
            );

        // The editor.
        let description_area = text_area(&self.description, window, cx);
        let editor: Option<AnyElement> = (creating || selected_role.is_some()).then(|| {
            let (smooth_scroll, smooth_glide) =
                vrcx_0_native_kit::smooth_scroll::smooth_parts("group-role-editor", window, cx);
            let counted = |name: SharedString, count: String| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(label(name, cx))
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .child(count),
                    )
            };
            let details_off = form_read_only || editability.details_read_only;
            let name_len = self.name.read(cx).value().chars().count();
            let description_len = self.description.read(cx).value().chars().count();
            let flags = [
                ("self_assignable", self.form.is_self_assignable, false),
                ("added_on_join", self.form.is_added_on_join, false),
                ("requires_two_factor", self.form.requires_two_factor, true),
                ("requires_purchase", self.form.requires_purchase, false),
            ];
            let flag_fields: Vec<_> = flags
                .into_iter()
                .enumerate()
                .map(|(i, (key, checked, details))| {
                    let disabled = form_read_only
                        || if details {
                            editability.details_read_only
                        } else {
                            editability.flags_read_only
                        };
                    let this = this.clone();
                    div().w(px(300.)).child(
                        field_row()
                            .items_start()
                            .child(
                                Checkbox::new(("group-role-flag", i), checked)
                                    .disabled(disabled)
                                    .on_change(move |on, _, cx| {
                                        this.update(cx, |d, cx| {
                                            match key {
                                                "self_assignable" => d.form.is_self_assignable = on,
                                                "added_on_join" => d.form.is_added_on_join = on,
                                                "requires_two_factor" => {
                                                    d.form.requires_two_factor = on
                                                }
                                                _ => d.form.requires_purchase = on,
                                            }
                                            cx.notify();
                                        })
                                    }),
                            )
                            .child(div().min_w(px(0.)).child(label(tr(key, cx), cx)).child(
                                field_description(tr(&format!("{key}_description"), cx), cx),
                            )),
                    )
                })
                .collect();
            let has_all = self.form.permissions.iter().any(|p| p == "*");
            let grid = |title: SharedString, management: bool, group: &'static str, cx: &App| {
                let rows: Vec<&PermissionDefinition> = self
                    .permissions
                    .iter()
                    .filter(|p| p.is_management_permission == management)
                    .collect();
                if rows.is_empty() {
                    return None;
                }
                let read_only = form_read_only || editability.permissions_read_only;
                Some(field().child(label(title, cx)).child(
                    div().flex().flex_wrap().gap(px(8.)).children(
                        rows.into_iter().enumerate().map(|(i, permission)| {
                            let disabled = read_only || !permission.allowed_to_add;
                            let name = permission.name.clone();
                            let this = this.clone();
                            let shown = if permission.display_name.is_empty() {
                                permission.name.clone()
                            } else {
                                permission.display_name.clone()
                            };
                            div().w(px(300.)).child(
                                field_row()
                                    .items_start()
                                    .child(
                                        Checkbox::new(
                                            (group, i),
                                            has_all
                                                || self.form.permissions.contains(&permission.name),
                                        )
                                        .disabled(disabled)
                                        .on_change(
                                            move |on, _, cx| {
                                                let name = name.clone();
                                                this.update(cx, |d, cx| {
                                                    d.form.permissions.retain(|p| *p != name);
                                                    if on {
                                                        d.form.permissions.push(name);
                                                    }
                                                    cx.notify();
                                                })
                                            },
                                        ),
                                    )
                                    .child(div().min_w(px(0.)).child(label(shown, cx)).when(
                                        !permission.help.is_empty(),
                                        |el| {
                                            el.child(field_description(permission.help.clone(), cx))
                                        },
                                    )),
                            )
                        }),
                    ),
                ))
            };
            let can_toggle_self = selected_role
                .as_ref()
                .is_some_and(|r| can_toggle_own_role(r, &sorted, &viewer));
            let self_assigned = self.my_role_ids.contains(&self.selected);
            let (save_this, cancel_this, self_this) = (this.clone(), this.clone(), this.clone());
            let self_role = selected_role.clone();
            let footer = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .pt(px(12.))
                .border_t_1()
                .border_color(p.get("border"))
                .when(can_toggle_self, |el| {
                    el.child(
                        Button::new(
                            "group-role-self",
                            tr(
                                if self_assigned {
                                    "remove_self"
                                } else {
                                    "add_self"
                                },
                                cx,
                            ),
                        )
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .disabled(saving)
                        .on_click(move |_, _, cx| {
                            if let Some(role) = self_role.clone() {
                                self_this.update(cx, |d, cx| d.toggle_own(&role, cx))
                            }
                        }),
                    )
                })
                .child(
                    div()
                        .ml_auto()
                        .flex()
                        .gap(px(8.))
                        .child(
                            Button::new("group-role-cancel", t("common.actions.cancel", cx))
                                .variant(ButtonVariant::Outline)
                                .size(ButtonSize::Sm)
                                .disabled(saving)
                                .on_click(move |_, window, cx| {
                                    cancel_this.update(cx, |d, cx| d.select("", window, cx))
                                }),
                        )
                        .when(!editability.read_only, |el| {
                            el.child(
                                Button::new(
                                    "group-role-save",
                                    tr(if creating { "create" } else { "save" }, cx),
                                )
                                .size(ButtonSize::Sm)
                                .disabled(!can_save)
                                .on_click(move |_, _, cx| save_this.update(cx, |d, cx| d.save(cx))),
                            )
                        }),
                );
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .min_h(px(0.))
                .gap(px(12.))
                .child(
                    div()
                        .id("group-role-editor")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h(px(0.))
                        .overflow_y_scroll()
                        .track_scroll(&smooth_scroll)
                        .child(smooth_glide)
                        .gap(px(16.))
                        .px(px(4.))
                        .pb(px(12.))
                        .child(
                            field()
                                .child(counted(
                                    tr("name", cx),
                                    format!("{name_len}/{GROUP_ROLE_NAME_MAX}"),
                                ))
                                .child(TextInput::new(&self.name).disabled(details_off)),
                        )
                        .child(
                            field()
                                .child(counted(
                                    tr("description", cx),
                                    format!("{description_len}/{GROUP_ROLE_DESCRIPTION_MAX}"),
                                ))
                                .child(description_area),
                        )
                        .child(div().flex().flex_wrap().gap(px(12.)).children(flag_fields))
                        .children(grid(tr("permissions", cx), false, "group-role-perm", cx))
                        .children(grid(
                            tr("management_permissions", cx),
                            true,
                            "group-role-mperm",
                            cx,
                        )),
                )
                .child(footer)
                .into_any_element()
        });

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(tr(
                                if self.can_edit_roles() {
                                    "header"
                                } else {
                                    "view_header"
                                },
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .text_color(p.get("muted-foreground"))
                            .child(self.group_name.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .h(px(height.max(240.)))
                    .child(list)
                    .children(editor),
            )
    }
}
