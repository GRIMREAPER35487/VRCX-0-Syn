//! Uploading a custom emoji or sticker: `useImageUploadIntake` (the
//! picker, the clipboard and a dropped file) and `confirmCroppedUpload`.
//!
//! Uploads go through the shared crop dialog (`dialogs::avatar::crop_dialog`),
//! square as in the TS.

use std::path::PathBuf;
use std::time::Duration;

use base64::Engine;
use gpui::{AppContext, ClipboardEntry, Context, PathPromptOptions};
use serde_json::{json, Value};
use vrcx_0_application::remote::MediaAssetUploadRequest;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;

use super::model::{Category, UploadTarget};
use super::InventoryPage;
use crate::dialogs::avatar::crop_dialog::{self, CropRequest, Done, UploadOptions};
use crate::entity::actions::toast;
use crate::entity::json::response_json;
use crate::gallery::emoji::{
    build_emoji_upload_params, parse_emoji_upload_settings, EmojiUploadSettings,
};
use crate::gallery::model::{
    prepend_unique, uploaded_record, validate_image_file, MAX_IMAGE_UPLOAD_BYTES,
};

/// `UPLOAD_TIMEOUT_MS`.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(30);

/// `uploadAsset`'s request for a target.
fn upload_request(
    target: UploadTarget,
    image_data: String,
    settings: &EmojiUploadSettings,
) -> Result<MediaAssetUploadRequest, String> {
    let value = match target {
        UploadTarget::Emojis => json!({
            "assetKind": "emojis",
            "imageData": image_data,
            "params": build_emoji_upload_params(settings),
        }),
        UploadTarget::Stickers => json!({ "assetKind": "stickers", "imageData": image_data }),
    };
    serde_json::from_value(value).map_err(|e| e.to_string())
}

/// The category whose custom tab a target uploads to.
fn category_of(target: UploadTarget) -> Category {
    match target {
        UploadTarget::Emojis => Category::Emojis,
        UploadTarget::Stickers => Category::Stickers,
    }
}

impl InventoryPage {
    /// The page can take an upload now (`enabled` and `activeTarget` of the
    /// intake).
    pub(super) fn intake_enabled(&self) -> bool {
        self.target.is_some()
            && self.uploading.is_none()
            && !self.upload_pending
            && !self.clipboard_pasting
            && self.active_tab().upload_target.is_some()
    }

    /// `ensureCanUpload`.
    fn ensure_can_upload(&self, cx: &mut Context<Self>) -> bool {
        if self.is_supporter(cx) {
            return true;
        }
        toast(ToastKind::Error, t("message.vrcplus.required", cx), cx);
        false
    }

