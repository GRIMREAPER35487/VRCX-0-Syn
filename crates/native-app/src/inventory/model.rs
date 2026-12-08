//! The Inventory page's pure logic: the category and tab definitions of
//! `inventoryHelpers.ts`, the display rules of `domain/entities/inventory.ts`,
//! the file-row merge of `loadInventoryFileRows` and the bundle store
//! (`inventoryBundleStore.ts`, `inventoryBundleService.ts`).
//!
//! The file helpers (`getLatestFileUrl`, `getUsefulDisplayName`), the emoji
//! upload settings and the grid density live in `gallery` and are reused.

use std::collections::HashSet;
use std::sync::Mutex;

use serde_json::{json, Value};
use vrcx_0_application::remote::{MediaFileTag, ProfileDecorationEquipSlot};

// ------------------------------------------------------------ Definitions

/// `PROFILE_DECORATION_ITEM_TYPES`.
pub const PROFILE_DECORATION_ITEM_TYPES: [&str; 3] =
    ["iconFrame", "profileEffect", "nameplateEffect"];

/// `InventoryCategory`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Emojis,
    Stickers,
    Items,
    Cosmetics,
}

/// `CATEGORY_ORDER`.
pub const CATEGORY_ORDER: [Category; 4] = [
    Category::Emojis,
    Category::Stickers,
    Category::Items,
    Category::Cosmetics,
];

/// `InventorySource`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    File,
    Inventory,
    Empty,
}

/// `InventoryUploadTarget`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadTarget {
    Emojis,
    Stickers,
}

impl UploadTarget {
    /// The target as the page shows it while uploading (`uploadingTarget`).
    pub fn key(self) -> &'static str {
        match self {
            UploadTarget::Emojis => "emojis",
            UploadTarget::Stickers => "stickers",
        }
    }
}

/// `InventoryTabDefinition`.
#[derive(Clone, Copy, Debug)]
pub struct TabDef {
    pub key: &'static str,
    pub label_key: &'static str,
    pub source: Source,
    pub file_tags: &'static [MediaFileTag],
    pub upload_target: Option<UploadTarget>,
    /// `params.types`.
    pub types: &'static [&'static str],
    /// `params.notFlags`.
    pub not_flags: &'static [&'static str],
    /// `params.archived`.
    pub archived: Option<bool>,
}

impl TabDef {
    /// The `InventoryItemsCollectInput` of the tab (`params`).
    pub fn collect_input(&self) -> Value {
        let mut input = serde_json::Map::new();
        if !self.types.is_empty() {
            input.insert("types".into(), json!(self.types));
        }
        if !self.not_flags.is_empty() {
            input.insert("notFlags".into(), json!(self.not_flags));
        }
        if let Some(archived) = self.archived {
            input.insert("archived".into(), json!(archived));
        }
        Value::Object(input)
    }
}

const fn tab(key: &'static str, label_key: &'static str) -> TabDef {
    TabDef {
        key,
        label_key,
        source: Source::Inventory,
        file_tags: &[],
        upload_target: None,
        types: &[],
        not_flags: &[],
        archived: None,
    }
}

const UGC: &[&str] = &["ugc"];

const EMOJI_TABS: [TabDef; 3] = [
    TabDef {
        source: Source::File,
        file_tags: &[MediaFileTag::Emoji, MediaFileTag::EmojiAnimated],
        upload_target: Some(UploadTarget::Emojis),
        ..tab("custom", "dialog.inventory.custom")
    },
    TabDef {
        types: &["emoji"],
        not_flags: UGC,
        archived: Some(false),
        ..tab("exclusive", "dialog.inventory.exclusive")
    },
    TabDef {
        types: &["emoji"],
        archived: Some(true),
        ..tab("archived", "dialog.inventory.archived")
    },
];

const STICKER_TABS: [TabDef; 3] = [
    TabDef {
        source: Source::File,
        file_tags: &[MediaFileTag::Sticker],
        upload_target: Some(UploadTarget::Stickers),
        ..tab("custom", "dialog.inventory.custom")
    },
    TabDef {
        types: &["sticker"],
        not_flags: UGC,
        archived: Some(false),
        ..tab("exclusive", "dialog.inventory.exclusive")
    },
    TabDef {
        types: &["sticker"],
        archived: Some(true),
        ..tab("archived", "dialog.inventory.archived")
    },
];

