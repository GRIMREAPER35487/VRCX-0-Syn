//! `CurrentUserSocialStatusDialog` (`UserSelfEditDialogs.tsx`, driven by
//! `useCurrentUserSocialStatusDialog` and `useSelfStatusPresets`): edit
//! your own status description (32 characters, with the recently used
//! ones and a clear button), pick the status, save and apply presets,
//! then Update.
//!
//! It opens on the app's dialog stack ([`super::host`]) as a popover
//! dialog. [`save_user`] is the `saveCurrentUserPatch` the side panel's
//! self header shares: one `appVrchatCurrentUserUpdate` call.

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, SharedString, Subscription, Task, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::{json, Value};
use vrcx_0_application::social::VrchatCurrentUserUpdateInput;
use vrcx_0_contracts::{resolve_config_key, ConfigWriteEntry};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuItem, Tipped};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_xl, text, theme, Palette};

use crate::entity::actions::toast;
use crate::entity::AppSession;
use crate::session::Session;

const DIALOG_ID: &str = "social-status";
const DIALOG_WIDTH: f32 = 576.;
/// The status description's length limit.
pub const DESCRIPTION_MAX: usize = 32;
/// `statusPresetsConfigKey` / `maxStatusPresets`.
const PRESETS_KEY: &str = "VRCX_statusPresets";
const MAX_PRESETS: usize = 10;

/// `selfStatusBaseOptions`: the status and its label key.
pub const STATUS_OPTIONS: [(&str, &str); 4] = [
    ("join me", "dialog.user.status.join_me"),
    ("active", "dialog.user.status.online"),
    ("ask me", "dialog.user.status.ask_me"),
    ("busy", "dialog.user.status.busy"),
];

/// `SocialStatusPreset`: a status and, when the preset has one, its
/// description.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preset {
    pub status: String,
    pub description: Option<String>,
}

/// `normalizeSelfStatusInput`: one of the five statuses, else nothing.
fn normalize_status(value: &str) -> &'static str {
    match value.trim().to_lowercase().as_str() {
        "active" => "active",
        "join me" => "join me",
        "ask me" => "ask me",
        "busy" => "busy",
        "offline" => "offline",
        _ => "",
    }
}

/// `normalizeSocialStatusPreset` over the stored array
/// (`configRepository.getArray`), at most [`MAX_PRESETS`].
pub fn parse_presets(raw: &str) -> Vec<Preset> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    items
        .iter()
        .take(MAX_PRESETS)
        .map(|item| Preset {
            status: normalize_status(item.get("status").and_then(Value::as_str).unwrap_or(""))
                .to_string(),
            description: item
                .get("statusDescription")
                .map(|d| d.as_str().unwrap_or("").to_string()),
        })
        .collect()
}

fn presets_json(presets: &[Preset]) -> String {
    Value::Array(
        presets
            .iter()
            .map(|p| match &p.description {
                Some(d) => json!({ "status": p.status, "statusDescription": d }),
                None => json!({ "status": p.status }),
            })
            .collect(),
    )
    .to_string()
}

/// Reads the stored presets (`useSelfStatusPresets`' effect).
pub fn load_presets(session: &Entity<Session>, cx: &mut App) -> Task<Vec<Preset>> {
    let backend = session.read(cx).backend.clone();
    cx.spawn(async move |_| {
        let Some(backend) = backend else {
            return Vec::new();
        };
        backend
            .call(|h| h.config_string(&resolve_config_key(PRESETS_KEY), "[]"))
            .await
            .map(|raw| parse_presets(&raw))
            .unwrap_or_default()
    })
}

/// `configRepository.setArray(statusPresetsConfigKey, presets)`.
fn store_presets(session: &Entity<Session>, presets: &[Preset], cx: &mut App) -> Task<bool> {
    let backend = session.read(cx).backend.clone();
    let value = presets_json(presets);
    cx.spawn(async move |_| {
        let Some(backend) = backend else {
            return false;
        };
        backend
            .call(move |h| {
                h.config_set_values(vec![ConfigWriteEntry {
                    key: resolve_config_key(PRESETS_KEY),
                    value,
                }])
                .is_ok()
            })
            .await
            .unwrap_or(false)
    })
}

