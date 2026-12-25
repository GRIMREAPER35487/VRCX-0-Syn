//! Uploading to the gallery: `useImageUploadIntake` (the picker, the
//! clipboard and a dropped file) and `confirmCroppedUpload`.

use std::path::PathBuf;
use std::time::Duration;

use base64::Engine;
use gpui::{App, AppContext, ClipboardEntry, Context, PathPromptOptions};
use serde_json::{json, Value};
use std::rc::Rc;
use vrcx_0_application::remote::MediaAssetUploadRequest;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;

use super::model::{
    build_print_upload_params, local_timestamp, prepend_unique, uploaded_record,
    validate_image_file, Tab, UploadTarget,
};
use super::GalleryPage;
use crate::dialogs::avatar::crop_dialog::{
    self, BorderField, CropRequest, Done, NoteField, UploadOptions,
};
use crate::entity::actions::toast;
use crate::entity::json::response_json;

/// `UPLOAD_TIMEOUT_MS`.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(30);

/// `uploadAsset`'s request for a tab.
fn upload_request(
    tab: Tab,
    image_data: String,
    options: &UploadOptions,
    timestamp: &str,
) -> Result<MediaAssetUploadRequest, String> {
    let value = match UploadTarget::from_tab(tab) {
        UploadTarget::Gallery => json!({ "assetKind": "gallery", "imageData": image_data }),
        UploadTarget::Icons => json!({ "assetKind": "icons", "imageData": image_data }),
        UploadTarget::Prints => {
            let (note, timestamp) = build_print_upload_params(options.note.as_deref(), timestamp);
            json!({
                "assetKind": "prints",
                "imageData": image_data,
                "cropWhiteBorder": options.crop_white_border.unwrap_or(true),
                "params": { "note": note, "timestamp": timestamp },
            })
        }
    };
    serde_json::from_value(value).map_err(|e| e.to_string())
}

impl GalleryPage {
    /// The page can take an upload now (`enabled` of the intake).
    pub(super) fn upload_enabled(&self) -> bool {
        self.target.is_some() && self.uploading.is_none() && !self.upload_pending
    }

    /// `ensureCanUpload`.
    fn ensure_can_upload(&self, tab: Tab, cx: &mut Context<Self>) -> bool {
        let supporter = self.is_supporter(cx);
        if UploadTarget::from_tab(tab).allowed(supporter) {
            return true;
        }
        toast(ToastKind::Error, t("message.vrcplus.required", cx), cx);
        false
    }

