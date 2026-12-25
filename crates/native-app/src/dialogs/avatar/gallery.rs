//! The gallery's owner actions (`createAvatarGalleryActions`): upload an
//! image, move it earlier or later, delete it. Each is the web's call
//! followed by a forced re-read of the gallery.

use std::future::Future;

use gpui::{App, AppContext, Entity, PathPromptOptions, Window};
use serde_json::Value;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;

use super::actions::{begin, error_text, label, run, settle, Host};
use super::crop_image::base64;
use super::image_upload::{validate, Problem};
use super::{gallery_url, s, AvatarDialog, GalleryLoad};
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};
use crate::revisions::{self, Topic};

/// `getAvatarGallery`'s rows: a list (or a `files` list) of records,
/// ordered by `order`.
pub(super) fn parse_rows(data: &str) -> Option<Vec<Value>> {
    let json: Value = serde_json::from_str(data).ok()?;
    let rows = match json {
        Value::Array(rows) => rows,
        Value::Object(mut map) => match map.remove("files")? {
            Value::Array(rows) => rows,
            _ => return None,
        },
        _ => return None,
    };
    let mut rows: Vec<Value> = rows.into_iter().filter(Value::is_object).collect();
    // A stable sort on the numeric `order`; rows without one count as 0.
    let order = |row: &Value| -> f64 {
        row.get("order")
            .and_then(|o| {
                o.as_f64()
                    .or_else(|| o.as_str().and_then(|s| s.parse().ok()))
            })
            .filter(|n| n.is_finite())
            .unwrap_or(0.)
    };
    rows.sort_by(|a, b| order(a).total_cmp(&order(b)));
    Some(rows)
}

/// The rows with an image to show (`displayedGalleryRows`), by index.
pub(super) fn displayed(rows: &[Value]) -> Vec<usize> {
    rows.iter()
        .enumerate()
        .filter(|(_, row)| !gallery_url(row).is_empty())
        .map(|(i, _)| i)
        .collect()
}

/// The file ids for `files/order`: the shown rows with `index` and
/// `index + direction` swapped, then the rows without an image.
pub(super) fn reordered_ids(rows: &[Value], index: usize, target: usize) -> Option<Vec<String>> {
    let mut shown = displayed(rows);
    if index >= shown.len() || target >= shown.len() {
        return None;
    }
    shown.swap(index, target);
    let hidden: Vec<usize> = (0..rows.len()).filter(|i| !shown.contains(i)).collect();
    Some(
        shown
            .into_iter()
            .chain(hidden)
            .map(|i| s(Some(&rows[i]), "id").to_string())
            .collect(),
    )
}

