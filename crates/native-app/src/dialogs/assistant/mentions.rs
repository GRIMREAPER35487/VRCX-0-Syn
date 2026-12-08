//! `mentions.ts` and `entityLinks.ts`: the `[@name](vrcx-0://user/open?id=)`
//! tokens a mention becomes in a prompt, and the links a reply's names get
//! when the tools returned them.

use std::collections::{HashMap, HashSet};

use super::store::Entity;

const MENTION_QUERY_LIMIT: usize = 32;

/// `MentionTarget`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionTarget {
    /// `user` or `world`.
    pub kind: &'static str,
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MentionSegment {
    Text(String),
    Mention(MentionTarget),
}

/// `entityHref`.
pub fn entity_href(kind: &str, id: &str) -> String {
    format!("vrcx-0://{kind}/open?id={id}")
}

/// `parseEntityHref`: `(kind, id)` of a `vrcx-0://user|world/open?id=` link
/// whose id has no `&`, `#` or whitespace.
pub fn parse_entity_href(href: &str) -> Option<(&'static str, String)> {
    let (kind, rest) = if let Some(rest) = href.strip_prefix("vrcx-0://user/open?id=") {
        ("user", rest)
    } else {
        let rest = href.strip_prefix("vrcx-0://world/open?id=")?;
        ("world", rest)
    };
    (!rest.is_empty() && !rest.contains(['&', '#']) && !rest.contains(char::is_whitespace))
        .then(|| (kind, rest.to_string()))
}

/// `mentionToken`: link syntax in the name is escaped so a name cannot
/// rewrite the link.
pub fn mention_token(target: &MentionTarget) -> String {
    let mut name = String::new();
    for c in target.name.chars() {
        if matches!(c, '\\' | '[' | ']' | '(' | ')') {
            name.push('\\');
        }
        name.push(c);
    }
    format!("[@{name}]({})", entity_href(target.kind, &target.id))
}

