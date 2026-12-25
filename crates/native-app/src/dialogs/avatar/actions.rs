//! The avatar dialog's outward actions (`createAvatarDialogActions`,
//! `createAvatarModerationActions`): each behind the confirm the web shows,
//! then the same backend call, with `actionStatus` set while it runs.

use std::future::Future;
use std::sync::Arc;

use gpui::{App, Context, Entity, WeakEntity, Window};
use serde_json::{json, Value};
use vrcx_0_contracts::vrchat_api::VrchatResponse;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use super::{s, AvatarDialog, GalleryLoad, DIALOG_ID};
pub(super) use crate::entity::actions::error_text;
use crate::entity::actions::{copy_text, toast};
use crate::entity::favorite_menu::{FavoriteKind, FavoriteMenu, FavoriteMenuStyle};
use crate::entity::json::{response_error, response_json};
use crate::entity::modal::{confirm, Confirm};
use crate::revisions::{self, Topic};

pub(super) type Host = Arc<DesktopRuntimeHostState>;
/// Runs in the app, so its toast and announcements happen even if the dialog
/// was closed meanwhile; [`settle`] reaches the dialog.
pub(super) type Done<T> = Box<dyn FnOnce(Result<T, String>, &WeakEntity<AvatarDialog>, &mut App)>;

/// Sets `actionStatus` when idle; false when something is running.
pub(super) fn begin(this: &Entity<AvatarDialog>, status: &str, cx: &mut App) -> bool {
    this.update(cx, |d, cx| {
        if d.busy() {
            return false;
        }
        d.action_status = status.to_string();
        cx.notify();
        true
    })
}

pub(super) fn finish(d: &mut AvatarDialog, cx: &mut Context<AvatarDialog>) {
    d.action_status = "idle".into();
    cx.notify();
}

/// Changes the dialog, if still open, and ends the running action.
pub(super) fn settle(
    this: &WeakEntity<AvatarDialog>,
    cx: &mut App,
    f: impl FnOnce(&mut AvatarDialog, &mut Context<AvatarDialog>),
) {
    let _ = this.update(cx, |d, cx| {
        f(d, cx);
        finish(d, cx);
    });
}

/// Runs `f` on the backend, then `done`.
pub(super) fn run<T, F, Fut>(this: &Entity<AvatarDialog>, f: F, done: Done<T>, cx: &mut App)
where
    T: Send + 'static,
    F: FnOnce(Host) -> Fut + Send + 'static,
    Fut: Future<Output = Result<T, String>> + Send + 'static,
{
    run_then(this, f, done, false, cx);
}

/// [`run`] for a call that changes your avatars: bumps [`Topic::Avatars`]
/// when it succeeds, also when the dialog was closed meanwhile.
fn run_change<T, F, Fut>(this: &Entity<AvatarDialog>, f: F, done: Done<T>, cx: &mut App)
where
    T: Send + 'static,
    F: FnOnce(Host) -> Fut + Send + 'static,
    Fut: Future<Output = Result<T, String>> + Send + 'static,
{
    run_then(this, f, done, true, cx);
}

fn run_then<T, F, Fut>(
    this: &Entity<AvatarDialog>,
    f: F,
    done: Done<T>,
    changes: bool,
    cx: &mut App,
) where
    T: Send + 'static,
    F: FnOnce(Host) -> Fut + Send + 'static,
    Fut: Future<Output = Result<T, String>> + Send + 'static,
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
        cx.update(|cx| {
            if changes && result.is_ok() {
                revisions::bump(Topic::Avatars, cx);
            }
            done(result, &weak, cx);
        });
    })
    .detach();
}

/// The success toast for a translation key.
fn toast_ok(key: &str, cx: &mut App) {
    let text = t(key, cx);
    toast(ToastKind::Success, text, cx);
}

/// The failure toast: the backend's message, else the translated fallback.
fn toast_failed(error: &str, fallback_key: &str, cx: &mut App) {
    let text = error_text(error, fallback_key, cx);
    toast(ToastKind::Error, text, cx);
}

/// `avatar.name || avatar.id`.
pub(super) fn label(d: &AvatarDialog) -> String {
    let name = s(d.avatar.as_ref(), "name");
    if name.is_empty() {
        d.avatar_id.clone()
    } else {
        name.to_string()
    }
}

