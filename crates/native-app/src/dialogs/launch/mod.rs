//! The launch dialog (`components/hosts/LaunchDialogHost.tsx`,
//! `LaunchProfileOption.tsx`, `LaunchAvatarSwitch.tsx`): start VRChat into
//! an instance (VR or desktop), open it in the running game, self invite,
//! invite friends, and copy the links.
//!
//! Nothing goes out until a button is pressed: the three tiles and the self
//! invite run `launcher` (the outward steps of `launchService.ts`), and the
//! avatar switch before a join happens only when its row is open and a
//! different avatar is picked.
//!
//! Open it with [`open`] (a location), [`open_with`] (the instance the world
//! dialog just created) or the `EntityActions` hooks [`open_target`]
//! (`showLaunchDialog`) and [`quick_launch`] (`launchVrchat` without the
//! dialog).

mod avatar_switch;
mod launcher;
mod model;
mod profile;

use gpui::{
    div, prelude::*, AnyElement, App, Context, ElementId, Entity, FontWeight, SharedString, Window,
};
use gpui_component::input::InputState;
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, DropdownMenu, MenuEntry, MenuItem, Tooltip};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css_size, px};
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

use self::avatar_switch::{AvatarSwitch, CurrentAvatar};
use self::launcher::LaunchRequest;
pub use self::model::LaunchCreatedInstance;
use self::model::{
    action_launch_token, action_tag, can_invite_created, parse_launch_profile_settings,
    remember_launch_profile, vrcx_instance_deep_link, LaunchProfileSettings, DEFAULT_PROFILE_INPUT,
};
use self::profile::ProfileOption;
use super::chrome::{band, width_md};
use super::host;
use super::instance_invite::{self, InviteTarget};
use crate::entity::actions::{copy_text, error_text, toast, LaunchDialogTarget};
use crate::entity::friend_actions::can_invite;
use crate::entity::hover_card::AppSession;
use crate::entity::location::access_label;
use crate::revisions::{Seen, Topic};
use crate::roster::Place;
use crate::session::Session;

const DIALOG: &str = "launch";
/// `LAUNCH_PROFILE_CONFIG_KEY`: `{ [userId]: { open, history } }`.
const LAUNCH_PROFILE_CONFIG_KEY: &str = "launchProfileHistory";

/// What `showLaunchDialog` is given (`launchStore.launchDialog`).
#[derive(Clone, Debug, Default)]
pub struct LaunchTarget {
    pub tag: String,
    pub short_name: String,
    pub launch_token: String,
    pub world_name: String,
    /// `createdInstance`: set when the world dialog launches an instance it
    /// just created.
    pub created: Option<LaunchCreatedInstance>,
}

/// Opens the launch dialog for an instance location (`worldId:instanceId`).
pub fn open(session: &Entity<Session>, location: &str, window: &mut Window, cx: &mut App) {
    open_with(
        session,
        LaunchTarget {
            tag: location.trim().to_string(),
            ..Default::default()
        },
        window,
        cx,
    );
}

/// `showLaunchDialog(tag, shortName, launchToken, { worldName,
/// createdInstance })`.
pub fn open_with(
    session: &Entity<Session>,
    target: LaunchTarget,
    window: &mut Window,
    cx: &mut App,
) {
    let profile_input =
        vrcx_0_native_kit::input::input_state("", DEFAULT_PROFILE_INPUT, window, cx);
    let query = vrcx_0_native_kit::input::input_state(
        &t("dialog.launch.avatar_switch.search_placeholder", cx),
        "",
        window,
        cx,
    );
    let dialog = cx.new(|cx| {
        let favorites = session.read(cx).favorites_revision;
        LaunchDialog::new(session.clone(), target, profile_input, query, favorites)
    });
    let footer_dialog = dialog.clone();
    host::open(
        DIALOG,
        dialog.clone(),
        host::DialogSpec::popover(width_md).footer(move |_, cx| footer(&footer_dialog, cx)),
        window,
        cx,
    );
    LaunchDialog::load_profile(&dialog, window, cx);
    LaunchDialog::resolve_details(&dialog, cx);
}

