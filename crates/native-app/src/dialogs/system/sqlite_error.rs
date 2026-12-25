//! `sqliteErrorDialogService.ts`: the dialog a database error raises, one
//! per error category: a corrupted database once per run, the others at most
//! once a minute. The web raises it from the
//! invoke wrapper for every failed command (`notifySQLiteError`); native
//! callers pass their error text to [`report_error`] (or
//! [`super::report_sqlite_error`]).
//!
//! A malformed database offers a confirm ("Open backup tools" / "Not now",
//! opening the profile backup dialog); the other categories are notices.
//! Every category's dialog shows the error text as collapsible details
//! (`details: error.message`).

use std::sync::Mutex;

use gpui::{App, Window};
use vrcx_0_native_kit::i18n::t;

use crate::entity::modal::{confirm, Confirm};
use crate::entity::AppSession;

/// `SQLITE_DIALOG_COOLDOWN_MS`.
pub const COOLDOWN_MS: i64 = 60_000;

/// `SqliteErrorCategory`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Malformed,
    DiskFull,
    Locked,
    IoError,
}

/// `SQLITE_ERROR_PATTERNS`: the lowercase message fragments of each category.
const PATTERNS: [(Category, &[&str]); 4] = [
    (Category::Malformed, &["database disk image is malformed"]),
    (Category::DiskFull, &["database or disk is full"]),
    (
        Category::Locked,
        &["database is locked", "attempt to write a readonly database"],
    ),
    (Category::IoError, &["disk i/o error"]),
];

impl Category {
    fn index(self) -> usize {
        match self {
            Category::Malformed => 0,
            Category::DiskFull => 1,
            Category::Locked => 2,
            Category::IoError => 3,
        }
    }

    /// `getSQLiteErrorCategory` for a message without a category of its own.
    pub fn of_message(message: &str) -> Option<Self> {
        let message = message.to_lowercase();
        PATTERNS
            .iter()
            .find(|(_, matches)| matches.iter().any(|pattern| message.contains(pattern)))
            .map(|(category, _)| *category)
    }

    /// `SQLITE_ERROR_DIALOGS[category].offerBackup`: a confirm that opens
    /// the profile backup dialog.
    pub fn offers_backup(self) -> bool {
        self == Category::Malformed
    }

    /// `repeatAfterMs`: `None` shows the dialog once per run.
    pub fn repeat_after_ms(self) -> Option<i64> {
        match self {
            Category::Malformed => None,
            _ => Some(COOLDOWN_MS),
        }
    }

    /// `titleKey`.
    pub fn title_key(self) -> &'static str {
        match self {
            Category::Malformed => "repository.sqlite_repository.modal.database_corrupted_title",
            Category::DiskFull => "repository.sqlite_repository.modal.disk_full_title",
            Category::Locked => "repository.sqlite_repository.modal.database_locked_title",
            Category::IoError => "repository.sqlite_repository.modal.disk_io_error_title",
        }
    }

    /// `descriptionKey`.
    pub fn description_key(self) -> &'static str {
        match self {
            Category::Malformed => {
                "repository.sqlite_repository.modal.database_corrupted_description"
            }
            Category::DiskFull => "repository.sqlite_repository.modal.disk_full_description",
            Category::Locked => "repository.sqlite_repository.modal.database_locked_description",
            Category::IoError => "repository.sqlite_repository.modal.disk_io_error_description",
        }
    }
}

/// `lastShownAtByCategory`.
static LAST_SHOWN: Mutex<[Option<i64>; 4]> = Mutex::new([None; 4]);

/// Whether a dialog shown at `last` (ms) may show again at `now`: never
/// shown, or `repeat_after` has passed (`None`: once per run).
pub fn may_repeat(last: Option<i64>, repeat_after: Option<i64>, now: i64) -> bool {
    match (last, repeat_after) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(last), Some(after)) => now - last >= after,
    }
}