const ITEM_TABS: [TabDef; 2] = [
    TabDef {
        types: &["bundle", "prop"],
        not_flags: UGC,
        archived: Some(false),
        ..tab("all", "dialog.inventory.all_items")
    },
    TabDef {
        types: &["bundle", "prop"],
        archived: Some(true),
        ..tab("archived", "dialog.inventory.archived")
    },
];

const COSMETIC_TABS: [TabDef; 6] = [
    TabDef {
        types: &PROFILE_DECORATION_ITEM_TYPES,
        not_flags: UGC,
        archived: Some(false),
        ..tab(
            "profile-decorations",
            "dialog.inventory.profile_decorations",
        )
    },
    TabDef {
        types: &["droneskin"],
        not_flags: UGC,
        archived: Some(false),
        ..tab("drones", "dialog.inventory.drones")
    },
    TabDef {
        types: &["portalskin"],
        not_flags: UGC,
        archived: Some(false),
        ..tab("portals", "dialog.inventory.portals")
    },
    TabDef {
        types: &["warpeffect"],
        not_flags: UGC,
        archived: Some(false),
        ..tab("warp-effects", "dialog.inventory.warp_effects")
    },
    TabDef {
        source: Source::Empty,
        ..tab("loading-screens", "dialog.inventory.loading_screens")
    },
    TabDef {
        types: &[
            "droneskin",
            "portalskin",
            "warpeffect",
            "iconFrame",
            "profileEffect",
            "nameplateEffect",
        ],
        archived: Some(true),
        ..tab("archived", "dialog.inventory.archived")
    },
];

impl Category {
    pub fn index(self) -> usize {
        CATEGORY_ORDER.iter().position(|c| *c == self).unwrap_or(0)
    }

    /// The name `scopeKey` and the delete confirmation use.
    pub fn key(self) -> &'static str {
        match self {
            Category::Emojis => "emojis",
            Category::Stickers => "stickers",
            Category::Items => "items",
            Category::Cosmetics => "cosmetics",
        }
    }

    /// `CATEGORY_DEFINITIONS[category].labelKey`.
    pub fn label_key(self) -> &'static str {
        match self {
            Category::Emojis => "dialog.inventory.emojis",
            Category::Stickers => "dialog.inventory.stickers",
            Category::Items => "dialog.inventory.items",
            Category::Cosmetics => "dialog.inventory.cosmetics",
        }
    }

    /// `CATEGORY_DEFINITIONS[category].tabs`.
    pub fn tabs(self) -> &'static [TabDef] {
        match self {
            Category::Emojis => &EMOJI_TABS,
            Category::Stickers => &STICKER_TABS,
            Category::Items => &ITEM_TABS,
            Category::Cosmetics => &COSMETIC_TABS,
        }
    }

    /// `INITIAL_INVENTORY_SUB_TABS`: the first tab of each category.
    pub fn initial_tab(self) -> usize {
        0
    }
}

/// `scopeKey`.
pub fn scope_key(category: Category, tab: &TabDef) -> String {
    format!("{}:{}", category.key(), tab.key)
}

/// The scope of a category's tab by position.
#[cfg(test)]
pub fn scope_of(category: Category, tab: usize) -> Option<String> {
    category.tabs().get(tab).map(|def| scope_key(category, def))
}

// ------------------------------------------------------------ File rows

/// `loadInventoryFileRows`: the lists of every tag as one, a file once (the
/// first row with its id), newest first.
pub fn merge_file_rows(lists: Vec<Vec<Value>>) -> Vec<Value> {
    let mut seen = HashSet::new();
    let mut rows: Vec<Value> = lists
        .into_iter()
        .flatten()
        .filter(|row| {
            let id = row.get("id").and_then(Value::as_str).unwrap_or("");
            !id.is_empty() && seen.insert(id.to_string())
        })
        .collect();
    rows.reverse();
    rows
}

/// The inventory items of a collect output that carry an id.
pub fn inventory_rows(items: Vec<Value>) -> Vec<Value> {
    items
        .into_iter()
        .filter(|item| item.get("id").and_then(Value::as_str).is_some())
        .collect()
}