/// The `EntityActions::launch_dialog` hook (`showLaunchDialog`).
pub fn open_target(target: LaunchDialogTarget, window: &mut Window, cx: &mut App) {
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    open_with(
        &session,
        LaunchTarget {
            tag: target.tag.trim().to_string(),
            short_name: target.short_name,
            launch_token: target.launch_token,
            world_name: target.world_name,
            created: None,
        },
        window,
        cx,
    );
}

/// The `EntityActions::launch` hook (`launchVrchat(location, shortName,
/// desktopMode)` without the dialog). Starts the game, so only a menu item
/// the user chose may call it.
pub fn quick_launch(
    (location, short_name, desktop_mode): (String, String, bool),
    window: &mut Window,
    cx: &mut App,
) {
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    let request = LaunchRequest {
        location: location.trim().to_string(),
        short_name: short_name.trim().to_string(),
        desktop_mode,
        profile: None,
        switch_avatar: None,
    };
    launcher::launch_vrchat(
        &session,
        request,
        window.window_handle(),
        |result, cx| {
            if let Err(message) = result {
                toast(ToastKind::Error, message, cx);
            }
        },
        cx,
    );
}

/// What `resolveLaunchDialogDetails` returned (`LaunchDialogDetails`).
#[derive(Clone, Debug, Default)]
struct Details {
    tag: String,
    location: String,
    url: String,
    short_name: String,
    launch_token: String,
    short_url: String,
}

/// The dialog's `useState`s.
struct LaunchDialog {
    session: Entity<Session>,
    target: LaunchTarget,
    details: Details,
    /// `loading`.
    loading: bool,
    /// `busy`: the running action's key, or empty.
    busy: &'static str,
    profile: ProfileOption,
    avatars: AvatarSwitch,
    /// Your avatars and favorites as the switch list was read.
    avatars_seen: Seen,
    favorites_revision: u64,
}

/// A snapshot of what the footer and the body derive their text from.
struct Inputs {
    session: Entity<Session>,
    target: LaunchTarget,
    details: Details,
    busy: &'static str,
    profile_invalid: bool,
}

/// What `LaunchDialogHost` computes from the details on every render.
struct View {
    tag: String,
    token: String,
    subtitle: String,
    instance_name: String,
    world_name: String,
    share_url: String,
    action_disabled: bool,
    launch_disabled: bool,
    invite_disabled: bool,
}

fn derive(inputs: &Inputs, cx: &mut App) -> View {
    let tag = action_tag(
        &inputs.details.location,
        &inputs.details.tag,
        inputs.target.created.as_ref(),
    );
    let token = action_launch_token(
        &inputs.details.launch_token,
        &inputs.details.short_name,
        inputs.target.created.as_ref(),
        &inputs.target.launch_token,
        &inputs.target.short_name,
    );
    let place = Place::parse(&tag);
    // `useLocationMetadata`: the hint, else the world's name once known.
    let hint = inputs.target.world_name.trim();
    let world_name = if !hint.is_empty() {
        hint.to_string()
    } else if place.world_id.is_empty() {
        String::new()
    } else {
        let names = inputs.session.read(cx).names.clone();
        names
            .world(&place.world_id, &inputs.session, cx)
            .unwrap_or_default()
    };
    let share_url = vrcx_instance_deep_link(
        &place.world_id,
        &place.instance_id,
        &inputs.details.short_name,
        &token,
    );
    let access = if place.access_type_name.is_empty() {
        String::new()
    } else {
        access_label(&place.access_type_name, cx)
    };
    let subtitle = [world_name.as_str(), access.as_str()]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" \u{b7} ");
    let subtitle = if subtitle.is_empty() {
        t("dialog.launch.subtitle_fallback", cx).to_string()
    } else {
        subtitle
    };
    let can_invite = {
        let s = inputs.session.read(cx);
        let user_id = s.user_id.to_string();
        let last = last_location(s);
        !tag.is_empty()
            && (can_invite(&tag, &user_id, &last, &s.group_instances)
                || can_invite_created(inputs.target.created.as_ref(), &user_id))
    };
    let busy = !inputs.busy.is_empty();
    let action_disabled = tag.is_empty() || busy;
    View {
        launch_disabled: action_disabled || inputs.profile_invalid,
        invite_disabled: !can_invite || busy,
        action_disabled,
        instance_name: place.instance_name,
        tag,
        token,
        subtitle,
        world_name,
        share_url,
    }
}

