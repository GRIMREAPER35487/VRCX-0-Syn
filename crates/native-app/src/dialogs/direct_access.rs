//! Direct access (`services/directAccessService.ts` `directAccessParse`,
//! `QuickSearchProvider` `performDirectAccess`): opens what pasted text
//! points at (ids, VRChat / VRCX-0 links, short names, group codes).
//! Parsing is `vrcx_0_core::direct_access`; the short name and group code
//! lookups are `app__direct_access_resolve`. Quick search shares
//! [`detect`] and [`open`] / [`open_from_clipboard`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gpui::{App, Window};
use vrcx_0_contracts::vrchat_requests::GroupSearchParams;
use vrcx_0_core::direct_access::{
    group_from_short_code, instance_from_short_name, parse_direct_access, DirectAccessResolution,
    DirectAccessTarget,
};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::{ToastKind, ToastOptions};
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use crate::backend::Backend;
use crate::entity::actions::{self, AvatarTarget, EntityActions, LaunchDialogTarget, WorldTarget};
use crate::entity::AppSession;
use crate::gallery::model::response_json;

/// `busy` in `QuickSearchProvider`: one direct access at a time.
static BUSY: AtomicBool = AtomicBool::new(false);
const TOAST_KEY: &str = "direct-access";

/// `directAccessParse(input, 'detect')`: whether the text is openable,
/// without any lookup.
pub fn detect(input: &str) -> bool {
    parse_direct_access(input.trim()).detected
}

/// What the pasted text needs from the API before it can open.
fn needs_lookup(resolution: &DirectAccessResolution) -> bool {
    matches!(
        resolution.target,
        Some(
            DirectAccessTarget::InstanceShortName { .. }
                | DirectAccessTarget::GroupShortCode { .. }
        )
    )
}

/// The API lookup for a short name or group code.
async fn lookup(
    host: Arc<DesktopRuntimeHostState>,
    target: Option<DirectAccessTarget>,
) -> Result<Option<DirectAccessTarget>, String> {
    let remote = host.vrchat_remote();
    match target {
        Some(DirectAccessTarget::InstanceShortName { short_name }) => {
            let response = remote
                .search_instance_short_name(short_name.clone())
                .await
                .map_err(|e| e.to_string())?;
            let json = response_json(
                response.status,
                &response.data,
                "Resolving the short name failed",
            )?;
            Ok(instance_from_short_name(&json, &short_name))
        }
        Some(DirectAccessTarget::GroupShortCode { short_code }) => {
            let response = remote
                .search_groups_strict(GroupSearchParams {
                    query: Some(short_code.clone()),
                    ..GroupSearchParams::default()
                })
                .await
                .map_err(|e| e.to_string())?;
            let json = response_json(
                response.status,
                &response.data,
                "Searching the group code failed",
            )?;
            Ok(group_from_short_code(&json, &short_code))
        }
        _ => Ok(None),
    }
}

/// `app__direct_access_resolve` with `lookup`: short names and group codes
/// are resolved through the API.
pub(crate) async fn resolve(
    backend: Backend,
    input: String,
) -> Result<DirectAccessResolution, String> {
    let mut resolution = parse_direct_access(input.trim());
    if !needs_lookup(&resolution) {
        return Ok(resolution);
    }
    let target = resolution.target.clone();
    let looked_up = backend
        .call_async(move |h| lookup(h, target))
        .await
        .unwrap_or_else(|| Err("runtime stopped".to_string()))?;
    resolution.target = looked_up;
    Ok(resolution)
}

