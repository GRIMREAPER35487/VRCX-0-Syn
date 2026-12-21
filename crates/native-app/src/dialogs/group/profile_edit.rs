//! `GroupProfileEditDialog` (with `groupProfileUpdateFromGroup` and
//! `ProfileLanguagesField` / `ProfileLinksField`): edit the group's name,
//! short code, description, rules, languages, links and who can join.
//!
//! Nothing is saved until Save is clicked; the whole profile goes out
//! (`appVrchatGroupUpdate`), as in the web.

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription,
    Window,
};
use gpui_component::input::{InputEvent, InputState, TextareaState};
use serde_json::Value;
use vrcx_0_contracts::vrchat_requests::{GroupProfileJoinState, GroupProfileUpdate};
use vrcx_0_native_kit::components::{
    separator, Button, ButtonSize, ButtonVariant, Checkbox, ToggleGroup,
};
use vrcx_0_native_kit::forms::label;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, text_area, TextInput};
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::scale::{css, css_size, px};
use vrcx_0_native_kit::theme::{text, theme};

use super::limits::{fetch_config, group_config_limits};
use super::{actions, strings, GroupDialog};
use crate::dialogs::host;
use crate::dialogs::settings_integration_ui::{field, footer, header};
use crate::dialogs::world::{language_items, multi_select};
use crate::session::Session;

const ID: &str = "group-profile-edit-dialog";

/// `GROUP_JOIN_STATES`.
const JOIN_STATES: [&str; 4] = ["open", "request", "invite", "closed"];

use crate::dialogs::chrome::width_xl as width;

// ---------------------------------------------------------- The model

/// `GroupProfileUpdate` as the form holds it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Draft {
    pub name: String,
    pub short_code: String,
    pub description: String,
    pub join_state: String,
    pub languages: Vec<String>,
    pub rules: String,
    pub links: Vec<String>,
    pub icon_id: Option<String>,
    pub banner_id: Option<String>,
    pub allow_group_join_prompt: bool,
}

fn text_of(group: &Value, key: &str) -> String {
    group
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// `normalizeProfileLanguageKeys(values, limit)`: distinct keys without the
/// `language_` prefix, `limit` at most.
fn language_keys(values: &[String], limit: usize) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for value in values {
        let lower = value.trim().to_lowercase();
        let key = lower.strip_prefix("language_").unwrap_or(&lower);
        if key.is_empty() || keys.iter().any(|k| k == key) {
            continue;
        }
        keys.push(key.to_string());
        if keys.len() >= limit {
            break;
        }
    }
    keys
}

/// `groupProfileUpdateFromGroup`: `None` when the group's join state is
/// not one the editor knows.
pub(super) fn draft_from_group(group: &Value) -> Option<Draft> {
    let join_state = text_of(group, "joinState");
    if !JOIN_STATES.contains(&join_state.as_str()) {
        return None;
    }
    let non_empty = |key: &str| Some(text_of(group, key)).filter(|v| !v.is_empty());
    Some(Draft {
        name: text_of(group, "name"),
        short_code: text_of(group, "shortCode"),
        description: text_of(group, "description"),
        join_state,
        languages: strings(Some(group), "languages"),
        rules: text_of(group, "rules"),
        links: strings(Some(group), "links"),
        icon_id: non_empty("iconId"),
        banner_id: non_empty("bannerId"),
        allow_group_join_prompt: group.get("allowGroupJoinPrompt") == Some(&Value::Bool(true)),
    })
}

/// `draft.name.trim().length >= 3` (UTF-16 units, as `String.length`).
pub(super) fn name_valid(name: &str) -> bool {
    name.trim().encode_utf16().count() >= 3
}

