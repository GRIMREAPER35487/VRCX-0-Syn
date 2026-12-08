//! The world dialog's owner editors (`WorldOwnerEditDialogs.tsx`,
//! `useWorldDialogOwnerActions`, `useWorldImageUpload`): details, tags and
//! allowed domains, and the image change (file, crop, upload).
//!
//! Nothing is saved until Save is clicked (or, for the image, until the
//! crop dialog's Upload button is clicked); a request carries only what
//! changed.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, PathPromptOptions, Pixels, Size,
    Window,
};
use gpui_component::input::{InputState, TextareaState};
use serde_json::{json, Map, Value};
use vrcx_0_application::media::{LegacyEntityImageKind, LegacyEntityImageUploadInput};
use vrcx_0_contracts::vrchat_requests::WorldUpdateRequest;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::forms::{label, NumberField};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{input_state, text_area, TextInput};
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css_size, px};
use vrcx_0_native_kit::theme::text;

use super::{actions, response_json, WorldDialog};
use crate::dialogs::avatar::crop_dialog::{self, CropRequest, Done, UploadOptions};
use crate::dialogs::avatar::crop_image::base64;
use crate::dialogs::avatar::image_upload::{validate, Problem};
use crate::dialogs::host;
use crate::dialogs::settings_integration_ui::{field, footer, header};
use crate::entity::actions::toast;

const DETAILS_ID: &str = "world-details-dialog";
const TAGS_ID: &str = "world-tags-dialog";
const DOMAINS_ID: &str = "world-allowed-domains-dialog";

/// `UPLOAD_TIMEOUT_MS`.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(30);

/// `FEATURE_TAGS`: the draft key, the tag that disables it, its label key.
const FEATURE_TAGS: [(&str, &str, &str); 6] = [
    (
        "emoji",
        "feature_emoji_disabled",
        "dialog.gallery_icons.emoji",
    ),
    (
        "stickers",
        "feature_stickers_disabled",
        "dialog.gallery_icons.stickers",
    ),
    (
        "pedestals",
        "feature_pedestals_disabled",
        "dialog.world.tags.pedestals",
    ),
    (
        "prints",
        "feature_prints_disabled",
        "dialog.gallery_icons.prints",
    ),
    (
        "drones",
        "feature_drones_disabled",
        "dialog.inventory.drones",
    ),
    ("props", "feature_props_disabled", "dialog.inventory.items"),
];

/// `CONTENT_TAG_OPTIONS`: the tag and its label key.
const CONTENT_TAG_OPTIONS: [(&str, &str); 5] = [
    ("content_horror", "dialog.world.tags.content_horror"),
    ("content_gore", "dialog.world.tags.content_gore"),
    ("content_violence", "dialog.world.tags.content_violence"),
    ("content_adult", "dialog.world.tags.content_adult"),
    ("content_sex", "dialog.world.tags.content_sex"),
];

const THIRD_PERSON_DISABLED_TAG: &str = "feature_third_person_view_disabled";
const PLAYER_MOVEMENT_PROP_ABILITY: &str = "player_movement";

/// `sm:max-w-xl`.
fn width_xl(viewport: Size<Pixels>) -> f32 {
    576f32.min(f32::from(viewport.width) - 32.)
}

/// `sm:max-w-md`.
fn width_md(viewport: Size<Pixels>) -> f32 {
    448f32.min(f32::from(viewport.width) - 32.)
}

// ---------------------------------------------------------- The model

/// `isManagedWorldTag`.
fn is_managed_tag(tag: &str) -> bool {
    tag.starts_with("author_tag_")
        || tag.starts_with("content_")
        || matches!(
            tag,
            "debug_allowed" | "feature_avatar_scaling_disabled" | "feature_focus_view_disabled"
        )
        || tag == THIRD_PERSON_DISABLED_TAG
        || FEATURE_TAGS.iter().any(|(_, disabled, _)| *disabled == tag)
}

fn push_unique(tags: &mut Vec<String>, tag: &str) {
    if !tag.is_empty() && !tags.iter().any(|t| t == tag) {
        tags.push(tag.to_string());
    }
}

/// `contentTagsCsv`: the content tags without their prefix.
pub(super) fn content_tags_csv(tags: &[String]) -> String {
    tags.iter()
        .filter_map(|tag| tag.strip_prefix("content_"))
        .collect::<Vec<_>>()
        .join(",")
}

/// `worldContentTagsFromCsv`: unique content tags; a name that matches the
/// world's own tag (case and all) keeps that tag.
pub(super) fn content_tags_from_csv(value: &str, base_tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in value.split(',') {
        let raw = entry.trim();
        if raw.is_empty() {
            continue;
        }
        let tag = match base_tags
            .iter()
            .find(|tag| tag.strip_prefix("content_") == Some(raw))
        {
            Some(original) => original.clone(),
            None => {
                let name = raw.strip_prefix("content_").unwrap_or(raw);
                if name.is_empty() {
                    continue;
                }
                format!("content_{name}")
            }
        };
        if !out.contains(&tag) {
            out.push(tag);
        }
    }
    out
}

/// `WorldTagsDraft`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TagsDraft {
    pub author_tags: String,
    pub content_tags: String,
    pub debug_allowed: bool,
    pub avatar_scaling_enabled: bool,
    pub focus_view_enabled: bool,
    pub prop_movement_enabled: bool,
    pub third_person_enabled: bool,
    /// `emoji`, `stickers`, `pedestals`, `prints`, `drones`, `props`, in
    /// [`FEATURE_TAGS`] order.
    pub features: [bool; 6],
}

