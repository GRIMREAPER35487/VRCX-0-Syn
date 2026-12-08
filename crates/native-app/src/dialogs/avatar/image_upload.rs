//! Changing an avatar's image (`avatarMediaActions.ts`'
//! `createAvatarImageUploadActions`, and `useMyAvatarsActions`' own
//! copy): pick a file, validate it (`validateImageUploadFile`), crop it
//! ([`super::crop_dialog`]), then shrink and upload it
//! (`uploadAvatarImageLegacy`).
//!
//! Nothing is sent until the crop dialog's Upload button is clicked.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{App, AppContext, PathPromptOptions, SharedString, Window};
use serde_json::Value;
use vrcx_0_application::media::{LegacyEntityImageKind, LegacyEntityImageUploadInput};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;

use super::crop_dialog::{self, CropRequest, Done};
use super::crop_image::base64;
use crate::entity::actions::toast;
use crate::entity::hover_card::AppSession;

/// `MAX_IMAGE_UPLOAD_BYTES`.
pub const MAX_IMAGE_UPLOAD_BYTES: u64 = 20_000_000;

/// `UPLOAD_TIMEOUT_MS`.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(30);

/// The avatar images are cropped 4:3.
const ASPECT: f64 = 4. / 3.;

/// Why a file is not accepted (`validateImageUploadFile`'s reasons).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    TooLarge,
    NotImage,
}

/// `validateImageUploadFile`: under the size limit, and a PNG, JPEG, WebP,
/// GIF or BMP by its extension (the browser's `File.type`).
pub fn validate(path: &Path, size: u64) -> Result<(), Problem> {
    if size >= MAX_IMAGE_UPLOAD_BYTES {
        return Err(Problem::TooLarge);
    }
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" => Ok(()),
        _ => Err(Problem::NotImage),
    }
}

/// The messages one caller shows (the avatar dialog's and My Avatars' use
/// different keys for the same things).
#[derive(Clone, Copy)]
pub struct Keys {
    pub too_large: &'static str,
    pub not_image: &'static str,
    pub updated_for: &'static str,
    pub success: &'static str,
    pub failed: &'static str,
}

/// `createAvatarImageUploadActions`' messages.
pub const DIALOG_KEYS: Keys = Keys {
    too_large: "message.image.error.selected_image_is_too_large",
    not_image: "message.image.success.selected_file_is_not_image",
    updated_for: "dialog.avatar.dynamic.avatar_image_updated_for_value",
    success: "dialog.avatar.success.avatar_image_updated",
    failed: "dialog.avatar.toast.failed_to_upload_avatar_image",
};

/// `useMyAvatarsActions`' messages.
pub const MY_AVATARS_KEYS: Keys = Keys {
    too_large: "view.my_avatars.error.selected_image_is_too_large",
    not_image: "view.my_avatars.error.selected_file_is_not_an_image",
    updated_for: "view.my_avatars.dynamic.avatar_image_updated_for_value",
    success: "view.my_avatars.success.avatar_image_updated",
    failed: "view.my_avatars.toast.failed_to_upload_avatar_image",
};

/// A caller's hook with a value.
pub type Callback<T> = Rc<dyn Fn(T, &mut App)>;

/// What a caller passes to [`begin`].
pub struct ImageChange {
    /// The avatar as the caller has it (its `imageUrl` names the file the
    /// new image replaces).
    pub avatar: Value,
    pub crop_title: SharedString,
    pub keys: Keys,
    /// Runs when the upload starts and when it ends (`actionStatus`,
    /// `uploadingImageAvatarId`).
    pub on_start: Rc<dyn Fn(&mut App)>,
    pub on_finish: Rc<dyn Fn(&mut App)>,
    /// The avatar VRChat answered with, after a successful upload.
    pub on_saved: Callback<Value>,
    /// `setDetail`: the outcome's text.
    pub on_detail: Callback<String>,
}

fn text(avatar: &Value, key: &str) -> String {
    avatar
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

/// `beginAvatarImageUpload` and `onFileChangeAvatarImage`: the file
/// picker, then the crop dialog.
pub fn begin(change: ImageChange, window: &mut Window, cx: &mut App) {
    if text(&change.avatar, "id").is_empty() {
        return;
    }
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: None,
    });
    let handle = window.window_handle();
    let change = Rc::new(change);
    cx.spawn(async move |cx| {
        let path: PathBuf = match receiver.await {
            Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                Some(path) => path,
                None => return,
            },
            Ok(Err(error)) => {
                cx.update(|cx| toast(ToastKind::Error, error.to_string(), cx));
                return;
            }
            _ => return,
        };
        let read = {
            let path = path.clone();
            cx.background_spawn(async move {
                let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
                if let Err(problem) = validate(&path, size) {
                    return Ok(Err(problem));
                }
                std::fs::read(&path).map(Ok).map_err(|e| e.to_string())
            })
            .await
        };
        let _ = handle.update(cx, |_, window, cx| match read {
            Err(error) => toast(ToastKind::Error, error, cx),
            Ok(Err(problem)) => {
                let key = match problem {
                    Problem::TooLarge => change.keys.too_large,
                    Problem::NotImage => change.keys.not_image,
                };
                let message = t(key, cx).to_string();
                (change.on_detail)(message.clone(), cx);
                toast(ToastKind::Error, message, cx);
            }
            Ok(Ok(bytes)) => open_crop(change.clone(), bytes, window, cx),
        });
    })
    .detach();
}

