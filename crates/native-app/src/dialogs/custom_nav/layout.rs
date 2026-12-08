//! `customNavLayout.ts`: the Customize Navigation dialog's layout model.
//! Icons are `lucide:Name` keys, "" for none (`icon?: string`); a folder
//! item is stored as a bare key when it has no icon of its own
//! (`createFolderItem`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Value};

use crate::nav::{icon_key, FOLDER_ICON_KEY};

/// `CustomNavFolderItem`: a key with an optional icon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderItem {
    pub key: String,
    pub icon: String,
}

/// `CustomNavFolderEntry`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub name_key: Option<String>,
    pub icon: String,
    pub items: Vec<FolderItem>,
}

/// `CustomNavItemEntry` or `CustomNavFolderEntry`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutEntry {
    Item { key: String, icon: String },
    Folder(Folder),
}

/// `CustomNavLayout`.
pub type Layout = Vec<LayoutEntry>;

/// `CustomNavHiddenPlacement`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub parent_id: Option<String>,
    pub index: usize,
    pub icon: String,
}

/// `VisibleNode` / `CustomNavDragNode` kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Folder,
    Item,
    FolderDrop,
}

/// A row the drag works on: a folder, an item (its `id` is the key) or a
/// folder's drop zone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub kind: NodeKind,
    pub id: String,
    pub icon: String,
    pub sortable_id: String,
    pub parent_id: Option<String>,
}

fn string_of(value: Option<&Value>) -> &str {
    value.and_then(Value::as_str).unwrap_or("")
}

fn raw_folder_item_key(item: &Value) -> &str {
    match item {
        Value::String(s) => s,
        Value::Object(o) => string_of(o.get("key")),
        _ => "",
    }
}

/// `createFolderItem`.
pub fn create_folder_item(key: &str, icon: &str) -> FolderItem {
    FolderItem {
        key: key.to_string(),
        icon: icon_key(icon, ""),
    }
}

pub fn item_sortable_id(key: &str) -> String {
    format!("item:{key}")
}

pub fn folder_sortable_id(id: &str) -> String {
    format!("folder:{id}")
}

pub fn folder_drop_id(id: &str) -> String {
    format!("folder-drop:{id}")
}

const FOLDER_DROP_PREFIX: &str = "folder-drop:";

/// `cloneLayout`: valid entries only, icons normalised.
pub fn clone_layout(source: &[Value]) -> Layout {
    source
        .iter()
        .filter_map(|entry| {
            let entry = entry.as_object()?;
            match entry.get("type").and_then(Value::as_str) {
                Some("folder") => {
                    let id = string_of(entry.get("id"));
                    if id.is_empty() {
                        return None;
                    }
                    let name_key = string_of(entry.get("nameKey"));
                    let items = entry
                        .get("items")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|item| {
                            let key = raw_folder_item_key(item);
                            if key.is_empty() {
                                return None;
                            }
                            let icon = match item {
                                Value::Object(o) => string_of(o.get("icon")),
                                _ => "",
                            };
                            Some(create_folder_item(key, icon))
                        })
                        .collect();
                    Some(LayoutEntry::Folder(Folder {
                        id: id.to_string(),
                        name: string_of(entry.get("name")).to_string(),
                        name_key: (!name_key.is_empty()).then(|| name_key.to_string()),
                        icon: icon_key(string_of(entry.get("icon")), FOLDER_ICON_KEY),
                        items,
                    }))
                }
                Some("item") => {
                    let key = string_of(entry.get("key"));
                    if key.is_empty() {
                        return None;
                    }
                    Some(LayoutEntry::Item {
                        key: key.to_string(),
                        icon: icon_key(string_of(entry.get("icon")), ""),
                    })
                }
                _ => None,
            }
        })
        .collect()
}

