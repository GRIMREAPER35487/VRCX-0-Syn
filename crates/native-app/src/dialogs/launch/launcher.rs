//! `launchService.ts`: the outward actions of the launch dialog. Each one
//! mirrors the web's: `launchVrchat` (the launch URL, the configured
//! arguments, the profile check, then `appStartGame` /
//! `appStartGameFromPath`), `attachRunningVrchat`, `selfInviteToInstance` and
//! the avatar switch that comes before joining. Nothing here runs unless a
//! button of the dialog (or a launch menu item) calls it.

use std::time::Duration;

use gpui::{AnyWindowHandle, App, AsyncApp, Entity, FutureExt as _};
use vrcx_0_application::game::{InstanceLaunchInput, InstanceLaunchMode, InstanceLaunchOutcome};
use vrcx_0_host_desktop::host_capabilities::{require_host_capability_supported, HostCapability};
use vrcx_0_host_desktop::process_status::{check_launch_profile, LaunchProfileCheck};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;

use super::model::{build_launch_arguments, AVATAR_SWITCH_TIMEOUT_MS};
use crate::backend::Backend;
use crate::entity::actions::{launch_location, toast};
use crate::entity::json;
use crate::entity::modal::{confirm, Confirm};
use crate::roster::Place;
use crate::session::Session;

/// What `launchVrchat` is asked to start.
#[derive(Clone, Debug, Default)]
pub(super) struct LaunchRequest {
    pub location: String,
    pub short_name: String,
    pub desktop_mode: bool,
    pub profile: Option<u64>,
    /// `beforeLaunch`: the avatar to switch to first.
    pub switch_avatar: Option<String>,
}

fn backend_of(session: &Entity<Session>, cx: &App) -> Option<Backend> {
    session.read(cx).backend.clone()
}

/// `selectAvatar` (`avatarSelectionService`): the VRChat call, which must
/// answer with the current user. A superseded answer is not an error.
async fn select_avatar(backend: &Backend, avatar_id: String) -> Result<(), String> {
    backend
        .call_async(move |h| async move {
            let outcome = h
                .avatars()
                .select(avatar_id.trim().to_string())
                .await
                .map_err(|e| e.to_string())?;
            let response = &outcome.response;
            if let Some(message) = json::response_error(
                response.status,
                &response.data,
                "VRChat avatar request failed",
            ) {
                return Err(message);
            }
            if !outcome.applied {
                return Ok(());
            }
            let user: serde_json::Value =
                serde_json::from_str(&outcome.response.data).unwrap_or(serde_json::Value::Null);
            if !json::s(Some(&user), "id").is_empty() {
                Ok(())
            } else {
                Err("VRChat avatar selection returned an invalid current user.".to_string())
            }
        })
        .await
        .unwrap_or_else(|| Err("runtime stopped".into()))
}

/// `switchAvatarBeforeJoin`: the avatar is selected within three seconds or
/// joining is paused; the success toast follows.
pub(super) async fn switch_avatar(
    backend: &Backend,
    avatar_id: String,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    let selecting = select_avatar(backend, avatar_id)
        .with_timeout(
            Duration::from_millis(AVATAR_SWITCH_TIMEOUT_MS),
            cx.background_executor(),
        )
        .await;
    match selecting {
        Err(_) => Err(cx.update(|cx| t("dialog.launch.avatar_switch.timeout", cx).to_string())),
        Ok(Err(message)) => Err(message),
        Ok(Ok(())) => {
            cx.update(|cx| {
                toast(
                    ToastKind::Success,
                    t("dialog.avatar.success.avatar_selected", cx),
                    cx,
                )
            });
            Ok(())
        }
    }
}

/// The join's short name: the given one, else the location's own.
fn join_token(parsed_short_name: String, short_name: &str) -> String {
    match short_name.trim() {
        "" => parsed_short_name,
        given => given.to_string(),
    }
}

