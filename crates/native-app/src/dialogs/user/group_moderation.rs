//! `UserDialogGroupQuickModerationDialog` with `useUserDialogGroupModeration`:
//! the groups you manage the user is in (kick) and the groups you can ban
//! them from. A kick or ban only runs after its inline Confirm.

use std::time::Duration;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Window};
use serde_json::{json, Value};
use vrcx_0_native_kit::components::{icon, spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::{EntityAvatar, EntityKind, RemoteImage};
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::panels::{Combobox, ComboboxState, ToastKind};
use vrcx_0_native_kit::scale::{css_size, px};
use vrcx_0_native_kit::theme::{radius_lg, radius_md, radius_xl, text, theme};

use super::parts::call;
use crate::entity::actions::toast;
use crate::entity::user::image_url;
use crate::entity::AppSession;
use crate::session::Session;

const DIALOG_ID: &str = "user-group-moderation-dialog";
/// `sm:max-w-[min(92vw,37rem)]`.
const MAX_WIDTH: f32 = 592.;
/// `groupQuickModerationLoadingDelayMs`.
const LOADING_DELAY_MS: u64 = 160;

/// A `GroupQuickModerationGroup`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Group {
    pub group_id: String,
    pub name: String,
    pub icon_url: String,
    pub membership_label: String,
    pub role_label: String,
}

impl Group {
    fn from_value(v: &Value) -> Self {
        let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            group_id: text("groupId"),
            name: text("name"),
            icon_url: text("iconUrl"),
            membership_label: text("membershipLabel"),
            role_label: text("roleLabel"),
        }
    }

    fn display_name(&self) -> &str {
        if self.name.is_empty() {
            &self.group_id
        } else {
            &self.name
        }
    }
}