/// `createWorldTagsDraft`.
pub(super) fn create_tags_draft(tags: &[String], disabled_abilities: &[String]) -> TagsDraft {
    let has = |tag: &str| tags.iter().any(|t| t == tag);
    let mut features = [true; 6];
    for (i, (_, disabled, _)) in FEATURE_TAGS.iter().enumerate() {
        features[i] = !has(disabled);
    }
    TagsDraft {
        author_tags: tags
            .iter()
            .filter_map(|tag| tag.strip_prefix("author_tag_"))
            .collect::<Vec<_>>()
            .join(","),
        content_tags: content_tags_csv(tags),
        debug_allowed: has("debug_allowed"),
        avatar_scaling_enabled: !has("feature_avatar_scaling_disabled"),
        focus_view_enabled: !has("feature_focus_view_disabled"),
        prop_movement_enabled: !disabled_abilities
            .iter()
            .any(|a| a == PLAYER_MOVEMENT_PROP_ABILITY),
        third_person_enabled: !has(THIRD_PERSON_DISABLED_TAG),
        features,
    }
}

/// `buildWorldTags`: the tags the editor does not manage stay, then the
/// author tags, content tags and the disabled features.
pub(super) fn build_world_tags(draft: &TagsDraft, base_tags: &[String]) -> Vec<String> {
    let mut tags: Vec<String> = base_tags
        .iter()
        .filter(|tag| !tag.is_empty() && !is_managed_tag(tag))
        .cloned()
        .collect();
    for tag in draft
        .author_tags
        .split(',')
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        push_unique(&mut tags, &format!("author_tag_{tag}"));
    }
    for tag in content_tags_from_csv(&draft.content_tags, base_tags) {
        push_unique(&mut tags, &tag);
    }
    if draft.debug_allowed {
        push_unique(&mut tags, "debug_allowed");
    }
    if !draft.avatar_scaling_enabled {
        push_unique(&mut tags, "feature_avatar_scaling_disabled");
    }
    if !draft.focus_view_enabled {
        push_unique(&mut tags, "feature_focus_view_disabled");
    }
    if !draft.third_person_enabled {
        push_unique(&mut tags, THIRD_PERSON_DISABLED_TAG);
    }
    for (i, (_, disabled, _)) in FEATURE_TAGS.iter().enumerate() {
        if !draft.features[i] {
            push_unique(&mut tags, disabled);
        }
    }
    tags
}

/// `buildDisabledPropAbilities`.
pub(super) fn build_disabled_prop_abilities(
    prop_movement_enabled: bool,
    base: &[String],
) -> Vec<String> {
    let mut abilities: Vec<String> = base.to_vec();
    if prop_movement_enabled {
        abilities.retain(|a| a != PLAYER_MOVEMENT_PROP_ABILITY);
    } else if !abilities.iter().any(|a| a == PLAYER_MOVEMENT_PROP_ABILITY) {
        abilities.push(PLAYER_MOVEMENT_PROP_ABILITY.to_string());
    }
    abilities
}

/// `Number.parseInt(value, 10)`: the leading integer, if any.
fn parse_int(value: &str) -> Option<i64> {
    let text = value.trim_start();
    let (sign, rest) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse::<i64>().ok().map(|n| n * sign)
}

/// A percent-decoded query value (`URLSearchParams`).
fn decode_component(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            other => out.push(other),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `new URL(value)`: the path and the query, or `None` when it has no
/// scheme (the constructor throws).
fn parse_url(value: &str) -> Option<(String, String)> {
    let colon = value.find(':')?;
    let scheme = &value[..colon];
    let mut chars = scheme.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic()
        || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return None;
    }
    let rest = &value[colon + 1..];
    let rest = rest.split('#').next().unwrap_or("");
    let (before_query, query) = match rest.split_once('?') {
        Some((a, b)) => (a, b.to_string()),
        None => (rest, String::new()),
    };
    let path = match before_query.strip_prefix("//") {
        Some(authority) => match authority.find('/') {
            Some(i) => authority[i..].to_string(),
            None => "/".to_string(),
        },
        None => before_query.to_string(),
    };
    Some((path, query))
}

/// `processWorldYouTubePreview`: a video id as is, a URL's `v` parameter
/// or last path segment when that is an id. `None` is an invalid URL.
pub(super) fn process_youtube_preview(value: &str) -> Option<String> {
    let mut processed = value.trim().to_string();
    if processed.chars().count() > 11 {
        let (path, query) = parse_url(&processed)?;
        let path_id = path.strip_prefix('/').unwrap_or(&path).to_string();
        let query_id = query
            .split('&')
            .find_map(|pair| {
                let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
                (decode_component(key) == "v").then(|| decode_component(value))
            })
            .unwrap_or_default();
        if query_id.chars().count() == 11 {
            processed = query_id;
        } else if path_id.chars().count() == 11 {
            processed = path_id;
        }
    }
    Some(processed)
}

/// What the details form holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct DetailsDraft {
    pub name: String,
    pub description: String,
    pub capacity: String,
    pub recommended_capacity: String,
    pub preview_youtube_id: String,
}

/// Why the details are not saved.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum DetailsError {
    /// `dialog.world.dynamic.value_must_be_a_positive_number` for a field.
    NotPositive(&'static str),
    /// `youtube_preview_must_be_a_video_id_or_valid_url`.
    BadPreview,
}

/// `String(world?.[field] ?? '')`.
fn js_string(world: &Value, key: &str) -> String {
    match world.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(n)) => match n.as_f64() {
            Some(f) if f.fract() == 0. && f.abs() < 1e15 => format!("{f:.0}"),
            _ => n.to_string(),
        },
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// `createWorldDetailsDraft`: `world?.capacity || ''` for the numbers.
pub(super) fn details_draft(world: &Value) -> DetailsDraft {
    let falsy_number = |key: &str| match world.get(key) {
        Some(Value::Number(n)) if n.as_f64() == Some(0.) => String::new(),
        _ => js_string(world, key),
    };
    DetailsDraft {
        name: js_string(world, "name"),
        description: js_string(world, "description"),
        capacity: falsy_number("capacity"),
        recommended_capacity: falsy_number("recommendedCapacity"),
        preview_youtube_id: js_string(world, "previewYoutubeId"),
    }
}

