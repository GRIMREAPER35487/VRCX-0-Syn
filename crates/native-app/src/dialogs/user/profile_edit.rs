//! `UserDialogProfileEditPanel`'s details tab (`useUserDialogSelfActions`'
//! `saveSelfProfileDetails`): your own bio (512), bio links (1000 each, up
//! to `PROFILE_LIST_LIMIT` = 3) and pronouns (32). The bio and links go in
//! one `appVrchatCurrentUserProfileUpdate`, the pronouns in
//! `appVrchatCurrentUserUpdate`; only changed fields are sent.
//!
//! Not ported here: the spoken languages, the media (icon, banner),
//! profile decorations and background tabs, which need the gallery and
//! inventory pickers.

use gpui::{div, prelude::*, px, AnyElement, App, Context, Entity, SharedString, Window};
use gpui_component::input::{InputState, TextareaState};
use serde_json::{json, Value};
use vrcx_0_application::social::{
    VrchatCurrentUserProfileUpdateInput, VrchatCurrentUserUpdateInput,
};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::forms::{field, label};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, text_area, textarea_state, TextInput};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::theme::{radius_xl, text, theme};

use super::parts;
use crate::entity::actions::toast;
use crate::entity::AppSession;
use crate::session::Session;

const DIALOG_ID: &str = "user-profile-edit";
const DIALOG_WIDTH: f32 = 576.;
const BIO_MAX: usize = 512;
const PRONOUNS_MAX: usize = 32;
const LINK_MAX: usize = 1000;
/// `PROFILE_LIST_LIMIT`.
const LINK_LIMIT: usize = 3;

pub struct ProfileEditDialog {
    session: Entity<Session>,
    bio: Entity<TextareaState>,
    pronouns: Entity<InputState>,
    links: Vec<Entity<InputState>>,
    original: Details,
    saving: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct Details {
    bio: String,
    bio_links: Vec<String>,
    pronouns: String,
}

/// `normalizeBioLinks`: trimmed, capped, non-empty, at most three.
fn normalize_links<'a>(values: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    values
        .into_iter()
        .map(|v| v.trim().chars().take(LINK_MAX).collect::<String>())
        .filter(|v| !v.is_empty())
        .take(LINK_LIMIT)
        .collect()
}

/// `normalizeProfilePronouns`: a list is joined, a string is as is.
fn normalize_pronouns(value: Option<&Value>) -> String {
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

fn read_details(user: &Value) -> Details {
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
    }
}

