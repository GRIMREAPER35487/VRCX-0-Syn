//! What the user dialog loads beside the profile
//! (`useUserDialogSupplementalData`, `useUserDialogProfileResource`,
//! `useUserDialogTabData`, `useEconomyBalance`): the friend status of a
//! non-friend (`appVrchatFriendStatusGet`), the friend log's relationship
//! history, the tab counts (`appUserDialogTabCountsGet`), the signed-in
//! user's VRC credits (`appVrchatEconomyBalanceGet`, live through
//! `realtimeEconomyBalance`) and the current avatar's details.

use gpui::Context;
use serde_json::{json, Value};
use vrcx_0_application::social::VrchatGroupUserGroupsInput;

use super::worlds_tab::response_json;
use super::{current_avatar, s, Relationship, TabCounts, UserDialog};
use crate::revisions::{revision, Topic};

/// `getFriendStatus`'s keys.
const FRIEND_STATUS_KEYS: [&str; 3] = ["incomingRequest", "isFriend", "outgoingRequest"];

/// `{ ...profile, ...friendStatus }`.
pub(super) fn merge_friend_status(profile: &mut Value, status: &Value) {
    let (Some(p), Some(s)) = (profile.as_object_mut(), status.as_object()) else {
        return;
    };
    for key in FRIEND_STATUS_KEYS {
        if let Some(value) = s.get(key) {
            p.insert(key.to_string(), value.clone());
        }
    }
}

/// `getFriendStatus`'s result: the three flags, `true` only when the API
/// says `true`.
pub(super) fn friend_status_from(json: &Value) -> Value {
    let flag = |k: &str| json.get(k).and_then(Value::as_bool) == Some(true);
    json!({
        "incomingRequest": flag("incomingRequest"),
        "isFriend": flag("isFriend"),
        "outgoingRequest": flag("outgoingRequest"),
    })
}