// ------------------------------------------------------------ Display

/// A string field; anything else is empty.
fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The first non-empty string among the fields of the item, the nested
/// `item` and `template` (`a || b || c`).
fn first_text<'a>(candidates: &[(Option<&'a Value>, &str)]) -> &'a str {
    for &(value, key) in candidates {
        if let Some(value) = value {
            let found = text(value, key);
            if !found.is_empty() {
                return found;
            }
        }
    }
    ""
}

/// `resolveInventoryImageUrl`.
pub fn resolve_image_url(item: &Value) -> String {
    let nested = item.get("item");
    let template = item.get("template");
    let metadata = item.get("metadata");
    first_text(&[
        (Some(item), "imageUrl"),
        (Some(item), "thumbnailUrl"),
        (nested, "imageUrl"),
        (nested, "thumbnailUrl"),
        (template, "imageUrl"),
        (template, "thumbnailUrl"),
        (metadata, "imageUrl"),
    ])
    .to_string()
}

/// `resolveInventoryName`.
pub fn resolve_name(item: &Value) -> String {
    first_text(&[
        (Some(item), "name"),
        (item.get("item"), "name"),
        (item.get("template"), "name"),
        (Some(item), "displayName"),
        (Some(item), "id"),
    ])
    .to_string()
}

/// `resolveInventoryDescription`.
pub fn resolve_description(item: &Value) -> String {
    first_text(&[
        (Some(item), "description"),
        (item.get("item"), "description"),
        (item.get("template"), "description"),
    ])
    .to_string()
}

/// `resolveInventoryType`.
pub fn resolve_type(item: &Value) -> String {
    first_text(&[
        (Some(item), "itemType"),
        (Some(item), "type"),
        (item.get("item"), "type"),
    ])
    .to_string()
}

/// `isProfileDecorationItemType`.
fn is_decoration_type(value: &str) -> bool {
    PROFILE_DECORATION_ITEM_TYPES.contains(&value)
}

/// `resolveProfileDecorationTypeLabelKey`.
pub fn decoration_type_label_key(item_type: &str) -> Option<&'static str> {
    match item_type {
        "iconFrame" => Some("dialog.inventory.icon_frame"),
        "profileEffect" => Some("dialog.inventory.profile_effect"),
        "nameplateEffect" => Some("dialog.inventory.nameplate_effect"),
        _ => None,
    }
}

/// `isEquippedProfileDecoration`: the item sits in the slot of its type.
pub fn is_equipped_decoration(item: &Value) -> bool {
    let item_type = text(item, "itemType");
    is_decoration_type(item_type) && text(item, "equipSlot") == item_type
}

/// `isArchivedInventoryItem`.
pub fn is_archived(item: &Value) -> bool {
    let flag = |key: &str| item.get(key).and_then(Value::as_bool).unwrap_or(false);
    flag("isArchived") || flag("archived")
}

/// `ProfileDecorationMutation`'s action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecorationAction {
    Equip,
    Unequip,
}

/// `ProfileDecorationMutation`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecorationMutation {
    pub action: DecorationAction,
    pub equip_slot: ProfileDecorationEquipSlot,
    pub inventory_id: String,
}

fn equip_slot_of(item_type: &str) -> Option<ProfileDecorationEquipSlot> {
    match item_type {
        "iconFrame" => Some(ProfileDecorationEquipSlot::IconFrame),
        "profileEffect" => Some(ProfileDecorationEquipSlot::ProfileEffect),
        "nameplateEffect" => Some(ProfileDecorationEquipSlot::NameplateEffect),
        _ => None,
    }
}