/// The layout as the stored JSON entries.
pub fn to_values(layout: &[LayoutEntry]) -> Vec<Value> {
    layout
        .iter()
        .map(|entry| match entry {
            LayoutEntry::Item { key, icon } => {
                let mut value = json!({ "type": "item", "key": key });
                if !icon.is_empty() {
                    value["icon"] = Value::String(icon.clone());
                }
                value
            }
            LayoutEntry::Folder(folder) => {
                let items: Vec<Value> = folder
                    .items
                    .iter()
                    .map(|item| {
                        if item.icon.is_empty() {
                            Value::String(item.key.clone())
                        } else {
                            json!({ "key": item.key, "icon": item.icon })
                        }
                    })
                    .collect();
                json!({
                    "type": "folder",
                    "id": folder.id,
                    "name": folder.name,
                    "nameKey": folder.name_key,
                    "icon": folder.icon,
                    "items": items,
                })
            }
        })
        .collect()
}

/// `createFolderId`.
pub fn create_folder_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut bytes = [0u8; 16];
    for chunk in bytes.chunks_mut(8) {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
        chunk.copy_from_slice(&hasher.finish().to_le_bytes());
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "custom-folder-{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// `removeKeyFromLayout`: the layout without `key`, whether it was there,
/// and where it was.
pub fn remove_key_from_layout(
    layout: &[LayoutEntry],
    key: &str,
) -> (Layout, bool, Option<Placement>) {
    let mut removed = false;
    let mut placement = None;
    let mut next: Layout = Vec::new();
    for (index, entry) in layout.iter().enumerate() {
        match entry {
            LayoutEntry::Item { key: k, icon } => {
                if k == key {
                    removed = true;
                    placement = Some(Placement {
                        parent_id: None,
                        index,
                        icon: icon.clone(),
                    });
                    continue;
                }
                next.push(entry.clone());
            }
            LayoutEntry::Folder(folder) => {
                let mut items = Vec::new();
                for (item_index, item) in folder.items.iter().enumerate() {
                    if item.key == key {
                        removed = true;
                        placement = Some(Placement {
                            parent_id: Some(folder.id.clone()),
                            index: item_index,
                            icon: item.icon.clone(),
                        });
                        continue;
                    }
                    items.push(item.clone());
                }
                next.push(LayoutEntry::Folder(Folder {
                    items,
                    ..folder.clone()
                }));
            }
        }
    }
    (next, removed, placement)
}

/// `insertKeyIntoLayout`: `key` back where `placement` was, or at the end
/// when its folder is gone.
pub fn insert_key_into_layout(
    layout: &[LayoutEntry],
    key: &str,
    placement: Option<&Placement>,
) -> Layout {
    let icon = placement.map_or_else(String::new, |p| icon_key(&p.icon, ""));
    let entry = LayoutEntry::Item {
        key: key.to_string(),
        icon: icon.clone(),
    };
    let mut next = layout.to_vec();

    if let Some(Placement {
        parent_id: Some(parent),
        index,
        ..
    }) = placement
    {
        if let Some(folder) = find_folder_mut(&mut next, parent) {
            let at = (*index).min(folder.items.len());
            folder.items.insert(at, create_folder_item(key, &icon));
            return next;
        }
    }
    if let Some(Placement {
        parent_id: None,
        index,
        ..
    }) = placement
    {
        let at = (*index).min(next.len());
        next.insert(at, entry);
        return next;
    }
    next.push(entry);
    next
}

/// `buildHiddenPlacementMap`: where each hidden key sits in `layout`.
pub fn build_hidden_placement_map(
    layout: &[Value],
    hidden: &[String],
) -> HashMap<String, Placement> {
    let mut placements = HashMap::new();
    for (index, entry) in clone_layout(layout).iter().enumerate() {
        match entry {
            LayoutEntry::Item { key, icon } => {
                if hidden.contains(key) {
                    placements.insert(
                        key.clone(),
                        Placement {
                            parent_id: None,
                            index,
                            icon: icon.clone(),
                        },
                    );
                }
            }
            LayoutEntry::Folder(folder) => {
                for (item_index, item) in folder.items.iter().enumerate() {
                    if !hidden.contains(&item.key) {
                        continue;
                    }
                    placements.insert(
                        item.key.clone(),
                        Placement {
                            parent_id: Some(folder.id.clone()),
                            index: item_index,
                            icon: item.icon.clone(),
                        },
                    );
                }
            }
        }
    }
    placements
}

/// `cleanLayout`: empty folders dropped.
pub fn clean_layout(layout: &[LayoutEntry]) -> Layout {
    layout
        .iter()
        .filter(|entry| match entry {
            LayoutEntry::Folder(folder) => !folder.items.is_empty(),
            LayoutEntry::Item { .. } => true,
        })
        .cloned()
        .collect()
}

/// `isDashboardKey`.
pub fn is_dashboard_key(key: &str) -> bool {
    key.starts_with("dashboard-")
}

/// `buildVisibleNodes`.
pub fn build_visible_nodes(layout: &[LayoutEntry]) -> Vec<Node> {
    let mut nodes = Vec::new();
    for entry in layout {
        match entry {
            LayoutEntry::Folder(folder) => {
                nodes.push(Node {
                    kind: NodeKind::Folder,
                    id: folder.id.clone(),
                    icon: String::new(),
                    sortable_id: folder_sortable_id(&folder.id),
                    parent_id: None,
                });
                for item in &folder.items {
                    nodes.push(Node {
                        kind: NodeKind::Item,
                        id: item.key.clone(),
                        icon: item.icon.clone(),
                        sortable_id: item_sortable_id(&item.key),
                        parent_id: Some(folder.id.clone()),
                    });
                }
            }
            LayoutEntry::Item { key, icon } => nodes.push(Node {
                kind: NodeKind::Item,
                id: key.clone(),
                icon: icon.clone(),
                sortable_id: item_sortable_id(key),
                parent_id: None,
            }),
        }
    }
    nodes
}

/// `resolveDragNode`.
pub fn resolve_drag_node(id: &str, nodes: &[Node]) -> Option<Node> {
    if id.is_empty() {
        return None;
    }
    if let Some(folder) = id
        .strip_prefix(FOLDER_DROP_PREFIX)
        .filter(|f| !f.is_empty())
    {
        return Some(Node {
            kind: NodeKind::FolderDrop,
            id: folder.to_string(),
            icon: String::new(),
            sortable_id: id.to_string(),
            parent_id: None,
        });
    }
    nodes.iter().find(|node| node.sortable_id == id).cloned()
}

/// `sameDragNode`.
pub fn same_drag_node(a: &Node, b: &Node) -> bool {
    a.kind == b.kind && a.id == b.id && a.parent_id == b.parent_id
}

/// `removeLayoutItem`: takes `key` out of `entries`, giving its key and icon.
pub fn remove_layout_item(entries: &mut Layout, key: &str) -> Option<FolderItem> {
    for index in 0..entries.len() {
        match &mut entries[index] {
            LayoutEntry::Item { key: k, icon } if k.as_str() == key => {
                let removed = FolderItem {
                    key: k.clone(),
                    icon: icon.clone(),
                };
                entries.remove(index);
                return Some(removed);
            }
            LayoutEntry::Folder(folder) => {
                if let Some(at) = folder.items.iter().position(|i| i.key == key) {
                    return Some(folder.items.remove(at));
                }
            }
            LayoutEntry::Item { .. } => {}
        }
    }
    None
}

/// `findTopLevelIndex`.
pub fn find_top_level_index(entries: &[LayoutEntry], node: &Node) -> Option<usize> {
    entries.iter().position(|entry| match entry {
        LayoutEntry::Folder(folder) => node.kind == NodeKind::Folder && folder.id == node.id,
        LayoutEntry::Item { key, .. } => node.kind != NodeKind::Folder && *key == node.id,
    })
}

/// `findFolder`.
pub fn find_folder<'a>(entries: &'a [LayoutEntry], id: &str) -> Option<&'a Folder> {
    entries.iter().find_map(|entry| match entry {
        LayoutEntry::Folder(folder) if folder.id == id => Some(folder),
        _ => None,
    })
}

