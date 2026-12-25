//! The world dialog's outward actions (`useWorldActions`,
//! `useWorldDialogOwnerActions`, `WorldRatingMenuItems`): each behind the
//! confirm the web shows, then the same backend call, with `actionStatus`
//! set while it runs.

use std::rc::Rc;

use gpui::{App, AppContext as _, Context, Entity, WeakEntity, Window};
use serde_json::{json, Value};
use vrcx_0_contracts::vrchat_requests::WorldRatingValue;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;

use super::{response_json, s, Cache, WorldDialog, DIALOG_ID};
pub(super) use crate::entity::actions::error_text;
use crate::entity::actions::{copy_text, toast};
use crate::entity::compare::extract_file_id;
use crate::entity::favorite_menu::{FavoriteKind, FavoriteMenu, FavoriteMenuStyle};
use crate::entity::memo::SaveMemo;
use crate::entity::modal::{confirm, Confirm};
use crate::revisions::{self, Topic};

/// `<FavoriteActionMenu kind="world" entityId={world.id} entity={world} iconOnly />`
/// (`WorldDialogHeaderSection`): the dialog's menu, created once with the
/// dialog; draw it with `.child(menu.clone())`.
pub(super) fn new_favorite_menu(cx: &mut App) -> Entity<FavoriteMenu> {
    FavoriteMenu::new(
        "world-dialog-favorite",
        FavoriteMenuStyle::IconButton,
        FavoriteKind::World,
        "",
        false,
        cx,
    )
}

/// Points the menu at the open world; call when the world loads.
pub(super) fn sync_favorite_menu(
    menu: &Entity<FavoriteMenu>,
    id: &str,
    world: Option<&Value>,
    cx: &mut App,
) {
    FavoriteMenu::set_target(menu, id, world.cloned(), cx);
}

/// Sets `actionStatus` when idle; false when something is running.
pub(super) fn begin(this: &Entity<WorldDialog>, status: &str, cx: &mut App) -> bool {
    this.update(cx, |d, cx| {
        if d.busy() {
            return false;
        }
        d.action_status = status.to_string();
        cx.notify();
        true
    })
}

/// `setActionStatus('idle')` from outside the dialog's own closures.
pub(super) fn end(this: &Entity<WorldDialog>, cx: &mut App) {
    this.update(cx, finish);
}

/// The "New instance" items: `openNewInstanceDialog(followUp, seed)`.
pub(super) fn new_instance(
    this: &Entity<WorldDialog>,
    follow_up: bool,
    seed: Option<super::instance_model::Seed>,
    window: &mut Window,
    cx: &mut App,
) {
    super::new_instance::begin(this, follow_up, seed, window, cx);
}

fn finish(d: &mut WorldDialog, cx: &mut Context<WorldDialog>) {
    d.action_status = "idle".into();
    cx.notify();
}

/// The world's name, else its id.
fn name_or_id(d: &WorldDialog) -> String {
    let w = d.world.as_ref();
    crate::entity::compare::name_or_id(s(w, "name"), s(w, "id"))
}

/// `copyWorldText`: `dialog.world.dynamic.value_copied`.
pub(super) fn copy_world_text(text: &str, label_key: &str, cx: &mut App) {
    if text.is_empty() {
        return;
    }
    let value = t(label_key, cx).to_string();
    let message = t_with("dialog.world.dynamic.value_copied", &[("value", value)], cx);
    copy_text(text, message, cx);
}

/// `onCopyVrcxWorldUrl`: the share text, then `registerWorldOpenShare`.
pub(super) fn copy_vrcx_url(this: &Entity<WorldDialog>, cx: &mut App) {
    let d = this.read(cx);
    let (id, name) = (d.world_id(), s(d.world.as_ref(), "name").to_string());
    let url = super::header::vrcx_url(&id);
    if url.is_empty() {
        return;
    }
    let text = t_with(
        "dialog.world.info.vrcx_share_text",
        &[("name", name), ("url", url)],
        cx,
    );
    copy_world_text(&text, "dialog.world.info.vrcx_url", cx);
    run_here(
        this,
        move |h| async move { h.register_world_open_share(id).await },
        |_, _, _| {},
        cx,
    );
}

