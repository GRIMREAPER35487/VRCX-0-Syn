//! `useMyGroupMembershipLists`: the invitations, join requests and blocked
//! groups of the signed-in user, and the actions on them.

use std::sync::Arc;

use gpui::{Context, Window};
use serde_json::Value;
use vrcx_0_application::social::{
    GroupMembershipListStatus, VrchatGroupIdInput, VrchatGroupMembershipListInput,
    VrchatGroupUserInput,
};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use super::api::{response_json, user_error};
use super::rows::GroupRow;
use super::MyGroupsPage;
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};

type Host = Arc<DesktopRuntimeHostState>;

/// `MyGroupMembershipKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Invited,
    Requested,
    Blocked,
}

impl Kind {
    /// `listStatusByKind`.
    fn status(self) -> GroupMembershipListStatus {
        match self {
            Kind::Invited => GroupMembershipListStatus::Invited,
            Kind::Requested => GroupMembershipListStatus::Requested,
            Kind::Blocked => GroupMembershipListStatus::UserBlocked,
        }
    }
}

/// `MyGroupMembershipRow`.
#[derive(Clone, Debug, PartialEq)]
pub struct MembershipRow {
    pub group: GroupRow,
    pub kind: Kind,
}

/// `MembershipLists`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lists {
    pub invited: Vec<MembershipRow>,
    pub requested: Vec<MembershipRow>,
    pub blocked: Vec<MembershipRow>,
}

impl Lists {
    fn list_mut(&mut self, kind: Kind) -> &mut Vec<MembershipRow> {
        match kind {
            Kind::Invited => &mut self.invited,
            Kind::Requested => &mut self.requested,
            Kind::Blocked => &mut self.blocked,
        }
    }

    /// `removeRow`.
    pub fn remove(&mut self, kind: Kind, group_id: &str) {
        self.list_mut(kind).retain(|row| row.group.id != group_id);
    }

    /// `blockGroup`'s `onDone`: the row leaves its list and heads the
    /// blocked one.
    pub fn block(&mut self, row: &MembershipRow) {
        self.remove(row.kind, &row.group.id);
        self.blocked.insert(
            0,
            MembershipRow {
                group: row.group.clone(),
                kind: Kind::Blocked,
            },
        );
    }

    /// The pending section: invitations, then requests.
    pub fn pending(&self) -> Vec<MembershipRow> {
        self.invited
            .iter()
            .chain(self.requested.iter())
            .cloned()
            .collect()
    }
}

/// `fetchMembershipList`'s mapping of the response rows.
pub fn parse_list(json: &Value, kind: Kind) -> Vec<MembershipRow> {
    json.as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(GroupRow::from_value)
                .map(|group| MembershipRow { group, kind })
                .collect()
        })
        .unwrap_or_default()
}

async fn fetch_list(h: Host, user_id: String, kind: Kind) -> Result<Vec<MembershipRow>, String> {
    let response = h
        .groups()
        .membership_list(VrchatGroupMembershipListInput {
            user_id,
            status: kind.status(),
        })
        .await
        .map_err(|e| e.to_string())?;
    let json = response_json(&response, "VRChat group request failed")?;
    Ok(parse_list(&json, kind))
}

/// What a membership card's button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Accept,
    Decline,
    Cancel,
    Block,
    Unblock,
}

async fn perform(h: Host, action: Action, group_id: String, user_id: String) -> Result<(), String> {
    let groups = h.groups();
    let response = match action {
        Action::Accept => groups.join(VrchatGroupIdInput { group_id }).await,
        Action::Decline => {
            groups
                .decline_invite(VrchatGroupUserInput { group_id, user_id })
                .await
        }
        Action::Cancel => groups.cancel_request(VrchatGroupIdInput { group_id }).await,
        Action::Block => groups.block(VrchatGroupIdInput { group_id }).await,
        Action::Unblock => {
            groups
                .unblock(VrchatGroupUserInput { group_id, user_id })
                .await
        }
    }
    .map_err(|e| e.to_string())?;
    response_json(&response, "VRChat group request failed").map(|_| ())
}

/// The membership half of the page's state.
#[derive(Default)]
pub struct Membership {
    pub lists: Lists,
    pub busy_group: String,
    pub seq: u64,
}

