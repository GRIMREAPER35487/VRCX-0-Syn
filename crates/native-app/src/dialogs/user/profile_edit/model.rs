//! The pure parts of the profile editor: `UserDialogProfileEditPanel`'s
//! tabs, the details draft (`useUserDialogSelfActions`' `normalizeBioLinks`,
//! `normalizeProfilePronouns`, the language diff of `saveSelfProfileDetails`),
//! the media selection (`UserProfileMediaPicker`), the background choices
//! (`profileBackgroundSelection.ts`, `profileBackgrounds.ts`) and the
//! optimistic decoration override (`applyDecorationOverrideToItems`).

use serde_json::{json, Value};

/// `PROFILE_LIST_LIMIT`.
pub(super) const LIST_LIMIT: usize = 3;
pub(super) const BIO_MAX: usize = 512;
pub(super) const PRONOUNS_MAX: usize = 32;
pub(super) const LINK_MAX: usize = 1000;

// ------------------------------------------------------------ Tabs

/// `ProfileEditTab`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Details,
    UserIcon,
    Banner,
    IconFrame,
    ProfileEffect,
    NameplateEffect,
    Background,
}

/// `PROFILE_EDIT_TABS`.
pub(super) const TABS: [Tab; 7] = [
    Tab::Details,
    Tab::UserIcon,
    Tab::Banner,
    Tab::IconFrame,
    Tab::ProfileEffect,
    Tab::NameplateEffect,
    Tab::Background,
];

impl Tab {
    /// `tabLabel`: the label's i18n key.
    pub fn label_key(self) -> &'static str {
        match self {
            Tab::Details => "dialog.user.profile_edit.details",
            Tab::UserIcon => "dialog.user.profile_media.profile_icon",
            Tab::Banner => "dialog.user.profile_media.banner",
            Tab::IconFrame => "dialog.inventory.icon_frame",
            Tab::ProfileEffect => "dialog.inventory.profile_effect",
            Tab::NameplateEffect => "dialog.inventory.nameplate_effect",
            Tab::Background => "dialog.inventory.background",
        }
    }

    /// `PROFILE_DECORATION_SLOTS` index of a decoration tab.
    pub fn slot(self) -> Option<usize> {
        match self {
            Tab::IconFrame => Some(0),
            Tab::ProfileEffect => Some(1),
            Tab::NameplateEffect => Some(2),
            _ => None,
        }
    }
}

/// `PROFILE_DECORATION_SLOTS`, by [`Tab::slot`].
pub(super) const SLOTS: [&str; 3] = ["iconFrame", "profileEffect", "nameplateEffect"];

// ------------------------------------------------------------ Details

/// A trimmed, capped, non-empty list of links (`normalizeBioLinks`), at most
/// three.
pub(super) fn normalize_links<'a>(values: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    values
        .into_iter()
        .map(|v| v.trim().chars().take(LINK_MAX).collect::<String>())
        .filter(|v| !v.is_empty())
        .take(LIST_LIMIT)
        .collect()
}

