//! `saveJsonFile` (`groupDialogDownloads.ts`): the platform's save dialog,
//! then the file.

use gpui::App;
use serde_json::Value;
use vrcx_0_native_kit::panels::ToastKind;

use crate::entity::actions::toast;

/// Saves `value` as pretty JSON to a path the user picks.
pub fn save_json(file_name: String, value: Value, cx: &mut App) {
    let dir = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|home| std::path::PathBuf::from(home).join("Downloads"))
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    cx.spawn(async move |cx| {
        let picked = cx.update(|cx| cx.prompt_for_new_path(&dir, Some(&file_name)));
        let path = picked.await.ok().and_then(Result::ok).flatten();
        if let Some(path) = path {
            let result = serde_json::to_string_pretty(&value)
                .map_err(|e| e.to_string())
                .and_then(|json| std::fs::write(&path, json).map_err(|e| e.to_string()));
            if let Err(e) = result {
                cx.update(|cx| toast(ToastKind::Error, e, cx));
            }
        }
    })
    .detach();
}