impl MyGroupsPage {
    /// `load`.
    pub(super) fn load_membership(&mut self, cx: &mut Context<Self>) {
        self.membership.seq += 1;
        let seq = self.membership.seq;
        let user_id = self.current_user(cx);
        let backend = self.session.read(cx).backend.clone();
        let (false, Some(backend)) = (user_id.is_empty(), backend) else {
            self.membership.lists = Lists::default();
            cx.notify();
            return;
        };
        cx.spawn(async move |this, cx| {
            // `Promise.all`: the three requests run together.
            let start = |kind: Kind| {
                let user_id = user_id.clone();
                backend.call_async(move |h| async move { fetch_list(h, user_id, kind).await })
            };
            let (invited, requested, blocked) = (
                start(Kind::Invited),
                start(Kind::Requested),
                start(Kind::Blocked),
            );
            let flatten = |r: Option<Result<Vec<MembershipRow>, String>>| {
                r.unwrap_or_else(|| Err("The runtime stopped.".to_string()))
            };
            let (invited, requested, blocked) = (
                flatten(invited.await),
                flatten(requested.await),
                flatten(blocked.await),
            );
            let result = (|| {
                Ok::<_, String>(Lists {
                    invited: invited?,
                    requested: requested?,
                    blocked: blocked?,
                })
            })();
            let _ = this.update(cx, |page, cx| {
                if page.membership.seq != seq {
                    return;
                }
                match result {
                    Ok(lists) => page.membership.lists = lists,
                    Err(message) => {
                        let fallback = t("view.my_groups.membership_load_failed", cx);
                        toast(ToastKind::Error, user_error(&message, &fallback), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `runAction`.
    fn run_membership_action(
        &mut self,
        row: MembershipRow,
        action: Action,
        success: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let group_id = row.group.id.clone();
        if group_id.is_empty() || !self.membership.busy_group.is_empty() {
            return;
        }
        let user_id = self.current_user(cx);
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.membership.busy_group = group_id.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let id = group_id.clone();
            let result = backend
                .call_async(move |h| async move { perform(h, action, id, user_id).await })
                .await
                .unwrap_or_else(|| Err("The runtime stopped.".to_string()));
            let _ = this.update(cx, |page, cx| {
                page.membership.busy_group.clear();
                match result {
                    Ok(()) => {
                        match action {
                            Action::Accept => {
                                page.membership.lists.remove(Kind::Invited, &group_id);
                                // `bumpMyGroupsRevision`: the joined list reloads.
                                page.load_groups(true, cx);
                            }
                            Action::Decline => {
                                page.membership.lists.remove(Kind::Invited, &group_id)
                            }
                            Action::Cancel => {
                                page.membership.lists.remove(Kind::Requested, &group_id)
                            }
                            Action::Block => page.membership.lists.block(&row),
                            Action::Unblock => {
                                page.membership.lists.remove(Kind::Blocked, &group_id)
                            }
                        }
                        if let Some(message) = success {
                            toast(ToastKind::Success, message, cx);
                        }
                    }
                    Err(message) => {
                        let fallback = t("view.my_groups.membership_action_failed", cx);
                        toast(ToastKind::Error, user_error(&message, &fallback), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn membership_action(
        &mut self,
        row: MembershipRow,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            Action::Accept => {
                let message = t("view.my_groups.invite_accepted", cx).to_string();
                self.run_membership_action(row, action, Some(message), cx);
            }
            Action::Block => {
                // `blockGroup`: confirm first.
                let options = Confirm {
                    details: String::new(),
                    title: t("view.my_groups.confirm_block_title", cx).to_string(),
                    description: row.group.label().to_string(),
                    confirm_text: t("view.my_groups.block", cx).to_string(),
                    cancel_text: t("common.actions.cancel", cx).to_string(),
                    destructive: true,
                };
                let page = cx.weak_entity();
                confirm(
                    options,
                    move |ok, _, cx| {
                        if ok {
                            let _ = page.update(cx, |page, cx| {
                                page.run_membership_action(row, Action::Block, None, cx)
                            });
                        }
                    },
                    window,
                    cx,
                );
            }
            _ => self.run_membership_action(row, action, None, cx),
        }
    }

    pub(super) fn reset_membership(&mut self) {
        self.membership.seq += 1;
        self.membership.lists = Lists::default();
        self.membership.busy_group.clear();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn row(id: &str, kind: Kind) -> MembershipRow {
        MembershipRow {
            group: GroupRow::from_value(&json!({"id": id, "name": id})).unwrap(),
            kind,
        }
    }

    #[test]
    fn rows_parse_with_their_kind() {
        let json = json!([{"groupId": "grp_1", "name": "A"}, 4, {"id": "grp_2"}]);
        let rows = parse_list(&json, Kind::Invited);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].group.id, "grp_1");
        assert!(rows.iter().all(|r| r.kind == Kind::Invited));
        assert!(parse_list(&json!({"x": 1}), Kind::Blocked).is_empty());
    }

    #[test]
    fn remove_and_block_move_rows() {
        let mut lists = Lists {
            invited: vec![row("grp_1", Kind::Invited), row("grp_2", Kind::Invited)],
            requested: vec![row("grp_3", Kind::Requested)],
            blocked: vec![row("grp_9", Kind::Blocked)],
        };
        lists.remove(Kind::Invited, "grp_1");
        assert_eq!(lists.invited.len(), 1);
        let blocked = row("grp_3", Kind::Requested);
        lists.block(&blocked);
        assert!(lists.requested.is_empty());
        assert_eq!(lists.blocked[0].group.id, "grp_3");
        assert_eq!(lists.blocked[0].kind, Kind::Blocked);
        assert_eq!(lists.blocked.len(), 2);
    }

    #[test]
    fn pending_lists_invitations_before_requests() {
        let lists = Lists {
            invited: vec![row("grp_1", Kind::Invited)],
            requested: vec![row("grp_2", Kind::Requested)],
            blocked: vec![],
        };
        let ids: Vec<_> = lists.pending().iter().map(|r| r.group.id.clone()).collect();
        assert_eq!(ids, ["grp_1", "grp_2"]);
    }
}