/// `normalizeProfilePronouns`: a list is joined, a string is as is.
pub(super) fn normalize_pronouns(value: Option<&Value>) -> String {
    match value {
        Some(Value::Array(rows)) => {
            let mut seen: Vec<String> = Vec::new();
            for row in rows.iter().filter_map(Value::as_str) {
                let row = row.trim().to_string();
                if !row.is_empty() && !seen.contains(&row) {
                    seen.push(row);
                }
            }
            seen.join(", ")
        }
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

/// What the details tab edits (`ProfileDetailsDraft` less the languages).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct Details {
    pub bio: String,
    pub bio_links: Vec<String>,
    pub pronouns: String,
    pub languages: Vec<String>,
}

/// `normalizeProfileLanguageKey`: lower case, without the `language_` tag
/// prefix.
fn language_key(value: &str) -> String {
    let lower = value.trim().to_lowercase();
    lower
        .strip_prefix("language_")
        .unwrap_or(&lower)
        .to_string()
}

/// `normalizeProfileLanguageRows`' keys: the `$languages` then `languages`
/// entries (strings or objects) then the `language_*` tags, without repeats.
pub(super) fn language_keys_of(profile: &Value) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    let mut add = |raw: &str| {
        let key = language_key(raw);
        if !key.is_empty() && !keys.contains(&key) {
            keys.push(key);
        }
    };
    for field in ["$languages", "languages"] {
        for entry in profile
            .get(field)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            match entry {
                Value::String(text) => add(text),
                Value::Object(_) => {
                    let raw = ["key", "id", "value", "label", "name"]
                        .into_iter()
                        .filter_map(|k| entry.get(k).and_then(Value::as_str))
                        .find(|v| !v.trim().is_empty())
                        .unwrap_or("");
                    add(raw);
                }
                _ => {}
            }
        }
    }
    for tag in profile
        .get("tags")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let tag = tag.trim().to_lowercase();
        if tag.starts_with("language_") {
            add(&tag);
        }
    }
    keys
}

/// `normalizeProfileLanguageKeys`: at most [`LIST_LIMIT`] distinct keys.
pub(super) fn normalize_language_keys(values: &[String]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for value in values {
        let key = language_key(value);
        if key.is_empty() || keys.contains(&key) {
            continue;
        }
        keys.push(key);
        if keys.len() >= LIST_LIMIT {
            break;
        }
    }
    keys
}

/// The details a profile holds (`resetSelfProfileDetailsDraft`).
pub(super) fn read_details(user: &Value) -> Details {
    Details {
        bio: user
            .get("bio")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        bio_links: normalize_links(
            user.get("bioLinks")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str),
        ),
        pronouns: normalize_pronouns(user.get("pronouns")),
        languages: normalize_language_keys(&language_keys_of(user)),
    }
}

/// The languages to add and to remove: the common leading run is kept, the
/// rest of the old list goes, the rest of the new one comes
/// (`saveSelfProfileDetails`' `keptLanguageCount`).
pub(super) fn language_changes(current: &[String], next: &[String]) -> (Vec<String>, Vec<String>) {
    let kept = current
        .iter()
        .zip(next.iter())
        .take_while(|(a, b)| a == b)
        .count();
    (next[kept..].to_vec(), current[kept..].to_vec())
}

// ------------------------------------------------------------ Media

/// `normalizeProfileAppearanceColor`: `#rrggbb` in lower case, else empty.
pub(super) fn normalize_color(value: &str) -> String {
    let color = value.trim().trim_start_matches('#');
    if color.len() == 6 && color.chars().all(|c| c.is_ascii_hexdigit()) {
        format!("#{}", color.to_lowercase())
    } else {
        String::new()
    }
}

/// `resolveUserDialogBannerColor`: the banner colour when the banner is a
/// colour.
pub(super) fn banner_color(profile: &Value) -> String {
    let text = |key: &str| {
        profile
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let color = text("bannerColor");
    if text("bannerType") == "color"
        && color.len() == 6
        && color.chars().all(|c| c.is_ascii_hexdigit())
    {
        format!("#{color}")
    } else {
        String::new()
    }
}

/// `extractFileId`: the first `file_...` in the text.
pub(super) fn file_id_of(text: &str) -> String {
    crate::gallery::model::extract_file_id(text)
}

/// What the media picker has as current (`resolveCurrentSelection`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Selection {
    pub file_id: String,
    pub avatar: bool,
    pub color: String,
}

