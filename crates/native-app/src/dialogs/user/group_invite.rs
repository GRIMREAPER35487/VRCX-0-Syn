//! `UserDialogGroupInviteDialog` (`UserDialogGroupInviteDialog.tsx`) with
//! `useUserDialogGroupInviteGroups` and `groupsForInvitePicker`
//! (`userDialogGroupInviteGroups.ts`): pick one of your groups you may
//! invite from, then invite the user. Nothing is sent until Invite is
//! pressed.

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Window};
use vrcx_0_application::social::{UserGroupsOverviewInput, VrchatGroupUserInput};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::{Combobox, ComboboxState, ToastKind};
use vrcx_0_native_kit::scale::{css_size, px};
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

use super::parts::{call, footer, header, response_failure};
use crate::entity::actions::toast;
use crate::entity::AppSession;
use crate::session::Session;

const DIALOG_ID: &str = "user-group-invite-dialog";
/// `sm:max-w-md`.
const DIALOG_WIDTH: f32 = 448.;
const MANAGE_GROUP_INVITES_PERMISSION: &str = "group-invites-manage";

/// A `UserGroupsOverviewGroup`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Group {
    pub group_id: String,
    pub name: String,
    pub short_code: String,
    pub permissions: Vec<String>,
}

/// `groupsForInvitePicker`: every group when the permissions could not be
/// read, else those you may manage invites in.
pub(super) fn groups_for_invite_picker(groups: &[Group], degraded: bool) -> Vec<Group> {
    if degraded {
        return groups.to_vec();
    }
    groups
        .iter()
        .filter(|g| {
            g.permissions
                .iter()
                .any(|p| p == "*" || p == MANAGE_GROUP_INVITES_PERMISSION)
        })
        .cloned()
        .collect()
}

/// `isAlreadyGroupMemberError`.
pub(super) fn is_already_member_error(status: i32, message: &str) -> bool {
    status == 400
        && message.starts_with("User ")
        && message.ends_with(" is already a member of this group.")
}

/// `groupLabel`: the name, with the short code in brackets.
fn group_label(group: &Group) -> String {
    let name = if group.name.is_empty() {
        &group.group_id
    } else {
        &group.name
    };
    if group.short_code.is_empty() {
        name.clone()
    } else {
        format!("{name} ({})", group.short_code)
    }
}

pub struct GroupInviteDialog {
    session: Entity<Session>,
    target_id: String,
    target_label: String,
    groups: Vec<Group>,
    loading: bool,
    degraded: bool,
    combo: Entity<ComboboxState>,
    sending: bool,
    generation: u64,
}

impl GroupInviteDialog {
    fn new(
        session: Entity<Session>,
        target_id: String,
        target_label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let combo = loading_combo(window, cx);
        let mut this = Self {
            session,
            target_id,
            target_label,
            groups: Vec::new(),
            loading: true,
            degraded: false,
            combo,
            sending: false,
            generation: 0,
        };
        this.reload(window, cx);
        this
    }

