//! What entity pieces do when clicked: toasts, the clipboard, instance
//! actions through the backend (`instanceActionService`), and the dialog
//! openers (`dialogService`), which the shell registers as the dialogs are
//! built. Until a dialog is registered its opener does nothing.

use std::rc::Rc;

use gpui::{App, ClipboardItem, Entity, Global, SharedString, Window};
use vrcx_0_application::game::{InstanceLaunchInput, InstanceLaunchMode, InstanceLaunchOutcome};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::{ToastKind, Toaster};

use crate::session::Session;

type Hook<A> = Option<Rc<dyn Fn(A, &mut Window, &mut App)>>;

/// `openWorldDialog`'s target: a world id or an instance tag, with the
/// title to show while it loads.
#[derive(Clone, Debug, Default)]
pub struct WorldTarget {
    pub target: String,
    pub title: String,
    /// `initialAction`: open the new-instance form (self-inviting when
    /// `Some(true)`).
    pub new_instance: Option<bool>,
    /// `initialNewInstanceDefaults`: group id, group access type, group
    /// name, region.
    pub defaults: Option<(String, String, String, String)>,
}

/// `openAvatarDialog`'s target: the avatar id, the title to show while it
/// loads and the `seedData` (a profile already at hand).
#[derive(Clone, Debug, Default)]
pub struct AvatarTarget {
    pub avatar_id: String,
    pub title: String,
    pub seed: Option<serde_json::Value>,
}

/// The app's dialog openers and the toaster. Set once by the shell.
#[derive(Default)]
pub struct EntityActions {
    pub toaster: Option<Entity<Toaster>>,
    /// `openWorldDialog`.
    pub open_world: Hook<WorldTarget>,
    /// `openGroupDialog`: group id and title.
    pub open_group: Hook<(String, String)>,
    /// `openUserDialog`: user id and title.
    pub open_user: Hook<(String, String)>,
    /// `openAvatarDialog`.
    pub open_avatar: Hook<AvatarTarget>,
    /// `useLocationPreviousInstancesDialog`: the location, world name and
    /// whether to open the exact instance's info (`showExactPreviousInstanceInfo`).
    pub previous_instances: Hook<(String, String, bool)>,
    /// `directAccessParse`: a pasted id, URL or short name.
    pub direct_access: Hook<String>,
    /// `openImagePreview`: url and title.
    pub image_preview: Hook<(String, String)>,
    /// `launchVrchat(location, shortName, desktopMode)`.
    pub launch: Hook<(String, String, bool)>,
    /// `showLaunchDialog(tag, shortName, launchToken, { worldName })`.
    pub launch_dialog: Hook<LaunchDialogTarget>,
    /// `boopPrompt` then `deliverFriendBoop` (`BoopEmojiDialog`): user id
    /// and label.
    pub boop: Hook<(String, String)>,
    /// `router.push(path)`: switch the shell to a nav route key such as
    /// `notification` or `favorite-friend`. Set by the shell.
    pub navigate: Hook<String>,
}

/// What `showLaunchDialog` opens.
#[derive(Clone, Debug, Default)]
pub struct LaunchDialogTarget {
    pub tag: String,
    pub short_name: String,
    pub launch_token: String,
    pub world_name: String,
}

impl Global for EntityActions {}

fn actions(cx: &App) -> Option<&EntityActions> {
    cx.try_global::<EntityActions>()
}

/// `toast.add({ type, title })`.
pub fn toast(kind: ToastKind, title: impl Into<SharedString>, cx: &mut App) {
    if let Some(toaster) = actions(cx).and_then(|a| a.toaster.clone()) {
        let title = title.into();
        toaster.update(cx, |t, cx| {
            t.add(kind, title, None, cx);
        });
    }
}

/// `toast.add({ title, position })`: a toast in the given stack.
pub fn toast_at(
    kind: ToastKind,
    title: impl Into<SharedString>,
    position: vrcx_0_native_kit::panels::ToastPosition,
    cx: &mut App,
) {
    if let Some(toaster) = actions(cx).and_then(|a| a.toaster.clone()) {
        let options = vrcx_0_native_kit::panels::ToastOptions::new(kind, title).position(position);
        toaster.update(cx, |t, cx| {
            t.show(options, cx);
        });
    }
}

/// `copyTextToClipboard(text, { successMessage })`.
pub fn copy_text(text: &str, success: impl Into<SharedString>, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
    toast(ToastKind::Success, success, cx);
}

macro_rules! opener {
    ($name:ident, $field:ident, $arg:ty) => {
        pub fn $name(arg: $arg, window: &mut Window, cx: &mut App) {
            if let Some(hook) = actions(cx).and_then(|a| a.$field.clone()) {
                hook(arg, window, cx);
            }
        }
    };
}