/// `currentUserLocation`: the game's location, else the current user's.
fn last_location(session: &Session) -> String {
    if !session.current_location.is_empty() {
        return session.current_location.clone();
    }
    let user = &session.current_user;
    ["$locationTag", "location"]
        .iter()
        .find_map(|key| {
            user.get(*key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("")
        .to_string()
}

impl LaunchDialog {
    fn new(
        session: Entity<Session>,
        target: LaunchTarget,
        profile_input: Entity<InputState>,
        query: Entity<InputState>,
        favorites_revision: u64,
    ) -> Self {
        Self {
            session,
            target,
            details: Details::default(),
            loading: false,
            busy: "",
            profile: ProfileOption::new(profile_input),
            avatars: AvatarSwitch::new(query),
            avatars_seen: Seen::new(Topic::Avatars),
            favorites_revision,
        }
    }

    fn inputs(&self, cx: &App) -> Inputs {
        Inputs {
            session: self.session.clone(),
            target: self.target.clone(),
            details: self.details.clone(),
            busy: self.busy,
            profile_invalid: self.profile.invalid(cx),
        }
    }

    /// The effect that reads the saved profile state when the dialog opens
    /// or the account changes (`[launchDialog.open, profileAccount]`).
    fn load_profile(this: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let session = this.read(cx).session.clone();
        let Some(backend) = session.read(cx).backend.clone() else {
            return;
        };
        let handle = window.window_handle();
        let this = this.clone();
        cx.spawn(async move |cx| {
            let loaded = backend
                .call(|h| h.config_string(LAUNCH_PROFILE_CONFIG_KEY, ""))
                .await;
            let Some(stored) = loaded else {
                return;
            };
            let stored: Value = serde_json::from_str(&stored).unwrap_or(Value::Null);
            let settings = parse_launch_profile_settings(&stored);
            cx.update(|cx| {
                let (input, first) = this.update(cx, |d, cx| {
                    // `profileAccount`: `currentUserId ?? ''`.
                    let account = d.session.read(cx).user_id.to_string();
                    d.profile.settings = settings;
                    d.profile.select_account(&account);
                    cx.notify();
                    let first = d
                        .profile
                        .history
                        .first()
                        .cloned()
                        .unwrap_or_else(|| DEFAULT_PROFILE_INPUT.to_string());
                    (d.profile.input.clone(), first)
                });
                let _ = handle.update(cx, |_, window, cx| {
                    input.update(cx, |s, cx| s.set_value(first, window, cx));
                });
            });
        })
        .detach();
    }

    /// `resolveLaunchDialogDetails`: the links, short name and launch token
    /// (`app__vrchat_instance_launch_details`).
    fn resolve_details(this: &Entity<Self>, cx: &mut App) {
        let (session, target) = {
            let d = this.read(cx);
            (d.session.clone(), d.target.clone())
        };
        if target.tag.is_empty() {
            return;
        }
        let Some(backend) = session.read(cx).backend.clone() else {
            return;
        };
        this.update(cx, |d, cx| {
            d.loading = true;
            cx.notify();
        });
        let this = this.clone();
        cx.spawn(async move |cx| {
            let tag = target.tag.clone();
            let details = backend
                .call_async(move |h| async move {
                    let d = h
                        .instance_launch()
                        .launch_details(
                            tag.trim(),
                            target.short_name.trim(),
                            target.launch_token.trim(),
                        )
                        .await;
                    Details {
                        tag: d.tag,
                        location: d.location,
                        url: d.url,
                        short_name: d.short_name,
                        launch_token: d.launch_token,
                        short_url: d.short_url,
                    }
                })
                .await;
            cx.update(|cx| {
                this.update(cx, |d, cx| {
                    d.loading = false;
                    match details {
                        Some(details) => d.details = details,
                        None => {
                            d.details = Details {
                                tag: d.target.tag.clone(),
                                location: d.target.tag.clone(),
                                ..Default::default()
                            };
                            let text = t(
                                "host.launch_dialog.toast.failed_to_resolve_launch_details",
                                cx,
                            );
                            toast(ToastKind::Error, text, cx);
                        }
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }

    // -------------------------------------------------------- Profile row

    /// `changeProfileOpen`: saved to this account's entry of
    /// `launchProfileHistory`.
    fn set_profile_open(&mut self, open: bool, cx: &mut Context<Self>) {
        let history = self.profile.history.clone();
        self.profile.list_open = false;
        self.save_profile_settings(LaunchProfileSettings { open, history }, cx);
        cx.notify();
    }

    /// `saveProfileSettings`: `setObject(LAUNCH_PROFILE_CONFIG_KEY, ...)`.
    fn save_profile_settings(&mut self, next: LaunchProfileSettings, cx: &mut Context<Self>) {
        let stored = self.profile.save(next);
        self.session.update(cx, |s, cx| {
            s.set_config(vec![(LAUNCH_PROFILE_CONFIG_KEY, stored)], cx)
        });
    }

    /// Choosing an earlier profile from the list.
    fn pick_profile(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let value = value.to_string();
        self.profile.list_open = false;
        self.profile.highlighted = None;
        self.profile
            .input
            .update(cx, |s, cx| s.set_value(value, window, cx));
        cx.notify();
    }

    // ------------------------------------------------------ Avatar switch

    /// `onOpenChange`: opening starts the (stale) queries.
    fn set_avatar_switch_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.avatars.open = open;
        if !open {
            self.avatars.picker_open = false;
        }
        if open && self.avatars.stale() {
            let this = cx.entity();
            cx.defer(move |cx| avatar_switch::load(&this, cx));
        }
        cx.notify();
    }

    fn toggle_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.avatars.picker_open = !self.avatars.picker_open;
        self.avatars.highlighted = None;
        if self.avatars.picker_open {
            self.avatars.scroll.set_offset(Default::default());
            let query = self.avatars.query.clone();
            query.update(cx, |s, cx| {
                s.set_value("", window, cx);
                s.focus(window, cx);
            });
        }
        cx.notify();
    }

    fn close_picker(&mut self, cx: &mut Context<Self>) {
        self.avatars.picker_open = false;
        self.avatars.highlighted = None;
        cx.notify();
    }

    /// `onValueChange`: the avatar to switch to before joining.
    fn pick_avatar(&mut self, id: &str, cx: &mut Context<Self>) {
        self.avatars.target = id.to_string();
        self.avatars.picker_open = false;
        self.avatars.highlighted = None;
        cx.notify();
    }

    fn step_avatar(&mut self, down: bool, cx: &mut Context<Self>) {
        let count = {
            let session = self.session.read(cx);
            avatar_switch::visible_ids_for(&self.avatars, session, cx).len()
        };
        if count == 0 {
            return;
        }
        self.avatars.highlighted = Some(match (self.avatars.highlighted, down) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(i), true) => (i + 1) % count,
            (Some(i), false) => (i + count - 1) % count,
        });
        self.avatars.follow.set(true);
        cx.notify();
    }

    fn pick_highlighted_avatar(&mut self, cx: &mut Context<Self>) {
        let ids = {
            let session = self.session.read(cx);
            avatar_switch::visible_ids_for(&self.avatars, session, cx)
        };
        if let Some(id) = self.avatars.highlighted.and_then(|i| ids.get(i)) {
            let id = id.clone();
            self.pick_avatar(&id, cx);
        }
    }

    /// `avatarSwitchValue` and the current avatar's id.
    fn avatar_value(&self, cx: &App) -> (String, String) {
        let current = CurrentAvatar::of(self.session.read(cx)).id;
        let value = if self.avatars.target.is_empty() {
            current.clone()
        } else {
            self.avatars.target.clone()
        };
        (value, current)
    }

    /// `switchAvatarBeforeJoin`'s condition: the row is open and holds a
    /// different avatar. The avatar to select, if any.
    fn avatar_to_switch(&self, cx: &App) -> Option<String> {
        let (value, current) = self.avatar_value(cx);
        (self.avatars.open && !value.is_empty() && value != current).then_some(value)
    }

    // ------------------------------------------------------------ Actions

    /// `runAction`: one at a time, not while the details load.
    fn begin(this: &Entity<Self>, key: &'static str, cx: &mut App) -> bool {
        this.update(cx, |d, cx| {
            if !d.busy.is_empty() || d.loading {
                return false;
            }
            d.busy = key;
            cx.notify();
            true
        })
    }

    /// `finally { setBusy('') }`.
    fn finish(this: &Entity<Self>, cx: &mut App) {
        this.update(cx, |d, cx| {
            d.busy = "";
            cx.notify();
        });
    }

    /// The `catch` of `runAction`.
    fn fail(this: &Entity<Self>, message: String, cx: &mut App) {
        let message = error_text(
            &message,
            "host.launch_dialog.toast.launch_action_failed",
            cx,
        );
        toast(ToastKind::Error, message, cx);
        Self::finish(this, cx);
    }

    /// `closeAfterAction`: closes the dialog.
    fn close(handle: gpui::AnyWindowHandle, cx: &mut App) {
        let _ = handle.update(cx, |_, window, cx| host::close(DIALOG, window, cx));
    }

    /// The VR and desktop tiles: `launchWithMode`.
    fn launch(
        this: &Entity<Self>,
        key: &'static str,
        desktop_mode: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !Self::begin(this, key, cx) {
            return;
        }
        let (inputs, profile, switch_avatar, history) = {
            let d = this.read(cx);
            (
                d.inputs(cx),
                d.profile.launch_profile(cx),
                d.avatar_to_switch(cx),
                d.profile.history.clone(),
            )
        };
        let view = derive(&inputs, cx);
        let session = inputs.session;
        let request = LaunchRequest {
            location: view.tag,
            short_name: view.token,
            desktop_mode,
            profile,
            switch_avatar,
        };
        let handle = window.window_handle();
        let done_dialog = this.clone();
        launcher::launch_vrchat(
            &session,
            request,
            handle,
            move |result, cx| match result {
                Ok(true) => {
                    if let Some(profile) = profile {
                        // `rememberLaunchProfile`, saved with the option open.
                        let next = remember_launch_profile(&history, profile);
                        done_dialog.update(cx, |d, cx| {
                            d.save_profile_settings(
                                LaunchProfileSettings {
                                    open: true,
                                    history: next,
                                },
                                cx,
                            );
                        });
                    }
                    Self::finish(&done_dialog, cx);
                    Self::close(handle, cx);
                }
                Ok(false) => Self::finish(&done_dialog, cx),
                Err(message) => Self::fail(&done_dialog, message, cx),
            },
            cx,
        );
    }

    /// The In-Game tile and Self Invite: `joinRunningGame`.
    fn join_running(this: &Entity<Self>, key: &'static str, window: &mut Window, cx: &mut App) {
        if !Self::begin(this, key, cx) {
            return;
        }
        let (inputs, switch_avatar) = {
            let d = this.read(cx);
            (d.inputs(cx), d.avatar_to_switch(cx))
        };
        let view = derive(&inputs, cx);
        let session = inputs.session;
        let Some(backend) = session.read(cx).backend.clone() else {
            return Self::fail(this, "not signed in".into(), cx);
        };
        let handle = window.window_handle();
        let this = this.clone();
        cx.spawn(async move |cx| {
            let result = async {
                if let Some(avatar) = switch_avatar {
                    launcher::switch_avatar(&backend, avatar, cx).await?;
                }
                if key == "attach" {
                    launcher::attach_running(&backend, &view.tag, &view.token, cx).await
                } else {
                    launcher::self_invite(&backend, &view.tag, &view.token).await
                }
            }
            .await;
            cx.update(|cx| match result {
                Ok(()) => {
                    Self::finish(&this, cx);
                    if key == "attach" {
                        Self::close(handle, cx);
                    }
                }
                Err(message) => Self::fail(&this, message, cx),
            });
        })
        .detach();
    }

    /// `copyField`: the value on the clipboard with its toast.
    fn copy_field(value: &str, label: &str, cx: &mut App) {
        if value.is_empty() {
            return;
        }
        let message = t_with(
            "host.launch_dialog.dynamic.value_copied",
            &[("value", label.to_string())],
            cx,
        );
        copy_text(value, message, cx);
    }
}

// ---------------------------------------------------------------- Footer

/// `DialogFooter`: Invite and Self Invite on the left, Share and the copy
/// menu on the right.
fn footer(dialog: &Entity<LaunchDialog>, cx: &mut App) -> AnyElement {
    let inputs = dialog.read(cx).inputs(cx);
    let view = derive(&inputs, cx);

    let invite_target = InviteTarget {
        location: view.tag.clone(),
        launch_token: view.token.clone(),
        world_name: view.world_name.clone(),
        endpoint: inputs.session.read(cx).endpoint.clone(),
    };
    let invite_session = inputs.session.clone();
    let invite = Button::new("launch-invite", t("dialog.launch.invite", cx))
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::Sm)
        .icon("user-plus")
        .disabled(view.invite_disabled)
        .on_click(move |_, window, cx| {
            instance_invite::open(&invite_session, invite_target.clone(), window, cx);
        });

    let self_dialog = dialog.clone();
    let self_busy = inputs.busy == "self-invite";
    let self_invite = Button::new(
        "launch-self-invite",
        t("dialog.launch.label.self_invite", cx),
    )
    .variant(ButtonVariant::Ghost)
    .size(ButtonSize::Sm)
    .icon("mail")
    .loading(self_busy)
    .disabled(view.action_disabled)
    .on_click(move |_, window, cx| {
        LaunchDialog::join_running(&self_dialog, "self-invite", window, cx)
    });

    let share_text = t_with(
        "dialog.world.info.vrcx_share_text",
        &[
            ("name", format!("{} #{}", view.subtitle, view.instance_name)),
            ("url", view.share_url.clone()),
        ],
        cx,
    )
    .to_string();
    let share_label = t("dialog.world.info.vrcx_url", cx).to_string();
    let share = Tooltip::new(
        "launch-share-tip",
        Button::new("launch-share", t("dialog.launch.share", cx))
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .icon("share-2")
            .disabled(view.share_url.is_empty())
            .on_click(move |_, _, cx| LaunchDialog::copy_field(&share_text, &share_label, cx)),
        t("dialog.launch.share_description", cx),
    );

    // The copy menu: the VRChat link, the short URL, the location.
    let copy_item = |value: String, label: String, cx: &App| -> MenuEntry {
        MenuItem::new(t_with(
            "accessibility.copy_value",
            &[("value", label.clone())],
            cx,
        ))
        .disabled(value.is_empty())
        .on_select(move |_, cx| LaunchDialog::copy_field(&value, &label, cx))
        .into()
    };
    let details = &inputs.details;
    let mut entries = vec![copy_item(
        details.url.clone(),
        t("dialog.launch.copy.vrchat_link", cx).to_string(),
        cx,
    )];
    if !details.short_url.is_empty() {
        entries.push(copy_item(
            details.short_url.clone(),
            t("dialog.launch.short_url", cx).to_string(),
            cx,
        ));
    }
    entries.push(MenuEntry::Separator);
    entries.push(copy_item(
        details.location.clone(),
        t("dialog.launch.copy.instance_id", cx).to_string(),
        cx,
    ));
    let more = hint_tooltip(
        "launch-more-tip",
        DropdownMenu::new(
            "launch-more",
            Button::new("launch-more-trigger", "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("ellipsis"),
        )
        .entries(entries)
        .align(Align::End),
        t("dialog.launch.more_copy_options", cx),
    );

    band(cx)
        .justify_between()
        .child(div().flex().gap(px(4.)).child(invite).child(self_invite))
        .child(div().flex().gap(px(2.)).child(share).child(more))
        .into_any_element()
}

// ------------------------------------------------------------------ Body

/// `LaunchTile`: an outline button with an icon over its label (and a
/// hint).
#[allow(clippy::too_many_arguments)]
fn tile(
    id: &'static str,
    icon_name: &'static str,
    label: String,
    hint: Option<String>,
    pending: bool,
    disabled: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let t_ = theme(cx);
    let p = t_.palette().clone();
    let dark = t_.is_dark();
    let (bg, hover) = if dark {
        (p.alpha("input", 32.), p.alpha("input", 64.))
    } else {
        (p.get("background"), p.get("accent"))
    };
    let fg = p.get("foreground");
    div()
        .id(ElementId::from(id))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .min_w_0()
        .px(px(8.))
        .py(px(12.))
        .rounded(radius_lg())
        .border_1()
        .border_color(if dark {
            p.get("input")
        } else {
            p.get("border")
        })
        .bg(bg)
        .text_color(fg)
        .text_size(px(text::SM))
        .font_weight(FontWeight::MEDIUM)
        .when(disabled, |el| el.opacity(0.5))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, window, cx| on_click(window, cx))
        })
        .child(if pending {
            spinner_sized((ElementId::from(id), "spinner"), 20., fg).into_any_element()
        } else {
            icon(icon_name, 20., fg).into_any_element()
        })
        .child(div().line_height(px(14.)).child(label))
        .children(hint.map(|hint| {
            div()
                .text_size(px(10.))
                .line_height(px(12.))
                .text_color(p.get("muted-foreground"))
                .font_weight(FontWeight::NORMAL)
                .child(hint)
        }))
        .into_any_element()
}

impl Render for LaunchDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // `profileAccount` changed while open: read the settings again.
        let account = self.session.read(cx).user_id.to_string();
        if self
            .profile
            .account
            .as_ref()
            .is_some_and(|loaded| *loaded != account)
        {
            self.profile.select_account(&account);
            let this = cx.entity();
            window.defer(cx, move |window, cx| {
                LaunchDialog::load_profile(&this, window, cx)
            });
        }
        // The switch list changed elsewhere: read it again, now when it is
        // open, else when it next opens.
        let favorites = self.session.read(cx).favorites_revision;
        if !self.avatars.fetching
            && (self.avatars_seen.changed() | (favorites != self.favorites_revision))
        {
            self.favorites_revision = favorites;
            if self.avatars.loaded_at.take().is_some() && self.avatars.open {
                let this = cx.entity();
                cx.defer(move |cx| avatar_switch::load(&this, cx));
            }
        }
        let this = cx.entity();
        let p = theme(cx).palette().clone();
        let inputs = self.inputs(cx);
        let view = derive(&inputs, cx);
        let busy = self.busy;
        let loading = self.loading;
        let game_running = self.session.read(cx).game_running;

        let header = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .min_w_0()
            .child(
                div()
                    .text_size(px(text::BASE))
                    .line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("dialog.launch.header", cx)),
            )
            .child(
                div()
                    .min_w_0()
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .child(SharedString::from(view.subtitle.clone())),
            );

        // The tile's id is also its busy key.
        let launch_tile =
            |id: &'static str, icon_name: &'static str, label: String, desktop: bool, cx: &App| {
                let dialog = this.clone();
                tile(
                    id,
                    icon_name,
                    label,
                    None,
                    busy == id,
                    view.launch_disabled,
                    move |window, cx| LaunchDialog::launch(&dialog, id, desktop, window, cx),
                    cx,
                )
            };
        let attach_dialog = this.clone();
        let tiles = div()
            .grid()
            .grid_cols(3)
            .gap(px(8.))
            .min_w_0()
            .when(loading, |el| el.opacity(0.6))
            .child(launch_tile(
                "launch-vr",
                "rectangle-goggles",
                t("dialog.launch.tile.vr", cx).to_string(),
                false,
                cx,
            ))
            .child(launch_tile(
                "launch-desktop",
                "monitor",
                t("dialog.launch.tile.desktop", cx).to_string(),
                true,
                cx,
            ))
            .child(tile(
                "launch-in-game",
                "gamepad-2",
                t("dialog.launch.tile.in_game", cx).to_string(),
                (!game_running).then(|| t("dialog.launch.tile.game_not_running", cx).to_string()),
                busy == "attach",
                view.action_disabled,
                move |window, cx| LaunchDialog::join_running(&attach_dialog, "attach", window, cx),
                cx,
            ));

        let (avatar_value, _) = self.avatar_value(cx);
        let avatar_row = self.session.clone().update(cx, |s, cx| {
            avatar_switch::render(
                &this,
                &self.avatars,
                s,
                &avatar_value,
                !busy.is_empty(),
                window,
                cx,
            )
        });
        // `sm:max-w-md` less the dialog's padding, the row's and the hint.
        let field_width = width_md(css_size(window.viewport_size())) - 32. - 30.;
        let profile_row = profile::render(&this, &self.profile, !busy.is_empty(), field_width, cx);

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .min_w_0()
            .child(header)
            .child(tiles)
            .child(avatar_row)
            .child(profile_row)
    }
}
