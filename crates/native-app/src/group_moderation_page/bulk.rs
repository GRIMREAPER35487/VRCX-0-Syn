//! `GroupModerationBulkPanel.tsx` and `useGroupModerationBatchController`:
//! the bulk actions over the selected members or bans.

use gpui::{div, prelude::*, AnyElement, Context, Entity, SharedString, Window};
use gpui_component::input::TextareaState;
use serde_json::{json, Value};
use vrcx_0_native_kit::components::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{text_area, textarea_state};
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::overlay::{DropdownMenu, MenuItem};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::perms::{has_group_permission, role_names, Tab};
use super::rows::{batch_targets, resolve_batch_progress, row_label, row_user_id, BulkKind};
use super::workspace::Workspace;
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};

/// The runtime event the batch reports its progress in.
pub const PROGRESS_EVENT: &str = "groupModerationBatchProgress";

/// `VISIBLE_SELECTION_BADGES`.
const VISIBLE_SELECTION_BADGES: usize = 8;

/// The bulk panel's state.
pub struct Bulk {
    pub(super) note: Entity<TextareaState>,
    pub(super) role_ids: Vec<String>,
    pub(super) busy: bool,
    pub(super) progress: Option<(u32, u32)>,
    /// The progress event that was there before the batch began.
    pub(super) baseline: Option<Value>,
    /// The note and the roles are cleared on the next draw.
    clear_pending: bool,
}

impl Bulk {
    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let placeholder = t("dialog.group_member_moderation.note_placeholder", cx);
        Self {
            note: textarea_state(&placeholder, window, cx),
            role_ids: Vec::new(),
            busy: false,
            progress: None,
            baseline: None,
            clear_pending: false,
        }
    }

    /// A tab change empties the note and the chosen roles. A running batch,
    /// its progress and the selections stay (the web's `resetKey` is the
    /// group, not the tab).
    pub fn clear_form(&mut self) {
        self.role_ids.clear();
        self.clear_pending = true;
    }

    fn toggle_role(&mut self, id: &str) {
        if let Some(at) = self.role_ids.iter().position(|r| r == id) {
            self.role_ids.remove(at);
        } else {
            self.role_ids.push(id.to_string());
        }
    }
}

impl Workspace {
    /// The effect over `batchProgressEvent`.
    pub(super) fn update_batch_progress(&mut self, cx: &mut Context<Self>) {
        if !self.bulk.busy {
            return;
        }
        let session = self.session.read(cx);
        let event = session.ancillary.get(PROGRESS_EVENT);
        let next = resolve_batch_progress(
            self.bulk.busy,
            &session.endpoint,
            &session.user_id,
            &self.group_id,
            event,
            self.bulk.baseline.as_ref(),
        );
        if let Some(next) = next {
            if self.bulk.progress != Some(next) {
                self.bulk.progress = Some(next);
                cx.notify();
            }
        }
    }