/// Runs `f` on the backend, then `done` on the dialog.
fn run_here<T, F, Fut>(
    this: &Entity<WorldDialog>,
    f: F,
    done: impl FnOnce(&mut WorldDialog, T, &mut Context<WorldDialog>) + 'static,
    cx: &mut App,
) where
    T: Send + 'static,
    F: FnOnce(std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>) -> Fut
        + Send
        + 'static,
    Fut: std::future::Future<Output = T> + Send + 'static,
{
    this.update(cx, |d, cx| d.run(cx, f, done));
}

/// [`run_here`] for a change: `done` runs in the app, so its announcement and
/// toast happen even if the dialog was closed meanwhile; it reaches the
/// dialog through the weak handle.
fn run_change<T, F, Fut>(
    this: &Entity<WorldDialog>,
    f: F,
    done: impl FnOnce(Result<T, String>, &WeakEntity<WorldDialog>, &mut App) + 'static,
    cx: &mut App,
) where
    T: Send + 'static,
    F: FnOnce(std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>) -> Fut
        + Send
        + 'static,
    Fut: std::future::Future<Output = Result<T, String>> + Send + 'static,
{
    let backend = this.read(cx).session.read(cx).backend.clone();
    let weak = this.downgrade();
    cx.spawn(async move |cx| {
        let result = match backend {
            Some(backend) => backend
                .call_async(f)
                .await
                .unwrap_or_else(|| Err("runtime stopped".into())),
            None => Err("not signed in".into()),
        };
        cx.update(|cx| done(result, &weak, cx));
    })
    .detach();
}

/// `refreshWorldProfile`.
pub(super) fn refresh(this: &Entity<WorldDialog>, cx: &mut App) {
    if this.read(cx).world.is_none() || !begin(this, "refresh", cx) {
        return;
    }
    let id = this.read(cx).profile_id.clone();
    run_change(
        this,
        move |h| async move {
            let world = super::fetch_world(h.clone(), id, true).await?;
            // The favorites draw their own copy of the card.
            if world.is_object() {
                h.refresh_favorite_world_card(&world).await;
            }
            Ok(world)
        },
        |result: Result<Value, String>, this, cx| {
            let world = match result {
                Ok(world) if world.is_object() => {
                    revisions::bump(Topic::Worlds, cx);
                    toast(
                        ToastKind::Success,
                        t("dialog.world.success.world_refreshed", cx),
                        cx,
                    );
                    Some(world)
                }
                Ok(_) => None,
                Err(e) => {
                    let text = error_text(&e, "dialog.world.toast.failed_to_refresh_world", cx);
                    toast(ToastKind::Error, text, cx);
                    None
                }
            };
            let _ = this.update(cx, |d, cx| {
                finish(d, cx);
                let Some(world) = world else {
                    return;
                };
                d.world = Some(world);
                d.detail.clear();
                d.after_world(cx);
                let menu = d.favorite.clone();
                sync_favorite_menu(&menu, &d.profile_id, d.world.as_ref(), cx);
                // Already fresh here.
                d.worlds_seen.mark();
            });
        },
        cx,
    );
}