/// `economyBalanceQueryOptions`: the finite `balance`.
pub(super) fn balance_from(json: &Value) -> Option<f64> {
    let balance = match json.get("balance")? {
        Value::Number(n) => n.as_f64()?,
        Value::String(text) => text.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    balance.is_finite().then_some(balance)
}

/// `normalizeUserRelationshipHistory` over friend log rows (`Friend` and
/// `Unfriend` only).
pub(super) fn relationship_from(rows: &[(i64, String, String)]) -> Vec<Relationship> {
    rows.iter()
        .filter(|(_, kind, _)| kind == "Friend" || kind == "Unfriend")
        .map(|(row_id, kind, created_at)| Relationship {
            row_id: *row_id,
            unfriend: kind == "Unfriend",
            created_at: created_at.clone(),
        })
        .collect()
}

/// `formatUserDialogTabCount`: the count text and whether it is zero.
pub(super) fn tab_count_text(count: Option<u32>) -> Option<(String, bool)> {
    count.map(|c| (c.to_string(), c == 0))
}

impl UserDialog {
    /// The latest `realtimeEconomyBalance` for the signed-in user:
    /// `(userId, walletBalance)`.
    pub(super) fn balance_event(&self, cx: &gpui::App) -> Option<(String, i64)> {
        let session = self.session.read(cx);
        let event = session.ancillary.get("realtimeEconomyBalance")?;
        Some((
            s(Some(event), "userId").to_string(),
            event.get("walletBalance").and_then(Value::as_i64)?,
        ))
    }

    /// `vrchatEconomyRepository.setBalance` from the realtime event: a new
    /// balance for this user replaces the shown one.
    pub(super) fn sync_balance(&mut self, cx: &gpui::App) {
        if !self.is_current_user(cx) {
            return;
        }
        let Some((user, balance)) = self.balance_event(cx) else {
            return;
        };
        if user == self.user_id && self.credits_event != Some(balance) {
            self.credits_event = Some(balance);
            self.credits = Some(balance as f64);
        }
    }

    /// `useEconomyBalance(userId, true)` and its `refetch`.
    pub(super) fn load_credits(&mut self, cx: &mut Context<Self>) {
        if !self.is_current_user(cx) {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let (id, user) = (self.user_id.clone(), self.user_id.clone());
        cx.spawn(async move |this, cx| {
            let balance = backend
                .call_async(move |h| async move {
                    let response = h.vrchat_remote().economy_balance(id).await.ok()?;
                    if !(200..300).contains(&response.status) {
                        return None;
                    }
                    balance_from(&serde_json::from_str::<Value>(&response.data).ok()?)
                })
                .await
                .flatten();
            let _ = this.update(cx, |d, cx| {
                if d.user_id == user {
                    d.credits = balance;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `getFriendStatus` for a non-friend target; merged into the profile.
    pub(super) fn load_friend_status(&mut self, generation: u64, cx: &mut Context<Self>) {
        if self.is_current_user(cx) {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let id = self.user_id.clone();
        let request = self.status_request;
        cx.spawn(async move |this, cx| {
            let status = backend
                .call_async(move |h| async move {
                    let response = h.vrchat_remote().friend_status(id).await.ok()?;
                    if !(200..300).contains(&response.status) {
                        return None;
                    }
                    let json = serde_json::from_str::<Value>(&response.data).ok()?;
                    Some(friend_status_from(&json))
                })
                .await
                .flatten();
            let _ = this.update(cx, |d, cx| {
                if d.generation != generation || d.status_request != request {
                    return;
                }
                let Some(status) = status else {
                    return;
                };
                if let Some(profile) = d.profile.as_mut() {
                    merge_friend_status(profile, &status);
                    d.sync_friend_menu(cx);
                }
                d.friend_status = Some(status);
                cx.notify();
            });
        })
        .detach();
    }

    /// `loadUserDialogTabCounts`.
    pub(super) fn load_tab_counts(&mut self, generation: u64, force: bool, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let me = self.is_current_user(cx);
        let opt_out = super::b(
            Some(&self.session.read(cx).current_user),
            "hasSharedConnectionsOptOut",
        );
        let input = json!({
            "userId": self.user_id,
            "avatarReleaseStatus": "all",
            "includeMutualFriends": !me && !opt_out,
            "force": force,
            "groupsRevision": revision(Topic::Groups) as u32,
            "ownContentRevision": if me {
                revision(Topic::Worlds).wrapping_add(revision(Topic::Avatars)) as u32
            } else {
                0
            },
        });
        cx.spawn(async move |this, cx| {
            let counts = backend
                .call_async(move |h| async move {
                    let input = serde_json::from_value(input).ok()?;
                    let out = h.user_dialog_tab_counts(input).await.ok()?;
                    serde_json::to_value(out).ok()
                })
                .await
                .flatten();
            let _ = this.update(cx, |d, cx| {
                if d.generation != generation {
                    return;
                }
                let Some(counts) = counts else {
                    return;
                };
                let count = |k: &str| {
                    counts
                        .get(k)
                        .and_then(Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok())
                };
                d.tab_counts = TabCounts {
                    mutual: count("mutualFriends"),
                    groups: count("groups"),
                    worlds: count("worlds"),
                    favorite_worlds: count("favoriteWorlds"),
                    avatars: count("avatars"),
                }
                .or(d.tab_counts);
                cx.notify();
            });
        })
        .detach();
    }

    /// The group count alone, from one read of the user's groups. A read
    /// that fails keeps the count shown.
    pub(super) fn load_group_count(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let (generation, request) = (self.generation, self.groups_request);
        let user_id = self.user_id.clone();
        cx.spawn(async move |this, cx| {
            let count = backend
                .call_async(move |h| async move {
                    let response = h
                        .groups()
                        .user_groups(VrchatGroupUserGroupsInput { user_id })
                        .await
                        .ok()?;
                    let json = response_json(&response, "groups").ok()?;
                    u32::try_from(json.as_array()?.len()).ok()
                })
                .await
                .flatten();
            let _ = this.update(cx, |d, cx| {
                if d.generation != generation || d.groups_request != request {
                    return;
                }
                if count.is_some() {
                    d.tab_counts.groups = count;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `getFriendLogHistory(owner, { targetUserId, types })`: the
    /// relationship history of a non-self target.
    pub(super) fn load_relationship(&mut self, generation: u64, cx: &mut Context<Self>) {
        let (backend, owner) = {
            let session = self.session.read(cx);
            (session.backend.clone(), session.user_id.to_string())
        };
        let target = self.user_id.trim().to_string();
        let Some(backend) = backend else {
            return;
        };
        if owner.is_empty() || target.is_empty() || self.is_current_user(cx) {
            return;
        }
        let input = json!({
            "userId": owner,
            "targetUserId": target,
            "types": ["Friend", "Unfriend", "DisplayName"],
        });
        let request = self.status_request;
        cx.spawn(async move |this, cx| {
            let rows = backend
                .call(move |h| {
                    let input = serde_json::from_value(input).ok()?;
                    let rows = h.local_data().friend_log_history_query(input).ok()?;
                    Some(
                        rows.into_iter()
                            .map(|r| (r.row_id, r.r#type, r.created_at))
                            .collect::<Vec<_>>(),
                    )
                })
                .await
                .flatten();
            let _ = this.update(cx, |d, cx| {
                if d.generation != generation || d.status_request != request {
                    return;
                }
                let Some(rows) = rows else {
                    return;
                };
                d.relationship = relationship_from(&rows);
                d.friended_log = d
                    .relationship
                    .first()
                    .filter(|latest| !latest.unfriend)
                    .map(|latest| latest.created_at.clone())
                    .unwrap_or_default();
                cx.notify();
            });
        })
        .detach();
    }

    /// The date `friendedAt` resolves from the friend log.
    pub(super) fn friended_from_log(&self) -> &str {
        &self.friended_log
    }

    /// `getCurrentAvatarDetails` for the signed-in user's profile, once per
    /// load, when its avatar lacks a usable name or image.
    pub(super) fn hydrate_current_avatar(&mut self, generation: u64, cx: &mut Context<Self>) {
        if self.avatar_hydrated || !self.is_current_user(cx) {
            return;
        }
        let Some(profile) = self.profile.clone().filter(current_avatar::should_hydrate) else {
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.avatar_hydrated = true;
        let avatar_id = s(Some(&profile), "currentAvatar").to_string();
        let id = avatar_id.clone();
        cx.spawn(async move |this, cx| {
            let avatar = backend
                .call_async(move |h| current_avatar::details(h, id, profile))
                .await
                .flatten();
            let _ = this.update(cx, |d, cx| {
                if d.generation != generation {
                    return;
                }
                let (Some(avatar), Some(profile)) = (avatar, d.profile.as_ref()) else {
                    return;
                };
                if s(Some(profile), "currentAvatar") != avatar_id
                    && !s(Some(profile), "currentAvatar").is_empty()
                {
                    return;
                }
                d.profile = Some(current_avatar::merge_current_avatar(profile, &avatar));
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friend_status_merges_over_the_profile() {
        let mut profile = json!({ "id": "usr_a", "isFriend": true, "note": "x" });
        merge_friend_status(
            &mut profile,
            &friend_status_from(&json!({ "outgoingRequest": true, "isFriend": false })),
        );
        assert_eq!(
            profile,
            json!({
                "id": "usr_a",
                "note": "x",
                "isFriend": false,
                "incomingRequest": false,
                "outgoingRequest": true,
            })
        );
    }

    #[test]
    fn balances_are_finite_numbers() {
        assert_eq!(balance_from(&json!({ "balance": 120 })), Some(120.));
        assert_eq!(balance_from(&json!({ "balance": "7" })), Some(7.));
        assert_eq!(balance_from(&json!({ "balance": null })), None);
        assert_eq!(balance_from(&json!({})), None);
    }

    #[test]
    fn relationship_keeps_friend_and_unfriend_rows() {
        let rows = vec![
            (3, "Unfriend".to_string(), "2024-02-01".to_string()),
            (2, "DisplayName".to_string(), "2024-01-15".to_string()),
            (1, "Friend".to_string(), "2024-01-01".to_string()),
        ];
        let history = relationship_from(&rows);
        assert_eq!(history.len(), 2);
        assert!(history[0].unfriend);
        assert_eq!(history[1].row_id, 1);
        assert_eq!(tab_count_text(Some(0)), Some(("0".into(), true)));
        assert_eq!(tab_count_text(None), None);
    }
}