    /// `GroupModerationBulkPanel`: shown while rows are selected.
    pub(super) fn bulk_panel(
        &mut self,
        tab: Tab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !matches!(tab, Tab::Members | Tab::Bans) {
            return None;
        }
        if self.bulk.clear_pending {
            self.bulk.clear_pending = false;
            self.bulk
                .note
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        let selected = self.selected_rows();
        if selected.is_empty() {
            return None;
        }
        let muted = theme(cx).palette().get("muted-foreground");
        let busy = self.bulk.busy;
        let group = &self.group;
        let can_assign = has_group_permission(group, "group-roles-assign");
        let can_manage = has_group_permission(group, "group-members-manage");
        let can_remove = has_group_permission(group, "group-members-remove");
        let can_ban = has_group_permission(group, "group-bans-manage");
        let role_ids = &self.bulk.role_ids;

        let mut badges = div().flex().flex_wrap().items_center().gap(px(6.)).child(
            div()
                .text_size(px(text::SM))
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(t_with(
                    "dialog.group_member_moderation.selected_users_count",
                    &[("count", selected.len().to_string())],
                    cx,
                )),
        );
        for row in selected.iter().take(VISIBLE_SELECTION_BADGES) {
            let id = row_user_id(row);
            let page = cx.weak_entity();
            let remove_id = id.clone();
            badges = badges.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(Badge::new(row_label(row)).variant(BadgeVariant::Outline))
                    .child(
                        Button::new(SharedString::from(format!("gm-bulk-x-{id}")), "")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .icon("x")
                            .disabled(busy)
                            .on_click(move |_, _, cx| {
                                let remove_id = remove_id.clone();
                                let _ = page.update(cx, |w, cx| {
                                    if let Some(tab) = w.active {
                                        w.toggle_row(tab, &remove_id, false, cx);
                                    }
                                });
                            }),
                    ),
            );
        }
        if selected.len() > VISIBLE_SELECTION_BADGES {
            badges = badges.child(
                div()
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(format!("+{}", selected.len() - VISIBLE_SELECTION_BADGES)),
            );
        }
        let clear_page = cx.weak_entity();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(badges)
            .child(
                Button::new("gm-bulk-clear", "")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon("trash-2")
                    .disabled(busy)
                    .on_click(move |_, _, cx| {
                        let _ = clear_page.update(cx, |w, cx| w.clear_selection(tab, cx));
                    }),
            );

        let mut panel = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(12.))
            .mt(px(12.))
            .p(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(theme(cx).palette().get("border"))
            .child(header);

        let mut actions = div().flex().flex_wrap().items_center().gap(px(8.));
        if tab == Tab::Members {
            let note_label = div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(text::XS))
                        .text_color(muted)
                        .child(t("dialog.group_member_moderation.notes", cx)),
                )
                .child(super::ui::disabled_wrap(
                    text_area(&self.bulk.note, window, cx),
                    busy || !can_manage,
                ));
            panel = panel.child(note_label);