/// `findFolder`, to change it.
pub fn find_folder_mut<'a>(entries: &'a mut [LayoutEntry], id: &str) -> Option<&'a mut Folder> {
    entries.iter_mut().find_map(|entry| match entry {
        LayoutEntry::Folder(folder) if folder.id == id => Some(folder),
        _ => None,
    })
}

/// `findFolderItemIndex`.
pub fn find_folder_item_index(folder: &Folder, node: &Node) -> Option<usize> {
    folder.items.iter().position(|item| item.key == node.id)
}

/// `moveItemByDrag`: the new layout, or `None` when nothing moves.
pub fn move_item_by_drag(current: &[LayoutEntry], active: &Node, target: &Node) -> Option<Layout> {
    if active.kind != NodeKind::Item {
        return None;
    }
    let nodes = build_visible_nodes(current);
    let source_index = nodes.iter().position(|n| same_drag_node(n, active));
    let target_index = nodes.iter().position(|n| same_drag_node(n, target));
    let moving_down = match (source_index, target_index) {
        (Some(source), Some(target)) => source < target,
        _ => false,
    };
    let mut next = current.to_vec();
    let removed = remove_layout_item(&mut next, &active.id)?;
    let icon = if removed.icon.is_empty() {
        active.icon.clone()
    } else {
        removed.icon.clone()
    };

    if matches!(target.kind, NodeKind::Folder | NodeKind::FolderDrop) {
        let folder = find_folder_mut(&mut next, &target.id)?;
        folder.items.push(create_folder_item(&removed.key, &icon));
        return Some(next);
    }

    if let Some(parent) = &target.parent_id {
        let folder = find_folder_mut(&mut next, parent)?;
        let at = find_folder_item_index(folder, target)?;
        let at = (at + usize::from(moving_down)).min(folder.items.len());
        folder
            .items
            .insert(at, create_folder_item(&removed.key, &icon));
        return Some(next);
    }

    let at = find_top_level_index(&next, target)?;
    let at = (at + usize::from(moving_down)).min(next.len());
    next.insert(
        at,
        LayoutEntry::Item {
            key: removed.key,
            icon: icon_key(&icon, ""),
        },
    );
    Some(next)
}

