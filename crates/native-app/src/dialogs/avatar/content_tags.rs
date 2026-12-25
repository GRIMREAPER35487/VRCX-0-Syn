//! `AvatarContentTagsDialog` (`AvatarOwnerEditDialogs.tsx`, with
//! `contentTags.ts`): set an avatar's content tags, on it or on several
//! of the user's avatars at once (`appAvatarContentTagsBatch`).
//!
//! Nothing is saved until Save is clicked.

use std::collections::HashSet;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, FontWeight, Pixels, Size, Window};
use gpui_component::input::TextareaState;
use serde_json::{json, Value};
use vrcx_0_native_kit::components::{icon, spinner, Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::forms::label;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::input::text_area;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::Saved;
use crate::dialogs::host;
use crate::dialogs::settings_integration_ui::{footer, header};
use crate::entity::actions::toast;
use crate::entity::hover_card::AppSession;
use crate::entity::user::image_url;
use crate::revisions::{self, Topic};
use crate::session::Session;

const ID: &str = "avatar-content-tags-dialog";
const FAILED: &str = "Failed to update avatar content tags.";

/// `CONTENT_TAG_OPTIONS`: the tag and its label key.
const OPTIONS: [(&str, &str); 5] = [
    ("content_horror", "dialog.world.tags.content_horror"),
    ("content_gore", "dialog.world.tags.content_gore"),
    ("content_violence", "dialog.world.tags.content_violence"),
    ("content_adult", "dialog.world.tags.content_adult"),
    ("content_sex", "dialog.world.tags.content_sex"),
];

/// `sm:max-w-[min(92vw,49rem)]`.
fn width(viewport: Size<Pixels>) -> f32 {
    (f32::from(viewport.width) * 0.92).min(784.)
}

// ---------------------------------------------------------- The model

/// `normalizeContentTag`.
fn normalize_content_tag(value: &str) -> String {
    let lowered = value.trim().to_lowercase();
    let bare = lowered.strip_prefix("content_").unwrap_or(&lowered);
    if bare.is_empty() {
        String::new()
    } else {
        format!("content_{bare}")
    }
}

/// `contentTagsFromCsv`: unique canonical content tags, in order.
pub fn content_tags_from_csv(value: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    value
        .split(',')
        .map(normalize_content_tag)
        .filter(|tag| !tag.is_empty() && seen.insert(tag.clone()))
        .collect()
}

/// `contentTagsCsv`: the content tags without their prefix.
pub fn content_tags_csv(tags: &[String]) -> String {
    tags.iter()
        .filter_map(|tag| tag.strip_prefix("content_"))
        .collect::<Vec<_>>()
        .join(",")
}

fn tags_of(avatar: &Value) -> Vec<String> {
    crate::entity::json::strings(Some(avatar), "tags")
}

fn id_of(avatar: &Value) -> &str {
    avatar.get("id").and_then(Value::as_str).unwrap_or("")
}

/// `mergeAvatars`: the current avatar first, then the user's, each id once.
pub fn merge_avatars(current: &Value, rows: &[Value]) -> Vec<Value> {
    let mut seen = HashSet::new();
    std::iter::once(current)
        .chain(rows)
        .filter(|row| {
            let id = id_of(row);
            !id.is_empty() && seen.insert(id.to_string())
        })
        .cloned()
        .collect()
}

/// How a batch's outcome is reported.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Success,
    /// A failure with nothing applied.
    Failed(String),
    /// Some avatars were changed and put back.
    RolledBack {
        message: String,
        rolled_back: u64,
    },
    /// Some were changed and some could not be put back.
    RollbackFailed {
        message: String,
        rolled_back: u64,
        rollback_failed: u64,
    },
}

