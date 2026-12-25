//! `SidePanelSelfHeader` and `SidePanelSelfAccountMenu`
//! (`src/components/sidebar/side-panel/`): the current user at the top of
//! the side panel. The avatar opens your own profile; the name and a right
//! click open `CurrentUserActionItems` (status, edit social status, clear
//! the description, recently used descriptions, presets); the status
//! description edits in place (32 characters, Enter or blur saves, Escape
//! cancels); the `…` menu lists the saved accounts, locks the app and logs
//! out.

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, Hsla, KeyDownEvent, MouseButton,
    SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::{json, Value};
use vrcx_0_application::auth::LoginSessionState;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant, Expandable};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::overlay::{
    Align, ContextMenu, DropdownMenu, MenuEntry, MenuItem, SubMenu, Tipped, Tooltip,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use crate::dialogs::social_status::{self, load_presets, save_user, Preset, STATUS_OPTIONS};
use crate::entity::actions::{error_text, open_user, toast};
use crate::entity::decorations::{profile_avatar_frame, profile_nameplate};
use crate::entity::location::Location;
use crate::entity::modal::{confirm, Confirm};
use crate::entity::user::{image_url, status_dot, trust_color, UserStatusAvatar};
use crate::roster::{Friend, Kind, Place, Section};
use crate::session::Session;

/// `STATUS_DESCRIPTION_MAX_LENGTH`.
const DESCRIPTION_MAX: usize = social_status::DESCRIPTION_MAX;
const AVATAR: f32 = 40.;

/// A saved account (`SavedCredentialRecord`) as the account menu lists it.
#[derive(Clone, Debug)]
struct Account {
    id: String,
    name: String,
    username: String,
    has_login_credentials: bool,
}

/// `SidePanelSelfHeader`'s place in `SidePanel::render`: the header view,
/// kept between frames (it owns the in-place editor and the menus' data).
pub fn header(session: &Entity<Session>, window: &mut Window, cx: &mut App) -> AnyElement {
    let session = session.clone();
    window
        .use_keyed_state("side-panel-self-header", cx, move |_, cx| {
            SelfHeader::new(session, cx)
        })
        .into_any_element()
}

/// The inline description editor.
struct Edit {
    input: Entity<InputState>,
    /// Blur saves only once the field has had focus.
    focused: bool,
    _subscription: Subscription,
}

struct SelfHeader {
    session: Entity<Session>,
    /// `useDecorationHover`.
    hovered: bool,
    edit: Option<Edit>,
    presets: Vec<Preset>,
    accounts: Vec<Account>,
    loading_accounts: bool,
    /// The user the accounts were read for.
    accounts_for: String,
}

impl SelfHeader {
    fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            session,
            hovered: false,
            edit: None,
            presets: Vec::new(),
            accounts: Vec::new(),
            loading_accounts: false,
            accounts_for: String::new(),
        };
        this.refresh_presets(cx);
        this.load_accounts(cx);
        this
    }

    /// The status presets (`useFriendsSidebarPreferences`), re-read when a
    /// menu opens so the dialog's changes show.
    fn refresh_presets(&mut self, cx: &mut Context<Self>) {
        let task = load_presets(&self.session, cx);
        cx.spawn(async move |this, cx| {
            let presets = task.await;
            let _ = this.update(cx, |h, cx| {
                if h.presets != presets {
                    h.presets = presets;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The right-click menu's rows, read as they are when it opens.
    fn context_entries(&self, cx: &App) -> Vec<MenuEntry> {
        let user = &self.session.read(cx).current_user;
        let Some(me) = current_user(user) else {
            return Vec::new();
        };
        action_entries(&self.session, &me, &status_history(user), &self.presets, cx)
    }

    /// `authRepository.getSavedAuthSnapshot` for the account menu.
    fn load_accounts(&mut self, cx: &mut Context<Self>) {
        if self.loading_accounts {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.loading_accounts = true;
        self.accounts_for = self.session.read(cx).user_id.to_string();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let accounts: Vec<Account> = backend
                .call(|h| {
                    h.saved_auth_snapshot()
                        .map(|snapshot| {
                            snapshot
                                .saved_credentials_list
                                .into_iter()
                                .map(|c| Account {
                                    name: c
                                        .user
                                        .display_name
                                        .clone()
                                        .filter(|n| !n.is_empty())
                                        .or_else(|| c.user.username.clone())
                                        .filter(|n| !n.is_empty())
                                        .unwrap_or_else(|| c.user.id.clone()),
                                    username: c.user.username.clone().unwrap_or_default(),
                                    id: c.user.id,
                                    has_login_credentials: c.has_login_credentials,
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                })
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |h, cx| {
                h.accounts = accounts;
                h.loading_accounts = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// Starts the in-place description editor on `description`.
    fn begin_edit(&mut self, description: &str, window: &mut Window, cx: &mut Context<Self>) {
        let input = input_state("", description, window, cx);
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let value = input.read(cx).value();
                    if value.chars().count() > DESCRIPTION_MAX {
                        let cut: String = value.chars().take(DESCRIPTION_MAX).collect();
                        input.update(cx, |s, cx| s.set_value(cut, window, cx));
                    }
                }
                InputEvent::PressEnter { .. } if input.read(cx).is_composing() => {}
                InputEvent::PressEnter { .. } => this.commit(cx),
                InputEvent::Focus => {
                    if let Some(edit) = this.edit.as_mut() {
                        edit.focused = true;
                    }
                }
                InputEvent::Blur => {
                    if this.edit.as_ref().is_some_and(|e| e.focused) {
                        this.commit(cx);
                    }
                }
            },
        );
        input.update(cx, |s, cx| s.focus(window, cx));
        self.edit = Some(Edit {
            input,
            focused: false,
            _subscription: subscription,
        });
        cx.notify();
    }

    /// `commitDescription`: saves unless it did not change.
    fn commit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.edit.take() else {
            return;
        };
        cx.notify();
        let next: String = edit
            .input
            .read(cx)
            .value()
            .chars()
            .take(DESCRIPTION_MAX)
            .collect();
        let next = next.trim().to_string();
        let current = self
            .session
            .read(cx)
            .current_user
            .get("statusDescription")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if next == current {
            return;
        }
        set_description(&self.session, next, cx);
    }
}

/// `setCurrentUserStatusDescription`.
fn set_description(session: &Entity<Session>, description: String, cx: &mut App) {
    save_user(
        session,
        json!({ "statusDescription": description }),
        "component.friends_sidebar.success.status_description_updated",
        "component.friends_sidebar.toast.failed_to_update_status_description",
        cx,
    )
    .detach();
}

/// The preset's label (`statusPresetLabel`).
fn preset_label(preset: &Preset, cx: &App) -> SharedString {
    if let Some(description) = preset.description.as_deref().filter(|d| !d.is_empty()) {
        return description.to_string().into();
    }
    match STATUS_OPTIONS.iter().find(|(v, _)| *v == preset.status) {
        Some((_, key)) => t(key, cx),
        None if preset.status == "offline" => t("dialog.user.status.offline", cx),
        None => preset.status.clone().into(),
    }
}

/// `CurrentUserActionItems` (with `showOpen`), as menu rows.
fn action_entries(
    session: &Entity<Session>,
    me: &Friend,
    history: &[String],
    presets: &[Preset],
    cx: &App,
) -> Vec<MenuEntry> {
    let mut entries: Vec<MenuEntry> = Vec::new();
    let (id, name) = (me.id.clone(), me.shown_name().to_string());
    entries.push(
        MenuItem::new(t("common.actions.view_profile", cx))
            .on_select(move |window, cx| open_user((id.clone(), name.clone()), window, cx))
            .into(),
    );
    entries.push(MenuEntry::Separator);
    for (value, key) in STATUS_OPTIONS {
        let session = session.clone();
        entries.push(
            MenuItem::new(t(key, cx))
                .checked(me.status == value)
                .on_select(move |_, cx| {
                    save_user(
                        &session,
                        json!({ "status": value }),
                        "component.friends_sidebar.success.social_status_updated",
                        "component.friends_sidebar.toast.failed_to_update_social_status",
                        cx,
                    )
                    .detach();
                })
                .into(),
        );
    }
    entries.push(MenuEntry::Separator);
    entries.push(
        MenuItem::new(t("dialog.user.action.edit_social_status", cx))
            .icon("square-pen")
            .on_select(social_status::open)
            .into(),
    );
    if !me.status_description.is_empty() {
        let session = session.clone();
        entries.push(
            MenuItem::new(t("side_panel.status_menu.clear_description", cx))
                .icon("eraser")
                .on_select(move |_, cx| set_description(&session, String::new(), cx))
                .into(),
        );
    }
    if !history.is_empty() {
        let rows: Vec<MenuItem> = history
            .iter()
            .map(|item| {
                let (session, value) = (session.clone(), item.clone());
                MenuItem::new(item.clone())
                    .checked(me.status_description == *item)
                    .on_select(move |_, cx| set_description(&session, value.clone(), cx))
            })
            .collect();
        entries.push(
            SubMenu::new(t("side_panel.status_menu.recently_used", cx), rows)
                .icon("history")
                .width(224.)
                .into(),
        );
    }
    if !presets.is_empty() {
        let rows: Vec<MenuItem> = presets
            .iter()
            .map(|preset| {
                let (session, applied) = (session.clone(), preset.clone());
                MenuItem::new(preset_label(preset, cx)).on_select(move |_, cx| {
                    // `applyCurrentUserStatusPreset`: nothing without a status.
                    if applied.status.is_empty() {
                        return;
                    }
                    let mut patch = json!({ "status": applied.status });
                    if let Some(description) = &applied.description {
                        patch["statusDescription"] = json!(description);
                    }
                    save_user(
                        &session,
                        patch,
                        "component.friends_sidebar.success.status_updated",
                        "component.friends_sidebar.toast.failed_to_update_status",
                        cx,
                    )
                    .detach();
                })
            })
            .collect();
        entries.push(
            SubMenu::new(t("side_panel.status_menu.presets", cx), rows)
                .icon("bookmark")
                .width(224.)
                .into(),
        );
    }
    entries
}

/// `logoutFromReactShell`: the confirm, then `appVrchatAuthSessionEnd`
/// with `{ kind: 'logout' }`. Only runs from the menu's own click.
fn logout(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let options = Confirm {
        details: String::new(),
        title: t("common.actions.confirm", cx).to_string(),
        description: t("confirm.logout", cx).to_string(),
        confirm_text: t("dialog.alertdialog.confirm", cx).to_string(),
        cancel_text: t("dialog.alertdialog.cancel", cx).to_string(),
        destructive: false,
    };
    let session = session.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if !ok {
                return;
            }
            let (backend, name) = {
                let s = session.read(cx);
                (
                    s.backend.clone(),
                    s.current_user
                        .get("displayName")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                )
            };
            let Some(backend) = backend else {
                return;
            };
            cx.spawn(async move |cx| {
                let result = backend
                    .call_async(move |h| async move {
                        let input = serde_json::from_value(json!({ "kind": "logout" }))
                            .map_err(|e| e.to_string())?;
                        h.end_login_session(input)
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    })
                    .await
                    .unwrap_or_else(|| Err(String::new()));
                cx.update(|cx| match result {
                    Ok(()) if !name.is_empty() => {
                        let title = t_with("message.auth.logout_greeting", &[("name", name)], cx);
                        toast(ToastKind::Success, title, cx);
                    }
                    Ok(()) => {}
                    Err(e) => {
                        let title = error_text(&e, "app_menu.messages.logout_failed", cx);
                        toast(ToastKind::Error, title, cx);
                    }
                });
            })
            .detach();
        },
        window,
        cx,
    );
}

/// `activateSavedAccount`: another account with its credentials starts a
/// saved-credential session; without them it logs out first (the web then
/// opens the login form for it).
fn activate(session: &Entity<Session>, account: &Account, window: &mut Window, cx: &mut App) {
    if account.id.is_empty() || account.id == session.read(cx).user_id.as_ref() {
        return;
    }
    if !account.has_login_credentials {
        logout(session, window, cx);
        return;
    }
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    let user_id = account.id.clone();
    cx.spawn(async move |cx| {
        let result = backend
            .call_async(move |h| async move {
                let input =
                    serde_json::from_value(json!({ "mode": "savedCredential", "userId": user_id }))
                        .map_err(|e| e.to_string())?;
                Ok::<_, String>(h.start_login_session(input).await)
            })
            .await
            .unwrap_or_else(|| Err(String::new()));
        let failure = match result {
            Ok(LoginSessionState::Failed { reason, .. }) => Some(reason),
            Ok(_) => None,
            Err(e) => Some(e),
        };
        if let Some(e) = failure {
            cx.update(|cx| {
                let title = error_text(
                    &e,
                    "view.auth.toast.failed_to_restore_the_saved_account",
                    cx,
                );
                toast(ToastKind::Error, title, cx);
            });
        }
    })
    .detach();
}

/// `activateSavedAccount` for a saved account known by its id, offered only
/// when its password is saved (`GameIsolationToggle`'s switch button).
pub(crate) fn activate_saved_account(
    session: &Entity<Session>,
    user_id: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let account = Account {
        id: user_id.to_string(),
        name: String::new(),
        username: String::new(),
        has_login_credentials: true,
    };
    activate(session, &account, window, cx);
}

/// `requestPrivacyLock`: engages the lock when a password is set, else
/// asks for the setup dialog.
fn lock(session: &Entity<Session>, cx: &mut App) {
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    cx.spawn(async move |cx| {
        let result = backend
            .call(|h| {
                let privacy = h.privacy_lock();
                if privacy.snapshot().has_password {
                    privacy.engage().map(|_| ()).map_err(|e| e.to_string())
                } else {
                    privacy.request_setup();
                    Ok(())
                }
            })
            .await
            .unwrap_or_else(|| Err(String::new()));
        if let Err(e) = result {
            cx.update(|cx| {
                let title = error_text(&e, "privacy_lock.error.failed", cx);
                toast(ToastKind::Error, title, cx);
            });
        }
    })
    .detach();
}

/// `SidePanelSelfAccountMenu`'s rows.
fn account_entries(
    session: &Entity<Session>,
    accounts: &[Account],
    loading: bool,
    cx: &App,
) -> Vec<MenuEntry> {
    let current = session.read(cx).user_id.to_string();
    let is_current = |a: &Account| !a.id.is_empty() && a.id == current;
    // `partitionSavedAccounts`.
    let (switchable, requires_login): (Vec<&Account>, Vec<&Account>) = accounts
        .iter()
        .partition(|a| a.has_login_credentials || is_current(a));
    let row = |account: &Account| {
        let (session, target) = (session.clone(), account.clone());
        let item = MenuItem::new(account.name.clone())
            .disabled(account.id.is_empty())
            .on_select(move |window, cx| activate(&session, &target, window, cx));
        if is_current(account) {
            item.trailing_icon("check")
        } else if !account.has_login_credentials {
            item.trailing_icon("log-in")
        } else if !account.username.is_empty() && account.username != account.name {
            item.trailing_text(account.username.clone())
        } else {
            item
        }
    };
    let mut entries: Vec<MenuEntry> = vec![MenuEntry::Label(t("side_panel.switch_account", cx))];
    if loading {
        entries.push(MenuItem::new("…").disabled(true).into());
    } else {
        entries.extend(switchable.into_iter().map(|a| MenuEntry::from(row(a))));
        if !requires_login.is_empty() {
            entries.push(MenuEntry::Separator);
            entries.push(MenuEntry::Label(t(
                "view.login.saved_group.switch_requires_login",
                cx,
            )));
            entries.extend(requires_login.into_iter().map(|a| MenuEntry::from(row(a))));
        }
    }
    entries.push(MenuEntry::Separator);
    let lock_session = session.clone();
    entries.push(
        MenuItem::new(t("privacy_lock.action.lock", cx))
            .icon("lock")
            .on_select(move |_, cx| lock(&lock_session, cx))
            .into(),
    );
    entries.push(MenuEntry::Separator);
    let other = session.clone();
    entries.push(
        MenuItem::new(t("view.login.useOtherAccount", cx))
            .on_select(move |window, cx| logout(&other, window, cx))
            .into(),
    );
    let out = session.clone();
    entries.push(
        MenuItem::new(t("app_menu.logout", cx))
            .destructive()
            .on_select(move |window, cx| logout(&out, window, cx))
            .into(),
    );
    entries
}

fn presence_value(user: &Value) -> Option<&Value> {
    user.get("$presence").filter(|v| v.is_object())
}

/// The signed-in user's record as a friend.
fn current_user(user: &Value) -> Option<Friend> {
    Friend::from_record(user, presence_value(user))
}

/// The ten latest status descriptions.
fn status_history(user: &Value) -> Vec<String> {
    user.get("statusHistory")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(10)
        .map(|r| r.as_str().unwrap_or("").to_string())
        .collect()
}

/// The name and chevron (`DropdownMenuTrigger`).
#[derive(IntoElement)]
struct NameTrigger {
    name: String,
    color: Hsla,
    muted: Hsla,
    expanded: bool,
    /// `gameIsolationEnabled`: the "Isolated" badge (`game_isolation.badge`).
    badge: Option<(SharedString, Hsla, Hsla)>,
}

impl Expandable for NameTrigger {
    fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
}

impl RenderOnce for NameTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .id("self-name")
            .flex()
            .items_center()
            .gap(px(2.))
            .min_w(px(0.))
            .cursor_pointer()
            .text_color(self.muted)
            .child(
                div()
                    .truncate()
                    .text_size(px(text::SM))
                    .line_height(px(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(self.color)
                    .child(self.name),
            )
            .children(self.badge.map(|(label, text_color, border)| {
                div()
                    .flex_none()
                    .px(px(4.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(border)
                    .text_size(px(10.))
                    .line_height(px(16.))
                    .text_color(text_color)
                    .child(label)
            }))
            .child(icon("chevron-down", 14., self.muted))
    }
}

impl Render for SelfHeader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let session = self.session.clone();
        // Another sign-in saved an account or changed which one is current.
        if !self.loading_accounts && self.accounts_for != session.read(cx).user_id.as_ref() {
            self.edit = None;
            self.load_accounts(cx);
        }
        // The user's record lists every friend: only what is drawn is copied.
        let (me, history, name_color, has_presence, endpoint, show_frame, show_nameplate) = {
            let s = session.read(cx);
            let Some(me) = current_user(&s.current_user) else {
                return div().into_any_element();
            };
            let name_color = trust_color(me.trust, &s.preferences);
            (
                me,
                status_history(&s.current_user),
                name_color,
                presence_value(&s.current_user).is_some(),
                s.endpoint.clone(),
                s.pref_bool("showSidebarAvatarFrame", true),
                s.pref_bool("showSidebarNameplate", true),
            )
        };
        let dot = has_presence
            .then(|| status_dot(&me.presence, &me.status, &p))
            .flatten();
        let muted = p.get("content-tertiary");

        // `resolveFriendRowLocationState` for the current user.
        let presence = &me.presence;
        let location = if presence.kind == Kind::Active {
            String::new()
        } else {
            presence.location_tag(false, false)
        };
        let traveling = location == "traveling";
        let active_or_offline = matches!(presence.section(), Section::Active | Section::Offline);
        let show_location = !location.is_empty()
            && presence.kind != Kind::PendingOffline
            && (!active_or_offline || Place::parse(&location).is_real_instance || traveling);

        // `useDecorationHover`: the decorations play while hovered.
        let active = self.hovered;
        let frame_id = if show_frame { me.icon_frame.trim() } else { "" };
        let nameplate_id = if show_nameplate {
            me.nameplate.trim()
        } else {
            ""
        };
        let frame = (!frame_id.is_empty())
            .then(|| {
                profile_avatar_frame(
                    "self-header-frame",
                    frame_id,
                    active,
                    AVATAR,
                    &session,
                    window,
                    cx,
                )
            })
            .flatten();
        let nameplate = (!nameplate_id.is_empty())
            .then(|| {
                profile_nameplate(
                    "self-header-nameplate",
                    nameplate_id,
                    active,
                    p.get("vrcx-0-main-content-surface"),
                    10.,
                    &session,
                    window,
                    cx,
                )
            })
            .flatten();
        let mut avatar =
            UserStatusAvatar::sized(image_url(&me.icon_url, 64, &endpoint), AVATAR).dot(dot);
        if let Some(frame) = frame {
            avatar = avatar.frame(frame);
        }

        // The description: text that edits in place, or the editor.
        let description = me.status_description.clone();
        let description_row = match &self.edit {
            Some(edit) => div()
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.edit = None;
                        cx.notify();
                    }
                }))
                .child(TextInput::new(&edit.input).compact(20., text::XS, 16.))
                .into_any_element(),
            None => {
                let shown: SharedString = if description.is_empty() {
                    t("dialog.user.action.edit_social_status", cx)
                } else {
                    description.clone().into()
                };
                let seed = description.clone();
                Tooltip::new(
                    "self-description-tip",
                    div()
                        .id("self-description")
                        .h(px(16.))
                        .min_w(px(0.))
                        .truncate()
                        .cursor_text()
                        .rounded(radius_md())
                        .text_size(px(text::XS))
                        .line_height(px(16.))
                        .text_color(if description.is_empty() {
                            p.get("content-disabled")
                        } else {
                            p.get("content-secondary")
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.begin_edit(&seed, window, cx)
                        }))
                        .child(shown.clone()),
                    shown,
                )
                .into_any_element()
            }
        };

        let isolated = session
            .read(cx)
            .ancillary
            .pointer("/gameIsolationState/enabled")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let open_id = (me.id.clone(), me.shown_name().to_string());
        let avatar_button = div()
            .id("self-avatar")
            .flex_none()
            .cursor_pointer()
            .rounded_full()
            .on_click(move |_, window, cx| open_user(open_id.clone(), window, cx))
            .child(avatar);
        let name_menu = DropdownMenu::new(
            "self-menu",
            NameTrigger {
                name: me.shown_name().to_string(),
                color: name_color,
                muted,
                expanded: false,
                badge: isolated.then(|| {
                    (
                        t("game_isolation.badge", cx),
                        p.get("content-secondary"),
                        p.get("border"),
                    )
                }),
            },
        )
        .width(224.)
        .entries(action_entries(&session, &me, &history, &self.presets, cx));
        let location_row = show_location.then(|| {
            let traveling_to = if traveling {
                presence.traveling_tag()
            } else {
                String::new()
            };
            div()
                .flex()
                .h(px(16.))
                .min_w(px(0.))
                .items_center()
                .text_size(px(text::XS))
                .line_height(px(16.))
                .text_color(p.get("content-secondary"))
                .child(
                    Location::new("self-location", location.clone(), &session)
                        .traveling(traveling_to),
                )
        });

        let body = div()
            .id("self-header-body")
            .relative()
            .flex()
            .flex_1()
            .w_full()
            .min_w(px(0.))
            .items_center()
            .gap(px(10.))
            .mr(px(6.))
            .p(px(6.))
            .rounded(px(10.))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if this.hovered != *over {
                    this.hovered = *over;
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.refresh_presets(cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| this.refresh_presets(cx)),
            )
            .children(nameplate)
            .child(avatar_button)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(2.))
                    .child(name_menu)
                    .child(description_row)
                    .children(location_row),
            );
        // The menu wrapper takes the body's size, so it needs its own
        // `flex-1` to keep the `…` button at the right edge.
        let header = cx.weak_entity();
        let body = div().flex().flex_1().min_w(px(0.)).child(
            ContextMenu::deferred("self-header-context", body, move |_, cx| {
                header
                    .upgrade()
                    .map(|header| header.read(cx).context_entries(cx))
                    .unwrap_or_default()
            })
            .fill()
            .width(224.),
        );

        // `SidePanelSelfAccountMenu`: `w-9`, a ghost `icon-sm` `…`.
        let more = DropdownMenu::new(
            "self-account-menu",
            Tipped::new(
                "self-more-tip",
                Button::new("self-more", "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconSm)
                    .icon("ellipsis")
                    .text_color(p.get("muted-foreground")),
                t("side_panel.self_more_actions", cx),
            ),
        )
        .align(Align::End)
        .width(256.)
        .entries(account_entries(
            &session,
            &self.accounts,
            // A refresh keeps the list on show.
            self.loading_accounts && self.accounts.is_empty(),
            cx,
        ));

        div()
            .flex_none()
            .flex()
            .items_center()
            .ml(px(8.))
            .pt(px(16.))
            .pb(px(8.))
            // TSX `pl-2`, less 7px so the avatar lines up with the friend
            // rows below (their native padding differs from the web's).
            .pl(px(1.))
            .child(body)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .justify_center()
                    .w(px(36.))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.load_accounts(cx)),
                    )
                    .child(more),
            )
            .into_any_element()
    }
}