/// `confirm(...)`, then `then` when accepted; resets `actionStatus` when
/// cancelled.
fn confirm_then(
    this: &Entity<AvatarDialog>,
    options: Confirm,
    then: impl FnOnce(&Entity<AvatarDialog>, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let this = this.clone();
    confirm(
        options,
        move |ok, window, cx| {
            if ok {
                then(&this, window, cx);
            } else {
                this.update(cx, finish);
            }
        },
        window,
        cx,
    );
}

/// `copyAvatarText`: `dialog.avatar.dynamic.value_copied`.
pub(super) fn copy_avatar_text(text: &str, label_key: &str, cx: &mut App) {
    if text.is_empty() {
        return;
    }
    let value = t(label_key, cx).to_string();
    let message = t_with(
        "dialog.avatar.dynamic.value_copied",
        &[("value", value)],
        cx,
    );
    copy_text(text, message, cx);
}

/// `<FavoriteActionMenu kind="avatar" entityId={avatar.id} entity={avatar} iconOnly />`
/// (`AvatarDialogHeaderActions`): the dialog's menu, created once with the
/// dialog; draw it with `.child(menu.clone())`.
pub(super) fn new_favorite_menu(cx: &mut App) -> Entity<FavoriteMenu> {
    FavoriteMenu::new(
        "avatar-dialog-favorite",
        FavoriteMenuStyle::IconButton,
        FavoriteKind::Avatar,
        "",
        false,
        cx,
    )
}

/// Points the menu at the open avatar; call when the avatar loads.
pub(super) fn sync_favorite_menu(
    menu: &Entity<FavoriteMenu>,
    id: &str,
    avatar: Option<&Value>,
    cx: &mut App,
) {
    FavoriteMenu::set_target(menu, id, avatar.cloned(), cx);
}

/// `refreshAvatarProfile`: a forced read.
pub(super) fn refresh(this: &Entity<AvatarDialog>, cx: &mut App) {
    if !begin(this, "refresh", cx) {
        return;
    }
    let (session, id) = {
        let d = this.read(cx);
        (d.session.clone(), d.avatar_id.clone())
    };
    let Some(request) = AvatarDialog::fetch(&session, id, true, cx) else {
        this.update(cx, finish);
        return;
    };
    let weak = this.downgrade();
    cx.spawn(async move |cx| {
        let result = request.await;
        cx.update(|cx| {
            match &result {
                Ok(avatar) => {
                    // The favorites hold their own copy of the card.
                    crate::favorites::avatar_refreshed(avatar, cx);
                    let me = session.read(cx).user_id.clone();
                    if !me.is_empty() && s(Some(avatar), "authorId") == me.as_ref() {
                        revisions::bump(Topic::Avatars, cx);
                    }
                    toast_ok("dialog.avatar.success.avatar_refreshed", cx)
                }
                Err(e) => toast_failed(e, "dialog.avatar.toast.failed_to_refresh_avatar", cx),
            }
            settle(&weak, cx, |d, cx| {
                let Ok(avatar) = result else {
                    return;
                };
                d.avatars_seen.mark();
                d.apply_update(avatar);
                d.detail.clear();
                d.read_cache();
                d.load_owned(cx);
                let menu = d.favorite.clone();
                sync_favorite_menu(&menu, &d.avatar_id, d.avatar.as_ref(), cx);
                d.gallery = GalleryLoad::Idle;
                d.load_analysis(cx);
            });
        });
    })
    .detach();
}

/// The message of a refused avatar request that carries none.
const REQUEST_FAILED: &str = "VRChat avatar request failed";

/// `selectCurrentAvatar` / `selectCurrentFallbackAvatar`: the VRChat call,
/// which must answer with the current user.
async fn select_call(h: Host, avatar_id: String, fallback: bool) -> Result<bool, String> {
    let outcome = if fallback {
        h.avatars().select_fallback(avatar_id).await
    } else {
        h.avatars().select(avatar_id).await
    }
    .map_err(|e| e.to_string())?;
    let response = &outcome.response;
    if let Some(message) = response_error(response.status, &response.data, REQUEST_FAILED) {
        return Err(message);
    }
    if !outcome.applied {
        return Ok(false);
    }
    let user: Value = serde_json::from_str(&outcome.response.data).unwrap_or(Value::Null);
    if s(Some(&user), "id").is_empty() {
        return Err("VRChat avatar selection returned an invalid current user.".into());
    }
    Ok(true)
}

/// `selectAvatar`.
pub(super) fn select(this: &Entity<AvatarDialog>, cx: &mut App) {
    if !this.read(cx).can_select(cx) || !begin(this, "selecting", cx) {
        return;
    }
    let id = this.read(cx).avatar_id.clone();
    run(
        this,
        move |h| select_call(h, id, false),
        Box::new(|result, this, cx| {
            match result {
                Ok(true) => {
                    toast_ok("dialog.avatar.success.avatar_selected", cx);
                }
                Ok(false) => {}
                Err(e) => {
                    toast_failed(&e, "dialog.avatar.toast.failed_to_select_avatar", cx);
                }
            }
            settle(this, cx, |_, _| {});
        }),
        cx,
    );
}

/// `selectFallbackAvatar`: behind a confirm.
pub(super) fn select_fallback(this: &Entity<AvatarDialog>, window: &mut Window, cx: &mut App) {
    if !this.read(cx).can_select_fallback() || !begin(this, "fallback", cx) {
        return;
    }
    let (id, name) = {
        let d = this.read(cx);
        (d.avatar_id.clone(), label(d))
    };
    let options = Confirm {
        details: String::new(),
        title: t("dialog.avatar.modal.select_fallback_avatar", cx).to_string(),
        description: t_with(
            "dialog.avatar.dynamic.use_value_as_your_vrchat_fallback_avatar",
            &[("value", name)],
            cx,
        )
        .to_string(),
        confirm_text: t("dialog.avatar.modal.select_fallback", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: false,
    };
    confirm_then(
        this,
        options,
        move |this, _, cx| {
            run_change(
                this,
                move |h| select_call(h, id, true),
                Box::new(|result, this, cx| {
                    match result {
                        Ok(true) => {
                            toast_ok("dialog.avatar.empty.fallback_avatar_updated", cx);
                        }
                        Ok(false) => {}
                        Err(e) => {
                            toast_failed(
                                &e,
                                "dialog.avatar.toast.failed_to_select_fallback_avatar",
                                cx,
                            );
                        }
                    }
                    settle(this, cx, |_, _| {});
                }),
                cx,
            );
        },
        window,
        cx,
    );
}

/// `updateReleaseStatus`: make public or private, behind a confirm.
pub(super) fn release_status(
    this: &Entity<AvatarDialog>,
    public: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if !this.read(cx).can_manage(cx) || !begin(this, "release-status", cx) {
        return;
    }
    let (id, name) = {
        let d = this.read(cx);
        (d.avatar_id.clone(), label(d))
    };
    let next = if public { "public" } else { "private" };
    let options = Confirm {
        details: String::new(),
        title: t(
            if public {
                "view.my_avatars.modal.make_avatar_public"
            } else {
                "view.my_avatars.modal.make_avatar_private"
            },
            cx,
        )
        .to_string(),
        description: name,
        confirm_text: t(
            if public {
                "dialog.avatar.actions.make_public"
            } else {
                "dialog.avatar.actions.make_private"
            },
            cx,
        )
        .to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: !public,
    };
    confirm_then(
        this,
        options,
        move |this, _, cx| {
            run_change::<Value, _, _>(
                this,
                move |h| async move {
                    let params = serde_json::from_value(json!({
                        "id": id,
                        "releaseStatus": next,
                    }))
                    .map_err(|e| e.to_string())?;
                    let response = h
                        .avatars()
                        .save(id, params)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, REQUEST_FAILED)
                },
                Box::new(move |result, this, cx| {
                    let saved = match result {
                        Ok(saved) => {
                            let text = t(
                                if public {
                                    "dialog.avatar.toast.avatar_made_public"
                                } else {
                                    "dialog.avatar.toast.avatar_made_private"
                                },
                                cx,
                            );
                            toast(ToastKind::Success, text, cx);
                            Some(saved)
                        }
                        Err(e) => {
                            toast_failed(
                                &e,
                                "dialog.avatar.toast.failed_to_update_avatar_release_status",
                                cx,
                            );
                            None
                        }
                    };
                    settle(this, cx, |d, _| {
                        let Some(saved) = saved else {
                            return;
                        };
                        if saved.is_object() {
                            d.apply_update(saved);
                        } else if let Some(map) = d.avatar.as_mut().and_then(Value::as_object_mut) {
                            map.insert("releaseStatus".into(), json!(next));
                        }
                    });
                }),
                cx,
            );
        },
        window,
        cx,
    );
}

/// `setAvatarBlock`: block or unblock, behind a confirm.
pub(super) fn set_block(
    this: &Entity<AvatarDialog>,
    enabled: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if this.read(cx).avatar_id.is_empty()
        || this.read(cx).is_current_avatar(cx)
        || !begin(this, "avatar-block", cx)
    {
        return;
    }
    let (id, name) = {
        let d = this.read(cx);
        (d.avatar_id.clone(), label(d))
    };
    let options = Confirm {
        details: String::new(),
        title: t(
            if enabled {
                "dialog.avatar.modal.block_avatar_title"
            } else {
                "dialog.avatar.modal.unblock_avatar_title"
            },
            cx,
        )
        .to_string(),
        description: name,
        confirm_text: t(
            if enabled {
                "dialog.avatar.modal.block"
            } else {
                "dialog.avatar.modal.unblock"
            },
            cx,
        )
        .to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: enabled,
    };
    confirm_then(
        this,
        options,
        move |this, _, cx| {
            run(
                this,
                move |h| async move {
                    let avatars = h.avatars();
                    let response = if enabled {
                        avatars.send_moderation(id).await
                    } else {
                        avatars.delete_moderation(id).await
                    }
                    .map_err(|e| e.to_string())?;
                    response_json(&response, REQUEST_FAILED).map(|_| ())
                },
                Box::new(move |result, this, cx| {
                    let done = result.is_ok();
                    match result {
                        Ok(()) => {
                            revisions::bump(Topic::Moderation, cx);
                            let text = t(
                                if enabled {
                                    "message.avatar.blocked"
                                } else {
                                    "dialog.avatar.toast.avatar_unblocked"
                                },
                                cx,
                            );
                            toast(ToastKind::Success, text, cx);
                        }
                        Err(e) => {
                            toast_failed(
                                &e,
                                "dialog.avatar.toast.failed_to_update_avatar_moderation",
                                cx,
                            );
                        }
                    }
                    settle(this, cx, |d, _| {
                        if done {
                            d.blocked = enabled;
                        }
                    });
                }),
                cx,
            );
        },
        window,
        cx,
    );
}

/// `updateAvatarImposter`: create, delete or regenerate, behind a confirm,
/// then a forced read of the avatar.
pub(super) fn imposter(
    this: &Entity<AvatarDialog>,
    action: &'static str,
    window: &mut Window,
    cx: &mut App,
) {
    if !this.read(cx).can_manage(cx) || !begin(this, "imposter", cx) {
        return;
    }
    let (id, name) = {
        let d = this.read(cx);
        (d.avatar_id.clone(), label(d))
    };
    // Title, confirm text, success, failure, destructive.
    let (title, confirm_text, success, failure, destructive) = match action {
        "create" => (
            "dialog.avatar.modal.create_impostor_title",
            "dialog.avatar.modal.create",
            "dialog.avatar.toast.impostor_queued_for_creation",
            "dialog.avatar.toast.failed_to_create_impostor",
            false,
        ),
        "delete" => (
            "dialog.avatar.modal.delete_impostor_title",
            "common.actions.delete",
            "dialog.avatar.toast.impostor_deleted",
            "dialog.avatar.toast.failed_to_delete_impostor",
            true,
        ),
        _ => (
            "dialog.avatar.modal.regenerate_impostor_title",
            "dialog.avatar.modal.regenerate",
            "dialog.avatar.toast.impostor_queued_for_regeneration",
            "dialog.avatar.toast.failed_to_regenerate_impostor",
            true,
        ),
    };
    let options = Confirm {
        details: String::new(),
        title: t(title, cx).to_string(),
        description: name,
        confirm_text: t(confirm_text, cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive,
    };
    confirm_then(
        this,
        options,
        move |this, _, cx| {
            run_change(
                this,
                move |h| async move {
                    let avatars = h.avatars();
                    let fail = |e: vrcx_0_runtime_host_desktop::Error| e.to_string();
                    let done = |response: VrchatResponse| {
                        response_json(&response, REQUEST_FAILED).map(|_| ())
                    };
                    match action {
                        "create" => done(avatars.create_impostor(id).await.map_err(fail)?)?,
                        "delete" => done(avatars.delete_impostor(id).await.map_err(fail)?)?,
                        _ => {
                            done(avatars.delete_impostor(id.clone()).await.map_err(fail)?)?;
                            // The delete went through: a failed create is
                            // still a change to announce.
                            let created = avatars.create_impostor(id).await.map_err(fail);
                            return Ok(created.and_then(done).err());
                        }
                    }
                    Ok(None)
                },
                Box::new(move |result: Result<Option<String>, String>, this, cx| {
                    let create_error = match result {
                        Ok(create_error) => create_error,
                        Err(e) => {
                            toast_failed(&e, failure, cx);
                            settle(this, cx, |_, _| {});
                            return;
                        }
                    };
                    // `refreshAvatarSnapshot({ force: true })`.
                    let request = this.upgrade().and_then(|d| {
                        let d = d.read(cx);
                        AvatarDialog::fetch(&d.session, d.avatar_id.clone(), true, cx)
                    });
                    let this = this.clone();
                    cx.spawn(async move |cx| {
                        let refreshed = match request {
                            Some(read) => read.await.ok(),
                            None => None,
                        };
                        cx.update(|cx| {
                            if let Some(e) = create_error {
                                toast_failed(&e, failure, cx);
                            } else {
                                let text = t(success, cx);
                                let text = if refreshed.is_none() {
                                    t_with(
                                        "dialog.avatar.toast.value_avatar_state_refresh_failed",
                                        &[("value", text.to_string())],
                                        cx,
                                    )
                                } else {
                                    text
                                };
                                toast(ToastKind::Success, text, cx);
                            }
                            settle(&this, cx, |d, _| {
                                if let Some(avatar) = refreshed {
                                    d.apply_update(avatar);
                                }
                            });
                        });
                    })
                    .detach();
                }),
                cx,
            );
        },
        window,
        cx,
    );
}

/// `deleteAvatar`: behind a destructive confirm; closes the dialog after.
pub(super) fn delete(this: &Entity<AvatarDialog>, window: &mut Window, cx: &mut App) {
    if !this.read(cx).can_manage(cx) || this.read(cx).busy() {
        return;
    }
    let (id, name) = {
        let d = this.read(cx);
        (d.avatar_id.clone(), label(d))
    };
    let options = Confirm {
        details: String::new(),
        title: t("dialog.avatar.modal.delete_avatar", cx).to_string(),
        description: name,
        confirm_text: t("common.actions.delete", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: true,
    };
    let this = this.clone();
    confirm(
        options,
        move |ok, window, cx| {
            if !ok || !begin(&this, "delete", cx) {
                return;
            }
            let handle = window.window_handle();
            run_change(
                &this,
                move |h| async move {
                    let response = h.avatars().delete(id).await.map_err(|e| e.to_string())?;
                    response_json(&response, REQUEST_FAILED).map(|_| ())
                },
                Box::new(move |result, this, cx| {
                    let deleted = result.is_ok();
                    match result {
                        Ok(()) => toast_ok("message.avatar.deleted", cx),
                        Err(e) => {
                            toast_failed(&e, "dialog.avatar.toast.failed_to_delete_avatar", cx);
                        }
                    }
                    // Only a dialog still there is closed.
                    settle(this, cx, |_, cx| {
                        if deleted {
                            cx.defer(move |cx| {
                                let _ = handle.update(cx, |_, window, cx| {
                                    super::super::host::close(DIALOG_ID, window, cx)
                                });
                            });
                        }
                    });
                }),
                cx,
            );
        },
        window,
        cx,
    );
}

/// `saveMemo`: `memo_save_avatar`, the dialog's memo and profile updated.
pub(super) fn save_memo(
    this: &Entity<AvatarDialog>,
    memo: String,
    cx: &mut App,
) -> gpui::Task<Result<(), String>> {
    let id = this.read(cx).avatar_id.clone();
    let backend = this.read(cx).session.read(cx).backend.clone();
    let weak = this.downgrade();
    cx.spawn(async move |cx| {
        let Some(backend) = backend else {
            return Err("not signed in".to_string());
        };
        let result = backend
            .call(move |h| {
                h.local_data()
                    .memo_save_avatar(id, memo)
                    .map(|r| r.memo)
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|| Err("runtime stopped".into()));
        let saved = match result {
            Ok(saved) => saved,
            Err(e) => {
                // The failure toast is this dialog's own
                // (`dialog.avatar.toast.failed_to_save_memo`).
                let shown = weak.update(cx, |_, cx| {
                    toast_failed(&e, "dialog.avatar.toast.failed_to_save_memo", cx);
                });
                // A closed dialog leaves it to the memo field.
                return if shown.is_ok() { Ok(()) } else { Err(e) };
            }
        };
        cx.update(|cx| {
            revisions::bump(Topic::EntityMemos, cx);
            let key = if saved.is_empty() {
                "dialog.avatar.toast.memo_cleared"
            } else {
                "dialog.avatar.toast.memo_saved"
            };
            toast_ok(key, cx);
        });
        let _ = weak.update(cx, |d, cx| {
            if let Some(map) = d.avatar.as_mut().and_then(Value::as_object_mut) {
                map.insert("$memo".into(), json!(saved));
            }
            d.memo = saved;
            cx.notify();
        });
        Ok(())
    })
}

// ------------------------------------------------------------ Cache

/// `resolveAssetBundleArgs` without an SDK version: the world dialog's
/// resolver reads the same fields from an avatar record.
pub(super) fn asset_args(avatar: &Value) -> Option<(String, i32, String, i32)> {
    crate::dialogs::world::asset_args(avatar)
}

/// `readAvatarCacheInfo`: `(in cache, size text, path)`.
pub(super) fn read_cache(avatar: &Value) -> (bool, String, String) {
    let Some((file_id, version, variant, variant_version)) = asset_args(avatar) else {
        return (false, String::new(), String::new());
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
    let text = if size > 0 {
        format!("{:.2} MB", size as f64 / 1_048_576.)
    } else {
        String::new()
    };
    (size > 0, text, path)
}

/// `openAvatarCacheFolder`.
pub(super) fn open_cache(this: &Entity<AvatarDialog>, cx: &mut App) {
    let path = this.read(cx).cache_path.clone();
    if path.is_empty() {
        return;
    }
    run(
        this,
        move |_| async move {
            vrcx_0_host_desktop::shell_actions::open_folder_and_select_item(&path, true)
                .map_err(|e| e.to_string())
        },
        Box::new(|result: Result<(), String>, _, cx| {
            if let Err(e) = result {
                toast_failed(
                    &e,
                    "dialog.avatar.toast.failed_to_open_avatar_cache_folder",
                    cx,
                );
            }
        }),
        cx,
    );
}

/// `deleteAvatarCache`.
pub(super) fn delete_cache(this: &Entity<AvatarDialog>, cx: &mut App) {
    let Some(avatar) = this.read(cx).avatar.clone() else {
        return;
    };
    if this.read(cx).busy() {
        return;
    }
    let Some(args) = asset_args(&avatar) else {
        toast(
            ToastKind::Error,
            t("dialog.avatar.error.avatar_cache_location_unavailable", cx),
            cx,
        );
        return;
    };
    if !begin(this, "cache", cx) {
        return;
    }
    let wanted = this.read(cx).avatar_id.clone();
    run(
        this,
        move |_| async move {
            vrcx_0_host_desktop::asset_bundle_cache::delete_cache(&args.0, args.1, &args.2, args.3);
            Ok::<_, String>(read_cache(&avatar))
        },
        Box::new(move |result, this, cx| {
            let cache = match result {
                Ok(cache) => {
                    toast_ok("dialog.avatar.success.avatar_cache_deleted", cx);
                    Some(cache)
                }
                Err(e) => {
                    toast_failed(&e, "dialog.avatar.toast.failed_to_delete_avatar_cache", cx);
                    None
                }
            };
            let _ = this.update(cx, |d, cx| {
                if d.action_status == "cache" {
                    finish(d, cx);
                }
                if d.avatar_id != wanted {
                    return;
                }
                if let Some((in_cache, size, path)) = cache {
                    d.set_cache(in_cache, size, path);
                    cx.notify();
                }
            });
        }),
        cx,
    );
}
