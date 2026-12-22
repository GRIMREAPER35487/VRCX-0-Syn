//! `removeConfusables` (`src/services/confusables.ts`): look-alike letters
//! and digits back to plain ones, for name search.

mod table;

use unicode_normalization::UnicodeNormalization;

/// `regexSymbolWithCombiningMarks`'s mark blocks: dropped after a symbol.
fn is_combining(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

/// `regexLineBreakCombiningMarks`.
fn is_line_break_mark(c: char) -> bool {
    let cp = c as u32;
    table::MARKS
        .binary_search_by(|&(lo, hi)| {
            if hi < cp {
                std::cmp::Ordering::Less
            } else if lo > cp {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// `removeConfusables`: NFC, marks and whitespace removed, each look-alike
/// replaced. Printable ASCII comes back unchanged (whitespace kept).
pub fn remove_confusables(text: &str) -> String {
    if text.bytes().all(|b| (b'!'..=b'~').contains(&b)) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut after_symbol = false;
    for c in text.nfc() {
        if is_line_break_mark(c) {
            continue;
        }
        if is_combining(c) && after_symbol {
            continue;
        }
        after_symbol = !is_combining(c);
        if c.is_whitespace() {
            continue;
        }
        match table::TABLE.binary_search_by_key(&c, |&(k, _)| k) {
            Ok(i) => out.push_str(table::TABLE[i].1),
            Err(_) => out.push(c),
        }
    }
    out
}

/// `toSearchKey`: what names and name queries are compared by, so a plain
/// query finds a fancy-font name.
pub fn to_search_key(text: &str) -> String {
    remove_confusables(text).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::{remove_confusables, to_search_key};

    #[test]
    fn builds_the_same_search_key_for_fancy_font_names_and_plain_queries() {
        assert_eq!(
            to_search_key("\u{1d4dc}\u{1d4ea}\u{1d4f9}\u{1d4ea} \u{1d1c}\u{455}\u{1d07}\u{280}"),
            to_search_key("Mapa user")
        );
    }

    #[test]
    fn folds_look_alikes_and_drops_whitespace() {
        assert_eq!(remove_confusables("plain"), "plain");
        assert_eq!(remove_confusables("\u{ff21}\u{ff4c}ice Star"), "AliceStar");
        assert_eq!(remove_confusables("z\u{0301}oe"), "zoe");
        assert_eq!(remove_confusables("\u{2460}"), "1");
    }
}
