//! `formatDifferenceHtml` (`FeedDifferenceHtml.ts`): a word diff of two
//! texts, removed words struck through on `destructive/10`, added ones on
//! `primary/10`, as text with highlight ranges instead of HTML.

use std::collections::HashMap;
use std::ops::Range;

/// What a highlighted range is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Added,
    Removed,
}

const BR: &str = "\u{4}";
const ADD: char = '\u{1}';
const DEL: char = '\u{2}';
const END: char = '\u{3}';

/// `split(/\s+/)` then `split(/(<br>)/)`: whitespace-separated words, each
/// line break its own token.
fn words(text: &str) -> Vec<String> {
    let text = text.replace('\n', BR);
    let mut parts: Vec<&str> = Vec::new();
    let mut start = 0;
    let mut in_space = false;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            if !in_space {
                parts.push(&text[start..i]);
                in_space = true;
            }
        } else if in_space {
            start = i;
            in_space = false;
        }
    }
    parts.push(if in_space { "" } else { &text[start..] });
    let mut out = Vec::new();
    for word in parts {
        let mut rest = word;
        loop {
            match rest.find(BR) {
                Some(at) => {
                    out.push(rest[..at].to_string());
                    out.push(BR.to_string());
                    rest = &rest[at + BR.len()..];
                }
                None => {
                    out.push(rest.to_string());
                    break;
                }
            }
        }
    }
    out
}

struct Diff {
    old: Vec<String>,
    new: Vec<String>,
}

impl Diff {
    fn longest(&self, os: usize, oe: usize, ns: usize, ne: usize) -> (usize, usize, usize) {
        let (mut bo, mut bn, mut size) = (os, ns, 0);
        let mut lookup: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, word) in self.old.iter().enumerate().take(oe).skip(os) {
            lookup.entry(word.as_str()).or_default().push(i);
        }
        for j in ns..ne {
            let Some(positions) = lookup.get(self.new[j].as_str()) else {
                continue;
            };
            for &i in positions {
                let mut n = 0;
                while i + n < oe && j + n < ne && self.old[i + n] == self.new[j + n] {
                    n += 1;
                }
                if n > size {
                    (bo, bn, size) = (i, j, n);
                }
            }
        }
        (bo, bn, size)
    }

    fn build(words: &[String], marker: char) -> Vec<String> {
        let joined = words
            .iter()
            .filter(|w| !w.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        let mut out = Vec::new();
        for (i, part) in joined.split(BR).enumerate() {
            if i > 0 {
                out.push(BR.to_string());
            }
            if !part.is_empty() {
                out.push(format!("{marker}{part}{END}"));
            }
        }
        out
    }

    fn run(&self, os: usize, oe: usize, ns: usize, ne: usize) -> Vec<String> {
        let mut out = Vec::new();
        let (mo, mn, size) = self.longest(os, oe, ns, ne);
        if size > 0 {
            if os < mo || ns < mn {
                out.extend(self.run(os, mo, ns, mn));
            }
            out.push(self.old[mo..mo + size].join(" "));
            if mo + size < oe || mn + size < ne {
                out.extend(self.run(mo + size, oe, mn + size, ne));
            }
        } else {
            if os < oe {
                out.extend(Self::build(&self.old[os..oe], DEL));
            }
            if ns < ne {
                out.extend(Self::build(&self.new[ns..ne], ADD));
            }
        }
        out
    }
}

/// `/<br>[ ]+<br>/g` to `<br><br>`, matches not overlapping.
fn collapse_break_spaces(text: &str, br: char) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == br {
            let mut j = i + 1;
            while j < chars.len() && chars[j] == ' ' {
                j += 1;
            }
            if j > i + 1 && j < chars.len() && chars[j] == br {
                out.push(br);
                out.push(br);
                i = j + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// The diff of `old` and `new` as display text (line breaks as `\n`) and
/// the added and removed ranges in it.
pub fn word_diff(old: &str, new: &str) -> (String, Vec<(Range<usize>, Mark)>) {
    let diff = Diff {
        old: words(old),
        new: words(new),
    };
    let joined = diff.run(0, diff.old.len(), 0, diff.new.len()).join(" ");
    // `.replace(/<br>[ ]+<br>/g, '<br><br>').replace(/<br> /g, '<br>')`.
    let br = BR.chars().next().unwrap_or(' ');
    let text = collapse_break_spaces(&joined, br);
    let text = text.replace(&format!("{br} "), BR);
    let mut shown = String::with_capacity(text.len());
    let mut marks = Vec::new();
    let mut open: Option<(usize, Mark)> = None;
    for c in text.chars() {
        match c {
            ADD => open = Some((shown.len(), Mark::Added)),
            DEL => open = Some((shown.len(), Mark::Removed)),
            END => {
                if let Some((start, mark)) = open.take() {
                    marks.push((start..shown.len(), mark));
                }
            }
            c if c == br => shown.push('\n'),
            c => shown.push(c),
        }
    }
    (shown, marks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(old: &str, new: &str) -> String {
        let (text, marks) = word_diff(old, new);
        let mut out = String::new();
        let mut last = 0;
        for (range, mark) in marks {
            out.push_str(&text[last..range.start]);
            let tag = if mark == Mark::Added { '+' } else { '-' };
            out.push_str(&format!("[{tag}{}]", &text[range.clone()]));
            last = range.end;
        }
        out.push_str(&text[last..]);
        out
    }

    #[test]
    fn marks_changed_words() {
        assert_eq!(
            render("hello big world", "hello small world"),
            "hello [-big] [+small] world"
        );
        assert_eq!(render("", "new bio"), "[+new bio]");
        assert_eq!(render("old", ""), "[-old]");
        assert_eq!(render("same", "same"), "same");
    }

    #[test]
    fn keeps_line_breaks() {
        // The matched run keeps its space before the break, as the HTML
        // ("a <br>") does.
        assert_eq!(render("a\nb", "a\nc"), "a \n[-b] [+c]");
        assert_eq!(render("a\n\nb", "a\n\nb"), "a \n\nb");
    }
}