/// `encodeMentions`: each picked `@name` (longest first) becomes its token;
/// other `@names` stay as typed.
pub fn encode_mentions(text: &str, mentions: &HashMap<String, MentionTarget>) -> String {
    let mut names: Vec<&String> = mentions.keys().filter(|n| !n.is_empty()).collect();
    if names.is_empty() {
        return text.to_string();
    }
    names.sort_by_key(|n| std::cmp::Reverse(n.chars().count()));
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('@') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        match names.iter().find(|name| after.starts_with(name.as_str())) {
            Some(name) => {
                out.push_str(&mention_token(&mentions[name.as_str()]));
                rest = &after[name.len()..];
            }
            None => {
                out.push('@');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The earliest `](vrcx-0://user|world/open?id=` in `text`: where it starts
/// and its length, and the kind.
fn find_marker(text: &str) -> Option<(usize, usize, &'static str)> {
    let user = text.find("](vrcx-0://user/open?id=");
    let world = text.find("](vrcx-0://world/open?id=");
    match (user, world) {
        (Some(u), Some(w)) if w < u => Some((w, "](vrcx-0://world/open?id=".len(), "world")),
        (Some(u), _) => Some((u, "](vrcx-0://user/open?id=".len(), "user")),
        (None, Some(w)) => Some((w, "](vrcx-0://world/open?id=".len(), "world")),
        (None, None) => None,
    }
}

/// `splitMentions`: a prompt's text and its mention tokens.
pub fn split_mentions(text: &str) -> Vec<MentionSegment> {
    let mut segments = Vec::new();
    let mut rest = text;
    let mut pending = String::new();
    while let Some((marker, len, kind)) = find_marker(rest) {
        let after = &rest[marker + len..];
        let open = rest[..marker].rfind("[@");
        let close = after.find(')');
        let (Some(open), Some(close)) = (open, close) else {
            pending.push_str(&rest[..marker + len]);
            rest = after;
            continue;
        };
        pending.push_str(&rest[..open]);
        if !pending.is_empty() {
            segments.push(MentionSegment::Text(std::mem::take(&mut pending)));
        }
        let raw_name = &rest[open + 2..marker];
        let mut name = String::new();
        let mut chars = raw_name.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\'
                && chars
                    .peek()
                    .is_some_and(|n| matches!(n, '\\' | '[' | ']' | '(' | ')'))
            {
                name.push(chars.next().unwrap_or(c));
            } else {
                name.push(c);
            }
        }
        segments.push(MentionSegment::Mention(MentionTarget {
            kind,
            id: after[..close].to_string(),
            name,
        }));
        rest = &after[close + 1..];
    }
    pending.push_str(rest);
    if !pending.is_empty() {
        segments.push(MentionSegment::Text(pending));
    }
    segments
}

/// `findMentionQuery`: the `@query` being typed before `caret` (a byte
/// offset), only at a word start.
pub fn find_mention_query(text: &str, caret: usize) -> Option<(usize, String)> {
    let caret = caret.min(text.len());
    let before = text.get(..caret)?;
    let start = before.rfind('@')?;
    if start > 0 {
        let previous = before[..start].chars().next_back()?;
        if !previous.is_whitespace() {
            return None;
        }
    }
    let query = &before[start + 1..];
    if query.chars().count() > MENTION_QUERY_LIMIT || query.contains(['\n', '@']) {
        return None;
    }
    Some((start, query.to_string()))
}

// ----------------------------------------------------------- Entity links

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `linkableNames`: name to href for the users and worlds a tool returned,
/// leaving out one-character names and names two entities share.
fn linkable_names(entities: &[Entity]) -> HashMap<String, String> {
    let mut by_name: HashMap<String, Option<String>> = HashMap::new();
    for entity in entities {
        if entity.kind != "user" && entity.kind != "world" {
            continue;
        }
        let name = entity.display_name.trim();
        if name.chars().count() < 2 {
            continue;
        }
        let href = entity_href(&entity.kind, &entity.id);
        let slot = by_name
            .entry(name.to_string())
            .or_insert(Some(href.clone()));
        if slot.as_deref() != Some(href.as_str()) {
            *slot = None;
        }
    }
    by_name
        .into_iter()
        .filter_map(|(name, href)| href.map(|h| (name, h)))
        .collect()
}

/// `entityLinking`: the markdown with every name the tools returned turned
/// into a link to its user or world (outside code and existing links), and
/// the set of hrefs that are allowed to stay links.
pub fn link_entities(markdown: &str, entities: &[Entity]) -> (String, HashSet<String>) {
    let names = linkable_names(entities);
    let hrefs: HashSet<String> = names.values().cloned().collect();
    if names.is_empty() {
        return (markdown.to_string(), hrefs);
    }
    let mut ordered: Vec<&String> = names.keys().collect();
    ordered.sort_by_key(|n| std::cmp::Reverse(n.chars().count()));

    let mut out = String::with_capacity(markdown.len() + 64);
    let mut fence: Option<(char, usize)> = None;
    for (index, line) in markdown.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let trimmed = line.trim_start_matches(' ');
        let marker = trimmed
            .chars()
            .next()
            .filter(|c| (*c == '`' || *c == '~') && line.len() - trimmed.len() <= 3);
        let run = marker.map_or(0, |m| trimmed.chars().take_while(|c| *c == m).count());
        match (fence, marker) {
            (Some((open, len)), Some(m)) if m == open && run >= len => {
                fence = None;
                out.push_str(line);
                continue;
            }
            (Some(_), _) => {
                out.push_str(line);
                continue;
            }
            (None, Some(m)) if run >= 3 => {
                fence = Some((m, run));
                out.push_str(line);
                continue;
            }
            _ => {}
        }
        link_line(line, &ordered, &names, &mut out);
    }
    (out, hrefs)
}

/// One line outside a fence: names in plain text become links.
fn link_line(line: &str, ordered: &[&String], names: &HashMap<String, String>, out: &mut String) {
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (byte, c) = chars[i];
        match c {
            '`' => {
                // An inline code span: copy to the matching run.
                let run = chars[i..].iter().take_while(|(_, ch)| *ch == '`').count();
                let ticks = "`".repeat(run);
                let after = byte + run;
                match line[after..].find(&ticks) {
                    Some(end) => {
                        let stop = after + end + run;
                        out.push_str(&line[byte..stop]);
                        i = chars.partition_point(|(b, _)| *b < stop);
                    }
                    None => {
                        out.push_str(&line[byte..after]);
                        i += run;
                    }
                }
                continue;
            }
            '[' => {
                // An existing link: `[text](url)` stays as written.
                if let Some(end) = existing_link_end(&line[byte..]) {
                    let stop = byte + end;
                    out.push_str(&line[byte..stop]);
                    i = chars.partition_point(|(b, _)| *b < stop);
                    continue;
                }
            }
            '<' => {
                if let Some(end) = line[byte..].find('>') {
                    let stop = byte + end + 1;
                    out.push_str(&line[byte..stop]);
                    i = chars.partition_point(|(b, _)| *b < stop);
                    continue;
                }
            }
            '\\' => {
                out.push_str(
                    &line[byte..(byte
                        + c.len_utf8()
                        + chars.get(i + 1).map_or(0, |(_, n)| n.len_utf8()))],
                );
                i += 2;
                continue;
            }
            _ => {}
        }
        let rest = &line[byte..];
        let matched = ordered.iter().find(|name| {
            if !rest.starts_with(name.as_str()) {
                return false;
            }
            let first = name.chars().next().unwrap_or(' ');
            let last = name.chars().next_back().unwrap_or(' ');
            let before = line[..byte].chars().next_back();
            let after = rest[name.len()..].chars().next();
            !(is_word(first) && before.is_some_and(is_word))
                && !(is_word(last) && after.is_some_and(is_word))
        });
        match matched {
            Some(name) => {
                out.push('[');
                for ch in name.chars() {
                    if matches!(ch, '\\' | '[' | ']') {
                        out.push('\\');
                    }
                    out.push(ch);
                }
                out.push_str("](");
                out.push_str(&names[name.as_str()]);
                out.push(')');
                let stop = byte + name.len();
                i = chars.partition_point(|(b, _)| *b < stop);
            }
            None => {
                out.push(c);
                i += 1;
            }
        }
    }
}