/// `saveWorldDetails`' patch: only the changed fields.
pub(super) fn details_patch(
    world: &Value,
    draft: &DetailsDraft,
) -> Result<Map<String, Value>, DetailsError> {
    let mut patch = Map::new();
    if draft.name != js_string(world, "name") {
        patch.insert("name".into(), json!(draft.name));
    }
    if draft.description != js_string(world, "description") {
        patch.insert("description".into(), json!(draft.description));
    }
    for (key, raw, label_key) in [
        ("capacity", &draft.capacity, "dialog.world.info.capacity"),
        (
            "recommendedCapacity",
            &draft.recommended_capacity,
            "dialog.world.label.recommended_capacity",
        ),
    ] {
        let raw = raw.trim();
        if raw == js_string(world, key) {
            continue;
        }
        match parse_int(raw) {
            Some(n) if n >= 1 => {
                patch.insert(key.into(), json!(n));
            }
            _ => return Err(DetailsError::NotPositive(label_key)),
        }
    }
    let preview =
        process_youtube_preview(&draft.preview_youtube_id).ok_or(DetailsError::BadPreview)?;
    if preview != js_string(world, "previewYoutubeId") {
        patch.insert("previewYoutubeId".into(), json!(preview));
    }
    Ok(patch)
}

fn world_strings(world: &Value, key: &str) -> Vec<String> {
    world
        .get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------- Saving

/// `saveWorldPatch`: `actionStatus` is `save-world` while the request is
/// out; `done` runs with whether it was saved. The world becomes the one
/// VRChat answered with (`worldProfileRepository.normalize`).
fn save_patch(
    this: &Entity<WorldDialog>,
    patch: Map<String, Value>,
    success_key: &'static str,
    failed_key: &'static str,
    done: impl FnOnce(bool, &mut App) + 'static,
    cx: &mut App,
) {
    let (world_id, backend) = {
        let d = this.read(cx);
        if d.world.is_none() || !d.can_manage(cx) || d.busy() {
            cx.defer(move |cx| done(false, cx));
            return;
        }
        (d.world_id(), d.session.read(cx).backend.clone())
    };
    // Deferred: the caller may be inside an update of the editor `done`
    // updates.
    let Some(backend) = backend else {
        cx.defer(move |cx| done(false, cx));
        return;
    };
    if !actions::begin(this, "save-world", cx) {
        cx.defer(move |cx| done(false, cx));
        return;
    }
    let mut request = patch.clone();
    request.insert("id".into(), json!(world_id));
    let weak = this.downgrade();
    cx.spawn(async move |cx| {
        let id = world_id.clone();
        let result: Result<Value, String> = backend
            .call_async(move |h| async move {
                let params: WorldUpdateRequest =
                    serde_json::from_value(Value::Object(request)).map_err(|e| e.to_string())?;
                let response = h
                    .worlds()
                    .save(id, params)
                    .await
                    .map_err(|e| e.to_string())?;
                response_json(&response, "VRChat world request failed")
            })
            .await
            .unwrap_or_else(|| Err("runtime stopped".into()));
        cx.update(|cx| {
            let saved = result.is_ok();
            if let Some(this) = weak.upgrade() {
                this.update(cx, |d, cx| {
                    d.action_status = "idle".into();
                    if d.world_id() == world_id {
                        match result {
                            Ok(json) => {
                                let next = match json {
                                    Value::Object(mut object) => {
                                        vrcx_0_core::entity_profile::shape_world_profile(
                                            &mut object,
                                        );
                                        Some(Value::Object(object))
                                    }
                                    _ => d.world.clone().map(|mut world| {
                                        if let Some(object) = world.as_object_mut() {
                                            for (key, value) in patch {
                                                object.insert(key, value);
                                            }
                                        }
                                        world
                                    }),
                                };
                                if next.is_some() {
                                    d.world = next;
                                }
                                toast(ToastKind::Success, t(success_key, cx), cx);
                            }
                            Err(e) => {
                                let text = actions::error_text(&e, failed_key, cx);
                                toast(ToastKind::Error, text, cx);
                            }
                        }
                    }
                    cx.notify();
                });
            }
            done(saved, cx);
        });
    })
    .detach();
}

/// What the editors call when they are done: closes the editor.
fn closer(id: &'static str, window: &mut Window) -> impl FnOnce(bool, &mut App) + 'static {
    let handle = window.window_handle();
    move |saved, cx| {
        if saved {
            let _ = handle.update(cx, |_, window, cx| host::close(id, window, cx));
        }
    }
}

// ---------------------------------------------------------- Details

/// `changeWorldDetails` (`ownerEditor` is `details`).
pub(super) fn edit_details(this: &Entity<WorldDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    if !d.can_manage(cx) {
        return;
    }
    let Some(world) = d.world.clone() else {
        return;
    };
    let draft = details_draft(&world);
    let name = input_state("", &draft.name, window, cx);
    let description = textarea(&draft.description, 5, 9, window, cx);
    let capacity = input_state("", &draft.capacity, window, cx);
    let recommended = input_state("", &draft.recommended_capacity, window, cx);
    let preview = input_state("", &draft.preview_youtube_id, window, cx);
    let dialog = cx.new(|_| DetailsDialog {
        world: this.clone(),
        name,
        description,
        capacity,
        recommended,
        preview,
        saving: false,
    });
    let footer_dialog = dialog.clone();
    host::open(
        DETAILS_ID,
        dialog,
        host::DialogSpec::popover(width_xl).footer(move |_, cx| {
            let saving = footer_dialog.read(cx).saving;
            let save = footer_dialog.clone();
            footer(
                vec![
                    Button::new("world-details-cancel", t("common.actions.cancel", cx))
                        .variant(ButtonVariant::Outline)
                        .disabled(saving)
                        .on_click(|_, window, cx| host::close(DETAILS_ID, window, cx))
                        .into_any_element(),
                    Button::new("world-details-save", t("common.actions.save", cx))
                        .loading(saving)
                        .disabled(saving)
                        .on_click(move |_, window, cx| {
                            save.update(cx, |d, cx| d.save(window, cx));
                        })
                        .into_any_element(),
                ],
                cx,
            )
        }),
        window,
        cx,
    );
}

fn textarea(
    value: &str,
    min_rows: usize,
    max_rows: usize,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextareaState> {
    let value = value.to_string();
    cx.new(|cx| {
        TextareaState::new(window, cx)
            .default_value(value)
            .auto_grow(min_rows, max_rows)
    })
}

struct DetailsDialog {
    world: Entity<WorldDialog>,
    name: Entity<InputState>,
    description: Entity<TextareaState>,
    capacity: Entity<InputState>,
    recommended: Entity<InputState>,
    preview: Entity<InputState>,
    saving: bool,
}

impl DetailsDialog {
    /// `saveWorldDetails`.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let draft = DetailsDraft {
            name: self.name.read(cx).value().to_string(),
            description: self.description.read(cx).value().to_string(),
            capacity: self.capacity.read(cx).value().to_string(),
            recommended_capacity: self.recommended.read(cx).value().to_string(),
            preview_youtube_id: self.preview.read(cx).value().to_string(),
        };
        let Some(world) = self.world.read(cx).world.clone() else {
            return;
        };
        let patch = match details_patch(&world, &draft) {
            Ok(patch) => patch,
            Err(DetailsError::NotPositive(label_key)) => {
                let value = t(label_key, cx).to_string();
                let title = t_with(
                    "dialog.world.dynamic.value_must_be_a_positive_number",
                    &[("value", value)],
                    cx,
                );
                toast(ToastKind::Error, title, cx);
                return;
            }
            Err(DetailsError::BadPreview) => {
                let title = t(
                    "dialog.world.label.youtube_preview_must_be_a_video_id_or_valid_url",
                    cx,
                );
                toast(ToastKind::Error, title, cx);
                return;
            }
        };
        if patch.is_empty() {
            host::close(DETAILS_ID, window, cx);
            return;
        }
        self.saving = true;
        host::set_busy(DETAILS_ID, true, cx);
        cx.notify();
        let this = cx.entity();
        let close = closer(DETAILS_ID, window);
        save_patch(
            &self.world,
            patch,
            "dialog.world.success.world_details_updated",
            "dialog.world.toast.failed_to_update_world_details",
            move |saved, cx| {
                this.update(cx, |d, cx| {
                    d.saving = false;
                    cx.notify();
                });
                host::set_busy(DETAILS_ID, false, cx);
                close(saved, cx);
            },
            cx,
        );
    }
}

impl Render for DetailsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = css_size(window.viewport_size());
        let wide = f32::from(viewport.width) >= 640.;
        let column = ((width_xl(viewport) - 32. - 16.) / 2.).max(120.);
        let saving = self.saving;
        let number = |id: &'static str, state: &Entity<InputState>| {
            NumberField::new(id, state)
                .min(1.)
                .width(if wide { column } else { 160. })
                .disabled(saving)
        };
        let numbers = div()
            .flex()
            .gap(px(16.))
            .when(!wide, |el| el.flex_col())
            .child(div().flex_1().child(field(
                t("dialog.world.info.capacity", cx),
                None,
                number("world-details-capacity", &self.capacity),
                cx,
            )))
            .child(div().flex_1().child(field(
                t("dialog.world.label.recommended_capacity", cx),
                None,
                number("world-details-recommended-capacity", &self.recommended),
                cx,
            )));
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t("dialog.world.description.edit_world_details", cx),
                t(
                    "dialog.world.action.update_world_name_description_capacity_and_preview",
                    cx,
                ),
                cx,
            ))
            .child(field(
                t("dialog.world.info.name", cx),
                None,
                TextInput::new(&self.name).disabled(saving),
                cx,
            ))
            .child(field(
                t("dialog.world.info.description", cx),
                None,
                text_area(&self.description, window, cx),
                cx,
            ))
            .child(numbers)
            .child(field(
                t("dialog.world.label.youtube_preview", cx),
                None,
                TextInput::new(&self.preview).disabled(saving),
                cx,
            ))
    }
}

