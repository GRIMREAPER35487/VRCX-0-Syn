//! `screenshotShareStore.ts` and `screenshotPrintOptionsStore.ts`: the
//! share targets, whether a send is running, and the saved print options,
//! shared by every share and print dialog.

use gpui::{App, AppContext as _, Entity, Global};
use vrcx_0_core::screenshots::ScreenshotShareTarget;

use super::caption::{PrintOptions, DEFAULT_OPTIONS};

/// The two stores.
pub struct ShareStore {
    pub targets: Vec<ScreenshotShareTarget>,
    pub loaded: bool,
    pub sending: bool,
    pub print_options: PrintOptions,
    pub print_loaded: bool,
}

impl Default for ShareStore {
    fn default() -> Self {
        Self {
            targets: Vec::new(),
            loaded: false,
            sending: false,
            print_options: DEFAULT_OPTIONS,
            print_loaded: false,
        }
    }
}

impl ShareStore {
    /// `setLoadedTargets`.
    pub fn set_loaded_targets(&mut self, targets: Vec<ScreenshotShareTarget>) {
        self.targets = targets;
        self.loaded = true;
    }

    /// `upsertTarget`: replaced in place, or appended.
    pub fn upsert_target(&mut self, saved: ScreenshotShareTarget) {
        match self.targets.iter_mut().find(|target| target.id == saved.id) {
            Some(slot) => *slot = saved,
            None => self.targets.push(saved),
        }
    }

    /// `removeTarget`.
    pub fn remove_target(&mut self, id: &str) {
        self.targets.retain(|target| target.id != id);
    }

    /// `markInvalid`.
    pub fn mark_invalid(&mut self, id: &str) {
        if let Some(target) = self.targets.iter_mut().find(|target| target.id == id) {
            target.invalid = true;
        }
    }

    /// `setLoadedOptions`.
    pub fn set_print_options(&mut self, options: PrintOptions) {
        self.print_options = options;
        self.print_loaded = true;
    }

    /// The targets a send can use (`!invalid`).
    pub fn valid_targets(&self) -> Vec<ScreenshotShareTarget> {
        self.targets
            .iter()
            .filter(|target| !target.invalid)
            .cloned()
            .collect()
    }

    /// The one-click targets (`quick && !invalid`).
    pub fn quick_targets(&self) -> Vec<ScreenshotShareTarget> {
        self.targets
            .iter()
            .filter(|target| target.quick && !target.invalid)
            .cloned()
            .collect()
    }
}

struct StoreHandle(Entity<ShareStore>);

impl Global for StoreHandle {}

/// The app's one store.
pub fn store(cx: &mut App) -> Entity<ShareStore> {
    if let Some(handle) = cx.try_global::<StoreHandle>() {
        return handle.0.clone();
    }
    let entity = cx.new(|_| ShareStore::default());
    cx.set_global(StoreHandle(entity.clone()));
    entity
}

/// What a share command's error means (`screenshotShareErrorText`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShareError {
    Http(String),
    Invalid,
    TooLarge,
    RateLimited,
    Network,
    File,
    Other(String),
}

impl ShareError {
    /// The code is what follows the last `": "`.
    pub fn classify(message: &str) -> Self {
        let code = message.rsplit(": ").next().unwrap_or(message);
        if let Some(status) = code.strip_prefix("http") {
            if !status.is_empty() && status.bytes().all(|b| b.is_ascii_digit()) {
                return Self::Http(status.to_string());
            }
        }
        match code {
            "invalid" => Self::Invalid,
            "tooLarge" => Self::TooLarge,
            "rateLimited" => Self::RateLimited,
            "network" => Self::Network,
            "file" => Self::File,
            _ => Self::Other(message.to_string()),
        }
    }
}

/// The text of a share error.
pub fn error_text(message: &str, cx: &App) -> String {
    use vrcx_0_native_kit::i18n::{t, t_with};
    match ShareError::classify(message) {
        ShareError::Http(status) => t_with(
            "view.tools.screenshot_share.error.http",
            &[("status", status)],
            cx,
        )
        .to_string(),
        ShareError::Invalid => t("view.tools.screenshot_share.error.invalid", cx).to_string(),
        ShareError::TooLarge => t("view.tools.screenshot_share.error.too_large", cx).to_string(),
        ShareError::RateLimited => {
            t("view.tools.screenshot_share.error.rate_limited", cx).to_string()
        }
        ShareError::Network => t("view.tools.screenshot_share.error.network", cx).to_string(),
        ShareError::File => t("view.tools.screenshot_share.error.file", cx).to_string(),
        ShareError::Other(message) => message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrcx_0_core::screenshots::ScreenshotShareFields;

    fn target(id: &str, name: &str) -> ScreenshotShareTarget {
        ScreenshotShareTarget {
            id: id.into(),
            name: name.into(),
            url_hint: "\u{2026}abcd".into(),
            fields: ScreenshotShareFields::default(),
            quick: false,
            invalid: false,
        }
    }

    #[test]
    fn loading_marks_the_store_loaded() {
        let mut store = ShareStore::default();
        assert!(!store.loaded);
        store.set_loaded_targets(vec![target("a", "A"), target("b", "B")]);
        assert!(store.loaded);
        assert_eq!(store.targets.len(), 2);
    }

    #[test]
    fn a_saved_target_replaces_in_place_and_a_new_one_appends() {
        let mut store = ShareStore::default();
        store.set_loaded_targets(vec![target("a", "A"), target("b", "B")]);
        store.upsert_target(target("a", "Renamed"));
        store.upsert_target(target("c", "C"));
        let names: Vec<&str> = store.targets.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Renamed", "B", "C"]);
    }

    #[test]
    fn removing_and_invalidating_targets() {
        let mut store = ShareStore::default();
        store.set_loaded_targets(vec![target("a", "A"), target("b", "B")]);
        store.mark_invalid("a");
        assert!(store.targets[0].invalid);
        assert_eq!(store.valid_targets().len(), 1);
        store.remove_target("a");
        assert_eq!(store.targets.len(), 1);
        assert_eq!(store.targets[0].id, "b");
    }

    #[test]
    fn quick_targets_skip_invalid_ones() {
        let mut store = ShareStore::default();
        let mut a = target("a", "A");
        a.quick = true;
        let mut b = target("b", "B");
        b.quick = true;
        b.invalid = true;
        store.set_loaded_targets(vec![a, b, target("c", "C")]);
        let quick: Vec<String> = store.quick_targets().into_iter().map(|t| t.id).collect();
        assert_eq!(quick, ["a"]);
    }

    #[test]
    fn print_options_load_once() {
        let mut store = ShareStore::default();
        assert!(!store.print_loaded);
        store.set_print_options(PrintOptions {
            style: super::super::caption::PrintStyle::Classic,
            ..DEFAULT_OPTIONS
        });
        assert!(store.print_loaded);
    }

    #[test]
    fn the_error_code_is_read_out_of_a_wrapped_command_error() {
        assert_eq!(
            ShareError::classify(
                "Tauri command failed: app__save_screenshot_share_target: invalid"
            ),
            ShareError::Invalid
        );
        assert_eq!(
            ShareError::classify("http500"),
            ShareError::Http("500".into())
        );
        assert_eq!(ShareError::classify("tooLarge"), ShareError::TooLarge);
        assert_eq!(
            ShareError::classify("something else"),
            ShareError::Other("something else".into())
        );
    }
}