/// `resolveCurrentSelection`.
pub(super) fn current_selection(banner: bool, profile: &Value) -> Selection {
    let text = |key: &str| profile.get(key).and_then(Value::as_str).unwrap_or("");
    if !banner {
        let file_id = file_id_of(text("userIcon"));
        return Selection {
            avatar: file_id.is_empty(),
            file_id,
            color: String::new(),
        };
    }
    let color = banner_color(profile);
    let file_id = if !color.is_empty() || text("bannerType") == "avatarBanner" {
        String::new()
    } else {
        file_id_of(text("bannerCustomUrl"))
    };
    Selection {
        avatar: color.is_empty() && file_id.is_empty(),
        file_id,
        color,
    }
}

/// `profileBannerColorUpdate`.
pub(super) fn banner_color_update(hex: &str) -> Value {
    json!({
        "bannerType": "color",
        "bannerColor": hex.trim_start_matches('#').to_lowercase(),
    })
}

/// The default solid banner colour of the picker.
pub(super) const DEFAULT_BANNER_COLOR: &str = "#2cc968";

// ------------------------------------------------------------ Background

const DEFAULT_GRADIENT_TOP: &str = "#5d3f86";
const DEFAULT_GRADIENT_BOTTOM: &str = "#21385b";

/// `resolveProfileGradientColors`.
pub(super) fn gradient_colors(profile: &Value) -> (String, String) {
    let pick = |key: &str, fallback: &str| {
        let color = normalize_color(profile.get(key).and_then(Value::as_str).unwrap_or(""));
        if color.is_empty() {
            fallback.to_string()
        } else {
            color
        }
    };
    (
        pick("backgroundGradientTop", DEFAULT_GRADIENT_TOP),
        pick("backgroundGradientBottom", DEFAULT_GRADIENT_BOTTOM),
    )
}

/// `buildGradientBackgroundUpdate`.
pub(super) fn gradient_update(top: &str, bottom: &str) -> Value {
    json!({
        "backgroundType": "gradient",
        "backgroundGradientTop": top.trim_start_matches('#'),
        "backgroundGradientBottom": bottom.trim_start_matches('#'),
    })
}

/// `profileBackgroundFileList`: texture id and file name.
pub(super) use crate::themes::PROFILE_BACKGROUND_FILES as TEXTURES;

/// `profileBackgroundAssetUrl`.
use crate::themes::PROFILE_BACKGROUND_ASSET_URL as TEXTURE_ASSET_URL;

/// A texture's picture (`imageUrl`).
pub(super) fn texture_image_url(file: &str) -> String {
    format!("{TEXTURE_ASSET_URL}{file}")
}

