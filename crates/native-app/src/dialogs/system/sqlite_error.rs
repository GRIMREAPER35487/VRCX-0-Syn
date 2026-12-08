//! `sqliteErrorDialogService.ts`: the dialog a database error raises, one
//! per error category and at most once a minute. The web raises it from the
//! invoke wrapper for every failed command (`notifySQLiteError`); native
//! callers pass their error text to [`report_error`] (or
//! [`super::report_sqlite_error`]).
//!
//! A malformed database offers a confirm; the other categories are notices.

use std::sync::Mutex;

use gpui::{App, Window};
use vrcx_0_native_kit::i18n::t;

use crate::entity::modal::{confirm, Confirm};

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

    /// `SQLITE_ERROR_DIALOGS[category].method === 'confirm'`.
    pub fn is_confirm(self) -> bool {
        self == Category::Malformed
    }

    /// `titleKey`.
    pub fn title_key(self) -> &'static str {
        match self {
            Category::Malformed => "repository.sqlite_repository.modal.your_database_is_corrupted",
            Category::DiskFull => "repository.sqlite_repository.modal.disk_full_title",
            Category::Locked => "repository.sqlite_repository.modal.database_locked_title",
            Category::IoError => "repository.sqlite_repository.modal.disk_io_error_title",
        }
    }

    /// `descriptionKey`.
    pub fn description_key(self) -> &'static str {
        match self {
            Category::Malformed => {
                "repository.sqlite_repository.modal.please_repair_or_delete_your_database_file_by_fo"
            }
            Category::DiskFull => "repository.sqlite_repository.modal.disk_full_description",
            Category::Locked => "repository.sqlite_repository.modal.database_locked_description",
            Category::IoError => "repository.sqlite_repository.modal.disk_io_error_description",
        }
    }
}

/// `lastShownAtByCategory`.
static LAST_SHOWN: Mutex<[Option<i64>; 4]> = Mutex::new([None; 4]);

/// Whether a dialog shown at `last` (ms) is past its cooldown at `now`.
pub fn cooldown_elapsed(last: Option<i64>, now: i64) -> bool {
    last.is_none_or(|last| now - last >= COOLDOWN_MS)
}

/// Takes the category's slot when its cooldown is over.
fn claim(category: Category, now: i64) -> bool {
    let Ok(mut shown) = LAST_SHOWN.lock() else {
        return false;
    };
    let slot = &mut shown[category.index()];
    if !cooldown_elapsed(*slot, now) {
        return false;
    }
    *slot = Some(now);
    true
}

/// `showSQLiteErrorDialog`: the dialog of the error's category on `window`,
/// unless one was shown in the last minute. Returns whether it opened.
pub fn show(message: &str, category: Option<Category>, window: &mut Window, cx: &mut App) -> bool {
    let Some(category) = category.or_else(|| Category::of_message(message)) else {
        return false;
    };
    if !claim(category, chrono::Utc::now().timestamp_millis()) {
        return false;
    }
    let close = t("common.actions.close", cx).to_string();
    let options = Confirm {
        title: t(category.title_key(), cx).to_string(),
        description: t(category.description_key(), cx).to_string(),
        // `alert` has one button; `confirm` the default pair.
        confirm_text: if category.is_confirm() {
            String::new()
        } else {
            close.clone()
        },
        cancel_text: if category.is_confirm() {
            String::new()
        } else {
            close
        },
        destructive: false,
    };
    confirm(options, |_, _, _| {}, window, cx);
    true
}

/// [`show`] on the active window, for a caller that only has `cx` (a task
/// that failed). Returns whether a dialog opened.
pub fn report_error(message: &str, category: Option<Category>, cx: &mut App) -> bool {
    // Don't take the cooldown for an error that is not one of ours.
    if category.is_none() && Category::of_message(message).is_none() {
        return false;
    }
    let Some(window) = cx.active_window() else {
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
    fn only_a_corrupted_database_offers_a_confirm() {
        assert!(Category::Malformed.is_confirm());
        assert!(!Category::DiskFull.is_confirm());
        assert!(!Category::Locked.is_confirm());
        assert!(!Category::IoError.is_confirm());
    }

    #[test]
    fn the_cooldown_lasts_a_minute() {
        assert!(cooldown_elapsed(None, 0));
        assert!(!cooldown_elapsed(Some(1_000), 60_999));
        assert!(cooldown_elapsed(Some(1_000), 61_000));
    }
}
