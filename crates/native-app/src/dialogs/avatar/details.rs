//! `AvatarDetailsDialog.tsx` (with `avatarDetailsModel.ts`): edit an
//! owned avatar's name, description, styles and author tags.
//!
//! Nothing is saved until Save is clicked, and only the fields that
//! changed are sent (`saveAvatar`).

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, Pixels, SharedString, Size, Window};
use gpui_component::input::{InputState, TextareaState};
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap};
use vrcx_0_native_kit::components::{Button, ButtonVariant};
use vrcx_0_native_kit::forms::field_description;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, text_area, TextInput};
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css_size, px};

use super::Saved;
use crate::dialogs::host;
use crate::dialogs::settings_integration_ui::{field, footer, header};
use crate::entity::actions::toast;
use crate::entity::hover_card::AppSession;
use crate::session::Session;

const ID: &str = "avatar-details-dialog";
const AUTHOR_TAG_PREFIX: &str = "author_tag_";

/// `sm:max-w-[min(92vw,38rem)]`.
fn width(viewport: Size<Pixels>) -> f32 {
    (f32::from(viewport.width) * 0.92).min(608.)
}

// ---------------------------------------------------------- The model

/// `normalizeTagName`: trimmed, lower case, the prefix once.
pub fn normalize_tag_name(value: &str, prefix: &str) -> String {
    let lowered = value.trim().to_lowercase();
    let bare = lowered.strip_prefix(prefix).unwrap_or(&lowered);
    if bare.is_empty() {
        String::new()
    } else {
        format!("{prefix}{bare}")
    }
}

/// `authorTagsFromCsv`: unique canonical author tags, in first-seen order.
pub fn author_tags_from_csv(value: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    value
        .split(',')
        .map(|entry| normalize_tag_name(entry, AUTHOR_TAG_PREFIX))
        .filter(|tag| !tag.is_empty() && seen.insert(tag.clone()))
        .collect()
}

/// `authorTagsCsv`: the author tags without their prefix, comma joined.
pub fn author_tags_csv(tags: &[String]) -> String {
    tags.iter()
        .filter_map(|tag| tag.strip_prefix(AUTHOR_TAG_PREFIX))
        .collect::<Vec<_>>()
        .join(",")
}

/// `tagsKey`: a stable key for the dirty check.
pub fn tags_key(tags: &[String]) -> String {
    let mut sorted = tags.to_vec();
    sorted.sort();
    sorted.join("\n")
}

/// `styleName`: `styleName`, else `name`, else `id`.
pub fn style_name(style: &Value) -> String {
    ["styleName", "name", "id"]
        .into_iter()
        .map(|key| {
            style
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string()
        })
        .find(|v| !v.is_empty())
        .unwrap_or_default()
}

