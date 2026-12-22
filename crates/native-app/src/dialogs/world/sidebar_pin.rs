//! `WorldSidebarPinButton`: pins the world's rooms as a tab of the side
//! panel (`pinWorldRoomsTab` / `unpinWorldRoomsTab`). The tab layout is the
//! `sidebarTabLayout` config, written through [`sidepanel_tabs::write_layout`]
//! so the side panel shows the change at once.

use gpui::{prelude::*, AnyElement, App, Entity};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::page::toolbar_icon_button;
use vrcx_0_native_kit::panels::ToastKind;

use super::WorldDialog;
use crate::entity::actions::toast;
use crate::sidepanel_tabs::{self, TabItem, TabKind, LAYOUT_KEY};

/// Whether the tab is a `worldRooms` tab of this world.
fn is_rooms_of(item: &TabItem, world_id: &str) -> bool {
    matches!(&item.kind, TabKind::WorldRooms { world_id: w, .. } if w == world_id)
}

/// Whether a visible `worldRooms` tab of this world exists.
pub(super) fn is_pinned(layout: &[TabItem], world_id: &str) -> bool {
    layout
        .iter()
        .any(|item| item.visible && is_rooms_of(item, world_id))
}

/// `upsertWorldRoomsTab`: the tab shown, or added with a free id.
pub(super) fn upsert(layout: &[TabItem], world_id: &str, name: &str) -> Vec<TabItem> {
    let mut layout = sidepanel_tabs::normalize(layout);
    if let Some(existing) = layout.iter_mut().find(|i| is_rooms_of(i, world_id)) {
        existing.visible = true;
        return layout;
    }
    let mut id = format!("world-rooms-{world_id}");
    let mut index = 2;
    while layout.iter().any(|i| i.id == id) {
        id = format!("world-rooms-{world_id}-{index}");
        index += 1;
    }
    layout.push(TabItem {
        id,
        kind: TabKind::WorldRooms {
            world_id: world_id.to_string(),
            name: if name.trim().is_empty() {
                world_id.to_string()
            } else {
                name.trim().to_string()
            },
        },
        icon: String::new(),
        visible: true,
    });
    sidepanel_tabs::normalize(&layout)
}

/// `unpinWorldRoomsTab`: every tab of the world removed.
pub(super) fn remove(layout: &[TabItem], world_id: &str) -> Vec<TabItem> {
    layout
        .iter()
        .filter(|i| !is_rooms_of(i, world_id))
        .cloned()
        .collect()
}

/// `hydrateSidebarTabLayout`: reads the layout, then `pinned`.
pub(super) fn load(d: &mut WorldDialog, cx: &mut gpui::Context<WorldDialog>) {
    if let Some(layout) = sidepanel_tabs::written_layout(cx) {
        d.pinned = Some(is_pinned(&layout, &d.profile_id));
        return;
    }
    let world_id = d.profile_id.clone();
    d.run(
        cx,
        move |h| async move {
            let stored = h.config_string(LAYOUT_KEY, "");
            is_pinned(&sidepanel_tabs::normalize_str(&stored), &world_id)
        },
        |d, pinned, cx| {
            // A layout written while this was read is newer.
            d.pinned = Some(match sidepanel_tabs::written_layout(cx) {
                Some(layout) => is_pinned(&layout, &d.profile_id),
                None => pinned,
            });
            cx.notify();
        },
    );
}

/// The layout was written elsewhere (the side panel's tabs).
pub(super) fn sync(d: &mut WorldDialog, cx: &App) {
    if let Some(layout) = sidepanel_tabs::written_layout(cx) {
        d.pinned = Some(is_pinned(&layout, &d.profile_id));
    }
}

/// The toolbar button's click.
fn toggle(this: &Entity<WorldDialog>, cx: &mut App) {
    let (world_id, name, pinned, session) = {
        let d = this.read(cx);
        let name = super::s(d.world.as_ref(), "name").to_string();
        (d.profile_id.clone(), name, d.pinned, d.session.clone())
    };
    let Some(pinned) = pinned else {
        return;
    };
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    let this = this.clone();
    cx.spawn(async move |cx| {
        let stored = backend
            .call(|h| sidepanel_tabs::normalize_str(&h.config_string(LAYOUT_KEY, "")))
            .await;
        cx.update(|cx| {
            let Some(stored) = stored else {
                let key = if pinned {
                    "dialog.world.instances.unpin_from_sidebar_failed"
                } else {
                    "dialog.world.instances.pin_to_sidebar_failed"
                };
                return toast(ToastKind::Error, t(key, cx), cx);
            };
            let layout = sidepanel_tabs::written_layout(cx).unwrap_or(stored);
            let next = if pinned {
                remove(&layout, &world_id)
            } else {
                upsert(&layout, &world_id, &name)
            };
            sidepanel_tabs::write_layout(&session, &next, cx);
            this.update(cx, |d, cx| {
                d.pinned = Some(!pinned);
                cx.notify();
            });
            let key = if pinned {
                "dialog.world.instances.unpinned_from_sidebar"
            } else {
                "dialog.world.instances.pinned_to_sidebar"
            };
            toast(ToastKind::Success, t(key, cx), cx);
        });
    })
    .detach();
}

/// The `ToolbarIconButton` of the instances toolbar.
pub(super) fn button(d: &WorldDialog, this: &Entity<WorldDialog>, cx: &App) -> AnyElement {
    let pinned = d.pinned == Some(true);
    let this = this.clone();
    toolbar_icon_button(
        "world-dialog-sidebar-pin",
        if pinned { "pin-off" } else { "pin" },
        t(
            if pinned {
                "dialog.world.instances.unpin_from_sidebar"
            } else {
                "dialog.world.instances.pin_to_sidebar"
            },
            cx,
        ),
        pinned,
        d.world_id().is_empty() || d.pinned.is_none(),
        false,
        move |_, _, cx| toggle(&this, cx),
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rooms(layout: &[TabItem]) -> Vec<(String, bool)> {
        layout
            .iter()
            .filter_map(|i| match &i.kind {
                TabKind::WorldRooms { world_id, .. } => {
                    Some((i.id.clone(), i.visible && !world_id.is_empty()))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn pins_adds_a_tab_and_shows_a_hidden_one() {
        let base = sidepanel_tabs::default_layout();
        let pinned = upsert(&base, "wrld_1", " Rooms ");
        assert!(is_pinned(&pinned, "wrld_1"));
        assert_eq!(rooms(&pinned), [("world-rooms-wrld_1".to_string(), true)]);
        assert!(pinned
            .iter()
            .any(|i| matches!(&i.kind, TabKind::WorldRooms { name, .. } if name == "Rooms")));

        let mut hidden = pinned;
        for item in hidden.iter_mut() {
            if matches!(item.kind, TabKind::WorldRooms { .. }) {
                item.visible = false;
            }
        }
        assert!(!is_pinned(&hidden, "wrld_1"));
        let shown = upsert(&hidden, "wrld_1", "x");
        assert!(is_pinned(&shown, "wrld_1"));
        assert_eq!(rooms(&shown).len(), 1);
    }

    #[test]
    fn unpins_every_tab_of_the_world() {
        let pinned = upsert(&sidepanel_tabs::default_layout(), "wrld_1", "A");
        let other = upsert(&pinned, "wrld_2", "B");
        let left = remove(&other, "wrld_1");
        assert!(!is_pinned(&left, "wrld_1"));
        assert!(is_pinned(&left, "wrld_2"));
    }
}
