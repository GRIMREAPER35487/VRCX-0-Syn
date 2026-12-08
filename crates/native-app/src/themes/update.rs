//! `CommunityThemeUpdateToastHost.tsx` and `communityThemeUpdate.ts`: the
//! "update available" toast for the active community theme, and the update
//! action it (and the Themes page) run.
//!
//! App-level wiring (the shell or session, not this module): call
//! [`sync_update_toast`] once after the session hydrates and again after
//! every `communityThemeState` event is stored in `Session::ancillary`
//! (see the session change in the Themes report). It reads the projection
//! from `session.ancillary["communityThemeState"]`.

use std::sync::Mutex;

use gpui::{App, Entity, Global};
use serde_json::Value;
use vrcx_0_application::profile::{CommunityThemeConfigureInput, CommunityThemeProjection};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::{ToastKind, ToastOptions, ToastPosition};

use crate::backend::Backend;
use crate::entity::actions::{toast, EntityActions};
use crate::session::Session;

/// What the toast says about the active theme's pending update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveUpdate {
    pub theme_id: String,
    pub theme_name: String,
    pub installed_version: String,
    pub latest_version: String,
}

impl ActiveUpdate {
    /// `${themeId}@${latestVersion}`: the key a dismissal is remembered by.
    pub fn key(&self) -> String {
        format!("{}@{}", self.theme_id, self.latest_version)
    }

    /// The toast description: `installed → latest`.
    pub fn description(&self) -> String {
        format!(
            "{} \u{2192} {}",
            self.installed_version, self.latest_version
        )
    }
}

/// `activeThemeName` and `activeUpdate` of the host: the update of the
/// installed theme while a community theme is enabled. `state` is the
/// `communityThemeState` projection as JSON.
pub fn active_update(state: &Value) -> Option<ActiveUpdate> {
    if !state
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return None;
    }
    let installed = state.get("installedTheme").filter(|v| v.is_object())?;
    let theme_id = installed.get("themeId")?.as_str()?;
    let update = state
        .get("updates")?
        .as_array()?
        .iter()
        .find(|u| u.get("themeId").and_then(Value::as_str) == Some(theme_id))?;
    let text = |v: &Value, key: &str| {
        v.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    Some(ActiveUpdate {
        theme_id: theme_id.to_string(),
        theme_name: text(installed, "themeName"),
        installed_version: text(update, "installedVersion"),
        latest_version: text(update, "latestVersion"),
    })
}

/// What the host remembers between calls (the toast id and the key it was
/// shown for, `dismissedUpdateKeyRef`).
#[derive(Default)]
struct ToastState {
    toast_id: Option<u64>,
    shown_key: Option<String>,
}

#[derive(Default)]
struct Shared(Mutex<ToastState>);

impl Global for Shared {}

/// `CommunityThemeUpdateToastHost`'s effect: shows the sticky update toast
/// for the active theme (once per `themeId@latestVersion`), and closes it
/// when there is no update for the active theme. Like `dismissedUpdateKeyRef`
/// the key is remembered for the life of the app, whether the user closed the
/// toast or the update went away for a moment (the theme state flaps while
/// the page checks or updates), so a dismissed toast does not come back for
/// the same version; a newer version shows it again.
pub fn sync_update_toast(session: &Entity<Session>, cx: &mut App) {
    if !cx.has_global::<Shared>() {
        cx.set_global(Shared::default());
    }
    let active = active_update(&session.read(cx).ancillary["communityThemeState"]);
    let toaster = cx
        .try_global::<EntityActions>()
        .and_then(|a| a.toaster.clone());
    let Some(toaster) = toaster else {
        return;
    };
    let Some(active) = active else {
        let id = cx.global::<Shared>().0.lock().unwrap().toast_id.take();
        if let Some(id) = id {
            toaster.update(cx, |toaster, cx| toaster.dismiss(id, cx));
        }
        return;
    };
    let key = active.key();
    {
        let state = cx.global::<Shared>().0.lock().unwrap();
        if state.shown_key.as_deref() == Some(key.as_str()) {
            return;
        }
    }
    // A toast for an older version is replaced.
    let previous = cx.global::<Shared>().0.lock().unwrap().toast_id.take();
    if let Some(id) = previous {
        toaster.update(cx, |toaster, cx| toaster.dismiss(id, cx));
    }
    let title = t_with(
        "view.community_themes.toast.update_available",
        &[("name", active.theme_name.clone())],
        cx,
    );
    let session = session.clone();
    let theme_id = active.theme_id.clone();
    let options = ToastOptions::new(ToastKind::Info, title)
        .description(active.description())
        .timeout(None)
        // `CommunityThemeUpdateToastHost`: `position: 'bottom-right'`.
        .position(ToastPosition::BottomRight)
        .close_button()
        .action(
            t("view.community_themes.action.update", cx),
            move |_, cx| {
                update_community_theme(&session, theme_id.clone(), cx);
            },
        );
    let id = toaster.update(cx, |toaster, cx| toaster.show(options, cx));
    let mut state = cx.global::<Shared>().0.lock().unwrap();
    state.toast_id = Some(id);
    state.shown_key = Some(key);
}