/// `resolveProfileDecorationMutation`: an owned, unarchived, equippable
/// decoration can be equipped, or unequipped when it is in its slot.
pub fn resolve_decoration_mutation(
    item: &Value,
    current_user_id: &str,
) -> Option<DecorationMutation> {
    let inventory_id = text(item, "id").trim();
    let current = current_user_id.trim();
    let holder = text(item, "holderId").trim();
    let item_type = text(item, "itemType");
    let listed = |key: &str, wanted: &str| {
        item.get(key)
            .and_then(Value::as_array)
            .is_some_and(|list| list.iter().any(|v| v.as_str() == Some(wanted)))
    };
    if !inventory_id.starts_with("inv_")
        || current.is_empty()
        || !is_decoration_type(item_type)
        || !listed("equipSlots", item_type)
        || !listed("flags", "equippable")
        || is_archived(item)
        || (!holder.is_empty() && holder != current)
    {
        return None;
    }
    Some(DecorationMutation {
        action: if text(item, "equipSlot") == item_type {
            DecorationAction::Unequip
        } else {
            DecorationAction::Equip
        },
        equip_slot: equip_slot_of(item_type)?,
        inventory_id: inventory_id.to_string(),
    })
}

/// `resolveProfileDecorationPreviewUrl`: the main animation, else the intro
/// animation, else the base drawing, else the item's picture.
pub fn resolve_decoration_preview_url(item: &Value) -> String {
    let assets = item
        .pointer("/metadata/assets")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    for kind in ["mainAnimation", "introAnimation", "base"] {
        let url = assets
            .iter()
            .find(|asset| text(asset, "type") == kind && !text(asset, "url").trim().is_empty())
            .map(|asset| text(asset, "url").trim())
            .unwrap_or("");
        if !url.is_empty() {
            return url.to_string();
        }
    }
    resolve_image_url(item)
}

// ------------------------------------------------------------ Grid

/// The smallest tile width that makes a grid `width` wide hold `columns`
/// tiles of `gap` apart: the grid takes the most tiles that fit, and the
/// inventory grid has a fixed number of columns (`grid-cols-N`).
pub fn min_width_for_columns(width: f32, columns: usize, gap: f32) -> f32 {
    ((width.max(0.) + gap) / (columns.max(1) as f32 + 0.5) - gap).max(1.)
}

// ------------------------------------------------------------ Bundles

/// `IGNORED_BUNDLE_TEMPLATE_IDS`.
const IGNORED_BUNDLE_TEMPLATE_IDS: [&str; 1] = ["invt_08e50f24-8807-4ec2-a0f9-9e008371280b"];

/// `useInventoryBundleStore`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BundleStore {
    pub owner_user_id: String,
    pub bundle_ids: Vec<String>,
    pub seen_bundle_ids: Vec<String>,
}

impl BundleStore {
    /// `setBundles`: the seen ids stay only for the same owner and while
    /// still listed.
    pub fn set_bundles(&mut self, owner_user_id: &str, bundle_ids: Vec<String>) {
        self.seen_bundle_ids = if self.owner_user_id == owner_user_id {
            self.seen_bundle_ids
                .iter()
                .filter(|id| bundle_ids.contains(id))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        self.owner_user_id = owner_user_id.to_string();
        self.bundle_ids = bundle_ids;
    }

    /// `markSeen`.
    pub fn mark_seen(&mut self) {
        self.seen_bundle_ids = self.bundle_ids.clone();
    }

    /// `hasUnseenInventoryBundles`.
    pub fn has_unseen(&self) -> bool {
        self.bundle_ids
            .iter()
            .any(|id| !self.seen_bundle_ids.contains(id))
    }
}

/// `refreshInventoryBundles`' filter: the bundle ids of the listing, less
/// the ignored template.
pub fn bundle_ids_of(response: &Value) -> Vec<String> {
    response
        .get("data")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| {
                    !text(item, "id").is_empty()
                        && !IGNORED_BUNDLE_TEMPLATE_IDS.contains(&text(item, "templateId"))
                })
                .map(|item| text(item, "id").to_string())
                .collect()
        })
        .unwrap_or_default()
}

static BUNDLES: Mutex<BundleStore> = Mutex::new(BundleStore {
    owner_user_id: String::new(),
    bundle_ids: Vec::new(),
    seen_bundle_ids: Vec::new(),
});

fn with_bundles<T>(f: impl FnOnce(&mut BundleStore) -> T) -> T {
    let mut store = BUNDLES.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut store)
}

/// Stores a fresh listing and tells the Tools page how many are unopened.
pub fn set_bundles(owner_user_id: &str, bundle_ids: Vec<String>) {
    let count = with_bundles(|store| {
        store.set_bundles(owner_user_id, bundle_ids);
        store.bundle_ids.len()
    });
    crate::tools::set_unopened_bundles(count);
}