/// `titleCaseValue`.
fn title_case(value: &str) -> String {
    let value = value.trim();
    let mut chars = value.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// `groupSubtitle`: the membership (or `member_fallback`) and the role.
fn group_subtitle(group: &Group, member_fallback: &str) -> String {
    let membership = title_case(&group.membership_label);
    let membership = if membership.is_empty() {
        member_fallback.to_string()
    } else {
        membership
    };
    [membership.as_str(), group.role_label.as_str()]
        .into_iter()
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

/// `displayInitials`.
fn display_initials(value: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        return "?".into();
    }
    let words: Vec<&str> = value.split_whitespace().collect();
    if words.len() > 1 {
        let first = |w: &str| w.chars().next().map(|c| c.to_string()).unwrap_or_default();
        return format!("{}{}", first(words[0]), first(words[1])).to_uppercase();
    }
    value.chars().take(2).collect::<String>().to_uppercase()
}

#[derive(Clone, Debug, PartialEq)]
enum Status {
    Running,
    Ready,
    Error(String),
}

pub struct GroupModerationDialog {
    session: Entity<Session>,
    target_id: String,
    target_label: String,
    target_image: String,
    status: Status,
    /// `groupsLoadingVisible`.
    loading_visible: bool,
    kick_groups: Vec<Group>,
    ban_groups: Vec<Group>,
    ban_combo: Entity<ComboboxState>,
    pending_kick: String,
    kick_busy: String,
    pending_ban: String,
    ban_busy: bool,
    generation: u64,
}

impl GroupModerationDialog {
    fn new(
        session: Entity<Session>,
        target_id: String,
        target_label: String,
        target_image: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ban_combo = ban_combo(&[], window, cx);
        let mut this = Self {
            session,
            target_id,
            target_label,
            target_image,
            status: Status::Running,
            loading_visible: false,
            kick_groups: Vec::new(),
            ban_groups: Vec::new(),
            ban_combo,
            pending_kick: String::new(),
            kick_busy: String::new(),
            pending_ban: String::new(),
            ban_busy: false,
            generation: 0,
        };
        this.reload(window, cx);
        this
    }

    fn selected_ban(&self, cx: &App) -> Option<&Group> {
        self.ban_combo
            .read(cx)
            .selected()
            .and_then(|i| self.ban_groups.get(i))
    }

    /// `detailedGroupId`: the chosen ban group, else the first ban group,
    /// else the first kick group.
    fn detailed_group_id(&self, cx: &App) -> String {
        self.selected_ban(cx)
            .or_else(|| self.ban_groups.first())
            .or_else(|| self.kick_groups.first())
            .map(|g| g.group_id.clone())
            .unwrap_or_default()
    }

    /// `appUserGroupQuickModerationGet`.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.status = Status::Running;
        self.loading_visible = false;
        self.pending_kick.clear();
        self.kick_busy.clear();
        self.pending_ban.clear();
        self.ban_busy = false;
        self.ban_combo = ban_combo(&[], window, cx);
        cx.notify();
        let (backend, current, endpoint) = {
            let s = self.session.read(cx);
            (s.backend.clone(), s.user_id.to_string(), s.endpoint.clone())
        };
        let target = self.target_id.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(LOADING_DELAY_MS))
                .await;
            let _ = this.update(cx, |d, cx| {
                if d.generation == generation && d.status == Status::Running {
                    d.loading_visible = true;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let result = call(backend, move |h| async move {
                let input = serde_json::from_value(json!({
                    "endpoint": endpoint,
                    "currentUserId": current,
                    "targetUserId": target,
                }))
                .map_err(|e| e.to_string())?;
                let out = h
                    .groups()
                    .quick_moderation(input)
                    .await
                    .map_err(|e| e.to_string())?;
                serde_json::to_value(out).map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update_in(cx, |d, window, cx| {
                if d.generation != generation {
                    return;
                }
                match result {
                    Ok(out) => {
                        let rows = |k: &str| -> Vec<Group> {
                            out.get(k)
                                .and_then(Value::as_array)
                                .map(|a| a.iter().map(Group::from_value).collect())
                                .unwrap_or_default()
                        };
                        d.kick_groups = rows("kickGroups");
                        d.ban_groups = rows("banGroups");
                        d.ban_combo = ban_combo(&d.ban_groups, window, cx);
                        d.status = Status::Ready;
                        if out.get("stale").and_then(Value::as_bool) == Some(true) {
                            let text = t("dialog.user.group_moderation.stale", cx);
                            toast(ToastKind::Info, text, cx);
                        }
                        let errors = out
                            .get("membershipErrorCount")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        if errors > 0 {
                            let text = t_with(
                                "dialog.user.group_moderation.membership_partial",
                                &[("count", errors.to_string())],
                                cx,
                            );
                            toast(ToastKind::Warning, text, cx);
                        }
                    }
                    Err(e) => {
                        let fallback = t("dialog.user.group_moderation.load_failed", cx);
                        d.status = Status::Error(user_facing_error(&e, &fallback));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `runAction`: `appUserGroupQuickModerationAction`.
    fn run_action(
        &self,
        group_id: String,
        action: &'static str,
        cx: &App,
    ) -> impl std::future::Future<Output = Result<(), String>> {
        let (backend, current, endpoint) = {
            let s = self.session.read(cx);
            (s.backend.clone(), s.user_id.to_string(), s.endpoint.clone())
        };
        let target = self.target_id.clone();
        call(backend, move |h| async move {
            let input = serde_json::from_value(json!({
                "endpoint": endpoint,
                "currentUserId": current,
                "targetUserId": target,
                "groupId": group_id,
                "action": action,
            }))
            .map_err(|e| e.to_string())?;
            h.groups()
                .run_quick_moderation_action(input)
                .await
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
    }

    /// `kickGroup`: only after the row's inline Confirm.
    fn kick(&mut self, group: Group, cx: &mut Context<Self>) {
        if !self.kick_busy.is_empty() || group.group_id.is_empty() {
            return;
        }
        self.kick_busy = group.group_id.clone();
        cx.notify();
        let task = self.run_action(group.group_id.clone(), "kick", cx);
        let target = self.target_id.clone();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            // Announced even if the dialog was closed meanwhile.
            cx.update(|cx| match &result {
                Ok(()) => {
                    crate::revisions::note_members(&group.group_id, [target.as_str()]);
                    crate::revisions::bump(crate::revisions::Topic::Groups, cx);
                    let text = t_with(
                        "dialog.user.group_moderation.kick_success",
                        &[("value", group.display_name().to_string())],
                        cx,
                    );
                    toast(ToastKind::Success, text, cx);
                }
                Err(e) => {
                    let fallback = t("dialog.user.group_moderation.kick_failed", cx);
                    toast(ToastKind::Error, user_facing_error(e, &fallback), cx);
                }
            });
            let _ = this.update(cx, |d, cx| {
                d.kick_busy.clear();
                if result.is_ok() {
                    d.kick_groups.retain(|g| g.group_id != group.group_id);
                    d.pending_kick.clear();
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `runBanAction`: only after the inline Confirm.
    fn ban(&mut self, cx: &mut Context<Self>) {
        let Some(group) = self.selected_ban(cx).cloned() else {
            return;
        };
        if self.ban_busy {
            return;
        }
        self.ban_busy = true;
        cx.notify();
        let task = self.run_action(group.group_id.clone(), "ban", cx);
        let target = self.target_id.clone();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            cx.update(|cx| match &result {
                Ok(()) => {
                    crate::revisions::note_members(&group.group_id, [target.as_str()]);
                    crate::revisions::bump(crate::revisions::Topic::Groups, cx);
                    let value = if group.name.is_empty() {
                        [group.group_id.as_str(), target.as_str()]
                            .into_iter()
                            .find(|v| !v.is_empty())
                            .unwrap_or("")
                            .to_string()
                    } else {
                        group.name.clone()
                    };
                    let text = t_with(
                        "dialog.user.group_moderation.ban_success",
                        &[("value", value)],
                        cx,
                    );
                    toast(ToastKind::Success, text, cx);
                }
                Err(e) => {
                    let fallback = t("dialog.user.group_moderation.ban_failed", cx);
                    toast(ToastKind::Error, user_facing_error(e, &fallback), cx);
                }
            });
            let _ = this.update(cx, |d, cx| {
                d.ban_busy = false;
                if result.is_ok() {
                    d.pending_ban.clear();
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// The ban picker over `groups` (`dialog.user.group_moderation.select_group`).
fn ban_combo(
    groups: &[Group],
    window: &mut Window,
    cx: &mut Context<GroupModerationDialog>,
) -> Entity<ComboboxState> {
    let placeholder = t("dialog.user.group_moderation.select_group", cx);
    let items: Vec<SharedString> = groups
        .iter()
        .map(|g| g.display_name().to_string().into())
        .collect();
    let state = cx.new(|cx| ComboboxState::new(&placeholder, items, None, window, cx));
    let this = cx.entity();
    // `setSelectedBanGroupId`, `setPendingBanGroupId('')`.
    state.update(cx, |s, _| {
        s.on_change(move |_, _, cx| {
            this.update(cx, |d, cx| {
                d.pending_ban.clear();
                cx.notify();
            })
        })
    });
    state
}

/// `SectionTitle`.
fn section_title(
    glyph: &str,
    title: SharedString,
    count: Option<SharedString>,
    cx: &App,
) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .px(px(24.))
        .text_size(px(text::SM))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(muted)
        .child(
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(8.))
                .child(icon(glyph, 16., muted))
                .child(div().truncate().child(title)),
        )
        .children(count.map(|c| {
            div()
                .flex_none()
                .text_size(px(text::XS))
                .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                .child(c)
        }))
        .into_any_element()
}

fn centered(min_h: f32, cx: &App) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .min_h(px(min_h))
        .px(px(16.))
        .text_size(px(text::SM))
        .text_color(theme(cx).palette().get("muted-foreground"))
}

/// `LoadingPanel`, or the blank space while the delay runs.
fn loading_panel(visible: bool, min_h: f32, cx: &App) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    if !visible {
        return div().h(px(min_h)).into_any_element();
    }
    centered(min_h, cx)
        .gap(px(8.))
        .child(spinner_sized("user-group-moderation-spinner", 16., muted))
        .child(t("dialog.user.group_moderation.loading", cx))
        .into_any_element()
}

/// `EmptyPanel`.
fn empty_panel(label: SharedString, min_h: f32, cx: &App) -> AnyElement {
    centered(min_h, cx).child(label).into_any_element()
}

/// `ErrorPanel`.
fn error_panel(
    message: &str,
    min_h: f32,
    on_retry: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .min_h(px(min_h))
        .px(px(16.))
        .text_size(px(text::SM))
        .text_color(theme(cx).palette().get("destructive"))
        .child(message.to_string())
        .child(
            Button::new("user-group-moderation-retry", t("common.action.retry", cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .on_click(move |_, window, cx| on_retry(window, cx)),
        )
        .into_any_element()
}

/// `InlineConfirmActions`.
fn inline_confirm(
    id: &'static str,
    busy: bool,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    on_cancel: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .child(
            Button::new((id, 0usize), t("common.actions.confirm", cx))
                .variant(ButtonVariant::Destructive)
                .loading(busy)
                .disabled(busy)
                .on_click(move |_, window, cx| on_confirm(window, cx)),
        )
        .child(
            Button::new((id, 1usize), t("common.actions.cancel", cx))
                .variant(ButtonVariant::Outline)
                .disabled(busy)
                .on_click(move |_, window, cx| on_cancel(window, cx)),
        )
        .into_any_element()
}

/// The Retry button's handler: reloads the dialog.
fn reload_handler(
    this: &Entity<GroupModerationDialog>,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let this = this.clone();
    move |window: &mut Window, cx: &mut App| this.update(cx, |d, cx| d.reload(window, cx))
}

impl GroupModerationDialog {
    fn kick_list(&self, this: &Entity<Self>, window: &mut Window, cx: &mut App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let retry = reload_handler(this);
        let member = t("dialog.user.group_moderation.member", cx);
        let endpoint = self.session.read(cx).endpoint.clone();
        let body: AnyElement = match &self.status {
            Status::Running => loading_panel(self.loading_visible, 132., cx),
            Status::Error(message) => error_panel(message, 132., retry, cx),
            Status::Ready if self.kick_groups.is_empty() => {
                empty_panel(t("dialog.user.group_moderation.no_kickable", cx), 132., cx)
            }
            Status::Ready => {
                let rows: Vec<AnyElement> = self
                    .kick_groups
                    .iter()
                    .enumerate()
                    .map(|(i, group)| {
                        let pending = self.pending_kick == group.group_id;
                        let busy = self.kick_busy == group.group_id;
                        let action = if pending {
                            let (confirm, cancel) = (this.clone(), this.clone());
                            let target = group.clone();
                            inline_confirm(
                                "user-group-kick-confirm",
                                busy,
                                move |_, cx| {
                                    let target = target.clone();
                                    confirm.update(cx, |d, cx| d.kick(target, cx))
                                },
                                move |_, cx| {
                                    cancel.update(cx, |d, cx| {
                                        d.pending_kick.clear();
                                        cx.notify();
                                    })
                                },
                                cx,
                            )
                        } else {
                            let ask = this.clone();
                            let id = group.group_id.clone();
                            Button::new(
                                ("user-group-kick", i),
                                t("dialog.group_member_moderation.kick", cx),
                            )
                            .variant(ButtonVariant::Outline)
                            .on_click(move |_, _, cx| {
                                let id = id.clone();
                                ask.update(cx, |d, cx| {
                                    d.pending_kick = id;
                                    cx.notify();
                                })
                            })
                            .into_any_element()
                        };
                        let icon_url = if group.icon_url.is_empty() {
                            String::new()
                        } else {
                            image_url(&group.icon_url, 128, &endpoint)
                        };
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .min_h(px(60.))
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(radius_md())
                            .child(EntityAvatar::new(EntityKind::Group, icon_url))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(group.display_name().to_string()),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(text::XS))
                                            .text_color(p.get("muted-foreground"))
                                            .child(group_subtitle(group, &member)),
                                    ),
                            )
                            .child(action)
                            .into_any_element()
                    })
                    .collect();
                div()
                    .id("user-group-kick-list")
                    .max_h(px(132.))
                    .smooth_scroll_y(window, cx)
                    .p(px(4.))
                    .children(rows)
                    .into_any_element()
            }
        };
        div()
            .mx(px(24.))
            .rounded(radius_lg())
            .bg(p.alpha("muted", 30.))
            .child(body)
            .into_any_element()
    }

    fn ban_section(&self, this: &Entity<Self>, width: f32, cx: &App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let can_use = self.status == Status::Ready;
        let retry = reload_handler(this);
        let selected = self.selected_ban(cx).cloned();
        let panel: AnyElement = match &self.status {
            Status::Running => loading_panel(self.loading_visible, 72., cx),
            Status::Error(message) => error_panel(message, 72., retry, cx),
            Status::Ready if self.ban_groups.is_empty() => {
                empty_panel(t("dialog.user.group_moderation.no_bannable", cx), 72., cx)
            }
            Status::Ready => match selected {
                None => empty_panel(
                    t("dialog.user.group_moderation.select_group_hint", cx),
                    72.,
                    cx,
                ),
                Some(group) => {
                    let pending = self.pending_ban == group.group_id;
                    let action = if pending {
                        let (confirm, cancel) = (this.clone(), this.clone());
                        inline_confirm(
                            "user-group-ban-confirm",
                            self.ban_busy,
                            move |_, cx| confirm.update(cx, |d, cx| d.ban(cx)),
                            move |_, cx| {
                                cancel.update(cx, |d, cx| {
                                    d.pending_ban.clear();
                                    cx.notify();
                                })
                            },
                            cx,
                        )
                    } else {
                        let ask = this.clone();
                        let id = group.group_id;
                        Button::new(
                            "user-group-ban",
                            t("dialog.group_member_moderation.ban", cx),
                        )
                        .variant(ButtonVariant::Destructive)
                        .on_click(move |_, _, cx| {
                            let id = id.clone();
                            ask.update(cx, |d, cx| {
                                d.pending_ban = id;
                                cx.notify();
                            })
                        })
                        .into_any_element()
                    };
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .min_h(px(72.))
                        .px(px(16.))
                        .py(px(12.))
                        .rounded(radius_lg())
                        .border_1()
                        .border_color(p.get("border"))
                        .child(icon("shield-alert", 20., p.get("muted-foreground")))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(text::SM))
                                .text_color(p.get("muted-foreground"))
                                .child(t("dialog.user.group_moderation.ban_ready", cx)),
                        )
                        .child(action)
                        .into_any_element()
                }
            },
        };
        let combo_disabled = !can_use || self.ban_groups.is_empty();
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(section_title(
                "ban",
                t("dialog.user.group_moderation.ban_section", cx),
                None,
                cx,
            ))
            .child(
                div()
                    .mx(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .when(combo_disabled, |el| {
                                el.opacity(0.5)
                                    .child(div().absolute().size_full().occlude())
                            })
                            .relative()
                            .child(
                                Combobox::new("user-group-ban-combo", &self.ban_combo)
                                    .width(width)
                                    .empty_text(t("dialog.user.empty.no_results", cx)),
                            ),
                    )
                    .child(panel),
            )
            .into_any_element()
    }
}

impl Render for GroupModerationDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let label = if self.target_label.is_empty() {
            self.target_id.clone()
        } else {
            self.target_label.clone()
        };
        let description: SharedString = if label.is_empty() {
            t("dialog.user.group_moderation.target", cx)
        } else {
            label.clone().into()
        };
        let avatar = div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(48.))
            .rounded_full()
            .overflow_hidden()
            .bg(p.alpha("primary", 20.))
            .text_color(p.get("primary"))
            .child(display_initials(&label))
            .when(!self.target_image.is_empty(), |el| {
                el.child(
                    div().absolute().top_0().left_0().size_full().child(
                        RemoteImage::new(self.target_image.clone())
                            .size_hint(48.)
                            .rounded(24.),
                    ),
                )
            });
        let close = Button::new("user-group-moderation-close", "")
            .icon("x")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconSm)
            .title(t("common.actions.close", cx))
            .on_click(|_, window, cx| super::super::host::close(DIALOG_ID, window, cx));
        // `px-0 py-0`: the bands run to the dialog's edges.
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .mx(px(-16.))
            .mt(px(-16.))
            .px(px(24.))
            .py(px(20.))
            .border_b_1()
            .border_color(p.get("border"))
            .child(avatar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(18.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(t("dialog.user.group_moderation.title", cx)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(text::SM))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.get("muted-foreground"))
                            .child(description),
                    ),
            )
            .child(close);
        let kick = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(section_title(
                "user-minus",
                t("dialog.user.group_moderation.kick_section", cx),
                Some(t_with(
                    "dialog.user.group_moderation.groups_count",
                    &[("count", self.kick_groups.len().to_string())],
                    cx,
                )),
                cx,
            ))
            .child(self.kick_list(&this, window, cx));
        div().flex().flex_col().child(header).child(
            div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .mx(px(-16.))
                .py(px(20.))
                .child(kick)
                .child(self.ban_section(
                    &this,
                    dialog_width(css_size(window.viewport_size())) - 48.,
                    cx,
                )),
        )
    }
}

fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    MAX_WIDTH.min(f32::from(viewport.width) * 0.92)
}

/// The band under the body (`bg-muted/40 border-t px-6 py-4`): Detailed
/// management, which opens the group moderation page.
fn dialog_footer(state: &Entity<GroupModerationDialog>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let group_id = state.read(cx).detailed_group_id(cx);
    div()
        .flex()
        .justify_end()
        .mx(px(-16.))
        .mb(px(-16.))
        .px(px(24.))
        .py(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 40.))
        .rounded_b(radius_xl())
        .child(
            Button::new(
                "user-group-moderation-detailed",
                t("dialog.user.group_moderation.detailed", cx),
            )
            .variant(ButtonVariant::Outline)
            .icon_end("arrow-right")
            .disabled(group_id.is_empty())
            .on_click(move |_, window, cx| {
                // `closeDialog()` then `navigate('/tools/group-moderation/<id>')`.
                super::super::host::close(DIALOG_ID, window, cx);
                super::super::host::close(super::DIALOG_ID, window, cx);
                crate::route_params::navigate_with(
                    "tool-group-moderation",
                    &[("groupId", group_id.as_str())],
                    window,
                    cx,
                );
            }),
        )
        .into_any_element()
}

/// Opens the dialog for the dialog's user (`groupQuickModerationOpen`).
/// The caller has checked it is another user and nothing is running.
pub(crate) fn open(
    target_id: String,
    target_label: String,
    target_image: String,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    let state = cx.new(|cx| {
        GroupModerationDialog::new(session, target_id, target_label, target_image, window, cx)
    });
    let footer_state = state.clone();
    let mut spec = super::super::host::DialogSpec::popover(dialog_width)
        .footer(move |_, cx| dialog_footer(&footer_state, cx));
    // `showCloseButton={false}`: the header has its own.
    spec.close_button = false;
    super::super::host::open(DIALOG_ID, state, spec, window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(membership: &str, role: &str) -> Group {
        Group {
            group_id: "grp_1".into(),
            name: String::new(),
            icon_url: String::new(),
            membership_label: membership.into(),
            role_label: role.into(),
        }
    }

    #[test]
    fn subtitle_joins_membership_and_role() {
        assert_eq!(
            group_subtitle(&group("owner", "Admin"), "Member"),
            "Owner \u{b7} Admin"
        );
        assert_eq!(
            group_subtitle(&group("", "Mod"), "Member"),
            "Member \u{b7} Mod"
        );
        assert_eq!(group_subtitle(&group("", ""), "Member"), "Member");
    }

    #[test]
    fn initials_follow_display_initials() {
        assert_eq!(display_initials("  "), "?");
        assert_eq!(display_initials("alice bob carol"), "AB");
        assert_eq!(display_initials("alice"), "AL");
    }

    #[test]
    fn name_falls_back_to_the_id() {
        assert_eq!(group("", "").display_name(), "grp_1");
    }
}
