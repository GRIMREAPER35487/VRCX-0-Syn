//! `useWorldDialogCurrentInstance`: when the dialog is for the instance the
//! game is in, the players of that instance from the game log's player list
//! (`loadCurrentInstanceRoster`), merged into the instance's row so it shows
//! who is there before (or without) the instance record naming them.
//!
//! Not ported: the owner fetch (`getUserProfile` / `getGroupProfile`) for
//! the row's creator: the row names the creator from the location, and
//! `recordLocationHintsFromInstances` / `recordGameRuntimePresence` have no
//! native store to write to.

use gpui::Context;

use super::WorldDialog;

/// `CurrentInstanceRosterSnapshot`, as far as the rows use it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Live {
    /// The location the snapshot is for.
    pub location: String,
    /// `players`: user id and display name.
    pub players: Vec<(String, String)>,
    /// `context.playerCount`.
    pub player_count: Option<f64>,
}

/// Whether `target` is a concrete instance location (`isInstanceLocation`).
pub(super) fn is_instance_location(target: &str) -> bool {
    let place = crate::roster::Place::parse(target);
    place.is_real_instance && !place.world_id.is_empty() && !place.instance_id.is_empty()
}

impl WorldDialog {
    /// Loads the live player list when this dialog is for the instance the
    /// running game is in, else drops it. Called when the session changes.
    pub(super) fn refresh_live(&mut self, cx: &mut Context<Self>) {
        let (running, current, backend) = {
            let s = self.session.read(cx);
            (
                s.game_running,
                s.current_location.clone(),
                s.backend.clone(),
            )
        };
        let live_here = running
            && is_instance_location(&self.target)
            && super::instances_tab::same_instance(&self.target, &current);
        if !live_here {
            if self.live.take().is_some() {
                cx.notify();
            }
            return;
        }
        let Some(backend) = backend else {
            return;
        };
        if self.live_loading {
            return;
        }
        self.live_loading = true;
        let target = self.target.clone();
        cx.spawn(async move |this, cx| {
            let asked = target.clone();
            let live = backend
                .call(move |h| {
                    let snapshot = h.current_player_list_snapshot(&asked);
                    Live {
                        location: asked,
                        player_count: snapshot.context.player_count.map(|n| n as f64),
                        players: snapshot
                            .players
                            .into_iter()
                            .map(|p| (p.user_id, p.display_name))
                            .collect(),
                    }
                })
                .await;
            let _ = this.update(cx, |d, cx| {
                d.live_loading = false;
                if let Some(live) = live {
                    if d.live.as_ref() != Some(&live) {
                        d.live = Some(live);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_concrete_instance_is_an_instance_location() {
        assert!(is_instance_location("wrld_1:123~region(us)"));
        assert!(!is_instance_location("wrld_1"));
        assert!(!is_instance_location("offline"));
        assert!(!is_instance_location(""));
    }
}