/// `updateHomeLocation`: confirm, then `homeLocation` through
/// `appVrchatCurrentUserUpdate`.
pub(super) fn home(this: &Entity<WorldDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    let user_id = d.current_user_id(cx);
    let world_id = d.world_id();
    if d.world.is_none() || user_id.is_empty() || world_id.is_empty() {
        return;
    }
    let is_home = d.is_home_world(cx);
    let label = name_or_id(d);
    let session = d.session.clone();
    if !begin(this, "home", cx) {
        return;
    }
    let options = Confirm {
        details: String::new(),
        title: t(
            if is_home {
                "dialog.world.modal.reset_home_world"
            } else {
                "dialog.world.modal.make_home_world"
            },
            cx,
        )
        .to_string(),
        description: if is_home {
            t("dialog.world.action.reset_your_vrchat_home_location", cx).to_string()
        } else {
            t_with(
                "dialog.world.dynamic.set_value_as_your_vrchat_home_world",
                &[("value", label)],
                cx,
            )
            .to_string()
        },
        confirm_text: t(
            if is_home {
                "dialog.world.actions.reset_home"
            } else {
                "dialog.world.actions.make_home"
            },
            cx,
        )
        .to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: false,
    };
    let this = this.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if !ok {
                this.update(cx, finish);
                return;
            }
            let next = if is_home { String::new() } else { world_id };
            let task = crate::dialogs::social_status::save_user(
                &session,
                json!({ "homeLocation": next }),
                if is_home {
                    "dialog.world.toast.home_world_reset"
                } else {
                    "message.world.home_updated"
                },
                "dialog.world.toast.failed_to_update_home_world",
                cx,
            );
            cx.spawn(async move |cx| {
                task.await;
                this.update(cx, finish);
            })
            .detach();
        },
        window,
        cx,
    );
}

// ------------------------------------------------------------ Cache

/// `defaultWorldCacheInfo` / `readWorldCacheInfo`.
pub(super) fn read_cache(world: &Value) -> Cache {
    let Some((file_id, version, variant, variant_version)) = asset_args(world) else {
        return Cache::default();
    };
    let result = vrcx_0_host_desktop::asset_bundle_cache::check_vrchat_cache(
        &file_id,
        version,
        &variant,
        variant_version,
    );
    let value = serde_json::to_value(result).unwrap_or(Value::Null);
    let size = value.get("Item1").and_then(Value::as_i64).unwrap_or(-1);
    let path = value
        .get("Item3")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Cache {
        in_cache: size > 0,
        size: if size > 0 {
            format!("{:.2} MB", size as f64 / 1_048_576.)
        } else {
            String::new()
        },
        path,
    }
}

/// `resolveWorldAssetBundleArgs` without an SDK version: the last
/// Windows package with a standard or security variant, else the world's
/// own `assetUrl`. Avatars use it the same way.
pub(crate) fn asset_args(world: &Value) -> Option<(String, i32, String, i32)> {
    let packages = world
        .get("unityPackages")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let selected = packages.iter().rev().find(|p| {
        s(Some(p), "platform") == "standalonewindows"
            && matches!(s(Some(p), "variant"), "" | "standard" | "security")
    });
    let asset_url = match selected {
        Some(p) if !s(Some(p), "assetUrl").is_empty() => s(Some(p), "assetUrl"),
        _ => s(Some(world), "assetUrl"),
    };
    let file_id = Some(extract_file_id(asset_url)).filter(|id| !id.is_empty())?;
    let version: i32 = extract_file_version(asset_url, file_id)?;
    let variant = match selected.map(|p| s(Some(p), "variant")) {
        None | Some("") | Some("standard") => "security".to_string(),
        Some(v) => v.to_string(),
    };
    Some((
        file_id.to_string(),
        version,
        variant,
        extract_variant_version(asset_url),
    ))
}