/// A non-2xx answer as the error `unwrapVrchatResponse` throws.
fn ensure_ok(status: i32, data: &str) -> Result<(), String> {
    if (200..300).contains(&status) {
        return Ok(());
    }
    Err(serde_json::from_str::<Value>(data)
        .ok()
        .and_then(|v| {
            v.pointer("/error/message")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| format!("VRChat request failed ({status})")))
}

/// `refreshAvatarGallery`'s read.
async fn fetch_rows(h: &Host, avatar_id: String) -> Result<Vec<Value>, String> {
    let response = h
        .vrchat_remote()
        .avatar_gallery(avatar_id)
        .await
        .map_err(|e| e.to_string())?;
    ensure_ok(response.status, &response.data)?;
    parse_rows(&response.data).ok_or_else(|| "Unexpected gallery response".to_string())
}

/// Stores the rows, and the URLs of the ones with an image.
pub(super) fn apply_rows(d: &mut AvatarDialog, rows: Vec<Value>, endpoint: &str) {
    d.gallery_images = rows
        .iter()
        .map(gallery_url)
        .filter(|u| !u.is_empty())
        .map(|u| crate::entity::user::image_url(&u, 1024, endpoint))
        .collect();
    d.gallery_rows = rows;
    d.gallery = GalleryLoad::Ready;
    d.gallery_index = d
        .gallery_index
        .min(d.gallery_images.len().saturating_sub(1));
}

fn endpoint(this: &Entity<AvatarDialog>, cx: &App) -> String {
    this.read(cx).session.read(cx).endpoint.clone()
}

/// What a gallery action did.
enum Done {
    /// A file was added or removed: announced, with this toast.
    Files(&'static str),
    /// The image moved to this place.
    Moved(usize),
}

/// Runs `action` then re-reads the gallery; the dialog shows the new rows.
/// Errors toast with `failure`'s text.
fn run_and_refresh<F, Fut>(
    this: &Entity<AvatarDialog>,
    action: F,
    failure: &'static str,
    done: Done,
    cx: &mut App,
) where
    F: FnOnce(Host, String) -> Fut + Send + 'static,
    Fut: Future<Output = Result<Vec<Value>, String>> + Send + 'static,
{
    let (id, endpoint) = (this.read(cx).avatar_id.clone(), endpoint(this, cx));
    run(
        this,
        move |h| action(h, id),
        Box::new(move |result, this, cx| {
            let rows = match result {
                Ok(rows) => {
                    if let Done::Files(key) = done {
                        revisions::bump(Topic::Gallery, cx);
                        let text = t(key, cx);
                        toast(ToastKind::Success, text, cx);
                    }
                    Some(rows)
                }
                Err(error) => {
                    let text = error_text(&error, failure, cx);
                    toast(ToastKind::Error, text, cx);
                    None
                }
            };
            settle(this, cx, |d, _| {
                let Some(rows) = rows else {
                    return;
                };
                apply_rows(d, rows, &endpoint);
                if let Done::Moved(index) = done {
                    d.gallery_index = index;
                }
            });
        }),
        cx,
    );
}

/// `beginAvatarGalleryUpload` and `onFileChangeAvatarGallery`.
pub(super) fn upload(this: &Entity<AvatarDialog>, window: &mut Window, cx: &mut App) {
    {
        let d = this.read(cx);
        if !d.can_manage(cx) || d.busy() {
            return;
        }
    }
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: None,
    });
    let (this, handle) = (this.clone(), window.window_handle());
    cx.spawn(async move |cx| {
        let path = match receiver.await {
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
        let read = cx
            .background_spawn(async move {
                let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
                if let Err(problem) = validate(&path, size) {
                    return Ok(Err(problem));
                }
                std::fs::read(&path).map(Ok).map_err(|e| e.to_string())
            })
            .await;
        let _ = handle.update(cx, |_, _, cx| match read {
            Err(error) => toast(ToastKind::Error, error, cx),
            Ok(Err(problem)) => {
                let key = match problem {
                    Problem::TooLarge => "dialog.avatar.toast.selected_file_is_too_large",
                    Problem::NotImage => "dialog.avatar.toast.selected_file_is_not_an_image",
                };
                let text = t(key, cx);
                toast(ToastKind::Error, text, cx);
            }
            Ok(Ok(bytes)) => send(&this, bytes, cx),
        });
    })
    .detach();
}

/// The upload itself, once the file is read.
fn send(this: &Entity<AvatarDialog>, bytes: Vec<u8>, cx: &mut App) {
    if !this.read(cx).can_manage(cx) || !begin(this, "gallery-upload", cx) {
        return;
    }
    run_and_refresh(
        this,
        move |h, id| async move {
            let encoded = base64(&bytes);
            drop(bytes);
            let response = h
                .vrchat_remote()
                .upload_avatar_gallery_image(encoded, id.clone())
                .await
                .map_err(|e| e.to_string())?;
            ensure_ok(response.status, &response.data)?;
            fetch_rows(&h, id).await
        },
        "dialog.avatar.toast.failed_to_upload_avatar_gallery_image",
        Done::Files("dialog.avatar.label.avatar_gallery_image_uploaded"),
        cx,
    );
}

/// `moveAvatarGalleryImage` for the image on show.
pub(super) fn move_image(this: &Entity<AvatarDialog>, direction: isize, cx: &mut App) {
    let (rows, index) = {
        let d = this.read(cx);
        if !d.can_manage(cx) || d.busy() || d.gallery_images.is_empty() {
            return;
        }
        (
            d.gallery_rows.clone(),
            d.gallery_index.min(d.gallery_images.len() - 1),
        )
    };
    let Some(target) = index.checked_add_signed(direction) else {
        return;
    };
    let Some(ids) = reordered_ids(&rows, index, target) else {
        return;
    };
    if !begin(this, "gallery-edit", cx) {
        return;
    }
    run_and_refresh(
        this,
        move |h, id| async move {
            let response = h
                .vrchat_remote()
                .set_avatar_gallery_order(id.clone(), ids)
                .await
                .map_err(|e| e.to_string())?;
            ensure_ok(response.status, &response.data)?;
            fetch_rows(&h, id).await
        },
        "dialog.avatar.toast.failed_to_reorder_avatar_gallery",
        Done::Moved(target),
        cx,
    );
}

/// `deleteAvatarGalleryImage` for the image on show, behind a destructive
/// confirm.
pub(super) fn delete_image(this: &Entity<AvatarDialog>, window: &mut Window, cx: &mut App) {
    let (file_id, name) = {
        let d = this.read(cx);
        if !d.can_manage(cx) || d.busy() || d.gallery_images.is_empty() {
            return;
        }
        let shown = displayed(&d.gallery_rows);
        let index = d.gallery_index.min(d.gallery_images.len() - 1);
        let Some(row) = shown.get(index).and_then(|i| d.gallery_rows.get(*i)) else {
            return;
        };
        (s(Some(row), "id").to_string(), label(d))
    };
    if file_id.is_empty() {
        return;
    }
    let options = Confirm {
        details: String::new(),
        title: t("dialog.avatar.modal.delete_gallery_image", cx).to_string(),
        description: name,
        confirm_text: t("common.actions.delete", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: true,
    };
    let this = this.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if !ok || !begin(&this, "gallery-edit", cx) {
                return;
            }
            run_and_refresh(
                &this,
                move |h, id| async move {
                    let response = h
                        .vrchat_remote()
                        .delete_media_file(file_id)
                        .await
                        .map_err(|e| e.to_string())?;
                    ensure_ok(response.status, &response.data)?;
                    fetch_rows(&h, id).await
                },
                "dialog.avatar.toast.failed_to_delete_avatar_gallery_image",
                Done::Files("dialog.avatar.label.avatar_gallery_image_deleted"),
                cx,
            );
        },
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn file(id: &str, url: &str, order: Option<i64>) -> Value {
        let mut value = json!({"id": id, "url": url});
        if let Some(order) = order {
            value["order"] = json!(order);
        }
        value
    }

    #[test]
    fn rows_are_read_from_a_list_or_a_files_list_and_ordered() {
        let rows = json!([
            file("file_b", "u", Some(2)),
            "junk",
            file("file_a", "u", Some(1))
        ]);
        let parsed = parse_rows(&rows.to_string()).unwrap();
        let ids: Vec<&str> = parsed.iter().map(|r| s(Some(r), "id")).collect();
        assert_eq!(ids, vec!["file_a", "file_b"]);
        let wrapped = json!({"files": [file("file_a", "u", None)]});
        assert_eq!(parse_rows(&wrapped.to_string()).unwrap().len(), 1);
        assert!(parse_rows("{}").is_none());
        assert!(parse_rows("not json").is_none());
    }

    #[test]
    fn unordered_rows_keep_their_places() {
        let rows = json!([
            file("a", "u", None),
            file("b", "u", None),
            file("c", "u", None)
        ]);
        let parsed = parse_rows(&rows.to_string()).unwrap();
        let ids: Vec<&str> = parsed.iter().map(|r| s(Some(r), "id")).collect();
        assert_eq!(ids, vec!["a", "b", "c"]);
    }

    #[test]
    fn moving_swaps_the_shown_rows_and_keeps_the_hidden_last() {
        let rows = vec![
            file("a", "u", None),
            file("hidden", "", None),
            file("b", "u", None),
            file("c", "u", None),
        ];
        assert_eq!(displayed(&rows), vec![0, 2, 3]);
        assert_eq!(
            reordered_ids(&rows, 0, 1).unwrap(),
            vec!["b", "a", "c", "hidden"]
        );
        assert_eq!(
            reordered_ids(&rows, 2, 1).unwrap(),
            vec!["a", "c", "b", "hidden"]
        );
        assert!(reordered_ids(&rows, 2, 3).is_none());
    }

    #[test]
    fn a_failed_status_is_an_error_with_vrchats_message() {
        assert!(ensure_ok(200, "").is_ok());
        assert_eq!(
            ensure_ok(403, r#"{"error":{"message":"Forbidden"}}"#).unwrap_err(),
            "Forbidden"
        );
        assert_eq!(
            ensure_ok(500, "oops").unwrap_err(),
            "VRChat request failed (500)"
        );
    }
}