// ---------------------------------------------------------- Tags

/// What a checkbox of the tags dialog does.
type Toggle = Rc<dyn Fn(&mut TagsDialog, &mut Window, &mut Context<TagsDialog>)>;

fn toggle(f: impl Fn(&mut TagsDialog, &mut Window, &mut Context<TagsDialog>) + 'static) -> Toggle {
    Rc::new(f)
}

/// `changeWorldTags` (`ownerEditor` is `tags`).
pub(super) fn edit_tags(this: &Entity<WorldDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    if !d.can_manage(cx) {
        return;
    }
    let Some(world) = d.world.clone() else {
        return;
    };
    let base_tags = world_strings(&world, "tags");
    let abilities = world_strings(&world, "disabledPropAbilities");
    let draft = create_tags_draft(&base_tags, &abilities);
    let author_tags = cx.new(|cx| {
        TextareaState::new(window, cx)
            .default_value(draft.author_tags.clone())
            .auto_grow(2, 2)
    });
    let content_tags = cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder("horror,gore,violence,adult,sex")
            .default_value(draft.content_tags.clone())
            .auto_grow(2, 2)
    });
    let dialog = cx.new(|cx| {
        // The checkboxes read the raw text.
        cx.observe(&content_tags, |_, _, cx| cx.notify()).detach();
        TagsDialog {
            world: this.clone(),
            base_tags,
            abilities,
            draft,
            author_tags,
            content_tags,
            saving: false,
        }
    });
    let footer_dialog = dialog.clone();
    host::open(
        TAGS_ID,
        dialog,
        host::DialogSpec::popover(width_md).footer(move |_, cx| {
            let saving = footer_dialog.read(cx).saving;
            let save = footer_dialog.clone();
            footer(
                vec![
                    Button::new("world-tags-cancel", t("common.actions.cancel", cx))
                        .variant(ButtonVariant::Secondary)
                        .disabled(saving)
                        .on_click(|_, window, cx| host::close(TAGS_ID, window, cx))
                        .into_any_element(),
                    Button::new("world-tags-save", t("common.actions.save", cx))
                        .loading(saving)
                        .disabled(saving)
                        .on_click(move |_, window, cx| {
                            save.update(cx, |d, cx| d.save(window, cx));
                        })
                        .into_any_element(),
                ],
                cx,
            )
        }),
        window,
        cx,
    );
}