    /// `beginUpload`: the file picker.
    pub(super) fn begin_upload(&mut self, target: UploadTarget, cx: &mut Context<Self>) {
        if !self.ensure_can_upload(cx) {
            return;
        }
        let Some(auth) = self.target.clone() else {
            return;
        };
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let path = match receiver.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => path,
                    None => return,
                },
                Ok(Err(error)) => {
                    let _ = this.update(cx, |_, cx| toast(ToastKind::Error, error.to_string(), cx));
                    return;
                }
                _ => return,
            };
            let _ = this.update(cx, |page, cx| page.read_and_request(path, target, auth, cx));
        })
        .detach();
    }

    /// A dropped file goes to the active tab (`useFileDropTarget`).
    pub(super) fn drop_upload(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let (Some(auth), Some(target), true) = (
            self.target.clone(),
            self.active_tab().upload_target,
            self.intake_enabled(),
        ) else {
            return;
        };
        self.read_and_request(path, target, auth, cx);
    }

    /// `readDroppedUploadImage`: reads the file, then the common request.
    fn read_and_request(
        &mut self,
        path: PathBuf,
        target: UploadTarget,
        auth: (String, String),
        cx: &mut Context<Self>,
    ) {
        self.upload_pending = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_spawn(async move {
                    let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    if let Err(problem) = validate_image_file(&name, size) {
                        return Ok::<_, String>(Err(problem));
                    }
                    std::fs::read(&path)
                        .map(|bytes| Ok((name, bytes)))
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                page.upload_pending = false;
                match read {
                    Err(error) => toast(ToastKind::Error, error, cx),
                    Ok(Err(problem)) => {
                        toast(ToastKind::Error, t(problem.message_key(), cx), cx);
                    }
                    Ok(Ok((name, bytes))) => page.request_upload(bytes, &name, target, auth, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `pasteClipboardUpload`: the image on the clipboard goes to the
    /// target.
    pub(super) fn paste_upload(&mut self, target: UploadTarget, cx: &mut Context<Self>) {
        if self.clipboard_pasting {
            return;
        }
        let Some(auth) = self.target.clone() else {
            return;
        };
        self.clipboard_pasting = true;
        cx.notify();
        let image = cx.read_from_clipboard().and_then(|item| {
            item.into_entries().find_map(|entry| match entry {
                ClipboardEntry::Image(image) => Some(image.bytes),
                _ => None,
            })
        });
        self.clipboard_pasting = false;
        match image {
            Some(bytes) => {
                if bytes.len() as u64 > MAX_IMAGE_UPLOAD_BYTES {
                    toast(ToastKind::Error, t("message.file.too_large", cx), cx);
                } else {
                    self.request_upload(bytes, "", target, auth, cx);
                }
            }
            None => toast(
                ToastKind::Error,
                t("message.file.clipboard_no_image", cx),
                cx,
            ),
        }
        cx.notify();
    }

    /// `requestUpload` then `openCropRequest`: the checks, then the
    /// emoji settings the file's name carries, then the upload.
    fn request_upload(
        &mut self,
        bytes: Vec<u8>,
        name: &str,
        target: UploadTarget,
        auth: (String, String),
        cx: &mut Context<Self>,
    ) {
        if !self.ensure_can_upload(cx) || !self.is_current(&auth, cx) {
            return;
        }
        let settings = if target == UploadTarget::Emojis {
            let parsed = parse_emoji_upload_settings(name, Some(&self.emoji));
            self.emoji = parsed.clone();
            self.show_emoji_settings(parsed.clone(), cx);
            parsed
        } else {
            self.emoji.clone()
        };
        let request = CropRequest {
            title: t("dialog.change_content_image.upload", cx),
            bytes,
            aspect: 1.,
            note_field: None,
            crop_white_border_field: None,
            on_confirm: {
                let page = cx.weak_entity();
                std::rc::Rc::new(
                    move |bytes: Vec<u8>, _: UploadOptions, done: Done, cx: &mut gpui::App| {
                        let (settings, auth) = (settings.clone(), auth.clone());
                        let _ = page.update(cx, |page, cx| {
                            page.upload(bytes, target, settings, auth, done, cx)
                        });
                    },
                )
            },
            on_close: None,
        };
        // The dialog needs a window: the page's own.
        let window = self.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| crop_dialog::open(request, window, cx));
        });
    }

    /// The settings form shows what the file's name set.
    fn show_emoji_settings(&self, settings: EmojiUploadSettings, cx: &mut Context<Self>) {
        let (form, window) = (self.emoji_form.clone(), self.window);
        // The form needs a window, and the page is being updated now.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                form.update(cx, |form, cx| form.set_settings(settings, window, cx));
            });
        });
    }

    /// `confirmCroppedUpload`.
    fn upload(
        &mut self,
        bytes: Vec<u8>,
        target: UploadTarget,
        settings: EmojiUploadSettings,
        auth: (String, String),
        done: Done,
        cx: &mut Context<Self>,
    ) {
        let backend = self.session.read(cx).backend.clone();
        let (true, Some(backend)) = (self.is_current(&auth, cx), backend) else {
            done(cx);
            return;
        };
        self.uploading = Some(target);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let prepared = cx
                .background_spawn(async move {
                    Ok::<_, String>(base64::engine::general_purpose::STANDARD.encode(bytes))
                })
                .await;
            let result: Result<Value, String> = match prepared {
                Err(error) => Err(error),
                Ok(encoded) => backend
                    .call_async(move |h| async move {
                        let resized = h
                            .media()
                            .resize_image_to_fit_limits(&encoded)
                            .map_err(|e| e.to_string())?;
                        drop(encoded);
                        let request = upload_request(target, resized, &settings)?;
                        let response = tokio::time::timeout(
                            UPLOAD_TIMEOUT,
                            h.vrchat_remote().upload_media_asset(request),
                        )
                        .await
                        .map_err(|_| "Upload timed out".to_string())?
                        .map_err(|e| e.to_string())?;
                        response_json(&response, "")
                    })
                    .await
                    .unwrap_or_else(|| Err(String::new())),
            };
            let _ = this.update(cx, |page, cx| {
                page.uploading = None;
                if result.is_ok() {
                    page.changed_here(true, cx);
                }
                if page.is_current(&auth, cx) {
                    match result {
                        Ok(json) => {
                            match uploaded_record(&json) {
                                Some(record) => {
                                    let scope = format!("{}:custom", target.key());
                                    page.requests
                                        .entry(scope.clone())
                                        .or_default()
                                        .rows_changed();
                                    let rows = page.rows.entry(scope).or_default();
                                    prepend_unique(std::rc::Rc::make_mut(rows), record);
                                }
                                None => page.refresh_scope(category_of(target), 0, cx),
                            }
                            toast(ToastKind::Success, t("message.upload.success", cx), cx);
                        }
                        Err(error) => {
                            let title = if error.is_empty() {
                                t("message.upload.error", cx).to_string()
                            } else {
                                error
                            };
                            toast(ToastKind::Error, title, cx);
                        }
                    }
                }
                cx.notify();
            });
            cx.update(done);
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_emoji_upload_carries_its_params() {
        let animated = EmojiUploadSettings {
            is_animated: true,
            animation_style: "Bounce".into(),
            fps: 20,
            frames: 8,
            loop_ping_pong: true,
        };
        let request = upload_request(UploadTarget::Emojis, "data".into(), &animated).unwrap();
        match request {
            MediaAssetUploadRequest::Emojis { image_data, params } => {
                assert_eq!(image_data, "data");
                let json = serde_json::to_value(&params).unwrap();
                assert_eq!(json["tag"], "emojianimated");
                assert_eq!(json["animationStyle"], "bounce");
                assert_eq!(json["frames"], 8);
                assert_eq!(json["framesOverTime"], 20);
                assert_eq!(json["loopStyle"], "pingpong");
            }
            _ => panic!("not an emoji upload"),
        }
        let still = upload_request(
            UploadTarget::Emojis,
            "data".into(),
            &EmojiUploadSettings::default(),
        )
        .unwrap();
        match still {
            MediaAssetUploadRequest::Emojis { params, .. } => {
                assert_eq!(serde_json::to_value(&params).unwrap()["tag"], "emoji");
            }
            _ => panic!("not an emoji upload"),
        }
    }

    #[test]
    fn a_sticker_upload_has_no_params() {
        let request = upload_request(
            UploadTarget::Stickers,
            "data".into(),
            &EmojiUploadSettings::default(),
        )
        .unwrap();
        assert!(matches!(
            request,
            MediaAssetUploadRequest::Stickers { image_data } if image_data == "data"
        ));
    }

    #[test]
    fn targets_upload_to_their_own_category() {
        assert_eq!(category_of(UploadTarget::Emojis), Category::Emojis);
        assert_eq!(category_of(UploadTarget::Stickers), Category::Stickers);
        for target in [UploadTarget::Emojis, UploadTarget::Stickers] {
            let custom = category_of(target).tabs()[0];
            assert_eq!(custom.key, "custom");
            assert_eq!(custom.upload_target, Some(target));
        }
    }
}