/// `moveFolderByDrag`: the new layout, or `None` when nothing moves.
pub fn move_folder_by_drag(
    current: &[LayoutEntry],
    active: &Node,
    target: &Node,
) -> Option<Layout> {
    if active.kind != NodeKind::Folder || target.kind == NodeKind::FolderDrop {
        return None;
    }
    let nodes = build_visible_nodes(current);
    let source_index = nodes.iter().position(|n| same_drag_node(n, active));
    let mut normalized = target.clone();
    if let Some(parent) = &target.parent_id {
        normalized = nodes
            .iter()
            .find(|n| n.kind == NodeKind::Folder && n.id == *parent)
            .cloned()
            .unwrap_or_else(|| target.clone());
    }
    if normalized.parent_id.is_some() {
        return None;
    }
    let target_index = nodes.iter().position(|n| same_drag_node(n, &normalized));
    let moving_down = match (source_index, target_index) {
        (Some(source), Some(target)) => source < target,
        _ => false,
    };
    let mut next = current.to_vec();
    let source_top = find_top_level_index(&next, active)?;
    let folder = next.remove(source_top);
    let target_top = find_top_level_index(&next, &normalized)?;
    let at = (target_top + usize::from(moving_down)).min(next.len());
    next.insert(at, folder);
    Some(next)
}

/// `handleDragEnd`: the layout after dropping `active_id` on `over_id`.
pub fn drag_end(layout: &[LayoutEntry], active_id: &str, over_id: Option<&str>) -> Option<Layout> {
    let nodes = build_visible_nodes(layout);
    let active = resolve_drag_node(active_id, &nodes)?;
    let mut target = resolve_drag_node(over_id?, &nodes)?;
    if same_drag_node(&active, &target) {
        return None;
    }
    if active.kind == NodeKind::Folder {
        if let Some(parent) = &target.parent_id {
            if let Some(folder) = nodes
                .iter()
                .find(|n| n.kind == NodeKind::Folder && n.id == *parent)
            {
                target = folder.clone();
            }
        }
        return move_folder_by_drag(layout, &active, &target);
    }
    move_item_by_drag(layout, &active, &target)
}