    /// `reload`: `getUserGroupsOverview({ force: true })`.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.groups.clear();
        self.loading = true;
        self.degraded = false;
        self.combo = loading_combo(window, cx);
        cx.notify();
        let (backend, user_id, endpoint) = {
            let s = self.session.read(cx);
            (s.backend.clone(), s.user_id.to_string(), s.endpoint.clone())
        };
        cx.spawn_in(window, async move |this, cx| {
            let result = call(backend, move |h| async move {
                let out = h
                    .groups()
                    .user_groups_overview(UserGroupsOverviewInput {
                        current_user_id: user_id,
                        endpoint,
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                let groups: Vec<Group> = out
                    .groups
                    .into_iter()
                    .map(|g| Group {
                        group_id: g.group_id,
                        name: g.name,
                        short_code: g.short_code.unwrap_or_default(),
                        permissions: g.permissions,
                    })
                    .collect();
                Ok((groups, out.permissions_degraded))
            })
            .await;
            let _ = this.update_in(cx, |d, window, cx| {
                if d.generation != generation {
                    return;
                }
                d.loading = false;
                match result {
                    Ok((groups, degraded)) => {
                        d.groups = groups_for_invite_picker(&groups, degraded);
                        d.degraded = degraded;
                        d.combo = group_combo(&d.groups, window, cx);
                    }
                    Err(_) => {
                        d.combo = group_combo(&[], window, cx);
                        let text = t("dialog.user.group_invite.load_failed", cx);
                        toast(ToastKind::Error, text, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `invite`: `sendGroupInvite`, then close.
    fn invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self
            .combo
            .read(cx)
            .selected()
            .and_then(|i| self.groups.get(i))
            .cloned()
        else {
            return;
        };
        if self.target_id.is_empty() || self.sending {
            return;
        }
        self.sending = true;
        super::super::host::set_busy(DIALOG_ID, true, cx);
        cx.notify();
        let backend = self.session.read(cx).backend.clone();
        let user_id = self.target_id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = call(backend, move |h| async move {
                let response = h
                    .groups()
                    .send_invite(VrchatGroupUserInput {
                        group_id: group.group_id,
                        user_id,
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                match response_failure(response.status, &response.data) {
                    None => Ok(()),
                    Some((status, message)) => Err(format!("{status}:{message}")),
                }
            })
            .await;
            // Told to the app even when the dialog was closed meanwhile.
            let _ = cx.update(|window, cx| {
                match &result {
                    Ok(()) => {
                        crate::revisions::bump(crate::revisions::Topic::Groups, cx);
                        let text = t("dialog.user.success.group_invite_sent", cx);
                        toast(ToastKind::Success, text, cx);
                    }
                    Err(e) => {
                        let (status, message) = e
                            .split_once(':')
                            .map(|(s, m)| (s.parse::<i32>().unwrap_or(0), m.to_string()))
                            .unwrap_or((0, e.clone()));
                        let key = if is_already_member_error(status, &message) {
                            "dialog.user.toast.user_already_group_member"
                        } else {
                            "dialog.user.toast.failed_to_send_group_invite"
                        };
                        toast(ToastKind::Error, t(key, cx), cx);
                    }
                }
                let _ = this.update(cx, |d, cx| {
                    d.sending = false;
                    super::super::host::set_busy(DIALOG_ID, false, cx);
                    if result.is_ok() {
                        super::super::host::close(DIALOG_ID, window, cx);
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
}

/// The picker while the groups load (`dialog.user.group_invite.loading`).
fn loading_combo(
    window: &mut Window,
    cx: &mut Context<GroupInviteDialog>,
) -> Entity<ComboboxState> {
    let placeholder = t("dialog.user.group_invite.loading", cx);
    cx.new(|cx| ComboboxState::new(&placeholder, Vec::new(), None, window, cx))
}

/// The picker over `groups` (`dialog.user.group_invite.select_group`).
fn group_combo(
    groups: &[Group],
    window: &mut Window,
    cx: &mut Context<GroupInviteDialog>,
) -> Entity<ComboboxState> {
    let placeholder = t("dialog.user.group_invite.select_group", cx);
    let items: Vec<SharedString> = groups.iter().map(|g| group_label(g).into()).collect();
    let state = cx.new(|cx| ComboboxState::new(&placeholder, items, None, window, cx));
    let this = cx.entity();
    // A pick re-renders the dialog so Invite enables.
    state.update(cx, |s, _| {
        s.on_change(move |_, _, cx| this.update(cx, |_, cx| cx.notify()))
    });
    state
}

impl Render for GroupInviteDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let label = if self.target_label.is_empty() {
            self.target_id.clone()
        } else {
            self.target_label.clone()
        };
        let description = t_with(
            "dialog.user.group_invite.description",
            &[("value", label)],
            cx,
        );
        let degraded: Option<AnyElement> = self.degraded.then(|| {
            let this = cx.entity();
            let disabled = self.loading || self.sending;
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(10.))
                .py(px(8.))
                .rounded(radius_lg())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.get("card"))
                .text_size(px(text::SM))
                .child(icon("alert-triangle", 16., p.get("card-foreground")))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(p.get("muted-foreground"))
                        .child(t("dialog.user.group_invite.permissions_degraded", cx)),
                )
                .child(
                    Button::new("user-group-invite-retry", t("common.action.retry", cx))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .disabled(disabled)
                        .on_click(move |_, window, cx| {
                            this.update(cx, |d, cx| d.reload(window, cx))
                        }),
                )
                .into_any_element()
        });
        let empty = t(
            if self.groups.is_empty() {
                "dialog.user.group_invite.no_groups"
            } else {
                "dialog.user.empty.no_results"
            },
            cx,
        );
        let _ = window;
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t("dialog.user.actions.invite_to_group", cx),
                Some(description),
                cx,
            ))
            .children(degraded)
            .child(
                div()
                    .when(self.loading || self.sending, |el| el.opacity(0.5))
                    .child(
                        Combobox::new("user-group-invite-combo", &self.combo)
                            // The dialog narrows with the window.
                            .width(dialog_width(css_size(window.viewport_size())) - 32.)
                            .empty_text(empty),
                    ),
            )
    }
}

fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    DIALOG_WIDTH.min(f32::from(viewport.width) - 32.)
}

fn dialog_footer(state: &Entity<GroupInviteDialog>, cx: &App) -> AnyElement {
    let d = state.read(cx);
    let (sending, loading) = (d.sending, d.loading);
    let can_invite = d.combo.read(cx).selected().is_some();
    let invite = state.clone();
    footer(cx)
        .child(
            Button::new("user-group-invite-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Outline)
                .disabled(sending)
                .on_click(|_, window, cx| super::super::host::close(DIALOG_ID, window, cx)),
        )
        .child(
            Button::new(
                "user-group-invite-send",
                t("dialog.user.actions.invite", cx),
            )
            .loading(sending)
            .disabled(!can_invite || loading || sending)
            .on_click(move |_, window, cx| invite.update(cx, |d, cx| d.invite(window, cx))),
        )
        .into_any_element()
}

/// Opens the dialog for the dialog's user (`groupInviteDialog.open`).
pub(crate) fn open(target_id: String, target_label: String, window: &mut Window, cx: &mut App) {
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    let state = cx.new(|cx| GroupInviteDialog::new(session, target_id, target_label, window, cx));
    let footer_state = state.clone();
    super::super::host::open(
        DIALOG_ID,
        state,
        super::super::host::DialogSpec::popover(dialog_width)
            .footer(move |_, cx| dialog_footer(&footer_state, cx)),
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: &str, permissions: &[&str]) -> Group {
        Group {
            group_id: id.into(),
            name: id.into(),
            short_code: String::new(),
            permissions: permissions.iter().map(|p| p.to_string()).collect(),
        }
    }

    #[test]
    fn picker_keeps_only_groups_you_can_invite_from() {
        let groups = vec![
            group("a", &["group-invites-manage"]),
            group("b", &["*"]),
            group("c", &["group-members-viewall"]),
            group("d", &[]),
        ];
        let ids = |rows: Vec<Group>| rows.into_iter().map(|g| g.group_id).collect::<Vec<_>>();
        assert_eq!(ids(groups_for_invite_picker(&groups, false)), ["a", "b"]);
        assert_eq!(
            ids(groups_for_invite_picker(&groups, true)),
            ["a", "b", "c", "d"]
        );
    }

    #[test]
    fn already_member_error_is_recognised() {
        let message = "User usr_1 is already a member of this group.";
        assert!(is_already_member_error(400, message));
        assert!(!is_already_member_error(403, message));
        assert!(!is_already_member_error(400, "nope"));
    }

    #[test]
    fn label_adds_the_short_code() {
        let mut g = group("g", &[]);
        g.name = "Name".into();
        assert_eq!(group_label(&g), "Name");
        g.short_code = "ABCD.1234".into();
        assert_eq!(group_label(&g), "Name (ABCD.1234)");
    }
}