/// `runJoinAction` (`appVrchatInstanceJoin`).
async fn join(
    backend: &Backend,
    location: String,
    short_name: String,
    mode: InstanceLaunchMode,
) -> Result<InstanceLaunchOutcome, String> {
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

/// `attachRunningVrchat`: opens the instance in the running game, or sends a
/// self invite with its two toasts when it cannot.
pub(super) async fn attach_running(
    backend: &Backend,
    location: &str,
    short_name: &str,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    let parsed = Place::parse(location);
    let token = join_token(parsed.short_name, short_name);
    match join(
        backend,
        launch_location(location),
        token,
        InstanceLaunchMode::Auto,
    )
    .await?
    {
        InstanceLaunchOutcome::Opened => Ok(()),
        InstanceLaunchOutcome::SelfInvited => {
            cx.update(|cx| {
                toast(
                    ToastKind::Warning,
                    t(
                        "common.error.failed_open_instance_in_vrchat_falling_back_to_self_invite",
                        cx,
                    ),
                    cx,
                );
                toast(ToastKind::Success, t("message.invite.self_sent", cx), cx);
            });
            Ok(())
        }
        InstanceLaunchOutcome::Failed { reason } => Err(reason),
    }
}

/// `selfInviteToInstance`: no toast, the failure is the reason.
pub(super) async fn self_invite(
    backend: &Backend,
    location: &str,
    short_name: &str,
) -> Result<(), String> {
    let parsed = Place::parse(location);
    if parsed.world_id.is_empty() || parsed.instance_id.is_empty() {
        return Err("Cannot self invite: location is not a concrete instance.".into());
    }
    let token = join_token(parsed.short_name, short_name);
    match join(
        backend,
        launch_location(location),
        token,
        InstanceLaunchMode::SelfInviteOnly,
    )
    .await?
    {
        InstanceLaunchOutcome::SelfInvited => Ok(()),
        InstanceLaunchOutcome::Failed { reason } => Err(reason),
        InstanceLaunchOutcome::Opened => Err("VRChat action failed.".into()),
    }
}

/// What the first step of `launchVrchat` found.
struct Prepared {
    arguments: String,
    path_override: String,
    check: LaunchProfileCheck,
}

/// `launchVrchat`, to the check of the running profiles: the launch URL
/// (`appVrchatInstanceLaunchUrl`), the configured arguments and path,
/// `appCheckGameLaunchProfile`.
async fn prepare(backend: &Backend, request: &LaunchRequest) -> Option<Prepared> {
    let location = request.location.trim().to_string();
    let short_name = request.short_name.trim().to_string();
    let (profile, desktop) = (request.profile, request.desktop_mode);
    backend
        .call_async(move |h| async move {
            let url = h
                .instance_launch()
                .vrc_launch_url(&location, &short_name)
                .await;
            let configured = h.config_string("launchArguments", "");
            let path_override = h
                .config_string("vrcLaunchPathOverride", "")
                .trim()
                .to_string();
            let arguments = build_launch_arguments(&url, &configured, profile, desktop);
            let to_check = arguments.clone();
            let check = tokio::task::spawn_blocking(move || check_launch_profile(&to_check))
                .await
                .unwrap_or(LaunchProfileCheck::Unknown);
            Prepared {
                arguments,
                path_override,
                check,
            }
        })
        .await
}

/// `launchVrchat`: starts the game into the instance. `done` gets whether
/// the game was started (`false` when the user declined the confirm), or
/// the failure. Only a button of the dialog (or a launch menu item) calls
/// this.
pub(super) fn launch_vrchat(
    session: &Entity<Session>,
    request: LaunchRequest,
    handle: AnyWindowHandle,
    done: impl FnOnce(Result<bool, String>, &mut App) + 'static,
    cx: &mut App,
) {
    // `requireHostCapabilitySupported('gameLaunch')`.
    if let Err(error) = require_host_capability_supported(HostCapability::GameLaunch) {
        return done(Err(error.to_string()), cx);
    }
    let Some(backend) = backend_of(session, cx) else {
        return done(Err("not signed in".into()), cx);
    };
    cx.spawn(async move |cx| {
        let Some(prepared) = prepare(&backend, &request).await else {
            return cx.update(|cx| done(Err("runtime stopped".into()), cx));
        };
        let check = prepared.check;
        cx.update(|cx| match check {
            // `confirmLaunchProfile`.
            LaunchProfileCheck::AlreadyRunning { profile } => done(
                Err(t_with(
                    "dialog.launch.profile.already_running",
                    &[("profile", profile.to_string())],
                    cx,
                )
                .to_string()),
                cx,
            ),
            LaunchProfileCheck::Available => start(backend, request, prepared, done, cx),
            LaunchProfileCheck::Unknown => {
                let options = Confirm {
                    details: String::new(),
                    title: t("host.launch_dialog.modal.launch_vrchat", cx).to_string(),
                    description: t(
                        "host.launch_dialog.modal.vrchat_is_already_running_continue_launching_this_instance",
                        cx,
                    )
                    .to_string(),
                    confirm_text: t("host.launch_dialog.modal.launch", cx).to_string(),
                    cancel_text: t("common.actions.cancel", cx).to_string(),
                    destructive: false,
                };
                // The window is gone: nothing to ask, nothing started.
                let _ = handle.update(cx, move |_, window, cx| {
                    confirm(
                        options,
                        move |ok, _, cx| {
                            if ok {
                                start(backend, request, prepared, done, cx);
                            } else {
                                done(Ok(false), cx);
                            }
                        },
                        window,
                        cx,
                    );
                });
            }
        });
    })
    .detach();
}

/// The rest of `launchVrchat`: the avatar switch (`beforeLaunch`), then the
/// game (`appStartGame`, or `appStartGameFromPath` with a custom path).
fn start(
    backend: Backend,
    request: LaunchRequest,
    prepared: Prepared,
    done: impl FnOnce(Result<bool, String>, &mut App) + 'static,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        if let Some(avatar) = request.switch_avatar.clone() {
            if let Err(message) = switch_avatar(&backend, avatar, cx).await {
                return cx.update(|cx| done(Err(message), cx));
            }
        }
        let Prepared {
            arguments,
            path_override,
            ..
        } = prepared;
        let custom_path = !path_override.is_empty();
        let started = backend
            .call(move |h| {
                if custom_path {
                    h.start_game_from_path(path_override, arguments)
                        .map_err(|e| e.to_string())
                } else {
                    vrcx_0_host_desktop::game_launch::start_game(&arguments)
                        .map_err(|e| e.to_string())
                }
            })
            .await
            .unwrap_or_else(|| Err("runtime stopped".into()));
        cx.update(|cx| match started {
            Ok(true) => {
                toast(
                    ToastKind::Success,
                    t("common.label.vrchat_launched", cx),
                    cx,
                );
                done(Ok(true), cx)
            }
            Ok(false) => done(
                Err(if custom_path {
                    "Failed to launch VRChat from the configured custom path."
                } else {
                    "Failed to find VRChat. Configure a custom launch path in launch options."
                }
                .to_string()),
                cx,
            ),
            Err(message) => done(Err(message), cx),
        });
    })
    .detach();
}