/// The result of one update: the host's projection and the updated
/// theme's version.
pub struct Updated {
    pub projection: CommunityThemeProjection,
    pub version: String,
}

/// `updateInstalledCommunityTheme`: `Update { themeId }`, then the version
/// the theme has in the result. An empty error means the runtime is not
/// running.
pub async fn update_installed(backend: &Backend, theme_id: String) -> Result<Updated, String> {
    let id = theme_id.clone();
    let result = backend
        .call_async(move |h| async move {
            h.configure_community_theme(CommunityThemeConfigureInput::Update { theme_id: id })
                .await
                .map_err(|e| e.to_string())
        })
        .await;
    let projection = result.ok_or_else(String::new)??;
    let version = projection
        .installed_themes
        .iter()
        .find(|theme| theme.theme_id == theme_id)
        .map(|theme| theme.version.clone())
        .ok_or_else(|| format!("Community theme was not updated: {theme_id}."))?;
    Ok(Updated {
        projection,
        version,
    })
}

/// An error message, or `view.community_themes.toast.update_failed` when
/// there is none.
pub fn failure_title(message: String, cx: &App) -> String {
    if message.is_empty() {
        t("view.community_themes.toast.update_failed", cx).to_string()
    } else {
        message
    }
}

/// `updateCommunityTheme(themeId, t)`: updates the theme and toasts the
/// result. Run by the toast's Update button (a user action).
pub fn update_community_theme(session: &Entity<Session>, theme_id: String, cx: &mut App) {
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    cx.spawn(async move |cx| {
        let result = update_installed(&backend, theme_id).await;
        cx.update(|cx| match result {
            Ok(updated) => toast(
                ToastKind::Success,
                t_with(
                    "view.community_themes.toast.theme_updated",
                    &[("version", updated.version)],
                    cx,
                ),
                cx,
            ),
            Err(message) => toast(ToastKind::Error, failure_title(message, cx), cx),
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(enabled: bool, updates: Value) -> Value {
        json!({
            "enabled": enabled,
            "installedTheme": { "themeId": "a", "themeName": "Alpha" },
            "updates": updates,
        })
    }

    fn update(id: &str) -> Value {
        json!({ "themeId": id, "installedVersion": "1.0.0", "latestVersion": "1.1.0" })
    }

    #[test]
    fn active_update_needs_an_enabled_theme_with_an_update() {
        let found = active_update(&state(true, json!([update("b"), update("a")]))).unwrap();
        assert_eq!(found.theme_name, "Alpha");
        assert_eq!(found.key(), "a@1.1.0");
        assert_eq!(found.description(), "1.0.0 \u{2192} 1.1.0");
        assert!(active_update(&state(false, json!([update("a")]))).is_none());
        assert!(active_update(&state(true, json!([update("b")]))).is_none());
        assert!(active_update(&json!(null)).is_none());
        let none_installed =
            json!({ "enabled": true, "installedTheme": null, "updates": [update("a")] });
        assert!(active_update(&none_installed).is_none());
    }
}