/// `useInventoryBundleStore.getState().reset()`.
pub fn reset_bundles() {
    with_bundles(|store| *store = BundleStore::default());
    crate::tools::set_unopened_bundles(0);
}

/// `markSeen` once there are bundles (the page effect).
pub fn mark_bundles_seen() {
    with_bundles(|store| {
        if !store.bundle_ids.is_empty() && store.has_unseen() {
            store.mark_seen();
        }
    });
}

/// `hasUnseenInventoryBundles` of the shared store, for the nav dot.
#[allow(dead_code)] // read by the navigation menu's Tools dot
pub fn has_unseen_bundles() -> bool {
    with_bundles(|store| store.has_unseen())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab_of(category: Category, key: &str) -> &'static TabDef {
        category.tabs().iter().find(|t| t.key == key).unwrap()
    }

    #[test]
    fn categories_start_on_their_first_tab() {
        for category in CATEGORY_ORDER {
            assert_eq!(category.initial_tab(), 0);
        }
        assert_eq!(Category::Emojis.tabs()[0].key, "custom");
        assert_eq!(Category::Items.tabs()[0].key, "all");
        assert_eq!(Category::Cosmetics.tabs()[0].key, "profile-decorations");
        assert_eq!(
            scope_of(Category::Cosmetics, 1).as_deref(),
            Some("cosmetics:drones")
        );
        assert_eq!(scope_of(Category::Items, 9), None);
    }

    #[test]
    fn only_the_custom_tabs_read_files_and_upload() {
        let emoji = tab_of(Category::Emojis, "custom");
        assert_eq!(emoji.source, Source::File);
        assert_eq!(emoji.upload_target, Some(UploadTarget::Emojis));
        assert_eq!(
            emoji.file_tags,
            &[MediaFileTag::Emoji, MediaFileTag::EmojiAnimated]
        );
        let sticker = tab_of(Category::Stickers, "custom");
        assert_eq!(sticker.upload_target, Some(UploadTarget::Stickers));
        assert_eq!(sticker.file_tags, &[MediaFileTag::Sticker]);
        assert_eq!(
            tab_of(Category::Cosmetics, "loading-screens").source,
            Source::Empty
        );
        for category in CATEGORY_ORDER {
            for def in category.tabs() {
                if def.upload_target.is_some() {
                    assert_eq!(def.source, Source::File);
                }
            }
        }
    }

    #[test]
    fn archived_cosmetics_cover_every_profile_decoration() {
        let decorations = tab_of(Category::Cosmetics, "profile-decorations").types;
        let archived = tab_of(Category::Cosmetics, "archived").types;
        assert!(!decorations.is_empty());
        for decoration in decorations {
            assert!(archived.contains(decoration));
        }
    }

    #[test]
    fn tabs_ask_the_collect_endpoint_for_their_params() {
        assert_eq!(
            tab_of(Category::Emojis, "exclusive").collect_input(),
            json!({"types": ["emoji"], "notFlags": ["ugc"], "archived": false})
        );
        assert_eq!(
            tab_of(Category::Items, "archived").collect_input(),
            json!({"types": ["bundle", "prop"], "archived": true})
        );
        assert_eq!(
            tab_of(Category::Cosmetics, "loading-screens").collect_input(),
            json!({})
        );
    }

    #[test]
    fn file_rows_merge_without_repeats_and_newest_first() {
        let rows = merge_file_rows(vec![
            vec![json!({"id": "a"}), json!({"id": "b"})],
            vec![json!({"id": "b", "x": 1}), json!({"id": "c"}), json!({})],
        ]);
        let ids: Vec<&str> = rows.iter().map(|r| r["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["c", "b", "a"]);
        // The first copy of a repeated id stays.
        assert!(rows[1].get("x").is_none());
    }

    #[test]
    fn inventory_rows_need_an_id() {
        let rows = inventory_rows(vec![json!({"id": "inv_1"}), json!({"id": 3}), json!({})]);
        assert_eq!(rows, vec![json!({"id": "inv_1"})]);
    }

    #[test]
    fn display_fields_fall_back_to_the_item_template_and_metadata() {
        let item = json!({
            "id": "inv_1",
            "item": {
                "name": "Nested Item",
                "description": "Nested description",
                "type": "sticker",
                "thumbnailUrl": "https://example.test/item-thumb.png"
            },
            "template": {
                "name": "Template Name",
                "description": "Template description",
                "imageUrl": "https://example.test/template.png"
            },
            "metadata": {"imageUrl": "https://example.test/metadata.png"}
        });
        assert_eq!(resolve_name(&item), "Nested Item");
        assert_eq!(resolve_description(&item), "Nested description");
        assert_eq!(resolve_type(&item), "sticker");
        assert_eq!(
            resolve_image_url(&item),
            "https://example.test/item-thumb.png"
        );
        // Further down the chain.
        assert_eq!(
            resolve_image_url(&json!({"metadata": {"imageUrl": "m"}})),
            "m"
        );
        assert_eq!(
            resolve_image_url(&json!({"template": {"thumbnailUrl": "t"}})),
            "t"
        );
        assert_eq!(resolve_name(&json!({"id": "inv_9"})), "inv_9");
        assert_eq!(resolve_name(&json!({"displayName": "D", "id": "x"})), "D");
        assert_eq!(
            resolve_type(&json!({"itemType": "bundle", "type": "x"})),
            "bundle"
        );
        assert_eq!(resolve_description(&json!({})), "");
    }

    fn frame() -> Value {
        json!({
            "id": "inv_frame",
            "holderId": "usr_self",
            "itemType": "iconFrame",
            "equipSlot": "",
            "equipSlots": ["iconFrame"],
            "flags": ["equippable"]
        })
    }

    #[test]
    fn equip_and_unequip_follow_the_active_slot() {
        let equip = resolve_decoration_mutation(&frame(), "usr_self").unwrap();
        assert_eq!(equip.action, DecorationAction::Equip);
        assert_eq!(equip.equip_slot, ProfileDecorationEquipSlot::IconFrame);
        assert_eq!(equip.inventory_id, "inv_frame");

        let mut equipped = frame();
        equipped["equipSlot"] = json!("iconFrame");
        equipped["last_equipped"] = json!({"iconFrame": "2026-07-26T15:12:39.373Z"});
        assert_eq!(
            resolve_decoration_mutation(&equipped, "usr_self")
                .unwrap()
                .action,
            DecorationAction::Unequip
        );
    }

    #[test]
    fn decorations_that_are_not_safe_to_change_have_no_mutation() {
        let with = |key: &str, value: Value| {
            let mut item = frame();
            item[key] = value;
            item
        };
        for item in [
            with("id", json!("invt_frame")),
            with("holderId", json!("usr_other")),
            with("itemType", json!("droneskin")),
            with("equipSlots", json!([])),
            with("flags", json!([])),
            with("isArchived", json!(true)),
            with("archived", json!(true)),
        ] {
            assert_eq!(resolve_decoration_mutation(&item, "usr_self"), None);
        }
        assert_eq!(resolve_decoration_mutation(&frame(), ""), None);
        assert_eq!(resolve_decoration_mutation(&frame(), "  "), None);
        // No holder id: the user's own.
        let mut anonymous = frame();
        anonymous.as_object_mut().unwrap().remove("holderId");
        assert!(resolve_decoration_mutation(&anonymous, "usr_self").is_some());
    }

    #[test]
    fn equipped_means_in_the_slot_not_in_the_history() {
        assert!(!is_equipped_decoration(&json!({
            "id": "inv_history",
            "itemType": "iconFrame",
            "equipSlot": "",
            "last_equipped": {"iconFrame": "2026-07-26T15:12:39.373Z"}
        })));
        assert!(is_equipped_decoration(&json!({
            "itemType": "profileEffect",
            "equipSlot": "profileEffect"
        })));
        assert!(!is_equipped_decoration(&json!({
            "itemType": "nameplateEffect",
            "equipSlot": "profileEffect"
        })));
        assert!(!is_equipped_decoration(&json!({
            "itemType": "droneskin",
            "equipSlot": "droneskin"
        })));
    }

    #[test]
    fn previews_prefer_the_animations() {
        let assets = json!([
            {"type": "base", "url": "https://example.test/base.png"},
            {"type": "introAnimation", "url": "https://example.test/intro.webp"},
            {"type": "mainAnimation", "url": "https://example.test/main.webp"}
        ]);
        let item = json!({
            "id": "inv_effect",
            "imageUrl": "https://example.test/thumbnail.png",
            "metadata": {"assets": assets}
        });
        assert_eq!(
            resolve_decoration_preview_url(&item),
            "https://example.test/main.webp"
        );
        let without = |dropped: &str| {
            let kept: Vec<Value> = assets
                .as_array()
                .unwrap()
                .iter()
                .filter(|a| a["type"] != dropped)
                .cloned()
                .collect();
            json!({"imageUrl": "https://example.test/thumbnail.png", "metadata": {"assets": kept}})
        };
        assert_eq!(
            resolve_decoration_preview_url(&without("mainAnimation")),
            "https://example.test/intro.webp"
        );
        let only_base = json!({
            "metadata": {"assets": [{"type": "base", "url": "https://example.test/base.png"}]}
        });
        assert_eq!(
            resolve_decoration_preview_url(&only_base),
            "https://example.test/base.png"
        );
        assert_eq!(
            resolve_decoration_preview_url(&json!({
                "id": "inv_fallback",
                "imageUrl": "https://example.test/thumbnail.png",
                "metadata": {"assets": [{"type": "mainAnimation", "url": ""}]}
            })),
            "https://example.test/thumbnail.png"
        );
        assert_eq!(
            resolve_decoration_preview_url(&json!({"id": "inv_none"})),
            ""
        );
    }

    #[test]
    fn only_profile_decorations_have_a_type_label() {
        assert_eq!(
            decoration_type_label_key("iconFrame"),
            Some("dialog.inventory.icon_frame")
        );
        assert_eq!(
            decoration_type_label_key("nameplateEffect"),
            Some("dialog.inventory.nameplate_effect")
        );
        assert_eq!(decoration_type_label_key("portalskin"), None);
        assert_eq!(decoration_type_label_key(""), None);
    }

    #[test]
    fn archived_is_either_flag() {
        assert!(is_archived(&json!({"isArchived": true})));
        assert!(is_archived(&json!({"archived": true})));
        assert!(!is_archived(&json!({"isArchived": false})));
        assert!(!is_archived(&json!({})));
    }

    #[test]
    fn a_grid_fits_exactly_the_columns_asked_for() {
        for columns in 1..=7 {
            for width in [320., 640., 913., 1280., 2000.] {
                let gap = 12.;
                let min = min_width_for_columns(width, columns, gap);
                let fit = (((width + gap) / (min + gap)).floor() as usize).max(1);
                assert_eq!(fit, columns, "width {width}, {columns} columns");
            }
        }
        assert!(min_width_for_columns(0., 3, 12.) >= 1.);
    }

    #[test]
    fn bundle_ids_skip_the_ignored_template() {
        let response = json!({"data": [
            {"id": "inv_1", "templateId": "invt_a"},
            {"id": "inv_2", "templateId": "invt_08e50f24-8807-4ec2-a0f9-9e008371280b"},
            {"templateId": "invt_b"},
            {"id": "inv_3"}
        ]});
        assert_eq!(bundle_ids_of(&response), ["inv_1", "inv_3"]);
        assert!(bundle_ids_of(&json!({})).is_empty());
    }

    #[test]
    fn bundles_stay_seen_only_for_the_same_owner() {
        let mut store = BundleStore::default();
        store.set_bundles("usr_a", vec!["inv_1".into(), "inv_2".into()]);
        assert!(store.has_unseen());
        store.mark_seen();
        assert!(!store.has_unseen());
        // A new listing of the same owner keeps what is still there.
        store.set_bundles("usr_a", vec!["inv_2".into(), "inv_3".into()]);
        assert_eq!(store.seen_bundle_ids, ["inv_2"]);
        assert!(store.has_unseen());
        // Another owner starts over.
        store.set_bundles("usr_b", vec!["inv_2".into()]);
        assert!(store.seen_bundle_ids.is_empty());
        assert!(store.has_unseen());
        store.set_bundles("usr_b", Vec::new());
        assert!(!store.has_unseen());
    }
}
