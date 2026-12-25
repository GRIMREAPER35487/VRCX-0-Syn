//! `useMyGroupsBatchController`: leave and visibility batches over the
//! selected groups, with the confirm for leaving and the progress.

use gpui::{Context, Window};
use serde_json::Value;
use vrcx_0_application::social::{
    GroupMembershipBatchAction, GroupMembershipBatchInput, GroupMembershipBatchItemState,
};
use vrcx_0_contracts::vrchat_requests::GroupMemberVisibility;
use vrcx_0_core::OwnerId;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;

use super::api::user_error;
use super::rows::{resolve_batch_progress, Visibility};
use super::MyGroupsPage;
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};

/// The runtime event the batch reports its progress in.
pub const PROGRESS_EVENT: &str = "groupMembershipBatchProgress";

/// `CONFIRM_NAME_LIMIT`.
const CONFIRM_NAME_LIMIT: usize = 8;

/// `MyGroupsBatchTarget`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub group_id: String,
    pub name: String,
}

/// `describeTargets` without the translation: the first names, and how many
/// more there are.
pub fn describe_targets(targets: &[Target]) -> (String, usize) {
    let names = targets
        .iter()
        .take(CONFIRM_NAME_LIMIT)
        .map(|target| {
            if target.name.is_empty() {
                target.group_id.as_str()
            } else {
                target.name.as_str()
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    (names, targets.len().saturating_sub(CONFIRM_NAME_LIMIT))
}

/// The page's batch state.
#[derive(Default)]
pub struct Batch {
    pub busy: bool,
    pub progress: Option<(u32, u32)>,
    pub run: u64,
    /// The progress event that was there before the batch began.
    pub baseline: Option<Value>,
}

fn api_visibility(visibility: Visibility) -> GroupMemberVisibility {
    match visibility {
        Visibility::Visible => GroupMemberVisibility::Visible,
        Visibility::Friends => GroupMemberVisibility::Friends,
        Visibility::Hidden => GroupMemberVisibility::Hidden,
    }
}

enum Kind {
    Leave,
    Visibility(Visibility),
}

impl MyGroupsPage {
    /// The effect over `batchProgressEvent`.
    pub(super) fn update_batch_progress(&mut self, cx: &mut Context<Self>) {
        if !self.batch.busy {
            return;
        }
        let session = self.session.read(cx);
        let event = session.ancillary.get(PROGRESS_EVENT);
        let next = resolve_batch_progress(
            self.batch.busy,
            &session.endpoint,
            &session.user_id,
            event,
            self.batch.baseline.as_ref(),
        );
        if let Some(next) = next {
            if self.batch.progress != Some(next) {
                self.batch.progress = Some(next);
                cx.notify();
            }
        }
    }

    /// `leaveGroups`.
    pub(super) fn leave_groups(
        &mut self,
        targets: Vec<Target>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.batch.busy || targets.is_empty() {
            return;
        }
        let (names, extra) = describe_targets(&targets);
        let names = if extra == 0 {
            names
        } else {
            t_with(
                "view.my_groups.confirm_more_groups",
                &[("names", names), ("count", extra.to_string())],
                cx,
            )
            .to_string()
        };
        let options = Confirm {
            details: String::new(),
            title: t_with(
                "view.my_groups.confirm_leave_title",
                &[("count", targets.len().to_string())],
                cx,
            )
            .to_string(),
            description: format!(
                "{names} — {}",
                t("view.my_groups.confirm_leave_warning", cx)
            ),
            confirm_text: t("view.my_groups.leave", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _, cx| {
                if ok {
                    let _ = page.update(cx, |page, cx| page.run_batch(Kind::Leave, targets, cx));
                }
            },
            window,
            cx,
        );
    }

    /// `setVisibility`.
    pub(super) fn set_visibility(
        &mut self,
        targets: Vec<Target>,
        visibility: Visibility,
        cx: &mut Context<Self>,
    ) {
        self.run_batch(Kind::Visibility(visibility), targets, cx);
    }

    fn run_batch(&mut self, kind: Kind, targets: Vec<Target>, cx: &mut Context<Self>) {
        if self.batch.busy || targets.is_empty() {
            return;
        }
        let (owner, endpoint, backend) = {
            let s = self.session.read(cx);
            (s.user_id.to_string(), s.endpoint.clone(), s.backend.clone())
        };
        let Some(backend) = backend else {
            return;
        };
        // The batch belongs to the account the page shows.
        if owner.is_empty() || owner != self.loaded_for {
            return;
        }
        self.batch.run += 1;
        let run = self.batch.run;
        self.batch.busy = true;
        self.batch.baseline = self.session.read(cx).ancillary.get(PROGRESS_EVENT).cloned();
        self.batch.progress = Some((0, targets.len() as u32));
        cx.notify();

        let action = match kind {
            Kind::Leave => GroupMembershipBatchAction::Leave,
            Kind::Visibility(v) => GroupMembershipBatchAction::SetVisibility {
                visibility: api_visibility(v),
            },
        };
        let input = GroupMembershipBatchInput {
            expected_owner_user_id: OwnerId::new(owner.clone()),
            expected_endpoint: endpoint.clone(),
            action,
            group_ids: targets.iter().map(|t| t.group_id.clone()).collect(),
        };
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    h.run_group_membership_batch(input)
                        .await
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("The runtime stopped.".to_string()));
            let _ = this.update(cx, |page, cx| {
                let current = |page: &Self, cx: &Context<Self>| {
                    let s = page.session.read(cx);
                    page.batch.run == run && s.user_id == owner && s.endpoint == endpoint
                };
                let is_current = current(page, cx);
                // Announced even for a batch of an account since left.
                let changed = result.as_ref().is_ok_and(|batch| batch.succeeded > 0);
                if changed {
                    super::notify_changed();
                    crate::revisions::bump(crate::revisions::Topic::Groups, cx);
                }
                match result {
                    Ok(batch) if is_current => {
                        if batch.owner_user_id.as_str() == owner && batch.endpoint == endpoint {
                            page.batch.progress = Some((batch.total, batch.total));
                            let fallback = t("view.my_groups.batch_item_failed", cx).to_string();
                            for item in &batch.items {
                                if item.state == GroupMembershipBatchItemState::Applied {
                                    continue;
                                }
                                let name = targets
                                    .iter()
                                    .find(|t| t.group_id == item.group_id)
                                    .map(|t| t.name.clone())
                                    .filter(|n| !n.is_empty())
                                    .unwrap_or_else(|| item.group_id.clone());
                                toast(
                                    ToastKind::Error,
                                    format!("{name}: {}", user_error(&item.message, &fallback)),
                                    cx,
                                );
                            }
                            if batch.succeeded > 0 {
                                let key = match kind {
                                    Kind::Leave => "view.my_groups.leave_completed",
                                    Kind::Visibility(_) => "view.my_groups.visibility_completed",
                                };
                                toast(
                                    ToastKind::Success,
                                    t_with(key, &[("count", batch.succeeded.to_string())], cx),
                                    cx,
                                );
                            }
                        }
                    }
                    Err(message) if is_current => {
                        let fallback = t("view.my_groups.batch_failed", cx);
                        toast(ToastKind::Error, user_error(&message, &fallback), cx);
                    }
                    _ => {}
                }
                if page.batch.run == run {
                    page.batch.busy = false;
                    page.batch.progress = None;
                    if is_current {
                        // `onCompleted`.
                        page.selection.clear();
                        page.load_groups(true, cx);
                        page.groups_seen.mark();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(id: &str, name: &str) -> Target {
        Target {
            group_id: id.into(),
            name: name.into(),
        }
    }

    #[test]
    fn names_fall_back_to_ids_and_cap_at_eight() {
        let targets: Vec<_> = (0..10)
            .map(|i| target(&format!("grp_{i}"), if i == 1 { "" } else { "N" }))
            .collect();
        let (names, extra) = describe_targets(&targets);
        assert_eq!(extra, 2);
        assert!(names.starts_with("N, grp_1, N"));
        assert_eq!(names.split(", ").count(), 8);
        let (names, extra) = describe_targets(&targets[..2]);
        assert_eq!((names.as_str(), extra), ("N, grp_1", 0));
    }
}