struct TagsDialog {
    world: Entity<WorldDialog>,
    /// The world's `tags` and `disabledPropAbilities` when it was opened.
    base_tags: Vec<String>,
    abilities: Vec<String>,
    draft: TagsDraft,
    author_tags: Entity<TextareaState>,
    content_tags: Entity<TextareaState>,
    saving: bool,
}

impl TagsDialog {
    /// The selected content tags (`selectedContentTags`).
    fn selected(&self, cx: &App) -> Vec<String> {
        content_tags_from_csv(self.content_tags.read(cx).value().as_ref(), &self.base_tags)
    }

    /// `toggleContentTag`.
    fn toggle_content_tag(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut tags = self.selected(cx);
        match tags.iter().position(|t| t == tag) {
            Some(index) => {
                tags.remove(index);
            }
            None => tags.push(tag.to_string()),
        }
        let csv = content_tags_csv(&tags);
        self.content_tags
            .update(cx, |state, cx| state.set_value(csv, window, cx));
        cx.notify();
    }

    /// The draft as the form holds it.
    fn current(&self, cx: &App) -> TagsDraft {
        TagsDraft {
            author_tags: self.author_tags.read(cx).value().to_string(),
            content_tags: self.content_tags.read(cx).value().to_string(),
            ..self.draft.clone()
        }
    }

    /// `saveWorldTags`.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let draft = self.current(cx);
        let mut patch = Map::new();
        patch.insert(
            "tags".into(),
            json!(build_world_tags(&draft, &self.base_tags)),
        );
        patch.insert(
            "disabledPropAbilities".into(),
            json!(build_disabled_prop_abilities(
                draft.prop_movement_enabled,
                &self.abilities
            )),
        );
        self.saving = true;
        host::set_busy(TAGS_ID, true, cx);
        cx.notify();
        let this = cx.entity();
        let close = closer(TAGS_ID, window);
        save_patch(
            &self.world,
            patch,
            "dialog.world.success.world_tags_updated",
            "dialog.world.toast.failed_to_update_world_tags",
            move |saved, cx| {
                this.update(cx, |d, cx| {
                    d.saving = false;
                    cx.notify();
                });
                host::set_busy(TAGS_ID, false, cx);
                close(saved, cx);
            },
            cx,
        );
    }
}

impl Render for TagsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let saving = self.saving;
        let selected = self.selected(cx);
        // `grid grid-cols-2 gap-2`.
        let half = ((width_md(css_size(window.viewport_size())) - 32. - 8.) / 2.).max(80.);

        // A checkbox beside its label (`Field orientation="horizontal"`).
        let check = |id: String,
                     checked: bool,
                     caption: gpui::SharedString,
                     on_toggle: Toggle,
                     width: Option<f32>| {
            let run = {
                let this = this.clone();
                move |window: &mut Window, cx: &mut App| {
                    let on_toggle = on_toggle.clone();
                    this.update(cx, |d, cx| on_toggle(d, window, cx));
                }
            };
            let on_box = run.clone();
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .when_some(width, |el, w| el.w(px(w)))
                .child(
                    Checkbox::new(id.clone(), checked)
                        .disabled(saving)
                        .on_change(move |_, window, cx| on_box(window, cx)),
                )
                .child(
                    div()
                        .id(gpui::SharedString::from(format!("{id}-label")))
                        .when(!saving, |el| el.cursor_pointer())
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .on_click(move |_, window, cx| {
                            if !saving {
                                run(window, cx)
                            }
                        })
                        .child(caption),
                )
                .into_any_element()
        };
        let flag = |id: &str,
                    checked: bool,
                    key: &str,
                    set: fn(&mut TagsDraft, bool),
                    cx: &App|
         -> AnyElement {
            check(
                id.to_string(),
                checked,
                t(key, cx),
                toggle(move |d, _, cx| {
                    set(&mut d.draft, !checked);
                    cx.notify();
                }),
                None,
            )
        };

        let flags = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(flag(
                "world-tag-avatar-scaling-enabled",
                self.draft.avatar_scaling_enabled,
                "dialog.world.action.enable_avatar_scaling",
                |d, v| d.avatar_scaling_enabled = v,
                cx,
            ))
            .child(flag(
                "world-tag-focus-view-enabled",
                self.draft.focus_view_enabled,
                "dialog.world.action.enable_focus_view",
                |d, v| d.focus_view_enabled = v,
                cx,
            ))
            .child(flag(
                "world-tag-third-person-enabled",
                self.draft.third_person_enabled,
                "dialog.world.action.enable_third_person_view",
                |d, v| d.third_person_enabled = v,
                cx,
            ))
            .child(flag(
                "world-prop-movement-enabled",
                self.draft.prop_movement_enabled,
                "dialog.world.action.allow_props_to_modify_player_movement",
                |d, v| d.prop_movement_enabled = v,
                cx,
            ))
            .child(flag(
                "world-tag-debug-allowed",
                self.draft.debug_allowed,
                "dialog.world.action.enable_debugging",
                |d, v| d.debug_allowed = v,
                cx,
            ));

        let content_boxes: Vec<AnyElement> = CONTENT_TAG_OPTIONS
            .iter()
            .map(|(value, key)| {
                let value = value.to_string();
                let on = selected.contains(&value);
                let tag = value.clone();
                check(
                    format!("world-content-tag-{value}"),
                    on,
                    t(key, cx),
                    toggle(move |d, window, cx| d.toggle_content_tag(&tag, window, cx)),
                    Some(half),
                )
            })
            .collect();

        let feature_boxes: Vec<AnyElement> = FEATURE_TAGS
            .iter()
            .enumerate()
            .map(|(i, (key, _, label_key))| {
                let on = self.draft.features[i];
                check(
                    format!("world-feature-tag-{key}"),
                    on,
                    t(label_key, cx),
                    toggle(move |d, _, cx| {
                        d.draft.features[i] = !on;
                        cx.notify();
                    }),
                    Some(half),
                )
            })
            .collect();

        let grid = |boxes: Vec<AnyElement>| {
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .children(boxes)
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(header(
                t("dialog.world.label.world_tags", cx),
                t(
                    "dialog.world.action.edit_managed_content_author_and_feature_tags_for_this_world",
                    cx,
                ),
                cx,
            ))
            .child(flags)
            .child(field(
                t("dialog.world.label.author_tags", cx),
                None,
                text_area(&self.author_tags, window, cx),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label(t("dialog.world.label.content_tags", cx), cx))
                    .child(grid(content_boxes))
                    // `sr-only` label: the raw field.
                    .child(text_area(&self.content_tags, window, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label(
                        t("dialog.world.label.default_content_settings", cx),
                        cx,
                    ))
                    .child(grid(feature_boxes)),
            )
    }
}