/// `extractFileVersion`: the number after `/file_…/`.
fn extract_file_version(url: &str, file_id: &str) -> Option<i32> {
    let marker = format!("/{file_id}/");
    let rest = &url[url.find(&marker)? + marker.len()..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// `extractVariantVersion`: the `v` query parameter, else 0.
fn extract_variant_version(url: &str) -> i32 {
    url.split_once('?')
        .map(|(_, query)| query.split('#').next().unwrap_or(""))
        .and_then(|query| {
            query
                .split('&')
                .filter_map(|pair| pair.split_once('='))
                .find(|(k, _)| *k == "v")
                .and_then(|(_, v)| v.parse().ok())
        })
        .unwrap_or(0)
}

/// `openWorldCacheFolder`.
pub(super) fn open_cache(this: &Entity<WorldDialog>, cx: &mut App) {
    let path = this.read(cx).cache.path.clone();
    if path.is_empty() {
        return;
    }
    run_here(
        this,
        move |_| async move {
            vrcx_0_host_desktop::shell_actions::open_folder_and_select_item(&path, true)
                .map_err(|e| e.to_string())
        },
        |_, result: Result<(), String>, cx| {
            if let Err(e) = result {
                let text = error_text(
                    &e,
                    "dialog.world.toast.failed_to_open_world_cache_folder",
                    cx,
                );
                toast(ToastKind::Error, text, cx);
            }
        },
        cx,
    );
}

/// `deleteWorldCache`.
pub(super) fn delete_cache(this: &Entity<WorldDialog>, cx: &mut App) {
    let Some(world) = this.read(cx).world.clone() else {
        return;
    };
    if !begin(this, "cache", cx) {
        return;
    }
    let wanted = this.read(cx).profile_id.clone();
    run_change(
        this,
        move |_| async move {
            let args = asset_args(&world).ok_or_else(String::new)?;
            vrcx_0_host_desktop::asset_bundle_cache::delete_cache(&args.0, args.1, &args.2, args.3);
            Ok::<Cache, String>(read_cache(&world))
        },
        move |result, this, cx| {
            let cache = match result {
                Ok(cache) => {
                    toast(
                        ToastKind::Success,
                        t("dialog.world.success.world_cache_deleted", cx),
                        cx,
                    );
                    Some(cache)
                }
                Err(e) if e.is_empty() => {
                    toast(
                        ToastKind::Error,
                        t("dialog.world.error.world_cache_location_unavailable", cx),
                        cx,
                    );
                    None
                }
                Err(e) => {
                    let text =
                        error_text(&e, "dialog.world.toast.failed_to_delete_world_cache", cx);
                    toast(ToastKind::Error, text, cx);
                    None
                }
            };
            let _ = this.update(cx, |d, cx| {
                if d.action_status == "cache" {
                    finish(d, cx);
                }
                if let Some(cache) = cache.filter(|_| d.profile_id == wanted) {
                    d.cache = cache;
                    cx.notify();
                }
            });
        },
        cx,
    );
}

// ------------------------------------------------------------ Owner actions

/// `updateWorldPublication`.
pub(super) fn publish(this: &Entity<WorldDialog>, next: bool, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    if d.world.is_none() || !d.can_manage(cx) || d.busy() {
        return;
    }
    let (world_id, label) = (d.world_id(), name_or_id(d));
    let options = Confirm {
        details: String::new(),
        title: t(
            if next {
                "dialog.world.modal.publish_world"
            } else {
                "dialog.world.modal.unpublish_world"
            },
            cx,
        )
        .to_string(),
        description: label,
        confirm_text: t(
            if next {
                "dialog.world.actions.publish"
            } else {
                "dialog.world.actions.unpublish"
            },
            cx,
        )
        .to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: !next,
    };
    let this = this.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if !ok || !begin(&this, "publish-world", cx) {
                return;
            }
            run_change(
                &this,
                move |h| async move {
                    let response = if next {
                        h.worlds().publish(world_id).await
                    } else {
                        h.worlds().unpublish(world_id).await
                    }
                    .map_err(|e| e.to_string())?;
                    let world = response_json(&response, "VRChat world request failed")?;
                    h.refresh_favorite_world_card(&world).await;
                    Ok(world)
                },
                move |result: Result<Value, String>, this, cx| {
                    let world = match result {
                        Ok(json) => {
                            revisions::bump(Topic::Worlds, cx);
                            toast(
                                ToastKind::Success,
                                t(
                                    if next {
                                        "dialog.world.toast.world_published"
                                    } else {
                                        "dialog.world.toast.world_unpublished"
                                    },
                                    cx,
                                ),
                                cx,
                            );
                            Some(json)
                        }
                        Err(e) => {
                            let text = error_text(
                                &e,
                                "dialog.world.toast.failed_to_update_world_publication",
                                cx,
                            );
                            toast(ToastKind::Error, text, cx);
                            None
                        }
                    };
                    let _ = this.update(cx, |d, cx| {
                        finish(d, cx);
                        if let Some(Value::Object(mut object)) = world {
                            vrcx_0_core::entity_profile::shape_world_profile(&mut object);
                            d.world = Some(Value::Object(object));
                        }
                    });
                },
                cx,
            );
        },
        window,
        cx,
    );
}