    /// `beginUpload`: the file picker.
    pub(super) fn begin_upload(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if !self.ensure_can_upload(tab, cx) {
            return;
        }
        let Some(target) = self.target.clone() else {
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
            let _ = this.update(cx, |page, cx| page.read_and_request(path, tab, target, cx));
        })
        .detach();
    }

    /// A dropped file goes to the active tab (`useFileDropTarget`).
    pub(super) fn drop_upload(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let (Some(target), true) = (self.target.clone(), self.upload_enabled()) else {
            return;
        };
        let tab = self.tab;
        self.read_and_request(path, tab, target, cx);
    }

    /// `readDroppedUploadImage`: reads the file, then the common request.
    fn read_and_request(
        &mut self,
        path: PathBuf,
        tab: Tab,
        target: (String, String),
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
                    Ok(Ok((_, bytes))) => page.request_upload(bytes, tab, target, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `pasteClipboardUpload`: the image on the clipboard goes to the tab.
    pub(super) fn paste_upload(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.clipboard_pasting {
            return;
        }
        let Some(target) = self.target.clone() else {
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
                if bytes.len() as u64 > super::model::MAX_IMAGE_UPLOAD_BYTES {
                    toast(ToastKind::Error, t("message.file.too_large", cx), cx);
                } else {
                    self.request_upload(bytes, tab, target, cx);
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

    /// `requestUpload` then `openCropRequest`: the checks, then the crop
    /// dialog (a print also asks for its note and whether to crop the
    /// border).
    fn request_upload(
        &mut self,
        bytes: Vec<u8>,
        tab: Tab,
        target: (String, String),
        cx: &mut Context<Self>,
    ) {
        if !self.ensure_can_upload(tab, cx) || !self.is_current(&target, cx) {
            return;
        }
        let prints = tab == Tab::Prints;
        let note = t("dialog.gallery_icons.note", cx);
        let request = CropRequest {
            title: t("dialog.change_content_image.upload", cx),
            bytes,
            aspect: UploadTarget::from_tab(tab).aspect(),
            note_field: prints.then(|| NoteField {
                label: note.clone(),
                placeholder: note,
                max_length: 32,
            }),
            crop_white_border_field: prints.then(|| BorderField {
                label: t("dialog.gallery_icons.crop_print_border", cx),
                default_checked: true,
            }),
            on_confirm: {
                let page = cx.weak_entity();
                Rc::new(
                    move |bytes: Vec<u8>, options: UploadOptions, done: Done, cx: &mut App| {
                        let target = target.clone();
                        let _ = page.update(cx, |page, cx| {
                            page.upload(bytes, tab, options, target, done, cx)
                        });
                    },
                )
            },
            on_close: {
                let page = cx.weak_entity();
                Some(Rc::new(move |cx: &mut App| {
                    let _ = page.update(cx, |page, cx| {
                        page.upload_pending = false;
                        cx.notify();
                    });
                }))
            },
        };
        self.upload_pending = true;
        cx.notify();
        // The dialog needs a window: the page's own.
        let window = self.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| crop_dialog::open(request, window, cx));
        });
    }

    /// `confirmCroppedUpload`: `done` closes the crop dialog once the upload
    /// has finished (`setCropRequest(null)`).
    fn upload(
        &mut self,
        bytes: Vec<u8>,
        tab: Tab,
        options: UploadOptions,
        target: (String, String),
        done: Done,
        cx: &mut Context<Self>,
    ) {
        let backend = self.session.read(cx).backend.clone();
        let (true, Some(backend)) = (self.is_current(&target, cx), backend) else {
            done(cx);
            return;
        };
        self.uploading = Some(tab);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let prepared = cx
                .background_spawn(
                    async move { base64::engine::general_purpose::STANDARD.encode(bytes) },
                )
                .await;
            let result: Result<Value, String> = backend
                .call_async(move |h| async move {
                    let resized = h
                        .media()
                        .resize_image_to_fit_limits(&prepared)
                        .map_err(|e| e.to_string())?;
                    drop(prepared);
                    let request = upload_request(tab, resized, &options, &local_timestamp())?;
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
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |page, cx| {
                page.uploading = None;
                if result.is_ok() {
                    page.changed_here(cx);
                }
                if page.is_current(&target, cx) {
                    match result {
                        Ok(json) => {
                            match uploaded_record(&json) {
                                Some(record) => {
                                    page.list_requests[tab.index()].rows_changed();
                                    prepend_unique(&mut page.assets[tab.index()], record);
                                }
                                None => page.refresh_tab(tab, cx),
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
    fn uploads_ask_for_their_asset_kind() {
        let gallery =
            upload_request(Tab::Gallery, "a".into(), &UploadOptions::default(), "t").unwrap();
        assert!(matches!(gallery, MediaAssetUploadRequest::Gallery { .. }));
        let icons = upload_request(Tab::Icons, "a".into(), &UploadOptions::default(), "t").unwrap();
        assert!(matches!(icons, MediaAssetUploadRequest::Icons { .. }));
        let print = upload_request(
            Tab::Prints,
            "a".into(),
            &UploadOptions {
                note: Some("hello".into()),
                crop_white_border: Some(false),
            },
            "2026-01-01",
        )
        .unwrap();
        match print {
            MediaAssetUploadRequest::Prints {
                crop_white_border,
                params,
                ..
            } => {
                assert!(!crop_white_border);
                assert_eq!(params.note, "hello");
                assert_eq!(params.timestamp, "2026-01-01");
            }
            _ => panic!("not a print"),
        }
    }
}
