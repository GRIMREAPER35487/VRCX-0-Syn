//! The pictures a row looks up: a group's icon for a group actor
//! (`useNotificationActorImage`, `groupProfileQueryOptions`) and an
//! inventory boop emoji's image (`useNotificationEmojiImage`,
//! `getUserInventoryItem` with `resolveInventoryImageUrl`). Rows ask while
//! drawing; the page fetches what is missing once, after the frame.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::Context;
use serde_json::Value;
use vrcx_0_application::social::VrchatGroupProfileInput;

use super::model::field;
use super::NotificationsPage;
use crate::revisions::{Seen, Topic};

/// The looked-up pictures and what is still to ask for.
pub(super) struct Media {
    groups_seen: Seen,
    /// A group's `iconUrl` by group id.
    groups: Rc<RefCell<HashMap<String, String>>>,
    asked_groups: HashSet<String>,
    /// An inventory item's image by (user id, inventory id).
    inventory: Rc<RefCell<HashMap<(String, String), String>>>,
    asked_inventory: HashSet<(String, String)>,
    missing_groups: RefCell<Vec<String>>,
    missing_inventory: RefCell<Vec<(String, String)>>,
}

impl Default for Media {
    fn default() -> Self {
        Self {
            groups_seen: Seen::new(Topic::Groups),
            groups: Rc::default(),
            asked_groups: HashSet::new(),
            inventory: Rc::default(),
            asked_inventory: HashSet::new(),
            missing_groups: RefCell::default(),
            missing_inventory: RefCell::default(),
        }
    }
}

impl Media {
    /// Called at the start of a frame: what the frame lacks is collected anew.
    /// A group that was edited, joined or left has its icon asked for again.
    pub(super) fn begin_frame(&mut self) {
        if self.groups_seen.changed() {
            self.groups.borrow_mut().clear();
            self.asked_groups.clear();
        }
        self.missing_groups.borrow_mut().clear();
        self.missing_inventory.borrow_mut().clear();
    }

    /// The group's icon (a file URL), or empty while it is not known.
    pub(super) fn group_icon(&self, group_id: &str) -> String {
        let id = group_id.trim();
        if id.is_empty() {
            return String::new();
        }
        if let Some(icon) = self.groups.borrow().get(id) {
            return icon.clone();
        }
        self.missing_groups.borrow_mut().push(id.to_string());
        String::new()
    }

    /// The inventory item's image (a file URL), or empty while unknown.
    pub(super) fn inventory_image(&self, user_id: &str, inventory_id: &str) -> String {
        let key = (user_id.trim().to_string(), inventory_id.trim().to_string());
        if key.0.is_empty() || key.1.is_empty() {
            return String::new();
        }
        if let Some(url) = self.inventory.borrow().get(&key) {
            return url.clone();
        }
        self.missing_inventory.borrow_mut().push(key);
        String::new()
    }
}

/// `resolveInventoryImageUrl`: the first non-empty image of the item, its
/// `item`, its `template` or its `metadata`.
pub(super) fn inventory_image_url(item: &Value) -> String {
    let at = |parent: &str, key: &str| -> String {
        if parent.is_empty() {
            field(item, key)
        } else {
            item.get(parent).map(|p| field(p, key)).unwrap_or_default()
        }
    };
    [
        ("", "imageUrl"),
        ("", "thumbnailUrl"),
        ("item", "imageUrl"),
        ("item", "thumbnailUrl"),
        ("template", "imageUrl"),
        ("template", "thumbnailUrl"),
        ("metadata", "imageUrl"),
    ]
    .into_iter()
    .map(|(parent, key)| at(parent, key))
    .find(|url| !url.is_empty())
    .unwrap_or_default()
}

fn body_json(status: i32, data: &str) -> Option<Value> {
    if !(200..300).contains(&status) {
        return None;
    }
    serde_json::from_str::<Value>(data).ok()
}

impl NotificationsPage {
    /// A group actor's icon, as a 64px image URL.
    pub(super) fn group_image(&self, group_id: &str, endpoint: &str) -> String {
        let icon = self.media.group_icon(group_id);
        if icon.is_empty() {
            String::new()
        } else {
            crate::entity::user::image_url(&icon, 64, endpoint)
        }
    }

    /// An inventory emoji's image, as a 64px image URL.
    pub(super) fn inventory_emoji_image(
        &self,
        user_id: &str,
        inventory_id: &str,
        endpoint: &str,
    ) -> String {
        let image = self.media.inventory_image(user_id, inventory_id);
        if image.is_empty() {
            String::new()
        } else {
            crate::entity::user::image_url(&image, 64, endpoint)
        }
    }

    /// Fetches the pictures the last frame lacked, each once.
    pub(super) fn fetch_media(&mut self, cx: &mut Context<Self>) {
        let groups: Vec<String> = std::mem::take(&mut *self.media.missing_groups.borrow_mut())
            .into_iter()
            .filter(|id| self.media.asked_groups.insert(id.clone()))
            .collect();
        let items: Vec<(String, String)> =
            std::mem::take(&mut *self.media.missing_inventory.borrow_mut())
                .into_iter()
                .filter(|key| self.media.asked_inventory.insert(key.clone()))
                .collect();
        if groups.is_empty() && items.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        for id in groups {
            let backend = backend.clone();
            cx.spawn(async move |this, cx| {
                let wanted = id.clone();
                let icon = backend
                    .call_async(move |h| async move {
                        let input = VrchatGroupProfileInput {
                            group_id: wanted,
                            include_roles: false,
                        };
                        let response = h.groups().get(input).await.ok()?;
                        let json = body_json(response.status, &response.data)?;
                        Some(field(&json, "iconUrl"))
                    })
                    .await
                    .flatten()
                    .unwrap_or_default();
                if icon.is_empty() {
                    return;
                }
                let _ = this.update(cx, |page, cx| {
                    page.media.groups.borrow_mut().insert(id, icon);
                    cx.notify();
                });
            })
            .detach();
        }
        for (user_id, inventory_id) in items {
            let backend = backend.clone();
            cx.spawn(async move |this, cx| {
                let (user, item) = (user_id.clone(), inventory_id.clone());
                let image = backend
                    .call_async(move |h| async move {
                        let response = h
                            .vrchat_remote()
                            .user_inventory_item(user, item)
                            .await
                            .ok()?;
                        let json = body_json(response.status, &response.data)?;
                        Some(inventory_image_url(&json))
                    })
                    .await
                    .flatten()
                    .unwrap_or_default();
                if image.is_empty() {
                    return;
                }
                let _ = this.update(cx, |page, cx| {
                    page.media
                        .inventory
                        .borrow_mut()
                        .insert((user_id, inventory_id), image);
                    cx.notify();
                });
            })
            .detach();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_inventory_image_prefers_the_item_itself() {
        let item = json!({
            "thumbnailUrl": "thumb",
            "item": { "imageUrl": "inner" },
            "template": { "imageUrl": "template" }
        });
        assert_eq!(inventory_image_url(&item), "thumb");
    }

    #[test]
    fn the_inventory_image_falls_back_through_the_nested_records() {
        assert_eq!(
            inventory_image_url(&json!({ "template": { "thumbnailUrl": "t" } })),
            "t"
        );
        assert_eq!(
            inventory_image_url(&json!({ "metadata": { "imageUrl": "m" } })),
            "m"
        );
        assert_eq!(inventory_image_url(&json!({})), "");
    }

    #[test]
    fn only_a_success_body_is_read() {
        assert!(body_json(200, "{}").is_some());
        assert!(body_json(404, "{}").is_none());
        assert!(body_json(200, "nope").is_none());
    }
}