/// Takes the category's slot when its cooldown is over.
fn claim(category: Category, now: i64) -> bool {
    let Ok(mut shown) = LAST_SHOWN.lock() else {
        return false;
    };
    let slot = &mut shown[category.index()];
    if !may_repeat(*slot, category.repeat_after_ms(), now) {
        return false;
    }
    *slot = Some(now);
    true
}

/// `showSQLiteErrorDialog`: the dialog of the error's category on `window`,
/// unless its repeat rule holds it back. Returns whether it opened.
pub fn show(message: &str, category: Option<Category>, window: &mut Window, cx: &mut App) -> bool {
    let Some(category) = category.or_else(|| Category::of_message(message)) else {
        return false;
    };
    if !claim(category, vrcx_0_native_kit::dates::now_ms()) {
        return false;
    }
    let title = t(category.title_key(), cx).to_string();
    let description = t(category.description_key(), cx).to_string();
    if category.offers_backup() {
        let options = Confirm {
            title,
            description,
            details: message.to_string(),
            confirm_text: t("repository.sqlite_repository.modal.open_backup_tools", cx).to_string(),
            cancel_text: t("repository.sqlite_repository.modal.not_now", cx).to_string(),
            destructive: false,
        };
        confirm(
            options,
            |ok, window, cx| {
                // `setSystemHostOpen('profileBackupOpen', true)`.
                if !ok {
                    return;
                }
                if let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) {
                    crate::dialogs::tools::profile_backup::open(&session, window, cx);
                }
            },
            window,
            cx,
        );
    } else {
        // `alert`: one button.
        let button = t("common.actions.close", cx).to_string();
        let options = Confirm {
            title,
            description,
            details: message.to_string(),
            confirm_text: button.clone(),
            cancel_text: button,
            destructive: false,
        };
        confirm(options, |_, _, _| {}, window, cx);
    }
    true
}

/// [`show`] on the main window (in front or not), for a caller that only has `cx` (a task
/// that failed). Returns whether a dialog opened.
pub fn report_error(message: &str, category: Option<Category>, cx: &mut App) -> bool {
    // Don't take the cooldown for an error that is not one of ours.
    if category.is_none() && Category::of_message(message).is_none() {
        return false;
    }
    let Some(window) = crate::platform::main_window::current(cx).or_else(|| cx.active_window())
    else {
        return false;
    };
    window
        .update(cx, |_, window, cx| show(message, category, window, cx))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_map_to_their_categories() {
        let of = Category::of_message;
        assert_eq!(
            of("Database error: database disk image is malformed"),
            Some(Category::Malformed)
        );
        assert_eq!(of("database or disk is full"), Some(Category::DiskFull));
        assert_eq!(of("Database Is Locked"), Some(Category::Locked));
        assert_eq!(
            of("attempt to write a readonly database"),
            Some(Category::Locked)
        );
        assert_eq!(of("disk I/O error"), Some(Category::IoError));
        assert_eq!(of("no such table: feed"), None);
    }

    #[test]
    fn only_a_corrupted_database_offers_the_backup_tools() {
        assert!(Category::Malformed.offers_backup());
        assert!(!Category::DiskFull.offers_backup());
        assert!(!Category::Locked.offers_backup());
        assert!(!Category::IoError.offers_backup());
        assert_eq!(
            Category::Malformed.title_key(),
            "repository.sqlite_repository.modal.database_corrupted_title"
        );
        assert_eq!(
            Category::Malformed.description_key(),
            "repository.sqlite_repository.modal.database_corrupted_description"
        );
    }

    #[test]
    fn the_cooldown_lasts_a_minute() {
        let after = Category::DiskFull.repeat_after_ms();
        assert_eq!(after, Some(COOLDOWN_MS));
        assert!(may_repeat(None, after, 0));
        assert!(!may_repeat(Some(1_000), after, 60_999));
        assert!(may_repeat(Some(1_000), after, 61_000));
    }

    #[test]
    fn the_corruption_notice_shows_once_per_run() {
        let after = Category::Malformed.repeat_after_ms();
        assert_eq!(after, None);
        assert!(may_repeat(None, after, 0));
        assert!(!may_repeat(Some(0), after, 24 * 60 * 60 * 1000));
    }
}