/// Where `[text](url)` ends in `text` (which starts at `[`), if it is one.
fn existing_link_end(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut close = None;
    let mut chars = text.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '[' => depth += 1,
            ']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    close = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let url = text[close + 1..].strip_prefix('(')?;
    url.find(')').map(|end| close + 2 + end + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(kind: &'static str, id: &str, name: &str) -> MentionTarget {
        MentionTarget {
            kind,
            id: id.into(),
            name: name.into(),
        }
    }

    #[test]
    fn encodes_picked_names_longest_first_and_leaves_unknown_names_alone() {
        let mentions: HashMap<String, MentionTarget> = [
            ("Al", target("user", "usr_1", "Al")),
            ("Alice B", target("user", "usr_2", "Alice B")),
            ("Night Pier", target("world", "wrld_1", "Night Pier")),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        assert_eq!(
            encode_mentions("@Al and @Alice B vs @Carol at @Night Pier", &mentions),
            "[@Al](vrcx-0://user/open?id=usr_1) and [@Alice B](vrcx-0://user/open?id=usr_2) vs @Carol at [@Night Pier](vrcx-0://world/open?id=wrld_1)"
        );
    }

    #[test]
    fn splits_mention_tokens_back_out_keeping_brackets_inside_names() {
        assert_eq!(
            split_mentions(
                "hi [@Alice [VR]](vrcx-0://user/open?id=usr_1) at [@Pier](vrcx-0://world/open?id=wrld_1)!"
            ),
            vec![
                MentionSegment::Text("hi ".into()),
                MentionSegment::Mention(target("user", "usr_1", "Alice [VR]")),
                MentionSegment::Text(" at ".into()),
                MentionSegment::Mention(target("world", "wrld_1", "Pier")),
                MentionSegment::Text("!".into()),
            ]
        );
        assert_eq!(
            split_mentions("[docs](vrcx-0://user/open?id=x)"),
            vec![MentionSegment::Text(
                "[docs](vrcx-0://user/open?id=x)".into()
            )]
        );
    }

    #[test]
    fn escapes_link_syntax_in_names_so_a_name_cannot_rewrite_the_link() {
        let target = target("user", "usr_1", "evil](https://x.example) [VR \\[");
        let token = mention_token(&target);
        assert_eq!(
            token,
            "[@evil\\]\\(https://x.example\\) \\[VR \\\\\\[](vrcx-0://user/open?id=usr_1)"
        );
        assert_eq!(
            split_mentions(&format!("hi {token}")),
            vec![
                MentionSegment::Text("hi ".into()),
                MentionSegment::Mention(target)
            ]
        );
    }

    #[test]
    fn finds_an_at_query_only_at_a_word_start_before_the_caret() {
        assert_eq!(find_mention_query("ask @ali", 8), Some((4, "ali".into())));
        assert_eq!(find_mention_query("mail a@b", 8), None);
        assert_eq!(find_mention_query("@ali\nnext", 9), None);
    }

    #[test]
    fn parses_entity_hrefs() {
        assert_eq!(
            parse_entity_href("vrcx-0://user/open?id=usr_1"),
            Some(("user", "usr_1".into()))
        );
        assert_eq!(parse_entity_href("vrcx-0://user/open?id=a&b"), None);
        assert_eq!(parse_entity_href("https://example.com"), None);
    }

    fn entity(kind: &str, id: &str, name: &str) -> Entity {
        Entity {
            kind: kind.into(),
            id: id.into(),
            display_name: name.into(),
        }
    }

    #[test]
    fn links_names_the_tools_returned() {
        let entities = [
            entity("user", "usr_k", "K0519"),
            entity("world", "wrld_m", "米白温馨小屋"),
            entity("user", "usr_al", "Al"),
            entity("user", "usr_1", "孤"),
        ];
        let (text, hrefs) = link_entities(
            "Most with **K0519** (not K05190), at 米白温馨小屋. Also `K0519` and [x](vrcx-0://user/open?id=usr_fake).",
            &entities,
        );
        assert_eq!(
            text,
            "Most with **[K0519](vrcx-0://user/open?id=usr_k)** (not K05190), at [米白温馨小屋](vrcx-0://world/open?id=wrld_m). Also `K0519` and [x](vrcx-0://user/open?id=usr_fake)."
        );
        assert!(hrefs.contains("vrcx-0://user/open?id=usr_k"));
        assert!(!hrefs.contains("vrcx-0://user/open?id=usr_fake"));
    }

    #[test]
    fn leaves_fenced_code_and_ambiguous_names_alone() {
        let entities = [
            entity("user", "usr_a", "Sam"),
            entity("user", "usr_b", "Sam"),
            entity("user", "usr_c", "Kim"),
        ];
        let (text, _) = link_entities("Sam met Kim\n```\nKim\n```\nKim", &entities);
        assert_eq!(
            text,
            "Sam met [Kim](vrcx-0://user/open?id=usr_c)\n```\nKim\n```\n[Kim](vrcx-0://user/open?id=usr_c)"
        );
    }
}