/// `deleteWorldPersistentData`.
pub(super) fn delete_persistent(this: &Entity<WorldDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    let user_id = d.current_user_id(cx);
    if user_id.is_empty() || d.world.is_none() || d.busy() {
        return;
    }
    let (world_id, label) = (d.world_id(), name_or_id(d));
    let options = Confirm {
        details: String::new(),
        title: t("dialog.world.modal.delete_persistent_data", cx).to_string(),
        description: label,
        confirm_text: t("common.actions.delete", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: true,
    };
    let this = this.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if !ok || !begin(&this, "persistent-data", cx) {
                return;
            }
            run_change(
                &this,
                move |h| async move {
                    let response = h
                        .worlds()
                        .persistent_data_delete(user_id, world_id)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "VRChat world request failed").map(|_| ())
                },
                move |result: Result<(), String>, this, cx| {
                    let deleted = result.is_ok();
                    match result {
                        Ok(()) => {
                            toast(
                                ToastKind::Success,
                                t("dialog.world.success.world_persistent_data_deleted", cx),
                                cx,
                            );
                        }
                        Err(e) => {
                            let text = error_text(
                                &e,
                                "dialog.world.toast.failed_to_delete_world_persistent_data",
                                cx,
                            );
                            toast(ToastKind::Error, text, cx);
                        }
                    }
                    let _ = this.update(cx, |d, cx| {
                        finish(d, cx);
                        if !deleted {
                            return;
                        }
                        if let Some(world) = d.world.as_mut().and_then(Value::as_object_mut) {
                            world.insert("hasPersistData".into(), Value::Bool(false));
                        }
                        d.has_persist = false;
                    });
                },
                cx,
            );
        },
        window,
        cx,
    );
}

/// `deleteWorld`: closes the dialog when it is gone.
pub(super) fn delete_world(this: &Entity<WorldDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    if d.world.is_none() || !d.can_manage(cx) || d.busy() {
        return;
    }
    let (world_id, label) = (d.world_id(), name_or_id(d));
    let options = Confirm {
        details: String::new(),
        title: t("dialog.world.modal.delete_world", cx).to_string(),
        description: label,
        confirm_text: t("common.actions.delete", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: true,
    };
    let handle = window.window_handle();
    let this = this.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if !ok || !begin(&this, "delete", cx) {
                return;
            }
            run_change(
                &this,
                move |h| async move {
                    let deleted = world_id.clone();
                    let response = h
                        .worlds()
                        .delete(world_id)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "VRChat world request failed")?;
                    h.mark_favorite_world_card_deleted(&deleted).await;
                    Ok(())
                },
                move |result: Result<(), String>, this, cx| {
                    let deleted = result.is_ok();
                    match result {
                        Ok(()) => {
                            revisions::bump(Topic::Worlds, cx);
                            toast(
                                ToastKind::Success,
                                t("dialog.world.success.world_deleted", cx),
                                cx,
                            );
                        }
                        Err(e) => {
                            let text =
                                error_text(&e, "dialog.world.toast.failed_to_delete_world", cx);
                            toast(ToastKind::Error, text, cx);
                        }
                    }
                    // Only a dialog still there is closed: another world's
                    // may be open by now.
                    let _ = this.update(cx, |d, cx| {
                        finish(d, cx);
                        if deleted {
                            cx.defer(move |cx| {
                                let _ = cx.update_window(handle, |_, window, cx| {
                                    super::super::host::close(DIALOG_ID, window, cx)
                                });
                            });
                        }
                    });
                },
                cx,
            );
        },
        window,
        cx,
    );
}