fn open_crop(change: Rc<ImageChange>, bytes: Vec<u8>, window: &mut Window, cx: &mut App) {
    let title = change.crop_title.clone();
    let on_confirm = {
        let change = change.clone();
        Rc::new(
            move |bytes: Vec<u8>,
                  _options: crop_dialog::UploadOptions,
                  done: Done,
                  cx: &mut App| { upload(change.clone(), bytes, done, cx) },
        )
    };
    crop_dialog::open(
        CropRequest {
            title,
            bytes,
            aspect: ASPECT,
            note_field: None,
            crop_white_border_field: None,
            on_confirm,
            on_close: None,
        },
        window,
        cx,
    );
}

/// `confirmAvatarImageUpload`: the cropped image shrunk to VRChat's limits
/// and uploaded, then `done` closes the crop dialog.
fn upload(change: Rc<ImageChange>, bytes: Vec<u8>, done: Done, cx: &mut App) {
    let avatar_id = text(&change.avatar, "id");
    let name = {
        let name = text(&change.avatar, "name");
        if name.is_empty() {
            avatar_id.clone()
        } else {
            name
        }
    };
    let image_url = {
        let url = text(&change.avatar, "imageUrl");
        if url.is_empty() {
            text(&change.avatar, "thumbnailImageUrl")
        } else {
            url
        }
    };
    let backend = cx
        .try_global::<AppSession>()
        .and_then(|s| s.0.read(cx).backend.clone());
    (change.on_start)(cx);
    let Some(backend) = backend else {
        finish_failed("not signed in".into(), &change, done, cx);
        return;
    };
    let id = avatar_id.clone();
    cx.spawn(async move |cx| {
        let result: Result<Value, String> = backend
            .call_async(move |h| async move {
                let encoded = base64(&bytes);
                drop(bytes);
                let resized = h
                    .media()
                    .resize_image_to_fit_limits(&encoded)
                    .map_err(|e| e.to_string())?;
                drop(encoded);
                let upload = h.media().upload_legacy_entity_image(
                    LegacyEntityImageUploadInput {
                        entity_id: id,
                        image_url,
                        base64_file: resized,
                        file_size_in_bytes: None,
                    },
                    LegacyEntityImageKind::Avatar,
                    "app__vrchat_media_avatar_image_upload_legacy",
                );
                let response = tokio::time::timeout(UPLOAD_TIMEOUT, upload)
                    .await
                    .map_err(|_| "Upload timed out".to_string())?
                    .map_err(|e| e.to_string())?;
                Ok(serde_json::from_str::<Value>(&response.data).unwrap_or(Value::Null))
            })
            .await
            .unwrap_or_else(|| Err("runtime stopped".into()));
        cx.update(|cx| match result {
            Ok(payload) => {
                if let Some(avatar) = payload.get("avatar").filter(|a| a.is_object()) {
                    (change.on_saved)(avatar.clone(), cx);
                }
                let detail = t_with(change.keys.updated_for, &[("value", name)], cx);
                (change.on_detail)(detail.to_string(), cx);
                let message = t(change.keys.success, cx);
                toast(ToastKind::Success, message, cx);
                (change.on_finish)(cx);
                done(cx);
            }
            Err(error) => finish_failed(error, &change, done, cx),
        });
    })
    .detach();
}

fn finish_failed(error: String, change: &ImageChange, done: Done, cx: &mut App) {
    let message = if error.trim().is_empty() {
        t(change.keys.failed, cx).to_string()
    } else {
        error
    };
    (change.on_detail)(message.clone(), cx);
    toast(ToastKind::Error, message, cx);
    (change.on_finish)(cx);
    done(cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_safe_raster_types_under_the_limit() {
        for name in ["a.png", "a.JPG", "a.jpeg", "a.webp", "a.gif", "a.bmp"] {
            assert_eq!(validate(Path::new(name), 1_000), Ok(()), "{name}");
        }
    }

    #[test]
    fn rejects_other_files() {
        assert_eq!(validate(Path::new("a.svg"), 10), Err(Problem::NotImage));
        assert_eq!(validate(Path::new("a"), 10), Err(Problem::NotImage));
        assert_eq!(validate(Path::new("a.txt"), 10), Err(Problem::NotImage));
    }

    #[test]
    fn the_size_limit_is_exclusive_and_checked_first() {
        assert_eq!(validate(Path::new("a.png"), 19_999_999), Ok(()));
        assert_eq!(
            validate(Path::new("a.png"), MAX_IMAGE_UPLOAD_BYTES),
            Err(Problem::TooLarge)
        );
        assert_eq!(
            validate(Path::new("a.txt"), MAX_IMAGE_UPLOAD_BYTES),
            Err(Problem::TooLarge)
        );
    }
}