/// `openDirectAccessTarget`: opens the dialog for a resolved target.
/// `false` for short names and codes the lookup could not resolve.
fn open_target(target: DirectAccessTarget, window: &mut Window, cx: &mut App) -> bool {
    match target {
        DirectAccessTarget::User { user_id } => {
            actions::open_user((user_id, String::new()), window, cx);
            true
        }
        DirectAccessTarget::Avatar { avatar_id } => {
            actions::open_avatar(
                AvatarTarget {
                    avatar_id,
                    ..Default::default()
                },
                window,
                cx,
            );
            true
        }
        DirectAccessTarget::Group {
            group_id, title, ..
        } => {
            actions::open_group((group_id, title), window, cx);
            true
        }
        DirectAccessTarget::World {
            world_id,
            title,
            launch,
        } => {
            actions::open_world(
                WorldTarget {
                    target: world_id,
                    title,
                    ..Default::default()
                },
                window,
                cx,
            );
            if let Some(launch) = launch {
                actions::launch_dialog(
                    LaunchDialogTarget {
                        tag: launch.location,
                        short_name: launch.short_name,
                        launch_token: launch.launch_token,
                        world_name: String::new(),
                    },
                    window,
                    cx,
                );
            }
            true
        }
        DirectAccessTarget::InstanceShortName { .. }
        | DirectAccessTarget::GroupShortCode { .. } => false,
    }
}

/// `openDirectAccess(input)`: the quick search's open row and every
/// `actions.direct_access` caller.
pub fn open(input: String, window: &mut Window, cx: &mut App) {
    perform(Some(input), window, cx);
}

/// `openDirectAccessFromClipboard` (Ctrl+D).
pub fn open_from_clipboard(window: &mut Window, cx: &mut App) {
    perform(None, window, cx);
}

/// `performDirectAccess`: closes the palette, shows "Opening", resolves and
/// opens; on failure the palette comes back with the text and an error.
fn perform(input: Option<String>, window: &mut Window, cx: &mut App) {
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    let backend = session.read(cx).backend.clone();
    if !session.read(cx).ready() || BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    super::quick_search::close(window, cx);
    let toaster = cx
        .try_global::<EntityActions>()
        .and_then(|a| a.toaster.clone());
    if let Some(toaster) = &toaster {
        let title = t("prompt.direct_access_omni.message.opening", cx);
        toaster.update(cx, |toaster, cx| {
            toaster.show(
                ToastOptions::new(ToastKind::Loading, title).key(TOAST_KEY),
                cx,
            );
        });
    }
    let handle = window.window_handle();
    let from_clipboard = input.is_none();
    let value = input.unwrap_or_default().trim().to_string();
    cx.spawn(async move |cx| {
        let mut value = value;
        if from_clipboard {
            value = cx.update(|cx| {
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default()
                    .trim()
                    .to_string()
            });
        }
        let resolved = match (&backend, value.is_empty()) {
            (Some(backend), false) => resolve(backend.clone(), value.clone()).await,
            _ => Ok(DirectAccessResolution::default()),
        };
        cx.update(|cx| {
            BUSY.store(false, Ordering::Release);
            if let Some(toaster) = cx
                .try_global::<EntityActions>()
                .and_then(|a| a.toaster.clone())
            {
                toaster.update(cx, |toaster, cx| toaster.dismiss_key(TOAST_KEY, cx));
            }
            let target = resolved.ok().and_then(|r| r.target);
            let _ = handle.update(cx, |_, window, cx| {
                let opened = target.is_some_and(|target| open_target(target, window, cx));
                if opened {
                    return;
                }
                super::quick_search::reopen_with_retry(value.clone(), window, cx);
                if !value.is_empty() {
                    actions::toast(
                        ToastKind::Error,
                        t("prompt.direct_access_omni.description_failed", cx),
                        cx,
                    );
                }
            });
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_ids_and_links_but_not_bare_names() {
        assert!(detect("usr_00000000-0000-0000-0000-000000000000"));
        assert!(detect("  grp_00000000-0000-0000-0000-000000000000 "));
        assert!(detect("https://vrc.group/ABC.1234"));
        assert!(!detect("hello"));
        assert!(!detect(""));
    }

    #[test]
    fn only_short_names_and_codes_need_a_lookup() {
        assert!(needs_lookup(&parse_direct_access("ABC.1234")));
        assert!(!needs_lookup(&parse_direct_access(
            "usr_00000000-0000-0000-0000-000000000000"
        )));
        assert!(!needs_lookup(&parse_direct_access("")));
    }
}