// ---------------------------------------------------------- Domains

/// `changeWorldAllowedDomains` (`ownerEditor` is `allowed-domains`).
pub(super) fn edit_domains(this: &Entity<WorldDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    if !d.can_manage(cx) {
        return;
    }
    let Some(world) = d.world.clone() else {
        return;
    };
    let rows: Vec<Entity<InputState>> = world_strings(&world, "urlList")
        .iter()
        .map(|domain| input_state("", domain, window, cx))
        .collect();
    let dialog = cx.new(|_| DomainsDialog {
        world: this.clone(),
        rows,
        saving: false,
    });
    let footer_dialog = dialog.clone();
    host::open(
        DOMAINS_ID,
        dialog,
        host::DialogSpec::popover(width_xl).footer(move |_, cx| {
            let saving = footer_dialog.read(cx).saving;
            let save = footer_dialog.clone();
            footer(
                vec![
                    Button::new("world-domains-save", t("common.actions.save", cx))
                        .loading(saving)
                        .disabled(saving)
                        .on_click(move |_, window, cx| {
                            save.update(cx, |d, cx| d.save(window, cx));
                        })
                        .into_any_element(),
                ],
                cx,
            )
        }),
        window,
        cx,
    );
}

struct DomainsDialog {
    world: Entity<WorldDialog>,
    rows: Vec<Entity<InputState>>,
    saving: bool,
}

impl DomainsDialog {
    /// `saveWorldAllowedDomains`: the trimmed, non-empty domains.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let domains: Vec<String> = self
            .rows
            .iter()
            .map(|row| row.read(cx).value().trim().to_string())
            .filter(|value| !value.is_empty())
            .collect();
        let mut patch = Map::new();
        patch.insert("urlList".into(), json!(domains));
        self.saving = true;
        host::set_busy(DOMAINS_ID, true, cx);
        cx.notify();
        let this = cx.entity();
        let close = closer(DOMAINS_ID, window);
        save_patch(
            &self.world,
            patch,
            "dialog.world.success.allowed_domains_updated",
            "dialog.world.toast.failed_to_update_allowed_domains",
            move |saved, cx| {
                this.update(cx, |d, cx| {
                    d.saving = false;
                    cx.notify();
                });
                host::set_busy(DOMAINS_ID, false, cx);
                close(saved, cx);
            },
            cx,
        );
    }
}

impl Render for DomainsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let saving = self.saving;
        let rows: Vec<AnyElement> = self
            .rows
            .iter()
            .enumerate()
            .map(|(index, state)| {
                let remove = {
                    let this = this.clone();
                    hint_tooltip(
                        ("world-allowed-domain-remove-tip", index),
                        Button::new(("world-allowed-domain-remove", index), "")
                            .size(ButtonSize::IconXs)
                            .variant(ButtonVariant::Ghost)
                            .icon("trash-2")
                            .disabled(saving)
                            .on_click(move |_, _, cx| {
                                this.update(cx, |d, cx| {
                                    if index < d.rows.len() {
                                        d.rows.remove(index);
                                    }
                                    cx.notify();
                                })
                            }),
                        t_with(
                            "accessibility.remove_domain",
                            &[("number", (index + 1).to_string())],
                            cx,
                        ),
                    )
                };
                TextInput::new(state)
                    .disabled(saving)
                    .suffix(remove)
                    .into_any_element()
            })
            .collect();
        let add = {
            let this = this.clone();
            Button::new(
                "world-allowed-domain-add",
                t("dialog.world.action.add_domain", cx),
            )
            .size(ButtonSize::Sm)
            .variant(ButtonVariant::Outline)
            .disabled(saving)
            .on_click(move |_, window, cx| {
                let state = input_state("", "", window, cx);
                this.update(cx, |d, cx| {
                    d.rows.push(state);
                    cx.notify();
                })
            })
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t("dialog.allowed_video_player_domains.header", cx),
                t(
                    "dialog.world.label.manage_domains_allowed_for_this_world_s_video_player",
                    cx,
                ),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(rows)
                    .child(div().flex().child(add)),
            )
    }
}

// ---------------------------------------------------------- Image