/// `save`'s reading of `BatchMutationResult`.
pub fn outcome(result: &Value) -> Outcome {
    let number = |key: &str| result.get(key).and_then(Value::as_u64).unwrap_or(0);
    if number("failed") == 0 {
        return Outcome::Success;
    }
    let message = result
        .get("lastError")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
        .unwrap_or(FAILED)
        .to_string();
    let (applied, rolled_back, rollback_failed) = (
        number("appliedBeforeFailure"),
        number("rolledBack"),
        number("rollbackFailed"),
    );
    if applied > 0 && rollback_failed > 0 {
        Outcome::RollbackFailed {
            message,
            rolled_back,
            rollback_failed,
        }
    } else if applied > 0 {
        Outcome::RolledBack {
            message,
            rolled_back,
        }
    } else {
        Outcome::Failed(message)
    }
}

// ------------------------------------------------------------- The view

struct ContentTagsDialog {
    session: Entity<Session>,
    avatar: Value,
    own: Vec<Value>,
    selected: Vec<String>,
    tags: Entity<TextareaState>,
    loading: bool,
    saving: bool,
    on_saved: Saved,
}

/// Opens the editor for `avatar`; `on_saved` gets the current avatar as
/// the batch returned it (`onSavedCurrentAvatar`).
pub fn open(avatar: Value, on_saved: Saved, window: &mut Window, cx: &mut App) {
    let id = id_of(&avatar).to_string();
    if id.is_empty() {
        return;
    }
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    let csv = content_tags_csv(&tags_of(&avatar));
    let tags = cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder("horror,gore,violence,adult,sex")
            .default_value(csv)
            .auto_grow(2, 2)
    });
    let dialog = cx.new(|cx| {
        // The checkboxes read the raw text.
        cx.observe(&tags, |_, _, cx| cx.notify()).detach();
        ContentTagsDialog {
            session,
            own: vec![avatar.clone()],
            avatar,
            selected: vec![id],
            tags,
            loading: false,
            saving: false,
            on_saved,
        }
    });
    dialog.update(cx, |d, cx| d.load_own(cx));
    let footer_dialog = dialog.clone();
    host::open(
        ID,
        dialog,
        host::DialogSpec::popover(width).footer(move |_, cx| footer_bar(&footer_dialog, cx)),
        window,
        cx,
    );
}

impl ContentTagsDialog {
    /// `selectedTagsSet` as a list.
    fn selected_tags(&self, cx: &App) -> Vec<String> {
        content_tags_from_csv(self.tags.read(cx).value().as_ref())
    }