/// `WorldRatingMenuItems.changeRating`.
pub(super) fn set_rating(this: &Entity<WorldDialog>, value: Option<&'static str>, cx: &mut App) {
    let d = this.read(cx);
    if d.rating_busy || d.profile_id.is_empty() {
        return;
    }
    let world_id = d.profile_id.clone();
    this.update(cx, |d, cx| {
        d.rating_busy = true;
        cx.notify();
    });
    let rating = value.map(|v| {
        if v == "like" {
            WorldRatingValue::Like
        } else {
            WorldRatingValue::Dislike
        }
    });
    run_change(
        this,
        move |h| async move {
            let response = h
                .worlds()
                .rating_set(world_id, rating)
                .await
                .map_err(|e| e.to_string())?;
            response_json(&response, "VRChat world request failed")
        },
        |result: Result<Value, String>, this, cx| {
            let rating = match result {
                Ok(json) => {
                    revisions::bump(Topic::EntityMemos, cx);
                    Some(
                        json.get("value")
                            .and_then(Value::as_str)
                            .filter(|v| *v == "like" || *v == "dislike")
                            .map(str::to_string),
                    )
                }
                Err(e) => {
                    let text = error_text(&e, "dialog.world.toast.failed_to_update_rating", cx);
                    toast(ToastKind::Error, text, cx);
                    None
                }
            };
            let _ = this.update(cx, |d, cx| {
                d.rating_busy = false;
                if rating.is_some() {
                    d.rating = rating;
                }
                cx.notify();
            });
        },
        cx,
    );
}

/// `saveMemo`: `memo_save_world`, then the saved text and its toast.
pub(super) fn save_memo(this: &Entity<WorldDialog>) -> SaveMemo {
    let this = this.clone();
    Rc::new(move |value: String, cx: &mut App| {
        let this = this.clone();
        let (backend, world_id) = {
            let d = this.read(cx);
            (d.session.read(cx).backend.clone(), d.world_id())
        };
        cx.spawn(async move |cx| {
            let Some(backend) = backend else {
                return Err("not signed in".to_string());
            };
            let result = backend
                .call(move |h| {
                    h.local_data()
                        .memo_save_world(world_id, value)
                        .map(|r| r.memo)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            match result {
                Ok(memo) => {
                    cx.update(|cx| {
                        revisions::bump(Topic::EntityMemos, cx);
                        let cleared = memo.is_empty();
                        this.update(cx, |d, cx| {
                            d.memo = memo;
                            cx.notify();
                        });
                        toast(
                            ToastKind::Success,
                            t(
                                if cleared {
                                    "dialog.world.toast.memo_cleared"
                                } else {
                                    "dialog.world.toast.memo_saved"
                                },
                                cx,
                            ),
                            cx,
                        );
                    });
                    Ok(())
                }
                Err(e) => Err(e),
            }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_url_parts() {
        let url = "https://api.vrchat.cloud/api/1/file/file_1a2b-3c/12/file?v=7";
        assert_eq!(extract_file_id(url), "file_1a2b-3c");
        assert_eq!(extract_file_version(url, "file_1a2b-3c"), Some(12));
        assert_eq!(extract_variant_version(url), 7);
        assert_eq!(extract_variant_version("https://x/y"), 0);
    }

    #[test]
    fn args_pick_the_last_windows_package() {
        let world = json!({
            "assetUrl": "",
            "unityPackages": [
                {"platform": "standalonewindows", "variant": "standard",
                 "assetUrl": "https://a/file/file_a/1/file"},
                {"platform": "android", "assetUrl": "https://a/file/file_b/2/file"},
                {"platform": "standalonewindows", "variant": "security",
                 "assetUrl": "https://a/file/file_c/3/file?v=5"}
            ]
        });
        assert_eq!(
            asset_args(&world),
            Some(("file_c".into(), 3, "security".into(), 5))
        );
    }
}