/// `unwrapVrchatResponse`'s failure: a non-2xx status or an `error` in
/// the body, as its message.
fn response_error(status: i32, data: &str) -> Option<String> {
    let json = serde_json::from_str::<Value>(data).ok();
    let api_error = json
        .as_ref()
        .and_then(|j| j.get("error"))
        .filter(|e| e.is_object() || e.as_str().is_some_and(|s| !s.trim().is_empty()));
    if (200..300).contains(&status) && api_error.is_none() {
        return None;
    }
    Some(
        api_error
            .and_then(|e| {
                e.as_str()
                    .map(str::to_string)
                    .or_else(|| e.get("message").and_then(Value::as_str).map(str::to_string))
            })
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_default(),
    )
}

/// `saveCurrentUserPatch` (`useFriendsSidebarActions`): sends `patch`
/// (`status`, `statusDescription`) through `appVrchatCurrentUserUpdate`,
/// merges the returned user into the session's current user and toasts
/// `success_key` or `error_key`. Resolves to whether it saved.
pub fn save_user(
    session: &Entity<Session>,
    patch: Value,
    success_key: &'static str,
    error_key: &'static str,
    cx: &mut App,
) -> Task<bool> {
    let (backend, user_id) = {
        let s = session.read(cx);
        (s.backend.clone(), s.user_id.to_string())
    };
    let session = session.downgrade();
    cx.spawn(async move |cx| {
        let result: Result<Value, String> = match backend {
            Some(_) if user_id.is_empty() => Err("no session".into()),
            Some(backend) => backend
                .call_async(move |h| async move {
                    let input: VrchatCurrentUserUpdateInput =
                        serde_json::from_value(json!({ "params": patch }))
                            .map_err(|e| e.to_string())?;
                    let response = h
                        .current_user_mutations()
                        .update_user(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    if let Some(error) = response_error(response.status, &response.data) {
                        return Err(error);
                    }
                    serde_json::from_str::<Value>(&response.data).map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into())),
            None => Err("no session".into()),
        };
        cx.update(|cx| match result {
            Ok(user) => {
                let _ = session.update(cx, |s, cx| {
                    // `mergeCurrentUserPresenceFields`: the returned user over
                    // the current one, which keeps its `$` presence fields.
                    if let (Some(current), Some(next)) =
                        (s.current_user.as_object_mut(), user.as_object())
                    {
                        if next.get("id") == current.get("id") {
                            for (k, v) in next.iter().filter(|(k, _)| !k.starts_with('$')) {
                                current.insert(k.clone(), v.clone());
                            }
                        }
                    }
                    cx.notify();
                });
                toast(ToastKind::Success, t(success_key, cx), cx);
                true
            }
            Err(error) => {
                let title: SharedString = if user_id.is_empty() {
                    t(
                        "side_panel.error.cannot_update_profile_no_current_user_session_is_available",
                        cx,
                    )
                } else if error.trim().is_empty() || error == "no session" {
                    t(error_key, cx)
                } else {
                    error.into()
                };
                toast(ToastKind::Error, title, cx);
                false
            }
        })
    })
}

/// The status colour (`userStatusIndicatorClassName`).
fn status_color(status: &str, p: &Palette) -> gpui::Hsla {
    p.get(match status {
        "join me" => "status-joinme",
        "ask me" => "status-askme",
        "busy" => "status-busy",
        "offline" => "status-offline",
        _ => "status-online",
    })
}

fn status_dot(status: &str, p: &Palette) -> gpui::Div {
    div()
        .flex_none()
        .size(px(8.))
        .rounded_full()
        .bg(status_color(status, p))
}

struct SocialStatusDialog {
    session: Entity<Session>,
    status: String,
    description: Entity<InputState>,
    presets: Vec<Preset>,
    history: Vec<String>,
    moderator: bool,
    saving: bool,
    _subscription: Subscription,
}

impl SocialStatusDialog {
    fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (status, description, history, moderator) = {
            let user = &session.read(cx).current_user;
            let status =
                match normalize_status(user.get("status").and_then(Value::as_str).unwrap_or("")) {
                    "" => "active",
                    s => s,
                };
            let description: String = user
                .get("statusDescription")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .take(DESCRIPTION_MAX)
                .collect();
            // `normalizeStatusHistoryRows`: the distinct, non-empty rows.
            let mut history: Vec<String> = Vec::new();
            for item in user
                .get("statusHistory")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let row = item
                    .as_str()
                    .or_else(|| item.get("status").and_then(Value::as_str))
                    .or_else(|| item.get("statusDescription").and_then(Value::as_str))
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !row.is_empty() && !history.contains(&row) {
                    history.push(row);
                }
            }
            let moderator = user
                .get("$isModerator")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            (status.to_string(), description, history, moderator)
        };
        let input = input_state(
            &t("dialog.user.description.status_description", cx),
            &description,
            window,
            cx,
        );
        let subscription = cx.subscribe_in(
            &input,
            window,
            |_, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value();
                    if value.chars().count() > DESCRIPTION_MAX {
                        let cut: String = value.chars().take(DESCRIPTION_MAX).collect();
                        input.update(cx, |s, cx| s.set_value(cut, window, cx));
                    }
                    cx.notify();
                }
            },
        );
        let loading = load_presets(&session, cx);
        cx.spawn(async move |this, cx| {
            let presets = loading.await;
            let _ = this.update(cx, |d, cx| {
                d.presets = presets;
                cx.notify();
            });
        })
        .detach();
        Self {
            session,
            status,
            description: input,
            presets: Vec::new(),
            history,
            moderator,
            saving: false,
            _subscription: subscription,
        }
    }

    fn text(&self, cx: &App) -> String {
        self.description
            .read(cx)
            .value()
            .chars()
            .take(DESCRIPTION_MAX)
            .collect()
    }

    fn set_description(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let value: String = value.chars().take(DESCRIPTION_MAX).collect();
        self.description
            .update(cx, |s, cx| s.set_value(value, window, cx));
        cx.notify();
    }

    /// `onSavePreset` (`saveSelfStatusPreset`).
    fn save_preset(&mut self, cx: &mut Context<Self>) {
        let status = normalize_status(&self.status);
        if status.is_empty() {
            let title = t("dialog.user.label.please_choose_a_valid_social_status", cx);
            toast(ToastKind::Warning, title, cx);
            return;
        }
        let preset = Preset {
            status: status.to_string(),
            description: Some(self.text(cx)),
        };
        if self.presets.iter().any(|p| {
            p.status == preset.status
                && p.description.clone().unwrap_or_default()
                    == preset.description.clone().unwrap_or_default()
        }) {
            toast(
                ToastKind::Info,
                t("dialog.user.label.status_preset_already_exists", cx),
                cx,
            );
            return;
        }
        if self.presets.len() >= MAX_PRESETS {
            let title = t_with(
                "dialog.user.dynamic.status_presets_are_limited_to_value",
                &[("value", MAX_PRESETS.to_string())],
                cx,
            );
            toast(ToastKind::Warning, title, cx);
            return;
        }
        let previous = self.presets.clone();
        self.presets.push(preset);
        cx.notify();
        let task = store_presets(&self.session, &self.presets, cx);
        cx.spawn(async move |this, cx| {
            let ok = task.await;
            let _ = this.update(cx, |d, cx| {
                if ok {
                    let title = t("dialog.user.success.status_preset_saved", cx);
                    toast(ToastKind::Success, title, cx);
                } else {
                    d.presets = previous;
                    let title = t("dialog.user.toast.failed_to_save_status_preset", cx);
                    toast(ToastKind::Error, title, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `onRemovePreset` (`removeSelfStatusPreset`).
    fn remove_preset(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.presets.len() {
            return;
        }
        let previous = self.presets.clone();
        self.presets.remove(index);
        cx.notify();
        let task = store_presets(&self.session, &self.presets, cx);
        cx.spawn(async move |this, cx| {
            if !task.await {
                let _ = this.update(cx, |d, cx| {
                    d.presets = previous;
                    let title = t("dialog.user.toast.failed_to_remove_status_preset", cx);
                    toast(ToastKind::Error, title, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// `save`: validates, sends the patch, closes on success.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let status = normalize_status(&self.status);
        if status.is_empty() || (!self.moderator && status == "offline") {
            let title = t("dialog.user.label.please_choose_a_valid_social_status", cx);
            toast(ToastKind::Warning, title, cx);
            return;
        }
        self.saving = true;
        cx.notify();
        let task = save_user(
            &self.session,
            json!({ "status": status, "statusDescription": self.text(cx) }),
            "component.friends_sidebar.success.social_status_updated",
            "component.friends_sidebar.toast.failed_to_update_social_status",
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let ok = task.await;
            let _ = this.update_in(cx, |d, window, cx| {
                d.saving = false;
                if ok {
                    super::host::close(DIALOG_ID, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for SocialStatusDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let busy = self.saving;
        let length = self.description.read(cx).value().chars().count();
        let muted = p.get("muted-foreground");
        let label = |key: &str| {
            div()
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(t(key, cx))
        };

        // The status description input with its clear and history addons.
        let mut addons = div().flex().items_center().gap(px(2.));
        if length > 0 {
            let clear = this.clone();
            addons = addons.child(Tipped::new(
                "social-status-clear-tip",
                Button::new("social-status-clear", "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconXs)
                    .icon("x")
                    .text_color(muted)
                    .disabled(busy)
                    .on_click(move |_, window, cx| {
                        clear.update(cx, |d, cx| d.set_description(String::new(), window, cx))
                    }),
                t("dialog.user.description.clear_status_description", cx),
            ));
        }
        let history_entries: Vec<MenuItem> = if self.history.is_empty() {
            vec![MenuItem::new(t("dialog.user.empty.no_status_history", cx)).disabled(true)]
        } else {
            self.history
                .iter()
                .map(|row| {
                    let (pick, value) = (this.clone(), row.clone());
                    MenuItem::new(row.clone()).on_select(move |window, cx| {
                        let value = value.clone();
                        pick.update(cx, |d, cx| d.set_description(value, window, cx));
                    })
                })
                .collect()
        };
        addons = addons.child(
            DropdownMenu::new(
                "social-status-history",
                Tipped::new(
                    "social-status-history-tip",
                    Button::new("social-status-history-button", "")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::IconXs)
                        .icon("history")
                        .text_color(muted)
                        .disabled(busy),
                    t("dialog.user.label.status_history", cx),
                ),
            )
            .align(Align::End)
            .width(288.)
            .entries(history_entries),
        );
        let description = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(label("dialog.user.description.status_description"))
            .child(
                TextInput::new(&self.description)
                    .disabled(busy)
                    .suffix(addons),
            )
            .child(
                div()
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(muted)
                    .flex()
                    .justify_end()
                    .child(format!("{length}/{DESCRIPTION_MAX}")),
            );

        // `ToggleGroup`: one outlined button per status.
        let mut options: Vec<(&str, SharedString)> = STATUS_OPTIONS
            .iter()
            .map(|(value, key)| (*value, t(key, cx)))
            .collect();
        if self.moderator {
            options.push(("offline", t("dialog.user.status.offline", cx)));
        }
        let toggles = options.into_iter().map(|(value, name)| {
            let selected = self.status == value;
            let pick = this.clone();
            div()
                .id(SharedString::from(format!("social-status-{value}")))
                .flex()
                .flex_1()
                .min_w(px(0.))
                .items_center()
                .justify_center()
                .gap(px(8.))
                .h(px(36.))
                .px(px(8.))
                .rounded(radius_lg())
                .border_1()
                .border_color(p.get("border"))
                .text_size(px(text::SM))
                .when(selected, |el| el.bg(p.get("muted")))
                .when(!busy, |el| {
                    el.cursor_pointer()
                        .hover(|s| s.bg(p.get("muted")))
                        .on_click(move |_, _, cx| {
                            pick.update(cx, |d, cx| {
                                d.status = value.to_string();
                                cx.notify();
                            })
                        })
                })
                .when(busy, |el| el.opacity(0.5))
                .child(status_dot(value, &p))
                .child(div().min_w(px(0.)).truncate().child(name))
        });
        let status_field = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(label("dialog.user.label.social_status"))
            .child(div().flex().gap(px(4.)).children(toggles));

        // The presets: apply with a click, remove with the `x`.
        let chips = self.presets.iter().enumerate().map(|(index, preset)| {
            let status = if preset.status.is_empty() {
                "active".to_string()
            } else {
                preset.status.clone()
            };
            let shown: String = preset
                .description
                .clone()
                .unwrap_or_default()
                .chars()
                .take(DESCRIPTION_MAX)
                .collect();
            let name: SharedString = if shown.is_empty() {
                STATUS_OPTIONS
                    .iter()
                    .find(|(value, _)| *value == status)
                    .map(|(_, key)| t(key, cx))
                    .unwrap_or_else(|| {
                        if status == "offline" {
                            t("dialog.user.status.offline", cx)
                        } else {
                            status.clone().into()
                        }
                    })
            } else {
                shown.clone().into()
            };
            let (apply, remove) = (this.clone(), this.clone());
            let applied = (status.clone(), shown);
            div()
                .flex()
                .items_center()
                .max_w(px(208.))
                .child(
                    div()
                        .id(SharedString::from(format!("social-status-preset-{index}")))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .min_w(px(0.))
                        .h(px(24.))
                        .px(px(8.))
                        .rounded_l(radius_lg())
                        .border_1()
                        .border_color(p.get("border"))
                        .text_size(px(text::XS))
                        .when(!busy, |el| {
                            el.cursor_pointer()
                                .hover(|s| s.bg(p.get("muted")))
                                .on_click(move |_, window, cx| {
                                    let (status, description) = applied.clone();
                                    apply.update(cx, |d, cx| {
                                        d.status = status;
                                        d.set_description(description, window, cx);
                                    })
                                })
                        })
                        .child(status_dot(&status, &p))
                        .child(div().min_w(px(0.)).truncate().child(name)),
                )
                .child(
                    Tipped::new(
                        SharedString::from(format!("social-status-remove-tip-{index}")),
                        Button::new(
                            SharedString::from(format!("social-status-remove-{index}")),
                            "",
                        )
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::IconXs)
                        .icon("x")
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            remove.update(cx, |d, cx| d.remove_preset(index, cx))
                        }),
                        t("accessibility.remove_status_preset", cx),
                    )
                    .into_any_element(),
                )
        });
        let save_preset = this.clone();
        let presets = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(label("dialog.social_status.presets"))
                    .child(
                        Button::new(
                            "social-status-save-preset",
                            t("dialog.user.action.save_preset", cx),
                        )
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .icon("bookmark")
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            save_preset.update(cx, |d, cx| d.save_preset(cx))
                        }),
                    ),
            )
            .when(!self.presets.is_empty(), |el| {
                el.child(div().flex().flex_wrap().gap(px(8.)).children(chips))
            });

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .line_height(px(text::BASE))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(t("dialog.user.action.edit_social_status", cx)),
                    )
                    .child(div().text_size(px(text::SM)).text_color(muted).child(t(
                        "dialog.user.description.update_your_social_status_and_status_description",
                        cx,
                    ))),
            )
            .child(description)
            .child(status_field)
            .child(presets)
    }
}

/// `DialogFooter`: Cancel (outline) and Update.
fn footer(state: &Entity<SocialStatusDialog>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let busy = state.read(cx).saving;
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
            Button::new("social-status-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .disabled(busy)
                .on_click(|_, window, cx| super::host::close(DIALOG_ID, window, cx)),
        )
        .child(
            Button::new("social-status-update", t("dialog.user.action.update", cx))
                .size(ButtonSize::Sm)
                .disabled(busy)
                .on_click(move |_, window, cx| save.update(cx, |d, cx| d.save(window, cx))),
        )
        .into_any_element()
}

/// `editCurrentUserSocialStatus` (`openDialog`): opens the dialog on the
/// current user. Does nothing without a signed-in user.
pub fn open(window: &mut Window, cx: &mut App) {
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    if session.read(cx).current_user.get("id").is_none() {
        return;
    }
    let state = cx.new(|cx| SocialStatusDialog::new(session, window, cx));
    let footer_state = state.clone();
    super::host::open(
        DIALOG_ID,
        state,
        super::host::DialogSpec::popover(|viewport| {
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
    fn presets_round_trip() {
        let raw = r#"[{"status":"busy","statusDescription":"x"},{"status":"bogus"},{"status":"join me"}]"#;
        let presets = parse_presets(raw);
        assert_eq!(presets[0].description.as_deref(), Some("x"));
        assert_eq!(presets[1].status, "");
        assert_eq!(presets[2].description, None);
        assert_eq!(parse_presets(&presets_json(&presets)), presets);
        assert!(parse_presets("nope").is_empty());
    }

    #[test]
    fn api_errors_are_read() {
        assert_eq!(response_error(200, "{}"), None);
        assert_eq!(
            response_error(403, r#"{"error":{"message":"nope"}}"#),
            Some("nope".into())
        );
        assert_eq!(response_error(500, ""), Some(String::new()));
    }
}