/// `moveItemToFolder`: `key` (from the top level) appended to the folder;
/// `None` when the folder is gone or already holds it.
pub fn move_item_to_folder(layout: &[LayoutEntry], key: &str, folder_id: &str) -> Option<Layout> {
    let mut next = layout.to_vec();
    let folder = find_folder(&next, folder_id)?;
    if folder.items.iter().any(|item| item.key == key) {
        return None;
    }
    let removed = remove_layout_item(&mut next, key)?;
    let folder = find_folder_mut(&mut next, folder_id)?;
    folder
        .items
        .push(create_folder_item(&removed.key, &removed.icon));
    Some(next)
}

/// `ungroupFolder`: the folder at `index` replaced by its items.
pub fn ungroup_folder(layout: &[LayoutEntry], index: usize) -> Option<Layout> {
    let LayoutEntry::Folder(folder) = layout.get(index)? else {
        return None;
    };
    let mut next = layout.to_vec();
    let items = folder
        .items
        .iter()
        .filter(|i| !i.key.is_empty())
        .map(|item| LayoutEntry::Item {
            key: item.key.clone(),
            icon: icon_key(&item.icon, ""),
        });
    let _ = next.splice(index..=index, items);
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clone_normalises_icons_and_drops_invalid_data() {
        let source = vec![
            Value::Null,
            json!({ "type": "unknown", "key": "ignored" }),
            json!({ "type": "item", "key": 42 }),
            json!({ "type": "folder", "name": "Missing id", "items": [] }),
            json!({ "type": "item", "key": "feed", "icon": "RssIcon" }),
            json!({
                "type": "folder", "id": "social", "name": "Social", "icon": "invalid",
                "items": ["friends", { "key": "groups", "icon": "Users" }, { "icon": "Heart" }]
            }),
        ];
        assert_eq!(
            to_values(&clone_layout(&source)),
            vec![
                json!({ "type": "item", "key": "feed", "icon": "lucide:Rss" }),
                json!({
                    "type": "folder", "id": "social", "name": "Social", "nameKey": null,
                    "icon": "lucide:Folder",
                    "items": ["friends", { "key": "groups", "icon": "lucide:Users" }]
                }),
            ]
        );
    }

    fn sample() -> Vec<Value> {
        vec![
            json!({ "type": "item", "key": "home" }),
            json!({
                "type": "folder", "id": "social", "name": "Social",
                "items": ["friends", { "key": "groups", "icon": "lucide:Users" }]
            }),
            json!({ "type": "item", "key": "tools", "icon": "lucide:Wrench" }),
        ]
    }

    #[test]
    fn hidden_root_and_folder_items_round_trip_with_position_and_icon() {
        let layout = clone_layout(&sample());

        let (without_groups, removed, placement) = remove_key_from_layout(&layout, "groups");
        assert!(removed);
        assert_eq!(
            placement,
            Some(Placement {
                parent_id: Some("social".into()),
                index: 1,
                icon: "lucide:Users".into()
            })
        );
        assert_eq!(
            insert_key_into_layout(&without_groups, "groups", placement.as_ref()),
            layout
        );

        let (without_tools, _, placement) = remove_key_from_layout(&layout, "tools");
        assert_eq!(
            insert_key_into_layout(&without_tools, "tools", placement.as_ref()),
            layout
        );
    }

    #[test]
    fn a_missing_folder_falls_back_to_the_top_level() {
        let placement = Placement {
            parent_id: Some("removed-folder".into()),
            index: 4,
            icon: "lucide:Heart".into(),
        };
        assert_eq!(
            insert_key_into_layout(&[], "friends", Some(&placement)),
            vec![LayoutEntry::Item {
                key: "friends".into(),
                icon: "lucide:Heart".into()
            }]
        );
    }

    #[test]
    fn hidden_placements_and_drag_nodes() {
        let source = vec![
            json!({ "type": "item", "key": "home" }),
            json!({
                "type": "folder", "id": "social",
                "items": [{ "key": "friends", "icon": "lucide:Heart" }]
            }),
        ];
        let hidden = vec!["home".to_string(), "friends".to_string()];
        let placements = build_hidden_placement_map(&source, &hidden);
        assert_eq!(
            placements["home"],
            Placement {
                parent_id: None,
                index: 0,
                icon: String::new()
            }
        );
        assert_eq!(
            placements["friends"],
            Placement {
                parent_id: Some("social".into()),
                index: 0,
                icon: "lucide:Heart".into()
            }
        );

        let nodes = build_visible_nodes(&clone_layout(&source));
        let friends = resolve_drag_node("item:friends", &nodes).unwrap();
        assert_eq!(
            (
                friends.kind,
                friends.id.as_str(),
                friends.parent_id.as_deref()
            ),
            (NodeKind::Item, "friends", Some("social"))
        );
        let drop = resolve_drag_node(&folder_drop_id("social"), &nodes).unwrap();
        assert_eq!(
            drop,
            Node {
                kind: NodeKind::FolderDrop,
                id: "social".into(),
                icon: String::new(),
                sortable_id: "folder-drop:social".into(),
                parent_id: None
            }
        );
    }

    fn keys(layout: &[LayoutEntry]) -> Vec<String> {
        layout
            .iter()
            .map(|entry| match entry {
                LayoutEntry::Item { key, .. } => key.clone(),
                LayoutEntry::Folder(f) => format!(
                    "{}[{}]",
                    f.id,
                    f.items
                        .iter()
                        .map(|i| i.key.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                ),
            })
            .collect()
    }

    #[test]
    fn dragging_items_and_folders() {
        let layout = clone_layout(&sample());
        // Down onto "tools": lands after it.
        let moved = drag_end(&layout, "item:home", Some("item:tools")).unwrap();
        assert_eq!(keys(&moved), ["social[friends,groups]", "tools", "home"]);
        // Up onto "home".
        let moved = drag_end(&layout, "item:tools", Some("item:home")).unwrap();
        assert_eq!(keys(&moved), ["tools", "home", "social[friends,groups]"]);
        // Onto a folder row: appended to it.
        let moved = drag_end(&layout, "item:home", Some("folder:social")).unwrap();
        assert_eq!(keys(&moved), ["social[friends,groups,home]", "tools"]);
        // Onto an item of a folder: next to it, after it moving down.
        let moved = drag_end(&layout, "item:home", Some("item:friends")).unwrap();
        assert_eq!(keys(&moved), ["social[friends,home,groups]", "tools"]);
        // A folder onto an item of another position.
        let moved = drag_end(&layout, "folder:social", Some("item:tools")).unwrap();
        assert_eq!(keys(&moved), ["home", "tools", "social[friends,groups]"]);
        // A folder onto its own item or itself: nothing.
        assert!(drag_end(&layout, "folder:social", Some("folder:social")).is_none());
        assert!(drag_end(&layout, "item:home", None).is_none());
        // The drop zone of an empty folder.
        let mut empty = layout.clone();
        if let LayoutEntry::Folder(f) = &mut empty[1] {
            f.items.clear();
        }
        let moved = drag_end(&empty, "item:home", Some(&folder_drop_id("social"))).unwrap();
        assert_eq!(keys(&moved), ["social[home]", "tools"]);
    }

    #[test]
    fn folder_helpers() {
        let layout = clone_layout(&sample());
        let moved = move_item_to_folder(&layout, "home", "social").unwrap();
        assert_eq!(keys(&moved), ["social[friends,groups,home]", "tools"]);
        assert!(move_item_to_folder(&layout, "friends", "social").is_none());
        let ungrouped = ungroup_folder(&layout, 1).unwrap();
        assert_eq!(keys(&ungrouped), ["home", "friends", "groups", "tools"]);
        assert!(ungroup_folder(&layout, 0).is_none());
        let mut emptied = layout.clone();
        if let LayoutEntry::Folder(f) = &mut emptied[1] {
            f.items.clear();
        }
        assert_eq!(keys(&clean_layout(&emptied)), ["home", "tools"]);
    }

    #[test]
    fn folder_ids_are_unique() {
        let (a, b) = (create_folder_id(), create_folder_id());
        assert!(a.starts_with("custom-folder-"));
        assert_ne!(a, b);
    }
}
