//! Uploading to the gallery: `useImageUploadIntake` (the picker, the
//! clipboard and a dropped file) and `confirmCroppedUpload`.

use std::io::Cursor;
use std::path::PathBuf;
use std::time::Duration;

use base64::Engine;
use gpui::{AppContext, ClipboardEntry, Context, PathPromptOptions};
use serde_json::{json, Value};
use vrcx_0_application::remote::MediaAssetUploadRequest;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;

use super::model::{
    build_print_upload_params, local_timestamp, prepend_unique, response_json, uploaded_record,
    validate_image_file, Tab, UploadTarget,
};
use super::GalleryPage;
use crate::entity::actions::toast;
use crate::entity::modal::{prompt, Prompt};

/// `UPLOAD_TIMEOUT_MS`.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(30);

/// The picture as PNG bytes.
fn encode_png(image: &image::DynamicImage) -> Result<Vec<u8>, String> {
    let mut out = Cursor::new(Vec::new());
    image
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// The largest centred area of the picture with the aspect ratio, as a PNG:
/// the crop dialog's starting selection, taken as is.
pub fn center_crop(bytes: &[u8], aspect: f64) -> Result<Vec<u8>, String> {
    let image = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let (width, height) = (image.width() as f64, image.height() as f64);
    if width < 1. || height < 1. || aspect <= 0. {
        return Err("empty image".into());
    }
    let (crop_w, crop_h) = if width / height > aspect {
        ((height * aspect).round().clamp(1., width), height)
    } else {
        (width, (width / aspect).round().clamp(1., height))
    };
    let x = ((width - crop_w) / 2.).floor() as u32;
    let y = ((height - crop_h) / 2.).floor() as u32;
    encode_png(&image.crop_imm(x, y, crop_w as u32, crop_h as u32))
}

/// `uploadAsset`'s request for a tab.
fn upload_request(
    tab: Tab,
    image_data: String,
    note: &str,
    timestamp: &str,
) -> Result<MediaAssetUploadRequest, String> {
    let value = match UploadTarget::from_tab(tab) {
        UploadTarget::Gallery => json!({ "assetKind": "gallery", "imageData": image_data }),
        UploadTarget::Icons => json!({ "assetKind": "icons", "imageData": image_data }),
        UploadTarget::Emojis | UploadTarget::Stickers => {
            return Err("Unsupported upload target".into());
        }
        UploadTarget::Prints => {
            let (note, timestamp) = build_print_upload_params(Some(note), timestamp);
            json!({
                "assetKind": "prints",
                "imageData": image_data,
                "cropWhiteBorder": true,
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

    /// `requestUpload` then `openCropRequest`: the checks, then (for a print)
    /// the note, then the upload.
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
        if tab != Tab::Prints {
            self.upload(bytes, tab, String::new(), target, cx);
            return;
        }
        // The crop dialog's upload options: the print's note.
        let options = Prompt {
            title: t("dialog.gallery_icons.upload_options", cx).to_string(),
            description: t("dialog.gallery_icons.note", cx).to_string(),
            input_value: String::new(),
            confirm_text: t("dialog.gallery_icons.upload", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
        };
        let page = cx.weak_entity();
        self.upload_pending = true;
        cx.notify();
        // `prompt` needs a window: the page's own.
        let window = self.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                prompt(
                    options,
                    move |note, _, cx| {
                        let _ = page.update(cx, |page, cx| {
                            page.upload_pending = false;
                            if let Some(note) = note {
                                page.upload(bytes, Tab::Prints, note, target, cx);
                            }
                            cx.notify();
                        });
                    },
                    window,
                    cx,
                );
            });
        });
    }

    /// `confirmCroppedUpload`.
    fn upload(
        &mut self,
        bytes: Vec<u8>,
        tab: Tab,
        note: String,
        target: (String, String),
        cx: &mut Context<Self>,
    ) {
        if !self.is_current(&target, cx) {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.uploading = Some(tab);
        cx.notify();
        let aspect = tab.upload_aspect();
        cx.spawn(async move |this, cx| {
            let prepared = cx
                .background_spawn(async move {
                    let png = center_crop(&bytes, aspect)?;
                    Ok::<_, String>(base64::engine::general_purpose::STANDARD.encode(png))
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
                        let request = upload_request(tab, resized, &note, &local_timestamp())?;
                        let response = tokio::time::timeout(
                            UPLOAD_TIMEOUT,
                            h.vrchat_remote().upload_media_asset(request),
                        )
                        .await
                        .map_err(|_| "Upload timed out".to_string())?
                        .map_err(|e| e.to_string())?;
                        response_json(response.status, &response.data, "")
                    })
                    .await
                    .unwrap_or_else(|| Err(String::new())),
            };
            let _ = this.update(cx, |page, cx| {
                page.uploading = None;
                if page.is_current(&target, cx) {
                    match result {
                        Ok(json) => {
                            match uploaded_record(&json) {
                                Some(record) => {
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
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            width,
            height,
            image::Rgba([10, 20, 30, 255]),
        ));
        encode_png(&image).unwrap()
    }

    fn size(bytes: &[u8]) -> (u32, u32) {
        let image = image::load_from_memory(bytes).unwrap();
        (image.width(), image.height())
    }

    #[test]
    fn a_wide_picture_is_cropped_to_the_aspect_from_the_middle() {
        assert_eq!(size(&center_crop(&png(400, 100), 1.).unwrap()), (100, 100));
        assert_eq!(
            size(&center_crop(&png(400, 300), 4. / 3.).unwrap()),
            (400, 300)
        );
        assert_eq!(
            size(&center_crop(&png(800, 300), 4. / 3.).unwrap()),
            (400, 300)
        );
    }

    #[test]
    fn a_tall_picture_is_cropped_to_the_aspect_from_the_middle() {
        assert_eq!(size(&center_crop(&png(100, 400), 1.).unwrap()), (100, 100));
        assert_eq!(
            size(&center_crop(&png(160, 900), 16. / 9.).unwrap()),
            (160, 90)
        );
    }

    #[test]
    fn a_broken_picture_is_an_error() {
        assert!(center_crop(b"not an image", 1.).is_err());
        assert!(center_crop(&png(10, 10), 0.).is_err());
    }

    #[test]
    fn uploads_ask_for_their_asset_kind() {
        let gallery = upload_request(Tab::Gallery, "a".into(), "", "t").unwrap();
        assert!(matches!(gallery, MediaAssetUploadRequest::Gallery { .. }));
        let icons = upload_request(Tab::Icons, "a".into(), "", "t").unwrap();
        assert!(matches!(icons, MediaAssetUploadRequest::Icons { .. }));
        let print = upload_request(Tab::Prints, "a".into(), "hello", "2026-01-01").unwrap();
        match print {
            MediaAssetUploadRequest::Prints {
                crop_white_border,
                params,
                ..
            } => {
                assert!(crop_white_border);
                assert_eq!(params.note, "hello");
                assert_eq!(params.timestamp, "2026-01-01");
            }
            _ => panic!("not a print"),
        }
    }
}