            let roles = role_names(group);
            if !roles.is_empty() {
                let label = if role_ids.is_empty() {
                    t(
                        "dialog.group_member_moderation.choose_roles_placeholder",
                        cx,
                    )
                    .to_string()
                } else {
                    t_with(
                        "dialog.group_member_moderation.roles_count",
                        &[("count", role_ids.len().to_string())],
                        cx,
                    )
                    .to_string()
                };
                let mut menu = DropdownMenu::new(
                    "gm-bulk-roles",
                    Button::new("gm-bulk-roles-button", label)
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .disabled(busy || !can_assign),
                )
                .width(256.)
                .max_height(320.);
                for (id, name) in roles {
                    let page = cx.weak_entity();
                    let toggle = id.clone();
                    menu = menu.entry(
                        MenuItem::new(if name.is_empty() { id.clone() } else { name })
                            .checked(role_ids.contains(&id))
                            .keep_open()
                            .on_select(move |_, cx| {
                                let toggle = toggle.clone();
                                let _ = page.update(cx, |w, cx| {
                                    w.bulk.toggle_role(&toggle);
                                    cx.notify();
                                });
                            }),
                    );
                }
                panel = panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(text::XS))
                                .text_color(muted)
                                .child(t("dialog.group_member_moderation.selected_roles", cx)),
                        )
                        .child(menu),
                );
            }

            let roles_off = busy || role_ids.is_empty() || !can_assign;
            actions = actions
                .child(self.bulk_button(
                    "gm-bulk-add-roles",
                    "dialog.group_member_moderation.add_roles",
                    ButtonVariant::Outline,
                    roles_off,
                    BulkKind::AddRoles,
                    false,
                    cx,
                ))
                .child(self.bulk_button(
                    "gm-bulk-remove-roles",
                    "dialog.group_member_moderation.remove_roles",
                    ButtonVariant::Secondary,
                    roles_off,
                    BulkKind::RemoveRoles,
                    false,
                    cx,
                ))
                .child(self.bulk_button(
                    "gm-bulk-save-note",
                    "dialog.group_member_moderation.save_note",
                    ButtonVariant::Outline,
                    busy || !can_manage,
                    BulkKind::SaveNote(String::new()),
                    false,
                    cx,
                ))
                .child(self.bulk_button(
                    "gm-bulk-kick",
                    "dialog.group_member_moderation.kick",
                    ButtonVariant::Outline,
                    busy || !can_remove,
                    BulkKind::Kick,
                    true,
                    cx,
                ))
                .child(self.bulk_button(
                    "gm-bulk-ban",
                    "dialog.group_member_moderation.ban",
                    ButtonVariant::Outline,
                    busy || !can_ban,
                    BulkKind::Ban,
                    true,
                    cx,
                ));
        } else {
            actions = actions.child(self.bulk_button(
                "gm-bulk-unban",
                "dialog.group_member_moderation.unban",
                ButtonVariant::Outline,
                busy || !can_ban,
                BulkKind::Unban,
                false,
                cx,
            ));
        }
        if let Some((current, total)) = self.bulk.progress {
            actions = actions.child(div().text_size(px(text::SM)).text_color(muted).child(
                format!(
                    "{} {current}/{total}",
                    t("dialog.group_member_moderation.progress", cx)
                ),
            ));
        }
        Some(panel.child(actions).into_any_element())
    }

    #[allow(clippy::too_many_arguments)]
    fn bulk_button(
        &self,
        id: &'static str,
        label_key: &'static str,
        variant: ButtonVariant,
        disabled: bool,
        kind: BulkKind,
        destructive: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        let label = t(label_key, cx).to_string();
        let page = cx.weak_entity();
        Button::new(id, label.clone())
            .variant(variant)
            .size(ButtonSize::Sm)
            .disabled(disabled)
            .on_click(move |_, window, cx| {
                let (kind, label) = (kind.clone(), label.clone());
                let _ = page.update(cx, |w, cx| w.run_bulk(kind, label, destructive, window, cx));
            })
    }

    /// `runBulkAction`: confirm, then the batch.
    fn run_bulk(
        &mut self,
        kind: BulkKind,
        label: String,
        destructive: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active else {
            return;
        };
        let rows: Vec<Value> = self.selected_rows().into_iter().cloned().collect();
        if self.bulk.busy || rows.is_empty() {
            return;
        }
        // The note is read at click time.
        let kind = match kind {
            BulkKind::SaveNote(_) => {
                BulkKind::SaveNote(self.bulk.note.read(cx).value().to_string())
            }
            other => other,
        };
        let options = Confirm {
            details: String::new(),
            title: t_with(
                "dialog.group.dynamic.value_group_user",
                &[("value", label.clone())],
                cx,
            )
            .to_string(),
            description: t_with(
                "dialog.group_member_moderation.bulk_action_confirm",
                &[("count", rows.len().to_string())],
                cx,
            )
            .to_string(),
            confirm_text: label.clone(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive,
        };
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _, cx| {
                if ok {
                    let _ = page.update(cx, |w, cx| w.start_bulk(tab, kind, label, rows, cx));
                }
            },
            window,
            cx,
        );
    }

    fn start_bulk(
        &mut self,
        tab: Tab,
        kind: BulkKind,
        label: String,
        rows: Vec<Value>,
        cx: &mut Context<Self>,
    ) {
        let (owner, endpoint) = {
            let s = self.session.read(cx);
            (s.user_id.to_string(), s.endpoint.clone())
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        if owner.is_empty() || endpoint != self.endpoint {
            return;
        }
        self.bulk.busy = true;
        self.bulk.baseline = self.session.read(cx).ancillary.get(PROGRESS_EVENT).cloned();
        self.bulk.progress = Some((0, rows.len() as u32));

        let targets = batch_targets(&kind, &self.bulk.role_ids, &rows);
        let target_ids: Vec<String> = targets.iter().map(|(id, _)| id.to_string()).collect();
        let group_id = self.group_id.clone();
        let targets: Vec<Value> = targets
            .into_iter()
            .map(|(user_id, role_ids)| json!({ "userId": user_id, "roleIds": role_ids }))
            .collect();
        let action = match &kind {
            BulkKind::Kick => json!({ "type": "kick" }),
            BulkKind::Ban => json!({ "type": "ban" }),
            BulkKind::Unban => json!({ "type": "unban" }),
            BulkKind::AddRoles => json!({ "type": "addRoles" }),
            BulkKind::RemoveRoles => json!({ "type": "removeRoles" }),
            BulkKind::SaveNote(note) => json!({ "type": "saveNote", "note": note }),
        };
        let input = json!({
            "expectedOwnerUserId": owner,
            "expectedEndpoint": endpoint,
            "groupId": self.group_id,
            "action": action,
            "targets": targets,
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result: Result<Value, String> = backend
                .call_async(move |h| async move {
                    let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                    let batch = h
                        .run_group_moderation_batch(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(&batch).map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("The runtime stopped.".to_string()));
            // Announced once for the batch, even if the workspace was left.
            // A member who got only some of the roles counts too.
            let changed = result.as_ref().is_ok_and(|batch| {
                batch.get("appliedOperations").and_then(Value::as_u64) > Some(0)
            });
            if changed {
                crate::revisions::note_members(&group_id, target_ids);
                cx.update(|cx| crate::revisions::bump(crate::revisions::Topic::Groups, cx));
            }
            let _ = this.update(cx, |w, cx| {
                let is_current = {
                    let s = w.session.read(cx);
                    s.user_id == owner && s.endpoint == endpoint
                };
                let failed = t_with(
                    "dialog.group.toast.value_failed",
                    &[("value", label.clone())],
                    cx,
                )
                .to_string();
                match result {
                    Ok(batch) if is_current => {
                        let text = |key: &str| batch.get(key).and_then(Value::as_str);
                        if text("ownerUserId") == Some(owner.as_str())
                            && text("endpoint") == Some(endpoint.as_str())
                        {
                            let total = batch.get("total").and_then(Value::as_u64).unwrap_or(0);
                            w.bulk.progress = Some((total as u32, total as u32));
                            let items = batch.get("items").and_then(Value::as_array);
                            for item in items.into_iter().flatten() {
                                let field = |key: &str| {
                                    item.get(key).and_then(Value::as_str).unwrap_or_default()
                                };
                                let state = field("state");
                                if !matches!(state, "failed" | "partiallyApplied" | "notAttempted")
                                {
                                    continue;
                                }
                                let user_id = field("userId");
                                let name = rows
                                    .iter()
                                    .find(|r| row_user_id(r) == user_id)
                                    .map(row_label)
                                    .unwrap_or_else(|| user_id.to_string());
                                let message = field("message");
                                toast(
                                    ToastKind::Error,
                                    format!("{name}: {}", user_facing_error(message, &failed)),
                                    cx,
                                );
                            }
                            let succeeded =
                                batch.get("succeeded").and_then(Value::as_u64).unwrap_or(0);
                            if succeeded > 0 {
                                toast(
                                    ToastKind::Success,
                                    t_with(
                                        "dialog.group_member_moderation.bulk_action_completed",
                                        &[("count", succeeded.to_string()), ("value", label)],
                                        cx,
                                    ),
                                    cx,
                                );
                            }
                        }
                    }
                    Err(message) if is_current => {
                        toast(ToastKind::Error, user_facing_error(&message, &failed), cx);
                    }
                    _ => {}
                }
                w.bulk.busy = false;
                w.bulk.progress = None;
                if is_current {
                    w.clear_selection(tab, cx);
                    w.groups_seen.mark();
                    w.reload(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