/// `/^[A-Z0-9]{3,6}$/`.
pub(super) fn short_code_valid(code: &str) -> bool {
    (3..=6).contains(&code.len())
        && code
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// The short code input's `onChange` and `maxLength={6}`: upper case,
/// letters and digits only, six at most.
pub(super) fn sanitize_short_code(value: &str) -> String {
    value
        .to_uppercase()
        .chars()
        .filter(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        .take(6)
        .collect()
}

/// The join state's value (`GroupProfileJoinState`).
fn join_state(value: &str) -> GroupProfileJoinState {
    match value {
        "request" => GroupProfileJoinState::Request,
        "invite" => GroupProfileJoinState::Invite,
        "closed" => GroupProfileJoinState::Closed,
        _ => GroupProfileJoinState::Open,
    }
}

/// The request Save sends: the text trimmed, the links trimmed and the
/// empty ones dropped.
pub(super) fn to_update(draft: &Draft) -> GroupProfileUpdate {
    GroupProfileUpdate {
        name: draft.name.trim().to_string(),
        short_code: draft.short_code.clone(),
        description: draft.description.trim().to_string(),
        join_state: join_state(&draft.join_state),
        languages: draft.languages.clone(),
        rules: draft.rules.trim().to_string(),
        links: draft
            .links
            .iter()
            .map(|link| link.trim().to_string())
            .filter(|link| !link.is_empty())
            .collect(),
        icon_id: draft.icon_id.clone(),
        banner_id: draft.banner_id.clone(),
        allow_group_join_prompt: draft.allow_group_join_prompt,
    }
}

/// `groupProfileUpdateFromGroup(group)` as the request the media panel
/// sends with one file changed.
pub(super) fn media_update(
    group: &Value,
    banner: bool,
    file_id: &str,
) -> Option<GroupProfileUpdate> {
    let mut draft = draft_from_group(group)?;
    if banner {
        draft.banner_id = Some(file_id.to_string());
    } else {
        draft.icon_id = Some(file_id.to_string());
    }
    // The media panel sends the profile as the group holds it, untrimmed.
    Some(GroupProfileUpdate {
        name: draft.name,
        short_code: draft.short_code,
        description: draft.description,
        join_state: join_state(&draft.join_state),
        languages: draft.languages,
        rules: draft.rules,
        links: draft.links,
        icon_id: draft.icon_id,
        banner_id: draft.banner_id,
        allow_group_join_prompt: draft.allow_group_join_prompt,
    })
}

// ------------------------------------------------------------- The view

struct ProfileDialog {
    group: Entity<GroupDialog>,
    title: String,
    discriminator: String,
    name: Entity<InputState>,
    short_code: Entity<InputState>,
    description: Entity<TextareaState>,
    rules: Entity<TextareaState>,
    languages: Vec<String>,
    /// `useVrchatConfigStore`'s config, once loaded.
    config: Option<Value>,
    links: Vec<Entity<InputState>>,
    join_state: String,
    allow_prompt: bool,
    icon_id: Option<String>,
    banner_id: Option<String>,
    saving: bool,
    _subs: Vec<Subscription>,
}

/// `onEditProfile`: opens the editor for the group on show.
pub(super) fn open(this: &Entity<GroupDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    if !d.view(cx).can_edit_profile {
        return;
    }
    let Some(group) = d.group.clone() else {
        return;
    };
    let Some(draft) = draft_from_group(&group) else {
        return;
    };
    let session: Entity<Session> = d.session.clone();
    let title = text_of(&group, "name");
    let discriminator = text_of(&group, "discriminator");
    let name = input_state("", &draft.name, window, cx);
    let short_code = input_state("", &draft.short_code, window, cx);
    let description = textarea(&draft.description, window, cx);
    let rules = textarea(&draft.rules, window, cx);
    let rows = if draft.links.is_empty() {
        vec![String::new()]
    } else {
        draft.links.clone()
    };
    let links: Vec<Entity<InputState>> = rows
        .iter()
        .enumerate()
        .map(|(i, link)| input_state(&format!("https://example.com/{}", i + 1), link, window, cx))
        .collect();
    let dialog = cx.new(|cx| {
        let mut subs = vec![
            cx.observe(&name, |_, _, cx| cx.notify()),
            // `onChange`: upper case, letters and digits only.
            cx.subscribe_in(
                &short_code,
                window,
                |_, state, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::Change) {
                        let raw = state.read(cx).value().to_string();
                        let clean = sanitize_short_code(&raw);
                        if clean != raw {
                            state.update(cx, |s, cx| s.set_value(clean, window, cx));
                        }
                        cx.notify();
                    }
                },
            ),
        ];
        subs.extend(
            links
                .iter()
                .map(|link| cx.observe(link, |_, _, cx| cx.notify())),
        );
        ProfileDialog {
            group: this.clone(),
            title,
            discriminator,
            name,
            short_code,
            description,
            rules,
            languages: draft.languages,
            config: None,
            links,
            join_state: draft.join_state,
            allow_prompt: draft.allow_group_join_prompt,
            icon_id: draft.icon_id,
            banner_id: draft.banner_id,
            saving: false,
            _subs: subs,
        }
    });
    dialog.update(cx, |d, cx| d.load_config(session, cx));
    let footer_dialog = dialog.clone();
    host::open(
        ID,
        dialog,
        host::DialogSpec::popover(width).footer(move |_, cx| {
            let d = footer_dialog.read(cx);
            let saving = d.saving;
            let valid = d.valid(cx);
            let save = footer_dialog.clone();
            footer(
                vec![
                    Button::new("group-profile-cancel", t("common.actions.cancel", cx))
                        .variant(ButtonVariant::Outline)
                        .disabled(saving)
                        .on_click(|_, window, cx| host::close(ID, window, cx))
                        .into_any_element(),
                    Button::new("group-profile-save", t("common.actions.save", cx))
                        .loading(saving)
                        .disabled(saving || !valid)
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

fn textarea(value: &str, window: &mut Window, cx: &mut App) -> Entity<TextareaState> {
    let value = value.to_string();
    cx.new(|cx| {
        TextareaState::new(window, cx)
            .default_value(value)
            .auto_grow(4, 8)
    })
}

impl ProfileDialog {
    /// The spoken language options (`useVrchatConfigStore`).
    fn load_config(&mut self, session: Entity<Session>, cx: &mut Context<Self>) {
        let Some(backend) = session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let config = backend.call_async(fetch_config).await.flatten();
            let _ = this.update(cx, |d, cx| {
                d.config = config;
                cx.notify();
            });
        })
        .detach();
    }

    fn short_code_value(&self, cx: &App) -> String {
        self.short_code.read(cx).value().to_string()
    }

    /// `nameValid && shortCodeValid`.
    fn valid(&self, cx: &App) -> bool {
        name_valid(self.name.read(cx).value().as_ref())
            && short_code_valid(&self.short_code_value(cx))
    }

    /// The form as a [`Draft`].
    fn draft(&self, cx: &App) -> Draft {
        Draft {
            name: self.name.read(cx).value().to_string(),
            short_code: self.short_code_value(cx),
            description: self.description.read(cx).value().to_string(),
            join_state: self.join_state.clone(),
            languages: self.languages.clone(),
            rules: self.rules.read(cx).value().to_string(),
            links: self
                .links
                .iter()
                .map(|link| link.read(cx).value().chars().take(1000).collect())
                .collect(),
            icon_id: self.icon_id.clone(),
            banner_id: self.banner_id.clone(),
            allow_group_join_prompt: self.allow_prompt,
        }
    }

    /// `onSave`: `onUpdateProfile(params)`, closing when it went through.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || !self.valid(cx) {
            return;
        }
        let params = to_update(&self.draft(cx));
        self.saving = true;
        host::set_busy(ID, true, cx);
        cx.notify();
        let this = cx.entity();
        let handle = window.window_handle();
        actions::update_profile(
            &self.group,
            params,
            move |saved, cx| {
                this.update(cx, |d, cx| {
                    d.saving = false;
                    cx.notify();
                });
                host::set_busy(ID, false, cx);
                if saved {
                    let _ = handle.update(cx, |_, window, cx| host::close(ID, window, cx));
                }
            },
            cx,
        );
    }

    /// `ProfileLinksField`'s `onChange` for an added row.
    fn add_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.links.len() >= group_config_limits(self.config.as_ref()).links {
            return;
        }
        let state = input_state(
            &format!("https://example.com/{}", self.links.len() + 1),
            "",
            window,
            cx,
        );
        self._subs.push(cx.observe(&state, |_, _, cx| cx.notify()));
        self.links.push(state);
        cx.notify();
    }

    /// The remove button: the last row is emptied, not removed.
    fn remove_link(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.links.len() <= 1 || index >= self.links.len() {
            return;
        }
        self.links.remove(index);
        cx.notify();
    }
}

impl Render for ProfileDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let saving = self.saving;
        let dialog_width = width(css_size(window.viewport_size()));
        let inner = dialog_width - 32.;
        let wide = css(window.viewport_size().width) >= 640.;
        let name_ok = name_valid(self.name.read(cx).value().as_ref());
        let code_ok = short_code_valid(&self.short_code_value(cx));

        // `sm:grid-cols-[minmax(0,1fr)_9rem]` gap-4.
        let discriminator = (!self.discriminator.is_empty()).then(|| {
            div()
                .font_family(vrcx_0_native_kit::extras::MONO)
                .text_size(px(text::SM))
                .text_color(p.get("muted-foreground"))
                .child(format!(".{}", self.discriminator))
        });
        let name_field = field(
            t("dialog.group.info.name", cx),
            None,
            TextInput::new(&self.name)
                .disabled(saving)
                .invalid(!name_ok),
            cx,
        );
        let mut code_input = TextInput::new(&self.short_code)
            .disabled(saving)
            .invalid(!code_ok);
        if let Some(suffix) = discriminator {
            code_input = code_input.suffix(suffix);
        }
        let code_field = field(t("dialog.group.edit.short_code", cx), None, code_input, cx);
        let top = div()
            .flex()
            .gap(px(16.))
            .when(!wide, |el| el.flex_col())
            .child(div().flex_1().min_w_0().child(name_field))
            .child(if wide {
                div().w(px(144.)).flex_none().child(code_field)
            } else {
                div().child(code_field)
            });
        // `FieldDescription className="-mt-2 text-xs"`.
        let hint = div()
            .mt(px(-8.))
            .text_size(px(text::XS))
            .line_height(px(18.))
            .text_color(p.get("muted-foreground"))
            .child(t("dialog.group.edit.short_code_hint", cx));

        let limits = group_config_limits(self.config.as_ref());
        let language_limit = limits.languages;
        let link_limit = limits.links;

        // `ProfileLanguagesField`.
        let language_options = language_items(self.config.as_ref(), &self.languages);
        let languages = multi_select(
            "group-profile-languages",
            t("dialog.user.label.languages", cx),
            t("dialog.user.action.select_language", cx),
            self.config.is_none().then(|| {
                t(
                    "dialog.user.label.vrchat_language_list_unavailable_using_local_language_codes",
                    cx,
                )
            }),
            language_options,
            self.languages.clone(),
            language_limit,
            saving,
            inner,
            {
                let this = this.clone();
                move |next, cx| {
                    this.update(cx, |d, cx| {
                        d.languages = language_keys(&next, language_limit);
                        cx.notify();
                    })
                }
            },
            cx,
        );

        // `ProfileLinksField`.
        let link_count = self.links.len();
        let link_rows: Vec<AnyElement> = self
            .links
            .iter()
            .enumerate()
            .map(|(index, state)| {
                let remove = {
                    let this = this.clone();
                    hint_tooltip(
                        ("group-profile-link-remove-tip", index),
                        Button::new(("group-profile-link-remove", index), "")
                            .size(ButtonSize::IconXs)
                            .variant(ButtonVariant::Ghost)
                            .icon("x")
                            .disabled(saving || link_count <= 1)
                            .on_click(move |_, _, cx| {
                                this.update(cx, |d, cx| d.remove_link(index, cx))
                            }),
                        t("dialog.group.edit.remove_link", cx),
                    )
                };
                TextInput::new(state)
                    .disabled(saving)
                    .suffix(remove)
                    .into_any_element()
            })
            .collect();
        let add_link = (link_count < link_limit).then(|| {
            let this = this.clone();
            Button::new(
                "group-profile-link-add",
                t("dialog.group.edit.add_link", cx),
            )
            .size(ButtonSize::Xs)
            .variant(ButtonVariant::Outline)
            .icon("plus")
            .disabled(saving)
            .on_click(move |_, window, cx| this.update(cx, |d, cx| d.add_link(window, cx)))
        });
        let links = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(label(t("dialog.group.info.links", cx), cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(text::XS))
                                    .text_color(p.get("muted-foreground"))
                                    .child(format!("{link_count}/{link_limit}")),
                            )
                            .children(add_link),
                    ),
            )
            .child(div().flex().flex_col().gap(px(8.)).children(link_rows));

        // `ToggleGroup variant="outline" size="sm"` over the join states.
        let join_labels: Vec<SharedString> = JOIN_STATES
            .iter()
            .map(|state| t(&format!("dialog.group.edit.join_state_{state}"), cx))
            .collect();
        let selected = JOIN_STATES.iter().position(|s| *s == self.join_state);
        let join = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(label(t("dialog.group.action.join_state", cx), cx))
            .child(
                div().flex().child(
                    ToggleGroup::new("group-profile-join-state", join_labels)
                        .separators()
                        .selected(selected)
                        .disabled_items([saving; 4])
                        .on_select({
                            let this = this.clone();
                            move |index, _, cx| {
                                if let Some(state) = JOIN_STATES.get(index) {
                                    this.update(cx, |d, cx| {
                                        d.join_state = state.to_string();
                                        cx.notify();
                                    });
                                }
                            }
                        }),
                ),
            );

        // The prompt checkbox: only while the group is open.
        let prompt_disabled = saving || self.join_state != "open";
        let prompt = {
            let toggle = {
                let this = this;
                move |_: &mut Window, cx: &mut App| {
                    this.update(cx, |d, cx| {
                        d.allow_prompt = !d.allow_prompt;
                        cx.notify();
                    })
                }
            };
            let on_box = toggle.clone();
            let checked = self.allow_prompt;
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .when(prompt_disabled, |el| el.opacity(0.5))
                .child(
                    Checkbox::new("group-profile-join-prompt", checked)
                        .disabled(prompt_disabled)
                        .on_change(move |_, window, cx| on_box(window, cx)),
                )
                .child(
                    div()
                        .id("group-profile-join-prompt-label")
                        .when(!prompt_disabled, |el| el.cursor_pointer())
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .on_click(move |_, window, cx| {
                            if !prompt_disabled {
                                toggle(window, cx)
                            }
                        })
                        .child(t("dialog.group.edit.allow_join_prompt", cx)),
                )
        };

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t("dialog.group.actions.edit_profile", cx),
                SharedString::from(self.title.clone()),
                cx,
            ))
            .child(top)
            .child(hint)
            .child(field(
                t("dialog.group.overview.description", cx),
                None,
                text_area(&self.description, window, cx),
                cx,
            ))
            .child(field(
                t("dialog.group.info.rules", cx),
                None,
                text_area(&self.rules, window, cx),
                cx,
            ))
            .child(div().my(px(-4.)).child(separator(cx)))
            .child(languages)
            .child(links)
            .child(div().my(px(-4.)).child(separator(cx)))
            .child(join)
            .child(prompt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn group() -> Value {
        json!({
            "name": "Group",
            "shortCode": "ABC",
            "description": "About",
            "joinState": "open",
            "languages": ["eng", "jpn", "kor", "fra"],
            "rules": "Be kind",
            "links": ["https://a", "https://b", "https://c", "https://d"],
            "iconId": "file_icon",
            "bannerId": "",
            "allowGroupJoinPrompt": true,
        })
    }

    #[test]
    fn the_draft_comes_from_the_group_with_whole_lists() {
        let draft = draft_from_group(&group()).unwrap();
        assert_eq!(draft.name, "Group");
        assert_eq!(draft.languages, vec!["eng", "jpn", "kor", "fra"]);
        assert_eq!(draft.links.len(), 4);
        assert_eq!(draft.icon_id.as_deref(), Some("file_icon"));
        assert_eq!(draft.banner_id, None);
        assert!(draft.allow_group_join_prompt);
    }

    #[test]
    fn language_keys_are_distinct_and_limited() {
        let values = ["Language_ENG", "eng", " jpn ", "", "kor"].map(String::from);
        assert_eq!(language_keys(&values, 2), ["eng", "jpn"]);
        assert_eq!(language_keys(&values, 5), ["eng", "jpn", "kor"]);
    }

    #[test]
    fn an_unknown_join_state_has_no_draft() {
        let mut value = group();
        value["joinState"] = json!("weird");
        assert!(draft_from_group(&value).is_none());
        value["joinState"] = json!("");
        assert!(draft_from_group(&value).is_none());
    }

    #[test]
    fn the_prompt_flag_needs_a_real_true() {
        let mut value = group();
        value["allowGroupJoinPrompt"] = json!("true");
        assert!(!draft_from_group(&value).unwrap().allow_group_join_prompt);
    }

    #[test]
    fn names_and_short_codes_are_checked() {
        assert!(name_valid("  abc "));
        assert!(!name_valid(" ab "));
        assert!(short_code_valid("ABC"));
        assert!(short_code_valid("AB12CD"));
        assert!(!short_code_valid("AB"));
        assert!(!short_code_valid("ABCDEFG"));
        assert!(!short_code_valid("abc"));
        assert!(!short_code_valid("AB-"));
    }

    #[test]
    fn the_short_code_input_upper_cases_and_filters() {
        assert_eq!(sanitize_short_code("ab-c 1x2yz"), "ABC1X2");
        assert_eq!(sanitize_short_code("!!"), "");
    }

    #[test]
    fn save_trims_and_drops_empty_links() {
        let mut draft = draft_from_group(&group()).unwrap();
        draft.name = "  New name ".into();
        draft.description = " d ".into();
        draft.rules = "\nr\n".into();
        draft.links = vec![" https://x ".into(), "  ".into(), String::new()];
        let update = to_update(&draft);
        assert_eq!(update.name, "New name");
        assert_eq!(update.description, "d");
        assert_eq!(update.rules, "r");
        assert_eq!(update.links, vec!["https://x"]);
        assert_eq!(update.join_state, GroupProfileJoinState::Open);
    }

    #[test]
    fn the_media_update_changes_one_file_and_nothing_else() {
        let update = media_update(&group(), true, "file_banner").unwrap();
        assert_eq!(update.banner_id.as_deref(), Some("file_banner"));
        assert_eq!(update.icon_id.as_deref(), Some("file_icon"));
        assert_eq!(update.name, "Group");
        let update = media_update(&group(), false, "file_new_icon").unwrap();
        assert_eq!(update.icon_id.as_deref(), Some("file_new_icon"));
        assert_eq!(update.banner_id, None);
    }
}