impl ProfileEditDialog {
    fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let original = read_details(&session.read(cx).current_user);
        let bio = textarea_state(&t("dialog.bio.bio_placeholder", cx), window, cx);
        bio.update(cx, |s, cx| s.set_value(original.bio.clone(), window, cx));
        cx.observe(&bio, |_, _, cx| cx.notify()).detach();
        let pronouns = input_state(
            &t("dialog.pronouns.pronouns_placeholder", cx),
            &original.pronouns,
            window,
            cx,
        );
        cx.observe(&pronouns, |_, _, cx| cx.notify()).detach();
        let links = (0..LINK_LIMIT)
            .map(|i| {
                let value = original.bio_links.get(i).map(String::as_str).unwrap_or("");
                let state = input_state("", value, window, cx);
                cx.observe(&state, |_, _, cx| cx.notify()).detach();
                state
            })
            .collect();
        Self {
            session,
            bio,
            pronouns,
            links,
            original,
            saving: false,
        }
    }

    fn draft(&self, cx: &App) -> Details {
        let values: Vec<String> = self
            .links
            .iter()
            .map(|l| l.read(cx).value().to_string())
            .collect();
        Details {
            bio: self.bio.read(cx).value().chars().take(BIO_MAX).collect(),
            bio_links: normalize_links(values.iter().map(String::as_str)),
            pronouns: self
                .pronouns
                .read(cx)
                .value()
                .chars()
                .take(PRONOUNS_MAX)
                .collect(),
        }
    }

    /// `saveSelfProfileDetails`.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let draft = self.draft(cx);
        let mut profile_patch = serde_json::Map::new();
        let mut user_patch = serde_json::Map::new();
        if draft.bio != self.original.bio {
            profile_patch.insert("bio".into(), json!(draft.bio));
        }
        if draft.bio_links != self.original.bio_links {
            profile_patch.insert("bioLinks".into(), json!(draft.bio_links));
        }
        if draft.pronouns != self.original.pronouns {
            user_patch.insert("pronouns".into(), json!(draft.pronouns));
        }
        if profile_patch.is_empty() && user_patch.is_empty() {
            crate::dialogs::host::close(DIALOG_ID, window, cx);
            return;
        }
        self.saving = true;
        cx.notify();
        let backend = self.session.read(cx).backend.clone();
        let (profile, user) = (Value::Object(profile_patch), Value::Object(user_patch));
        let (has_profile, has_user) = (
            profile.as_object().is_some_and(|m| !m.is_empty()),
            user.as_object().is_some_and(|m| !m.is_empty()),
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = parts::call(backend, move |h| async move {
                if has_profile {
                    let input: VrchatCurrentUserProfileUpdateInput =
                        serde_json::from_value(json!({ "params": profile }))
                            .map_err(|e| e.to_string())?;
                    let response = h
                        .current_user_mutations()
                        .update_profile(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    parts::response_ok(response.status, &response.data)?;
                }
                if has_user {
                    let input: VrchatCurrentUserUpdateInput =
                        serde_json::from_value(json!({ "params": user }))
                            .map_err(|e| e.to_string())?;
                    let response = h
                        .current_user_mutations()
                        .update_user(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    parts::response_ok(response.status, &response.data)?;
                }
                Ok(())
            })
            .await;
            let _ = this.update_in(cx, |d, window, cx| {
                d.saving = false;
                match result {
                    Ok(()) => {
                        // `applyCurrentUserSnapshot`.
                        d.session.update(cx, |s, cx| {
                            if let Some(user) = s.current_user.as_object_mut() {
                                user.insert("bio".into(), json!(draft.bio));
                                user.insert("bioLinks".into(), json!(draft.bio_links));
                                user.insert("pronouns".into(), json!(draft.pronouns));
                            }
                            cx.notify();
                        });
                        toast(
                            ToastKind::Success,
                            t("dialog.user.success.profile_details_updated", cx),
                            cx,
                        );
                        crate::dialogs::host::close(DIALOG_ID, window, cx);
                    }
                    Err(error) => {
                        let title: SharedString = if error.trim().is_empty() {
                            t("dialog.user.toast.failed_to_update_profile_details", cx)
                        } else {
                            error.into()
                        };
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn counted(&self, key: &str, length: usize, max: usize, cx: &App) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(label(t(key, cx), cx))
            .child(
                div()
                    .text_size(px(text::XS))
                    .text_color(theme(cx).palette().get("muted-foreground"))
                    .child(SharedString::from(format!("{length}/{max}"))),
            )
            .into_any_element()
    }
}

impl Render for ProfileEditDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let draft = self.draft(cx);
        let saving = self.saving;
        let mut links = field().child(label(t("dialog.user.label.bio_links", cx), cx));
        for (i, state) in self.links.iter().enumerate() {
            links = links.child(
                div()
                    .id(SharedString::from(format!("user-profile-link-{i}")))
                    .child(TextInput::new(state).disabled(saving)),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .line_height(px(text::BASE))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(t("dialog.user.actions.edit_profile", cx)),
            )
            .child(
                field()
                    .child(self.counted(
                        "dialog.user.label.pronouns",
                        self.pronouns.read(cx).value().chars().count(),
                        PRONOUNS_MAX,
                        cx,
                    ))
                    .child(TextInput::new(&self.pronouns).disabled(saving)),
            )
            .child(links)
            .child(
                field()
                    .child(self.counted(
                        "dialog.user.label.bio",
                        draft.bio.chars().count(),
                        BIO_MAX,
                        cx,
                    ))
                    .child(text_area(&self.bio, window, cx)),
            )
            .text_color(p.get("foreground"))
    }
}

fn footer(state: &Entity<ProfileEditDialog>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let saving = state.read(cx).saving;
    let save = state.clone();
    div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
        .child(
            Button::new("user-profile-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .disabled(saving)
                .on_click(|_, window, cx| crate::dialogs::host::close(DIALOG_ID, window, cx)),
        )
        .child(
            Button::new("user-profile-save", t("dialog.user.action.update", cx))
                .size(ButtonSize::Sm)
                .loading(saving)
                .disabled(saving)
                .on_click(move |_, window, cx| save.update(cx, |d, cx| d.save(window, cx))),
        )
        .into_any_element()
}

/// `openSelfProfileEditor`: opens the details editor on your own profile.
pub fn open(window: &mut Window, cx: &mut App) {
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    if session.read(cx).current_user.get("id").is_none() {
        return;
    }
    let state = cx.new(|cx| ProfileEditDialog::new(session, window, cx));
    let footer_state = state.clone();
    crate::dialogs::host::open(
        DIALOG_ID,
        state,
        crate::dialogs::host::DialogSpec::popover(|viewport| {
            DIALOG_WIDTH.min(f32::from(viewport.width) - 32.)
        })
        .footer(move |_, cx| footer(&footer_state, cx)),
        window,
        cx,
    );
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
}
