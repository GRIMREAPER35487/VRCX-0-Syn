//! Shared id normalisation, comparators and search matching.

use std::cmp::Ordering;

use serde_json::Value;

/// `normalizeString` / `normalizeFriendListId` / `normalizeMutualFriendId`:
/// the id trimmed.
pub fn normalize_id(value: &str) -> String {
    value.trim().to_string()
}

/// `normalizeEntityId` / `normalizeFavoriteEntityId` on a JSON value.
pub fn normalize_entity_id(value: &Value) -> String {
    match value {
        Value::String(s) => s.trim().to_string(),
        Value::Null => String::new(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        other => other.to_string().trim().to_string(),
    }
}

/// A name to show, or the id when the name is empty.
pub fn name_or_id(name: &str, id: &str) -> String {
    (if name.is_empty() { id } else { name }).to_string()
}

/// `extractFileId`: the first `file_[0-9A-Za-z-]+` in the text (empty when
/// there is none).
pub fn extract_file_id(text: &str) -> &str {
    let mut from = 0;
    while let Some(found) = text[from..].find("file_") {
        let start = from + found;
        let rest = &text[start + 5..];
        let len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(rest.len());
        if len > 0 {
            return &text[start..start + 5 + len];
        }
        from = start + 5;
    }
    ""
}

/// `friendOptionMatches`: every whitespace-separated token of the query is
/// in the option's search text, case-blind.
pub fn option_matches(search: &str, query: &str) -> bool {
    let text = search.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|token| text.contains(token))
}

/// `localeCompare`, roughly: case-insensitive (by `str::to_lowercase`), then
/// lower case before upper. [`crate::roster::locale_compare`] folds per
/// character instead.
pub fn locale_compare_lowercased(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| b.cmp(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_ids_skip_a_bare_prefix() {
        assert_eq!(extract_file_id("file_ then file_x1-Y/2"), "file_x1-Y");
        assert_eq!(extract_file_id("https://example.com"), "");
    }
}