/// `beginWorldImageUpload`, `onFileChangeWorldImage` and
/// `confirmWorldImageUpload`: the file picker, the crop dialog (4:3), then
/// the image shrunk to VRChat's limits and uploaded.
pub(super) fn change_image(this: &Entity<WorldDialog>, window: &mut Window, cx: &mut App) {
    {
        let d = this.read(cx);
        if !d.can_manage(cx) || d.busy() || d.world.is_none() {
            return;
        }
    }
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: None,
    });
    let handle = window.window_handle();
    let this = this.clone();
    cx.spawn(async move |cx| {
        let path: PathBuf = match receiver.await {
            Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                Some(path) => path,
                None => return,
            },
            Ok(Err(error)) => {
                cx.update(|cx| toast(ToastKind::Error, error.to_string(), cx));
                return;
            }
            _ => return,
        };
        let read = {
            let path = path.clone();
            cx.background_spawn(async move {
                let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
                if let Err(problem) = validate(&path, size) {
                    return Ok(Err(problem));
                }
                std::fs::read(&path).map(Ok).map_err(|e| e.to_string())
            })
            .await
        };
        let _ = handle.update(cx, |_, window, cx| match read {
            Err(error) => toast(ToastKind::Error, error, cx),
            Ok(Err(problem)) => {
                let key = match problem {
                    Problem::TooLarge => "dialog.world.error.selected_image_is_too_large",
                    Problem::NotImage => "dialog.world.error.selected_file_is_not_an_image",
                };
                let message = t(key, cx).to_string();
                this.update(cx, |d, cx| {
                    d.detail = message.clone();
                    cx.notify();
                });
                toast(ToastKind::Error, message, cx);
            }
            Ok(Ok(bytes)) => open_crop(&this, bytes, window, cx),
        });
    })
    .detach();
}

fn open_crop(this: &Entity<WorldDialog>, bytes: Vec<u8>, window: &mut Window, cx: &mut App) {
    let Some(world) = this.read(cx).world.clone() else {
        return;
    };
    let on_confirm = {
        let this = this.clone();
        Rc::new(
            move |bytes: Vec<u8>, _: UploadOptions, done: Done, cx: &mut App| {
                upload(&this, world.clone(), bytes, done, cx)
            },
        )
    };
    crop_dialog::open(
        CropRequest {
            title: t("dialog.world.action.change_world_image", cx),
            bytes,
            aspect: 4. / 3.,
            note_field: None,
            crop_white_border_field: None,
            on_confirm,
            on_close: None,
        },
        window,
        cx,
    );
}