/// `profileBackgroundTextureLabel`: `cat-dream` is "Cat Dream".
pub(super) fn texture_label(texture_id: &str) -> String {
    texture_id
        .split('-')
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `profileBackgroundTextureRequiresVrcPlus`: only the grid is free.
pub(super) fn texture_requires_vrc_plus(texture_id: &str) -> bool {
    texture_id != "grid"
}

/// `isProfileBackgroundTextureAvailable`.
pub(super) fn texture_available(texture_id: &str, vrc_plus: bool) -> bool {
    !texture_requires_vrc_plus(texture_id) || vrc_plus
}

// ------------------------------------------------------------ Decorations

/// `applyDecorationOverrideToItems`: the item `selected` (an inventory item)
/// is in the slot, every other item of the slot is out of it; a selected item
/// the list lacks joins it.
pub(super) fn apply_decoration_override(
    items: &[Value],
    slot: &str,
    selected: Option<&Value>,
) -> Vec<Value> {
    let selected_id = selected
        .and_then(|item| item.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut next: Vec<Value> = items
        .iter()
        .map(|item| {
            let mut item = item.clone();
            let current = item
                .get("equipSlot")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let id = item.get("id").and_then(Value::as_str).unwrap_or("");
            let equip_slot = if !selected_id.is_empty() && id == selected_id {
                Some(slot.to_string())
            } else if current == slot {
                Some(String::new())
            } else {
                None
            };
            if let (Some(value), Some(object)) = (equip_slot, item.as_object_mut()) {
                object.insert("equipSlot".into(), json!(value));
            }
            item
        })
        .collect();
    if let Some(item) = selected {
        if !selected_id.is_empty()
            && !next
                .iter()
                .any(|i| i.get("id").and_then(Value::as_str) == Some(selected_id))
        {
            let mut item = item.clone();
            if let Some(object) = item.as_object_mut() {
                object.insert("equipSlot".into(), json!(slot));
            }
            next.push(item);
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_trimmed_capped_and_limited() {
        let long = "x".repeat(1200);
        let links = normalize_links([" a ", "", long.as_str(), "b", "c"]);
        assert_eq!(links.len(), 3);
        assert_eq!(links[0], "a");
        assert_eq!(links[1].chars().count(), LINK_MAX);
    }

    #[test]
    fn pronouns_join_a_list() {
        assert_eq!(
            normalize_pronouns(Some(&json!(["he", " he ", "they"]))),
            "he, they"
        );
        assert_eq!(normalize_pronouns(Some(&json!("she"))), "she");
        assert_eq!(normalize_pronouns(None), "");
    }

    #[test]
    fn language_keys_come_from_the_fields_then_the_tags() {
        let profile = json!({
            "$languages": [{ "key": "eng", "value": "English" }, "JPN"],
            "languages": ["eng", "language_kor"],
            "tags": ["system_trust_known", "language_fra", "language_eng"],
        });
        assert_eq!(language_keys_of(&profile), vec!["eng", "jpn", "kor", "fra"]);
        // At most three are kept in the draft.
        assert_eq!(read_details(&profile).languages, vec!["eng", "jpn", "kor"]);
    }

    #[test]
    fn language_changes_keep_the_common_leading_run() {
        let list = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (add, remove) = language_changes(&list(&["eng", "jpn"]), &list(&["eng", "kor", "fra"]));
        assert_eq!(add, list(&["kor", "fra"]));
        assert_eq!(remove, list(&["jpn"]));
        let (add, remove) = language_changes(&list(&["eng"]), &list(&["eng"]));
        assert!(add.is_empty() && remove.is_empty());
        let (add, remove) = language_changes(&list(&["eng", "jpn"]), &list(&[]));
        assert!(add.is_empty());
        assert_eq!(remove, list(&["eng", "jpn"]));
    }

    #[test]
    fn language_keys_are_normalized_and_limited() {
        let values: Vec<String> = ["Language_ENG", "eng", " jpn ", "", "kor", "fra"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(normalize_language_keys(&values), vec!["eng", "jpn", "kor"]);
    }

    #[test]
    fn colours_are_six_digit_hex() {
        assert_eq!(normalize_color("ABCDEF"), "#abcdef");
        assert_eq!(normalize_color(" #123456 "), "#123456");
        assert_eq!(normalize_color("12345"), "");
        assert_eq!(normalize_color("gggggg"), "");
    }

    #[test]
    fn the_banner_colour_needs_the_colour_type() {
        assert_eq!(
            banner_color(&json!({ "bannerType": "color", "bannerColor": "2CC968" })),
            "#2CC968"
        );
        assert_eq!(
            banner_color(&json!({ "bannerType": "avatarBanner", "bannerColor": "2cc968" })),
            ""
        );
        assert_eq!(
            banner_color(&json!({ "bannerType": "color", "bannerColor": "zzz" })),
            ""
        );
    }

    #[test]
    fn the_current_media_selection_follows_the_profile() {
        let icon = current_selection(
            false,
            &json!({ "userIcon": "https://api.vrchat.cloud/api/1/file/file_abc-1/1/file" }),
        );
        assert_eq!(icon.file_id, "file_abc-1");
        assert!(!icon.avatar);
        assert!(current_selection(false, &json!({ "userIcon": "" })).avatar);

        let colour = current_selection(
            true,
            &json!({ "bannerType": "color", "bannerColor": "2cc968",
                     "bannerCustomUrl": "https://x/file/file_old/1" }),
        );
        assert_eq!(colour.color, "#2cc968");
        assert_eq!(colour.file_id, "");
        assert!(!colour.avatar);

        let custom = current_selection(
            true,
            &json!({ "bannerType": "customImage", "bannerCustomUrl": "https://x/file/file_new/1" }),
        );
        assert_eq!(custom.file_id, "file_new");

        let avatar = current_selection(
            true,
            &json!({ "bannerType": "avatarBanner", "bannerCustomUrl": "https://x/file/file_old/1" }),
        );
        assert!(avatar.avatar);
        assert_eq!(avatar.file_id, "");
    }

    #[test]
    fn the_banner_colour_update_drops_the_hash() {
        assert_eq!(
            banner_color_update("#2CC968"),
            json!({ "bannerType": "color", "bannerColor": "2cc968" })
        );
    }

    #[test]
    fn grid_is_free_and_the_other_textures_need_vrc_plus() {
        assert!(texture_available("grid", false));
        assert!(!texture_available("cat-dream", false));
        assert!(texture_available("cat-dream", true));
    }

    #[test]
    fn the_gradient_payload_has_no_hash_prefixes() {
        assert_eq!(
            gradient_update("#5d3f86", "#21385b"),
            json!({
                "backgroundType": "gradient",
                "backgroundGradientTop": "5d3f86",
                "backgroundGradientBottom": "21385b",
            })
        );
    }

    #[test]
    fn the_gradient_colours_fall_back_to_the_defaults() {
        assert_eq!(
            gradient_colors(&json!({
                "backgroundGradientTop": "ABCDEF",
                "backgroundGradientBottom": "123456",
            })),
            ("#abcdef".to_string(), "#123456".to_string())
        );
        assert_eq!(
            gradient_colors(&json!({})),
            ("#5d3f86".to_string(), "#21385b".to_string())
        );
    }

    #[test]
    fn textures_are_labelled_from_their_ids() {
        assert_eq!(texture_label("cat-dream"), "Cat Dream");
        assert_eq!(texture_label("i-am-speed"), "I Am Speed");
        assert_eq!(TEXTURES.len(), 34);
        assert_eq!(
            texture_image_url(TEXTURES[0].1),
            "https://assets.vrchat.com/www/profile_decorations/profile_backgrounds/BG_Grid.png"
        );
    }

    #[test]
    fn an_equip_override_moves_the_slot_to_the_item() {
        let items = vec![
            json!({ "id": "inv_a", "equipSlot": "iconFrame" }),
            json!({ "id": "inv_b", "equipSlot": "" }),
        ];
        let next = apply_decoration_override(&items, "iconFrame", Some(&items[1]));
        assert_eq!(next[0]["equipSlot"], "");
        assert_eq!(next[1]["equipSlot"], "iconFrame");
    }

    #[test]
    fn an_equip_override_adds_a_missing_item_and_unequip_clears_the_slot() {
        let items = vec![json!({ "id": "inv_a", "equipSlot": "iconFrame" })];
        let fresh = json!({ "id": "inv_new" });
        let next = apply_decoration_override(&items, "iconFrame", Some(&fresh));
        assert_eq!(next.len(), 2);
        assert_eq!(next[0]["equipSlot"], "");
        assert_eq!(next[1]["equipSlot"], "iconFrame");
        let cleared = apply_decoration_override(&items, "iconFrame", None);
        assert_eq!(cleared.len(), 1);
        assert_eq!(cleared[0]["equipSlot"], "");
    }

    #[test]
    fn the_tabs_run_details_media_decorations_background() {
        assert_eq!(TABS[0], Tab::Details);
        assert_eq!(TABS[6], Tab::Background);
        assert_eq!(Tab::NameplateEffect.slot(), Some(2));
        assert_eq!(Tab::Banner.slot(), None);
        assert_eq!(SLOTS[Tab::ProfileEffect.slot().unwrap()], "profileEffect");
    }
}