/// `normalizeString`: a trimmed string, else empty.
fn normalized(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn string_tags(avatar: &Value) -> Vec<String> {
    avatar
        .get("tags")
        .and_then(Value::as_array)
        .map(|tags| {
            tags.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The values the form starts from (`initial*`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Initial {
    pub id: String,
    pub name: String,
    pub description: String,
    pub primary: String,
    pub secondary: String,
    pub tags: Vec<String>,
}

impl Initial {
    pub fn from_avatar(avatar: &Value) -> Self {
        let raw = |key: &str| {
            avatar
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        Self {
            id: normalized(avatar.get("id")),
            name: raw("name"),
            description: raw("description"),
            primary: normalized(avatar.get("styles").and_then(|s| s.get("primary"))),
            secondary: normalized(avatar.get("styles").and_then(|s| s.get("secondary"))),
            tags: string_tags(avatar),
        }
    }
}

/// What the form holds when Save is clicked.
pub struct Edited<'a> {
    pub name: &'a str,
    pub description: &'a str,
    pub primary: &'a str,
    pub secondary: &'a str,
    pub author_tags: &'a str,
    /// The style names and their ids (`stylesByName`).
    pub styles_by_name: &'a HashMap<String, String>,
}

/// `save`'s request: only what changed, or `None` when nothing did (the
/// dialog just closes).
pub fn changes(initial: &Initial, edited: &Edited) -> Option<Map<String, Value>> {
    let mut params = Map::new();
    let next_author_tags = author_tags_from_csv(edited.author_tags);
    let initial_author_tags = author_tags_from_csv(&author_tags_csv(&initial.tags));
    let style_id = |name: &str| {
        if name.is_empty() {
            String::new()
        } else {
            edited
                .styles_by_name
                .get(name)
                .cloned()
                .unwrap_or_else(|| name.to_string())
        }
    };
    if edited.name != initial.name {
        params.insert("name".into(), json!(edited.name));
    }
    if edited.description != initial.description {
        params.insert("description".into(), json!(edited.description));
    }
    if edited.primary != initial.primary {
        params.insert("primaryStyle".into(), json!(style_id(edited.primary)));
    }
    if edited.secondary != initial.secondary {
        params.insert("secondaryStyle".into(), json!(style_id(edited.secondary)));
    }
    if tags_key(&initial_author_tags) != tags_key(&next_author_tags) {
        let mut tags: Vec<String> = initial
            .tags
            .iter()
            .filter(|tag| !tag.starts_with(AUTHOR_TAG_PREFIX))
            .cloned()
            .collect();
        tags.extend(next_author_tags);
        params.insert("tags".into(), json!(tags));
    }
    (!params.is_empty()).then_some(params)
}

/// `fallbackAvatar`: the avatar with the sent changes applied, for when
/// VRChat's answer has no profile.
pub fn fallback_avatar(avatar: &Value, params: &Map<String, Value>, edited: &Edited) -> Value {
    let mut next = avatar.as_object().cloned().unwrap_or_default();
    if params.contains_key("name") {
        next.insert("name".into(), json!(edited.name));
    }
    if params.contains_key("description") {
        next.insert("description".into(), json!(edited.description));
    }
    if let Some(tags) = params.get("tags") {
        next.insert("tags".into(), tags.clone());
    }
    let (primary, secondary) = (
        params.contains_key("primaryStyle"),
        params.contains_key("secondaryStyle"),
    );
    if primary || secondary {
        let mut styles = avatar
            .get("styles")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        if primary {
            styles.insert("primary".into(), json!(edited.primary));
        }
        if secondary {
            styles.insert("secondary".into(), json!(edited.secondary));
        }
        next.insert("styles".into(), Value::Object(styles));
    }
    Value::Object(next)
}

// ------------------------------------------------------------- The view

#[derive(Clone, Copy, PartialEq)]
enum Styles {
    Running,
    Ready,
    Error,
}

struct DetailsDialog {
    session: Entity<Session>,
    avatar: Value,
    initial: Initial,
    name: Entity<InputState>,
    description: Entity<TextareaState>,
    author_tags: Entity<TextareaState>,
    primary: String,
    secondary: String,
    styles: Vec<Value>,
    styles_status: Styles,
    saving: bool,
    on_saved: Saved,
}

/// Opens the editor for `avatar` (`AvatarDetailsDialog`); `on_saved` gets
/// the avatar after it is saved (`onSavedCurrentAvatar`).
pub fn open(avatar: Value, on_saved: Saved, window: &mut Window, cx: &mut App) {
    let initial = Initial::from_avatar(&avatar);
    if initial.id.is_empty() {
        return;
    }
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    let name = input_state("", &initial.name, window, cx);
    let description = textarea(&initial.description, "", 4, window, cx);
    let author_tags = textarea(
        &author_tags_csv(&initial.tags),
        "tag_one,tag_two",
        2,
        window,
        cx,
    );
    let dialog = cx.new(|_| DetailsDialog {
        session,
        avatar,
        primary: initial.primary.clone(),
        secondary: initial.secondary.clone(),
        initial,
        name,
        description,
        author_tags,
        styles: Vec::new(),
        styles_status: Styles::Running,
        saving: false,
        on_saved,
    });
    dialog.update(cx, |d, cx| d.load_styles(cx));
    let footer_dialog = dialog.clone();
    host::open(
        ID,
        dialog,
        host::DialogSpec::popover(width).footer(move |_, cx| footer_bar(&footer_dialog, cx)),
        window,
        cx,
    );
}

fn textarea(
    value: &str,
    placeholder: &str,
    rows: usize,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextareaState> {
    let (value, placeholder) = (value.to_string(), placeholder.to_string());
    cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
            .auto_grow(rows, rows)
    })
}

impl DetailsDialog {
    fn controls_disabled(&self) -> bool {
        self.saving || self.styles_status == Styles::Running
    }

    /// `avatarProfileRepository.getAvatarStyles`.
    fn load_styles(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.styles_status = Styles::Error;
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(|h| async move {
                    let response = h
                        .vrchat_remote()
                        .avatar_styles()
                        .await
                        .map_err(|e| e.to_string())?;
                    if !(200..300).contains(&response.status) {
                        return Err(error_message(&response.data));
                    }
                    let json: Value = serde_json::from_str(&response.data).unwrap_or(Value::Null);
                    Ok(json.as_array().cloned().unwrap_or_default())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |d, cx| {
                match result {
                    Ok(rows) => {
                        d.styles = rows;
                        d.styles_status = Styles::Ready;
                    }
                    Err(error) => {
                        d.styles.clear();
                        d.styles_status = Styles::Error;
                        let title = if error.trim().is_empty() {
                            t("dialog.avatar.toast.failed_to_load_avatar_styles", cx).to_string()
                        } else {
                            error
                        };
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `stylesByName`.
    fn styles_by_name(&self) -> HashMap<String, String> {
        self.styles
            .iter()
            .filter_map(|style| {
                let name = style_name(style);
                let id = normalized(style.get("id"));
                (!name.is_empty() && !id.is_empty()).then_some((name, id))
            })
            .collect()
    }

    /// `styleNames`: the avatar's own styles, then the loaded ones.
    fn style_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        let mut add = |name: String| {
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        };
        add(self.initial.primary.clone());
        add(self.initial.secondary.clone());
        for style in &self.styles {
            add(style_name(style));
        }
        names
    }

    /// `save`.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.styles_status == Styles::Running || self.initial.id.is_empty() {
            return;
        }
        let name = self.name.read(cx).value().to_string();
        let description = self.description.read(cx).value().to_string();
        let author_tags = self.author_tags.read(cx).value().to_string();
        let by_name = self.styles_by_name();
        let edited = Edited {
            name: &name,
            description: &description,
            primary: &self.primary,
            secondary: &self.secondary,
            author_tags: &author_tags,
            styles_by_name: &by_name,
        };
        let Some(params) = changes(&self.initial, &edited) else {
            host::close(ID, window, cx);
            return;
        };
        let fallback = fallback_avatar(&self.avatar, &params, &edited);
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.saving = true;
        host::set_busy(ID, true, cx);
        cx.notify();
        let (id, handle) = (self.initial.id.clone(), window.window_handle());
        let mut request = params;
        request.insert("id".into(), json!(id));
        cx.spawn(async move |this, cx| {
            let id_for_call = id.clone();
            let result = backend
                .call_async(move |h| async move {
                    let params = serde_json::from_value(Value::Object(request))
                        .map_err(|e| e.to_string())?;
                    let response = h
                        .avatars()
                        .save(id_for_call, params)
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok::<_, String>(
                        serde_json::from_str::<Value>(&response.data).unwrap_or(Value::Null),
                    )
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |d, cx| {
                    d.saving = false;
                    host::set_busy(ID, false, cx);
                    match result {
                        Ok(saved) => {
                            let avatar = if saved.is_object() { saved } else { fallback };
                            (d.on_saved)(avatar, cx);
                            let title = t("dialog.avatar.success.avatar_details_updated", cx);
                            toast(ToastKind::Success, title, cx);
                            host::close(ID, window, cx);
                        }
                        Err(error) => {
                            let title = if error.trim().is_empty() {
                                t("dialog.avatar.toast.failed_to_update_avatar_details", cx)
                                    .to_string()
                            } else {
                                error
                            };
                            toast(ToastKind::Error, title, cx);
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
}

/// A VRChat error body's message, else the body.
fn error_message(data: &str) -> String {
    serde_json::from_str::<Value>(data)
        .ok()
        .and_then(|v| {
            v.pointer("/error/message")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| data.to_string())
}

fn footer_bar(dialog: &Entity<DetailsDialog>, cx: &App) -> AnyElement {
    let d = dialog.read(cx);
    let (saving, disabled) = (d.saving, d.controls_disabled());
    let save = dialog.clone();
    footer(
        vec![
            Button::new("avatar-details-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Secondary)
                .disabled(saving)
                .on_click(|_, window, cx| host::close(ID, window, cx))
                .into_any_element(),
            Button::new("avatar-details-save", t("common.actions.save", cx))
                .loading(disabled)
                .disabled(disabled)
                .on_click(move |_, window, cx| {
                    save.update(cx, |d, cx| d.save(window, cx));
                })
                .into_any_element(),
        ],
        cx,
    )
}

impl Render for DetailsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let viewport = css_size(window.viewport_size());
        let two_columns = f32::from(viewport.width) >= 640.;
        let column = ((width(viewport) - 32. - 16.) / 2.).max(120.);
        let disabled = self.controls_disabled();
        let names = self.style_names();
        let none: SharedString = t("dialog.avatar.label.none", cx);
        let options: Vec<SharedString> = std::iter::once(none)
            .chain(names.iter().cloned().map(SharedString::from))
            .collect();
        let style_select = |id: &'static str, current: &str, set_primary: bool| {
            let selected = names
                .iter()
                .position(|n| n == current)
                .map(|i| i + 1)
                .unwrap_or(0);
            let (this, names) = (this.clone(), names.clone());
            let select = Select::new(
                id,
                options.clone(),
                selected,
                if two_columns { column } else { 200. },
            )
            .on_change(move |index, _, cx| {
                let value = if index == 0 {
                    String::new()
                } else {
                    names.get(index - 1).cloned().unwrap_or_default()
                };
                this.update(cx, |d, cx| {
                    if set_primary {
                        d.primary = value;
                    } else {
                        d.secondary = value;
                    }
                    cx.notify();
                });
            });
            div().when(disabled, |el| el.opacity(0.5)).child(
                // A disabled select takes no clicks.
                div().when(disabled, |el| el.occlude()).child(select),
            )
        };

        let styles_row = div()
            .flex()
            .gap(px(16.))
            .when(!two_columns, |el| el.flex_col())
            .child(div().flex_1().child(field(
                t("dialog.set_avatar_styles.primary_style", cx),
                None,
                style_select("avatar-details-primary", &self.primary.clone(), true),
                cx,
            )))
            .child(div().flex_1().child(field(
                t("dialog.set_avatar_styles.secondary_style", cx),
                None,
                style_select("avatar-details-secondary", &self.secondary.clone(), false),
                cx,
            )));
        let tags_description = (self.styles_status == Styles::Error)
            .then(|| t("dialog.avatar.error.style_list_unavailable", cx));

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t("dialog.avatar.actions.edit_details", cx),
                t(
                    "dialog.avatar.description.edit_avatar_details_description",
                    cx,
                ),
                cx,
            ))
            .child(field(
                t("dialog.avatar.info.name", cx),
                None,
                TextInput::new(&self.name).disabled(self.saving),
                cx,
            ))
            .child(field(
                t("dialog.avatar.info.description", cx),
                None,
                text_area(&self.description, window, cx),
                cx,
            ))
            .child(styles_row)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(field(
                        t("dialog.world.info.author_tags", cx),
                        None,
                        text_area(&self.author_tags, window, cx),
                        cx,
                    ))
                    .children(tags_description.map(|d| field_description(d, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    #[test]
    fn normalizes_tag_names_with_an_idempotent_prefix() {
        assert_eq!(
            normalize_tag_name("  Author_Tag_Name  ", "author_tag_"),
            "author_tag_name"
        );
        assert_eq!(
            normalize_tag_name("author_tag_name", "author_tag_"),
            "author_tag_name"
        );
        assert_eq!(normalize_tag_name("   ", "author_tag_"), "");
    }

    #[test]
    fn author_tag_csv_round_trips_through_canonical_tags() {
        let tags = author_tags_from_csv("A, b, author_tag_c, AUTHOR_TAG_A, , author_tag_b");
        assert_eq!(
            tags,
            strings(&["author_tag_a", "author_tag_b", "author_tag_c"])
        );
        assert_eq!(author_tags_csv(&tags), "a,b,c");
    }

    #[test]
    fn only_canonical_author_tags_reach_the_csv() {
        let tags = strings(&[
            "author_tag_a",
            "content_warning",
            "AUTHOR_TAG_B",
            "author_tag_c",
        ]);
        assert_eq!(author_tags_csv(&tags), "a,c");
    }

    #[test]
    fn the_dirty_key_is_stable_and_leaves_the_tags_alone() {
        let tags = strings(&["author_tag_b", "author_tag_a"]);
        assert_eq!(tags_key(&tags), "author_tag_a\nauthor_tag_b");
        assert_eq!(
            tags_key(&strings(&["author_tag_a", "author_tag_b"])),
            tags_key(&tags)
        );
        assert_eq!(tags, strings(&["author_tag_b", "author_tag_a"]));
    }

    #[test]
    fn style_labels_fall_back_from_style_name_to_name_to_id() {
        assert_eq!(
            style_name(&json!({"styleName": " Primary ", "name": "Name", "id": "style_1"})),
            "Primary"
        );
        assert_eq!(
            style_name(&json!({"styleName": "", "name": " Named ", "id": "style_1"})),
            "Named"
        );
        assert_eq!(
            style_name(&json!({"name": "", "id": " style_1 "})),
            "style_1"
        );
        assert_eq!(style_name(&Value::Null), "");
    }

    fn avatar() -> Value {
        json!({
            "id": "avtr_1",
            "name": "Fox",
            "description": "A fox",
            "styles": {"primary": "Cute", "secondary": ""},
            "tags": ["author_tag_fluffy", "content_horror"],
        })
    }

    fn edited<'a>(
        initial: &'a Initial,
        by_name: &'a HashMap<String, String>,
        patch: impl Fn(&mut Edited<'a>),
    ) -> Edited<'a> {
        let mut edited = Edited {
            name: &initial.name,
            description: &initial.description,
            primary: &initial.primary,
            secondary: &initial.secondary,
            author_tags: "fluffy",
            styles_by_name: by_name,
        };
        patch(&mut edited);
        edited
    }

    #[test]
    fn nothing_changed_sends_nothing() {
        let initial = Initial::from_avatar(&avatar());
        let by_name = HashMap::new();
        assert!(changes(&initial, &edited(&initial, &by_name, |_| {})).is_none());
    }

    #[test]
    fn only_the_changed_fields_are_sent() {
        let initial = Initial::from_avatar(&avatar());
        let by_name: HashMap<String, String> = [
            ("Cute".to_string(), "style_cute".to_string()),
            ("Dark".into(), "style_dark".into()),
        ]
        .into();
        let params = changes(
            &initial,
            &edited(&initial, &by_name, |e| {
                e.name = "Wolf";
                e.primary = "Dark";
                e.secondary = "Cute";
                e.author_tags = "Fluffy, Tail";
            }),
        )
        .unwrap();
        assert_eq!(params["name"], "Wolf");
        assert!(!params.contains_key("description"));
        assert_eq!(params["primaryStyle"], "style_dark");
        assert_eq!(params["secondaryStyle"], "style_cute");
        // The other tags stay; the author tags are replaced.
        assert_eq!(
            params["tags"],
            json!(["content_horror", "author_tag_fluffy", "author_tag_tail"])
        );
    }

    #[test]
    fn clearing_a_style_sends_an_empty_id_and_unknown_names_pass_through() {
        let initial = Initial::from_avatar(&avatar());
        let by_name = HashMap::new();
        let params = changes(
            &initial,
            &edited(&initial, &by_name, |e| {
                e.primary = "";
                e.secondary = "Custom";
            }),
        )
        .unwrap();
        assert_eq!(params["primaryStyle"], "");
        assert_eq!(params["secondaryStyle"], "Custom");
    }

    #[test]
    fn reordering_the_author_tags_is_not_a_change() {
        let mut value = avatar();
        value["tags"] = json!(["author_tag_a", "author_tag_b"]);
        let initial = Initial::from_avatar(&value);
        let by_name = HashMap::new();
        let edited = edited(&initial, &by_name, |e| e.author_tags = "b,a");
        assert!(changes(&initial, &edited).is_none());
    }

    #[test]
    fn the_fallback_avatar_carries_the_sent_changes() {
        let value = avatar();
        let initial = Initial::from_avatar(&value);
        let by_name = HashMap::new();
        let edited = edited(&initial, &by_name, |e| {
            e.name = "Wolf";
            e.secondary = "Cute";
        });
        let params = changes(&initial, &edited).unwrap();
        let next = fallback_avatar(&value, &params, &edited);
        assert_eq!(next["name"], "Wolf");
        assert_eq!(next["description"], "A fox");
        assert_eq!(next["styles"]["primary"], "Cute");
        assert_eq!(next["styles"]["secondary"], "Cute");
    }
}