    /// `myAvatarRepository.getMyAvatars`.
    fn load_own(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.loading = true;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(|h| async move {
                    let input = serde_json::from_value(json!({
                        "currentAvatarId": "",
                        "previousAvatarSwapTime": 0.0,
                    }))
                    .map_err(|e| e.to_string())?;
                    h.avatars()
                        .my_avatars(input)
                        .await
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |d, cx| {
                d.loading = false;
                match result {
                    Ok(rows) => {
                        let rows: Vec<Value> = rows.into_iter().filter(Value::is_object).collect();
                        d.own = merge_avatars(&d.avatar, &rows);
                    }
                    Err(error) => {
                        d.own = vec![d.avatar.clone()];
                        let title = if error.trim().is_empty() {
                            t(
                                "dialog.avatar_owner_edit_dialogs.toast.failed_to_load_own_avatars",
                                cx,
                            )
                            .to_string()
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

    /// `toggleBuiltInTag`.
    fn toggle_tag(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut tags = self.selected_tags(cx);
        match tags.iter().position(|t| t == tag) {
            Some(index) => {
                tags.remove(index);
            }
            None => tags.push(tag.to_string()),
        }
        let csv = content_tags_csv(&tags);
        self.tags
            .update(cx, |state, cx| state.set_value(csv, window, cx));
        cx.notify();
    }

    /// `toggleAvatar`.
    fn toggle_avatar(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.selected.iter().position(|s| s == id) {
            Some(index) => {
                self.selected.remove(index);
            }
            None => self.selected.push(id.to_string()),
        }
        cx.notify();
    }

    /// `toggleAllAvatars`.
    fn toggle_all(&mut self, cx: &mut Context<Self>) {
        self.selected = if self.selected.len() == self.own.len() {
            Vec::new()
        } else {
            self.own
                .iter()
                .map(id_of)
                .filter(|id| !id.is_empty())
                .map(str::to_string)
                .collect()
        };
        cx.notify();
    }

    fn can_save(&self) -> bool {
        !self.saving && !self.loading && !self.selected.is_empty()
    }

    /// `save`.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_save() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let input = json!({
            "avatarIds": self.selected,
            "contentTags": self.selected_tags(cx),
        });
        let current = id_of(&self.avatar).to_string();
        self.saving = true;
        host::set_busy(ID, true, cx);
        cx.notify();
        let handle = window.window_handle();
        let on_saved = self.on_saved.clone();
        cx.spawn(async move |this, cx| {
            let result: Result<Value, String> = backend
                .call_async(move |h| async move {
                    let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                    let result = h
                        .run_avatar_content_tags_batch(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(result).map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = handle.update(cx, |_, window, cx| {
                host::set_busy(ID, false, cx);
                // Outside the editor's update: reported even if it is gone.
                let close = report(result, &current, &on_saved, cx);
                let alive = this
                    .update(cx, |d, cx| {
                        d.saving = false;
                        cx.notify();
                    })
                    .is_ok();
                if close && alive {
                    host::close(ID, window, cx);
                }
            });
        })
        .detach();
    }
}

/// Announces and toasts a batch's `result`; true when the editor is done.
fn report(result: Result<Value, String>, current: &str, on_saved: &Saved, cx: &mut App) -> bool {
    let result = match result {
        Ok(result) => result,
        Err(error) => {
            let title = if error.trim().is_empty() {
                FAILED.to_string()
            } else {
                error
            };
            toast(ToastKind::Error, title, cx);
            return false;
        }
    };
    // Some avatars stay changed.
    if matches!(
        outcome(&result),
        Outcome::Success | Outcome::RollbackFailed { .. }
    ) {
        revisions::bump(Topic::Avatars, cx);
    }
    let entity = result
        .get("items")
        .and_then(Value::as_array)
        .and_then(|items| items.iter().find(|i| id_of(i) == current))
        .and_then(|item| item.get("entity"))
        .filter(|entity| entity.is_object() && !id_of(entity).is_empty());
    if let Some(entity) = entity {
        on_saved(entity.clone(), cx);
    }
    let count = |key: &str| {
        result
            .get(key)
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .to_string()
    };
    match outcome(&result) {
        Outcome::Success => {
            let title = t("dialog.avatar.success.avatar_content_tags_updated", cx);
            toast(ToastKind::Success, title, cx);
            return true;
        }
        Outcome::Failed(message) => toast(ToastKind::Error, message, cx),
        Outcome::RolledBack { message, .. } => {
            let title = t_with(
                "dialog.avatar_owner_edit_dialogs.dynamic.value_rolled_back_value_avatar_s",
                &[("value", message), ("value2", count("rolledBack"))],
                cx,
            );
            toast(ToastKind::Error, title, cx);
        }
        Outcome::RollbackFailed { message, .. } => {
            let title = t_with(
                "dialog.avatar_owner_edit_dialogs.dynamic.value_rolled_back_value_avatar_s_but_value_rollback",
                &[
                    ("value", message),
                    ("value2", count("rolledBack")),
                    ("value3", count("rollbackFailed")),
                ],
                cx,
            );
            toast(ToastKind::Error, title, cx);
        }
    }
    false
}

fn footer_bar(dialog: &Entity<ContentTagsDialog>, cx: &App) -> AnyElement {
    let d = dialog.read(cx);
    let (saving, can_save) = (d.saving, d.can_save());
    let save = dialog.clone();
    footer(
        vec![
            Button::new("avatar-content-tags-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Secondary)
                .disabled(saving)
                .on_click(|_, window, cx| host::close(ID, window, cx))
                .into_any_element(),
            Button::new("avatar-content-tags-save", t("common.actions.save", cx))
                .disabled(!can_save)
                .on_click(move |_, window, cx| {
                    save.update(cx, |d, cx| d.save(window, cx));
                })
                .into_any_element(),
        ],
        cx,
    )
}

impl Render for ContentTagsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let selected_tags = self.selected_tags(cx);

        // The built-in tags: two columns from `sm`.
        let wide = css(window.viewport_size().width) >= 640.;
        let boxes: Vec<AnyElement> = OPTIONS
            .iter()
            .map(|(value, key)| {
                let checked = selected_tags.iter().any(|t| t == value);
                let toggle = {
                    let this = this.clone();
                    let value = value.to_string();
                    move |_: bool, window: &mut Window, cx: &mut App| {
                        this.update(cx, |d, cx| d.toggle_tag(&value, window, cx));
                    }
                };
                let on_label = toggle.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(wide, |el| el.w(relative_half()))
                    .child(
                        Checkbox::new(format!("avatar-content-tag-{value}"), checked)
                            .on_change(toggle),
                    )
                    .child(
                        div()
                            .id(format!("avatar-content-tag-label-{value}"))
                            .cursor_pointer()
                            .text_size(px(text::SM))
                            .font_weight(FontWeight::MEDIUM)
                            .on_click(move |_, window, cx| on_label(!checked, window, cx))
                            .child(t(key, cx)),
                    )
                    .into_any_element()
            })
            .collect();
        let built_in = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(label(
                t("dialog.avatar.label.built_in_content_tags", cx),
                cx,
            ))
            .child(div().flex().flex_wrap().gap_y(px(8.)).children(boxes));

        // `sr-only` label: the raw field.
        let raw = div()
            .child(text_area(&self.tags, window, cx))
            .into_any_element();

        let all = self.selected.len() == self.own.len();
        let select_all = {
            let this = this.clone();
            Button::new(
                "avatar-content-tags-all",
                if all { "Select None" } else { "Select All" },
            )
            .size(ButtonSize::Sm)
            .variant(ButtonVariant::Outline)
            .on_click(move |_, _, cx| this.update(cx, |d, cx| d.toggle_all(cx)))
        };
        let count_row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(select_all)
            .child(
                div()
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .child(format!("{} / {}", self.selected.len(), self.own.len())),
            )
            .when(self.loading, |el| {
                el.child(spinner("avatar-content-tags-loading", cx))
            });

        let endpoint = self.session.read(cx).endpoint.clone();
        let rows: Vec<AnyElement> = self
            .own
            .iter()
            .filter(|row| !id_of(row).is_empty())
            .map(|row| owner_row(row, &self.selected, &endpoint, &this, cx))
            .collect();
        let list = div()
            .id("avatar-content-tags-list")
            .flex()
            .flex_wrap()
            .items_start()
            .max_h(px(288.))
            .min_h(px(64.))
            .smooth_scroll_y(window, cx)
            .p(px(4.))
            .children(rows);

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t("dialog.avatar.actions.change_content_tags", cx),
                t(
                    "dialog.avatar.action.apply_content_tags_to_this_avatar_or_selected_owned_avatars",
                    cx,
                ),
                cx,
            ))
            .child(built_in)
            .child(raw)
            .child(count_row)
            .child(list)
    }
}

/// Half the row, for the two-column checkbox grid.
fn relative_half() -> gpui::DefiniteLength {
    gpui::relative(0.5)
}

/// `AvatarOwnerRow`: a `w-80` row, its thumbnail, name, release status
/// and content tags, and a checkbox.
fn owner_row(
    avatar: &Value,
    selected: &[String],
    endpoint: &str,
    this: &Entity<ContentTagsDialog>,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let id = id_of(avatar).to_string();
    let is_selected = selected.contains(&id);
    let thumb = ["thumbnailImageUrl", "imageUrl"]
        .into_iter()
        .map(|k| avatar.get(k).and_then(Value::as_str).unwrap_or(""))
        .find(|u| !u.is_empty())
        .map(|u| image_url(u, 128, endpoint));
    let name = {
        let name = avatar.get("name").and_then(Value::as_str).unwrap_or("");
        if name.is_empty() {
            id.clone()
        } else {
            name.to_string()
        }
    };
    let status = {
        let s = avatar
            .get("releaseStatus")
            .and_then(Value::as_str)
            .unwrap_or("");
        if s.is_empty() { "unknown" } else { s }.to_string()
    };
    let tag_text = {
        let csv = content_tags_csv(&tags_of(avatar));
        if csv.is_empty() {
            "\u{2014}".to_string()
        } else {
            csv
        }
    };
    let muted = p.get("muted-foreground");
    let avatar_image = match thumb {
        Some(url) => RemoteImage::new(url)
            .size_hint(36.)
            .rounded(18.)
            .fallback(icon("person-standing", 16., muted))
            .into_any_element(),
        None => icon("person-standing", 16., muted).into_any_element(),
    };
    let (toggle_this, toggle_id) = (this.clone(), id.clone());
    let checkbox_this = this.clone();
    let checkbox_id = id.clone();
    div()
        .flex()
        .items_center()
        .w(px(320.))
        .rounded(radius_md())
        .text_size(px(text::SM))
        .when(is_selected, |el| el.bg(p.alpha("muted", 40.)))
        .child(
            div()
                .id(format!("avatar-content-tags-row-{id}"))
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(10.))
                .p(px(6.))
                .rounded(radius_md())
                .cursor_pointer()
                .hover(|s| s.bg(gpui::transparent_black()))
                .on_click(move |_, _, cx| {
                    toggle_this.update(cx, |d, cx| d.toggle_avatar(&toggle_id, cx))
                })
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(36.))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(p.get("muted"))
                        .child(avatar_image),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .truncate()
                                .line_height(px(20.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(name),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(text::XS))
                                .text_color(muted)
                                .child(status),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(text::XS))
                                .text_color(muted)
                                .child(tag_text),
                        ),
                ),
        )
        .child(div().mx(px(8.)).child(
            Checkbox::new(format!("avatar-content-tags-check-{id}"), is_selected).on_change(
                move |_, _, cx| checkbox_this.update(cx, |d, cx| d.toggle_avatar(&checkbox_id, cx)),
            ),
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    #[test]
    fn csv_entries_become_unique_canonical_tags() {
        assert_eq!(
            content_tags_from_csv(" Horror, content_GORE, horror,, sex "),
            strings(&["content_horror", "content_gore", "content_sex"])
        );
        assert!(content_tags_from_csv("").is_empty());
    }

    #[test]
    fn the_csv_keeps_only_content_tags_without_their_prefix() {
        assert_eq!(
            content_tags_csv(&strings(&["content_horror", "author_tag_x", "content_sex"])),
            "horror,sex"
        );
    }

    #[test]
    fn the_current_avatar_leads_the_merged_list_once() {
        let current = json!({"id": "avtr_b", "name": "current"});
        let rows = vec![
            json!({"id": "avtr_a"}),
            json!({"id": "avtr_b", "name": "listed"}),
            json!({"name": "no id"}),
            json!({"id": "avtr_a"}),
        ];
        let merged = merge_avatars(&current, &rows);
        let ids: Vec<&str> = merged.iter().map(id_of).collect();
        assert_eq!(ids, vec!["avtr_b", "avtr_a"]);
        assert_eq!(merged[0]["name"], "current");
    }

    #[test]
    fn reads_the_batch_outcome() {
        assert_eq!(outcome(&json!({"failed": 0})), Outcome::Success);
        assert_eq!(
            outcome(&json!({"failed": 1, "lastError": "nope"})),
            Outcome::Failed("nope".into())
        );
        assert_eq!(
            outcome(&json!({"failed": 1})),
            Outcome::Failed(FAILED.into())
        );
        assert_eq!(
            outcome(
                &json!({"failed": 1, "lastError": "x", "appliedBeforeFailure": 2, "rolledBack": 2})
            ),
            Outcome::RolledBack {
                message: "x".into(),
                rolled_back: 2
            }
        );
        assert_eq!(
            outcome(&json!({
                "failed": 1, "lastError": "x", "appliedBeforeFailure": 3,
                "rolledBack": 1, "rollbackFailed": 2
            })),
            Outcome::RollbackFailed {
                message: "x".into(),
                rolled_back: 1,
                rollback_failed: 2
            }
        );
    }
}