opener!(open_world, open_world, WorldTarget);
opener!(open_group, open_group, (String, String));
opener!(open_user, open_user, (String, String));
opener!(open_avatar, open_avatar, AvatarTarget);
opener!(
    previous_instances,
    previous_instances,
    (String, String, bool)
);
opener!(direct_access, direct_access, String);
opener!(image_preview, image_preview, (String, String));
opener!(launch, launch, (String, String, bool));
opener!(launch_dialog, launch_dialog, LaunchDialogTarget);
opener!(boop, boop, (String, String));
opener!(navigate, navigate, String);

/// `runJoinAction`: `appVrchatInstanceJoin` with a mode.
async fn join(
    session: &Entity<Session>,
    location: String,
    short_name: String,
    mode: InstanceLaunchMode,
    cx: &mut gpui::AsyncApp,
) -> Result<InstanceLaunchOutcome, String> {
    let backend = session
        .read_with(cx, |s, _| s.backend.clone())
        .ok_or_else(|| "not signed in".to_string())?;
    backend
        .call_async(move |h| async move {
            h.instance_launch()
                .join(InstanceLaunchInput {
                    location: location.trim().to_string(),
                    short_name: short_name.trim().to_string(),
                    mode,
                })
                .await
                .map_err(|e| e.to_string())
        })
        .await
        .unwrap_or_else(|| Err("runtime stopped".into()))
}

/// `resolveLaunchLocation`: `world:instance`, or the world alone.
pub fn launch_location(location: &str) -> String {
    let place = crate::roster::Place::parse(location);
    if place.world_id.is_empty() {
        return location.trim().to_string();
    }
    if place.instance_id.is_empty() {
        place.world_id
    } else {
        format!("{}:{}", place.world_id, place.instance_id)
    }
}

/// `selfInviteToInstance` with its toasts (`Location`'s self invite):
/// success `message.invite.self_sent`, else the reason or
/// `component.location.toast.failed_to_send_self_invite`.
pub fn self_invite(location: &str, short_name: &str, session: &Entity<Session>, cx: &mut App) {
    self_invite_then(location, short_name, session, |_| {}, cx)
}

/// [`self_invite`], then `done` (`setBusy('')`).
pub fn self_invite_then(
    location: &str,
    short_name: &str,
    session: &Entity<Session>,
    done: impl FnOnce(&mut App) + 'static,
    cx: &mut App,
) {
    let place = crate::roster::Place::parse(location);
    if place.world_id.is_empty() || place.instance_id.is_empty() {
        return done(cx);
    }
    let location = launch_location(location);
    let short_name = if short_name.trim().is_empty() {
        place.short_name
    } else {
        short_name.trim().to_string()
    };
    let session = session.clone();
    cx.spawn(async move |cx| {
        let result = join(
            &session,
            location,
            short_name,
            InstanceLaunchMode::SelfInviteOnly,
            cx,
        )
        .await;
        cx.update(|cx| match result {
            Ok(InstanceLaunchOutcome::SelfInvited) => {
                toast(ToastKind::Success, t("message.invite.self_sent", cx), cx)
            }
            Ok(InstanceLaunchOutcome::Failed { reason }) => toast(ToastKind::Error, reason, cx),
            Ok(_) => toast(ToastKind::Error, "VRChat action failed.", cx),
            Err(_) => toast(
                ToastKind::Error,
                t("component.location.toast.failed_to_send_self_invite", cx),
                cx,
            ),
        });
        cx.update(done);
    })
    .detach();
}

/// `LaunchModeContextMenuGroup`'s "Open in game" (`tryOpenLaunchLocation`):
/// asks the running game to open the instance.
pub fn open_in_game(location: &str, short_name: &str, session: &Entity<Session>, cx: &mut App) {
    open_in_game_then(location, short_name, session, |_| {}, cx)
}

/// [`open_in_game`], then `done`.
pub fn open_in_game_then(
    location: &str,
    short_name: &str,
    session: &Entity<Session>,
    done: impl FnOnce(&mut App) + 'static,
    cx: &mut App,
) {
    let location = location.trim().to_string();
    if location.is_empty() || !location.contains(':') {
        return done(cx);
    }
    let short_name = if short_name.trim().is_empty() {
        crate::roster::Place::parse(&location).short_name
    } else {
        short_name.trim().to_string()
    };
    let session = session.clone();
    cx.spawn(async move |cx| {
        let result = join(
            &session,
            location,
            short_name,
            InstanceLaunchMode::OpenOnly,
            cx,
        )
        .await;
        cx.update(|cx| {
            let key = match result {
                Ok(InstanceLaunchOutcome::Opened) => {
                    return toast(
                        ToastKind::Success,
                        t("dialog.instance.success.vrchat_launch_request_sent", cx),
                        cx,
                    );
                }
                _ => "dialog.instance.error.unable_to_open_this_instance_in_vrchat",
            };
            toast(ToastKind::Error, t(key, cx), cx);
        });
        cx.update(done);
    })
    .detach();
}

/// The error's text, or the translated `fallback` when it is empty.
pub fn error_text(error: &str, fallback: &str, cx: &App) -> String {
    if error.trim().is_empty() {
        t(fallback, cx).to_string()
    } else {
        error.to_string()
    }
}