/// `confirmWorldImageUpload`: `actionStatus` is `image-upload` while it
/// runs; `done` closes the crop dialog.
fn upload(this: &Entity<WorldDialog>, world: Value, bytes: Vec<u8>, done: Done, cx: &mut App) {
    let text = |key: &str| {
        world
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let world_id = text("id");
    if world_id.is_empty() {
        done(cx);
        return;
    }
    let name = {
        let name = text("name");
        if name.is_empty() {
            world_id.clone()
        } else {
            name
        }
    };
    let image_url = {
        let url = text("imageUrl");
        if url.is_empty() {
            text("thumbnailImageUrl")
        } else {
            url
        }
    };
    let backend = this.read(cx).session.read(cx).backend.clone();
    let Some(backend) = backend else {
        done(cx);
        return;
    };
    // The crop dialog is open on top of an idle world dialog; the TS sets
    // the status without a guard too.
    this.update(cx, |d, cx| {
        d.action_status = "image-upload".into();
        cx.notify();
    });
    let weak = this.downgrade();
    let id = world_id.clone();
    cx.spawn(async move |cx| {
        let result: Result<Value, String> = backend
            .call_async(move |h| async move {
                let encoded = base64(&bytes);
                drop(bytes);
                let resized = h
                    .media()
                    .resize_image_to_fit_limits(&encoded)
                    .map_err(|e| e.to_string())?;
                drop(encoded);
                let upload = h.media().upload_legacy_entity_image(
                    LegacyEntityImageUploadInput {
                        entity_id: id,
                        image_url,
                        base64_file: resized,
                        file_size_in_bytes: None,
                    },
                    LegacyEntityImageKind::World,
                    "app__vrchat_media_world_image_upload_legacy",
                );
                let response = tokio::time::timeout(UPLOAD_TIMEOUT, upload)
                    .await
                    .map_err(|_| "Upload timed out".to_string())?
                    .map_err(|e| e.to_string())?;
                Ok(serde_json::from_str::<Value>(&response.data).unwrap_or(Value::Null))
            })
            .await
            .unwrap_or_else(|| Err("runtime stopped".into()));
        cx.update(|cx| {
            if let Some(this) = weak.upgrade() {
                this.update(cx, |d, cx| {
                    d.action_status = "idle".into();
                    // Only the world still on show is updated.
                    let current = d.world_id() == world_id;
                    match result {
                        Ok(payload) => {
                            if current {
                                if let Some(Value::Object(mut object)) =
                                    payload.get("world").cloned()
                                {
                                    vrcx_0_core::entity_profile::shape_world_profile(&mut object);
                                    d.world = Some(Value::Object(object));
                                }
                                d.detail = t_with(
                                    "dialog.world.dynamic.world_image_updated_for_value",
                                    &[("value", name)],
                                    cx,
                                )
                                .to_string();
                            }
                            toast(
                                ToastKind::Success,
                                t("dialog.world.success.world_image_updated", cx),
                                cx,
                            );
                        }
                        Err(error) => {
                            let message = actions::error_text(
                                &error,
                                "dialog.world.toast.failed_to_upload_world_image",
                                cx,
                            );
                            d.detail = message.clone();
                            toast(ToastKind::Error, message, cx);
                        }
                    }
                    cx.notify();
                });
            }
            done(cx);
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    #[test]
    fn managed_features_start_as_positive_controls() {
        let draft = create_tags_draft(
            &strings(&[
                "feature_avatar_scaling_disabled",
                "feature_focus_view_disabled",
                "feature_third_person_view_disabled",
            ]),
            &[],
        );
        assert!(!draft.avatar_scaling_enabled);
        assert!(!draft.focus_view_enabled);
        assert!(!draft.third_person_enabled);
        assert!(draft.prop_movement_enabled);
        assert_eq!(draft.features, [true; 6]);
    }

    #[test]
    fn the_positive_controls_turn_back_into_disabled_tags() {
        let mut draft = create_tags_draft(&[], &[]);
        draft.avatar_scaling_enabled = false;
        draft.focus_view_enabled = false;
        draft.third_person_enabled = false;
        draft.features[0] = false;
        let tags = build_world_tags(&draft, &[]);
        for tag in [
            "feature_avatar_scaling_disabled",
            "feature_focus_view_disabled",
            "feature_third_person_view_disabled",
            "feature_emoji_disabled",
        ] {
            assert!(tags.iter().any(|t| t == tag), "{tag}");
        }
    }

    #[test]
    fn only_player_movement_is_removed_from_the_disabled_abilities() {
        assert_eq!(
            build_disabled_prop_abilities(true, &strings(&["future_ability", "player_movement"])),
            strings(&["future_ability"])
        );
        assert_eq!(
            build_disabled_prop_abilities(false, &strings(&["future_ability"])),
            strings(&["future_ability", "player_movement"])
        );
        assert_eq!(
            build_disabled_prop_abilities(false, &strings(&["player_movement"])),
            strings(&["player_movement"])
        );
    }

    #[test]
    fn content_tags_and_the_raw_field_stay_in_sync() {
        let base = strings(&["content_horror", "content_custom", "system_approved"]);
        let draft = create_tags_draft(&base, &[]);
        assert_eq!(draft.content_tags, "horror,custom");
        // Typed: `violence,content_custom`.
        assert_eq!(
            content_tags_from_csv("violence,content_custom", &base),
            strings(&["content_violence", "content_custom"])
        );
        // Horror toggled on again appends it.
        let mut selected = content_tags_from_csv("violence,content_custom", &base);
        selected.push("content_horror".into());
        assert_eq!(content_tags_csv(&selected), "violence,custom,horror");
        let mut draft = draft;
        draft.content_tags = "violence,content_custom,horror".into();
        let tags = build_world_tags(&draft, &base);
        for tag in [
            "content_violence",
            "content_custom",
            "content_horror",
            "system_approved",
        ] {
            assert!(tags.iter().any(|t| t == tag), "{tag}");
        }
    }

    #[test]
    fn existing_custom_content_tags_keep_their_spelling() {
        let base = strings(&[
            "content_Custom",
            "content_content_custom",
            "content_Foo",
            "content_foo",
            "system_approved",
        ]);
        let mut draft = create_tags_draft(&base, &[]);
        assert_eq!(draft.content_tags, "Custom,content_custom,Foo,foo");
        draft.content_tags.push_str(",horror");
        let tags = build_world_tags(&draft, &base);
        let content: Vec<&String> = tags.iter().filter(|t| t.starts_with("content_")).collect();
        assert_eq!(
            content,
            vec![
                "content_Custom",
                "content_content_custom",
                "content_Foo",
                "content_foo",
                "content_horror"
            ]
        );
        assert!(tags.iter().any(|t| t == "system_approved"));
    }

    #[test]
    fn author_tags_round_trip_and_unmanaged_tags_stay() {
        let base = strings(&["author_tag_a", "system_x", "debug_allowed"]);
        let mut draft = create_tags_draft(&base, &[]);
        assert_eq!(draft.author_tags, "a");
        assert!(draft.debug_allowed);
        draft.author_tags = "b, c".into();
        draft.debug_allowed = false;
        assert_eq!(
            build_world_tags(&draft, &base),
            strings(&["system_x", "author_tag_b", "author_tag_c"])
        );
    }

    #[test]
    fn youtube_previews_take_ids_and_extract_them_from_urls() {
        assert_eq!(
            process_youtube_preview(" dQw4w9WgXcQ "),
            Some("dQw4w9WgXcQ".into())
        );
        assert_eq!(
            process_youtube_preview("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=3"),
            Some("dQw4w9WgXcQ".into())
        );
        assert_eq!(
            process_youtube_preview("https://youtu.be/dQw4w9WgXcQ"),
            Some("dQw4w9WgXcQ".into())
        );
        // A URL with no id in it stays as typed.
        assert_eq!(
            process_youtube_preview("https://example.com/video"),
            Some("https://example.com/video".into())
        );
        // Long and not a URL.
        assert_eq!(process_youtube_preview("not a valid url at all"), None);
        assert_eq!(process_youtube_preview(""), Some(String::new()));
    }

    #[test]
    fn details_send_only_what_changed() {
        let world = json!({
            "name": "W", "description": "D", "capacity": 32,
            "recommendedCapacity": 16, "previewYoutubeId": ""
        });
        let mut draft = details_draft(&world);
        assert_eq!(draft.capacity, "32");
        assert!(details_patch(&world, &draft).unwrap().is_empty());
        draft.name = "World".into();
        draft.capacity = "40".into();
        let patch = details_patch(&world, &draft).unwrap();
        assert_eq!(patch.len(), 2);
        assert_eq!(patch["name"], "World");
        assert_eq!(patch["capacity"], 40);
    }

    #[test]
    fn details_reject_a_capacity_below_one() {
        let world = json!({ "name": "W", "capacity": 32 });
        let mut draft = details_draft(&world);
        draft.capacity = "0".into();
        assert_eq!(
            details_patch(&world, &draft),
            Err(DetailsError::NotPositive("dialog.world.info.capacity"))
        );
        draft.capacity = "32".into();
        draft.recommended_capacity = "x".into();
        assert_eq!(
            details_patch(&world, &draft),
            Err(DetailsError::NotPositive(
                "dialog.world.label.recommended_capacity"
            ))
        );
        draft.recommended_capacity = String::new();
        draft.preview_youtube_id = "not a valid url at all".into();
        assert_eq!(details_patch(&world, &draft), Err(DetailsError::BadPreview));
    }

    #[test]
    fn parse_int_reads_the_leading_integer() {
        assert_eq!(parse_int("12abc"), Some(12));
        assert_eq!(parse_int(" 7"), Some(7));
        assert_eq!(parse_int("-3"), Some(-3));
        assert_eq!(parse_int("abc"), None);
        assert_eq!(parse_int(""), None);
    }
}
