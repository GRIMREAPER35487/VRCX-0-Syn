//! `code-block.tsx` as `HighlightedCodeBlock` uses it: a bordered block with
//! a language header and copy button over monospace lines, coloured like
//! the app's shiki setup (`github-light` / `github-dark`) for the languages
//! the app shows outside the assistant: JSON, bash and TOML.
//! Gallery: `--page code`, the web's `?page=code`.

use crate::smooth_scroll::SmoothScroll;
use std::time::Duration;

use crate::scale::px;
use gpui::{
    div, prelude::*, App, ClipboardItem, ElementId, FontWeight, HighlightStyle, Hsla, SharedString,
    StyledText, Window,
};

use crate::components::{icon, text_xs, Button, ButtonSize, ButtonVariant};
use crate::extras::MONO;
use crate::theme::{radius_lg, text, theme};

/// What a piece of code is, as far as the GitHub themes colour it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    /// Punctuation, operators, bare TOML keys: the theme foreground.
    Plain,
    /// JSON keys, numbers, `true`/`false`/`null`, command-line flags.
    Constant,
    String,
    /// A shell command name, a TOML table name.
    Function,
    Comment,
}

impl Token {
    fn color(self, dark: bool) -> Hsla {
        let hex = match (self, dark) {
            (Token::Plain, false) => 0x24292e,
            (Token::Plain, true) => 0xe1e4e8,
            (Token::Constant, false) => 0x005cc5,
            (Token::Constant, true) => 0x79b8ff,
            (Token::String, false) => 0x032f62,
            (Token::String, true) => 0x9ecbff,
            (Token::Function, false) => 0x6f42c1,
            (Token::Function, true) => 0xb392f0,
            (Token::Comment, _) => 0x6a737d,
        };
        gpui::rgb(hex).into()
    }
}

/// One line as `(byte range, token)` runs covering it.
pub type Line = Vec<(std::ops::Range<usize>, Token)>;

/// Splits `code` into lines of coloured runs. Unknown languages stay plain
/// (as the web shows code it has no grammar for).
pub fn tokenize(code: &str, language: &str) -> Vec<(String, Line)> {
    let lang = language.to_ascii_lowercase();
    code.strip_suffix('\n')
        .unwrap_or(code)
        .split('\n')
        .map(|line| {
            let runs = match lang.as_str() {
                "json" => json_line(line),
                "bash" | "sh" | "shell" | "shellscript" | "zsh" => bash_line(line),
                "toml" => toml_line(line),
                _ => vec![(0..line.len(), Token::Plain)],
            };
            (line.to_string(), runs)
        })
        .collect()
}

/// The end of a `"…"` string starting at `start` (past the closing quote,
/// or the line's end), honouring backslash escapes.
fn string_end(line: &str, start: usize) -> usize {
    let bytes = line.as_bytes();
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

fn push(runs: &mut Line, range: std::ops::Range<usize>, token: Token) {
    if range.is_empty() {
        return;
    }
    match runs.last_mut() {
        Some((last, t)) if *t == token && last.end == range.start => last.end = range.end,
        _ => runs.push((range, token)),
    }
}

fn json_line(line: &str) -> Line {
    let bytes = line.as_bytes();
    let mut runs = Line::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' {
            let end = string_end(line, i);
            // A key is a string followed by `:`.
            let key = line[end..].trim_start().starts_with(':');
            push(
                &mut runs,
                i..end,
                if key { Token::Constant } else { Token::String },
            );
            i = end;
        } else if c == b'-' || c.is_ascii_digit() {
            let end = i + line[i..]
                .find(|ch: char| !(ch.is_ascii_alphanumeric() || "+-.".contains(ch)))
                .unwrap_or(line.len() - i);
            push(&mut runs, i..end, Token::Constant);
            i = end;
        } else if c.is_ascii_alphabetic() {
            let end = i + line[i..]
                .find(|ch: char| !ch.is_ascii_alphabetic())
                .unwrap_or(line.len() - i);
            push(&mut runs, i..end, Token::Constant);
            i = end;
        } else {
            push(&mut runs, i..i + 1, Token::Plain);
            i += 1;
        }
    }
    runs
}

/// Shell words: the first word of each command is the command name, the
/// rest are arguments (strings), `-`/`--` flags are constants, `#` starts
/// a comment, and `|`, `&&`, `;` start a new command.
fn bash_line(line: &str) -> Line {
    let bytes = line.as_bytes();
    let mut runs = Line::new();
    let mut i = 0;
    let mut command = true;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b' ' || c == b'\t' {
            push(&mut runs, i..i + 1, Token::Plain);
            i += 1;
        } else if c == b'#' {
            push(&mut runs, i..bytes.len(), Token::Comment);
            break;
        } else if matches!(c, b'|' | b'&' | b';') {
            let end = i + line[i..]
                .find(|ch: char| !"|&;".contains(ch))
                .unwrap_or(line.len() - i);
            push(&mut runs, i..end, Token::Plain);
            command = true;
            i = end;
        } else {
            // One word, with quoted parts kept whole.
            let start = i;
            while i < bytes.len() && !matches!(bytes[i], b' ' | b'\t' | b'|' | b';' | b'&') {
                i = if matches!(bytes[i], b'"' | b'\'') {
                    let quote = bytes[i];
                    line[i + 1..]
                        .find(quote as char)
                        .map_or(bytes.len(), |n| i + n + 2)
                } else {
                    i + 1
                };
            }
            let token = if command {
                Token::Function
            } else if bytes[start] == b'-' {
                Token::Constant
            } else {
                Token::String
            };
            push(&mut runs, start..i, token);
            command = false;
        }
    }
    runs
}

/// TOML: `[table.names]` (names as functions), strings, numbers and
/// booleans (constants), `#` comments; keys and punctuation stay plain.
fn toml_line(line: &str) -> Line {
    let bytes = line.as_bytes();
    let mut runs = Line::new();
    let trimmed = line.trim_start();
    if trimmed.starts_with('[') {
        for (i, ch) in line.char_indices() {
            let token = if "[]. \t".contains(ch) {
                Token::Plain
            } else {
                Token::Function
            };
            push(&mut runs, i..i + ch.len_utf8(), token);
        }
        return runs;
    }
    let mut i = 0;
    let mut value = false;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'#' {
            push(&mut runs, i..bytes.len(), Token::Comment);
            break;
        } else if c == b'"' || c == b'\'' {
            let end = if c == b'"' {
                string_end(line, i)
            } else {
                line[i + 1..].find('\'').map_or(bytes.len(), |n| i + n + 2)
            };
            // Quoted keys (before `=`) stay plain.
            let key = line[end..].trim_start().starts_with('=');
            push(
                &mut runs,
                i..end,
                if key { Token::Plain } else { Token::String },
            );
            i = end;
        } else if value && (c.is_ascii_digit() || c == b'-' || c == b'+') {
            let end = i + line[i..]
                .find(|ch: char| !(ch.is_ascii_alphanumeric() || "+-._:".contains(ch)))
                .unwrap_or(line.len() - i);
            push(&mut runs, i..end, Token::Constant);
            i = end;
        } else if value && (line[i..].starts_with("true") || line[i..].starts_with("false")) {
            let end = i + if line[i..].starts_with("true") { 4 } else { 5 };
            push(&mut runs, i..end, Token::Constant);
            i = end;
        } else {
            if c == b'=' {
                value = true;
            } else if c == b',' || c == b'{' {
                value = false;
            }
            push(&mut runs, i..i + 1, Token::Plain);
            i += 1;
        }
    }
    runs
}

#[derive(Default)]
struct CopyState {
    copied: bool,
}

/// `HighlightedCodeBlock`: `rounded-lg border border-input` (dark
/// `bg-input/30`); a header with the language (a terminal icon and
/// "Terminal" for shells, "JSON" for json) and the copy button, then the
/// lines in 13px monospace at `leading-relaxed`. `small()` is `size="sm"`
/// (the only size the app uses), `wrap()` wraps long lines instead of
/// scrolling them.
#[derive(IntoElement)]
pub struct CodeBlock {
    id: ElementId,
    code: SharedString,
    language: SharedString,
    small: bool,
    wrap: bool,
    max_height: Option<f32>,
}

impl CodeBlock {
    pub fn new(
        id: impl Into<ElementId>,
        code: impl Into<SharedString>,
        language: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            code: code.into(),
            language: language.into(),
            small: false,
            wrap: false,
            max_height: None,
        }
    }
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }
    /// A cap on the lines' height, scrolling past it (`max-h-[45vh]`).
    pub fn max_height(mut self, height: f32) -> Self {
        self.max_height = Some(height);
        self
    }
}

const SHELLS: [&str; 5] = ["bash", "sh", "shell", "shellscript", "zsh"];
/// `leading-relaxed` at 13px.
const LINE: f32 = 13. * 1.625;

impl RenderOnce for CodeBlock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let p = t.palette().clone();
        let dark = t.is_dark();
        let pad = if self.small { 10. } else { 12. };
        let lower = self.language.to_ascii_lowercase();
        let shell = SHELLS.contains(&lower.as_str());
        let (title_icon, title): (&str, SharedString) = if shell {
            ("terminal", "Terminal".into())
        } else if lower == "json" {
            ("file-code", "JSON".into())
        } else {
            ("file-code", self.language.clone())
        };

        let copy =
            window.use_keyed_state((self.id.clone(), "copy"), cx, |_, _| CopyState::default());
        let copied = copy.read(cx).copied;
        let code = self.code.clone();
        let copy_button = Button::new((self.id.clone(), "copy-button"), "")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconXsMd)
            .icon(if copied { "check" } else { "copy" })
            .text_color(p.get("muted-foreground"))
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
                copy.update(cx, |s, cx| {
                    s.copied = true;
                    cx.notify();
                });
                let copy = copy.clone();
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                    copy.update(cx, |s, cx| {
                        s.copied = false;
                        cx.notify();
                    });
                })
                .detach();
            });

        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .px(px(pad))
            .pt(px(pad))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .text_size(px(if self.small { text::XS } else { text::SM }))
                    .line_height(px(if self.small {
                        text::XS_LINE
                    } else {
                        text::SM_LINE
                    }))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.get("foreground"))
                    .child(icon(title_icon, 14., p.get("foreground")))
                    .child(div().relative().top(px(-1.)).truncate().child(title)),
            )
            .child(div().ml_auto().mr(px(-6.)).my(px(-4.)).child(copy_button));

        let lines = tokenize(&self.code, &self.language);
        let wrap = self.wrap;
        let rows = lines.into_iter().map(move |(text_line, runs)| {
            let highlights: Vec<_> = runs
                .into_iter()
                .map(|(range, token)| {
                    (
                        range,
                        HighlightStyle {
                            color: Some(token.color(dark)),
                            ..Default::default()
                        },
                    )
                })
                .collect();
            let body = if text_line.is_empty() {
                // An empty line keeps its height.
                StyledText::new(" ")
            } else {
                StyledText::new(text_line).with_highlights(highlights)
            };
            div()
                .min_h(px(LINE))
                .when(!wrap, |el| el.whitespace_nowrap())
                .child(body)
        });

        let content = div()
            .id((self.id.clone(), "content"))
            .flex()
            .flex_col()
            .px(px(pad))
            .pt(px(if self.small { 6. } else { 8. }))
            .pb(px(pad))
            .font_family(MONO)
            .text_size(px(13.))
            .line_height(px(LINE))
            .text_color(Token::Plain.color(dark))
            .when(!wrap, |el| el.overflow_x_scroll())
            .when_some(self.max_height, |el, h| {
                el.max_h(px(h)).smooth_scroll_y(window, cx)
            })
            .children(rows);

        text_xs(div())
            .id(self.id)
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("input"))
            .when(dark, |el| el.bg(p.get("input/30")))
            .child(header)
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(line: &str, lang: &str) -> Vec<(String, Token)> {
        let (text, runs) = tokenize(line, lang).remove(0);
        runs.into_iter()
            .map(|(r, t)| (text[r].to_string(), t))
            .collect()
    }

    #[test]
    fn json_keys_values_and_literals() {
        assert_eq!(
            tokens(r#"  "id": "usr_1", "n": 12, "ok": null"#, "json"),
            vec![
                ("  ".into(), Token::Plain),
                ("\"id\"".into(), Token::Constant),
                (": ".into(), Token::Plain),
                ("\"usr_1\"".into(), Token::String),
                (", ".into(), Token::Plain),
                ("\"n\"".into(), Token::Constant),
                (": ".into(), Token::Plain),
                ("12".into(), Token::Constant),
                (", ".into(), Token::Plain),
                ("\"ok\"".into(), Token::Constant),
                (": ".into(), Token::Plain),
                ("null".into(), Token::Constant),
            ]
        );
    }

    #[test]
    fn bash_command_flags_and_arguments() {
        assert_eq!(
            tokens(r#"claude mcp --header "A: B""#, "bash"),
            vec![
                ("claude".into(), Token::Function),
                (" ".into(), Token::Plain),
                ("mcp".into(), Token::String),
                (" ".into(), Token::Plain),
                ("--header".into(), Token::Constant),
                (" ".into(), Token::Plain),
                ("\"A: B\"".into(), Token::String),
            ]
        );
    }

    #[test]
    fn toml_tables_keys_and_strings() {
        assert_eq!(
            tokens("[mcp_servers.vrcx-0]", "toml"),
            vec![
                ("[".into(), Token::Plain),
                ("mcp_servers".into(), Token::Function),
                (".".into(), Token::Plain),
                ("vrcx-0".into(), Token::Function),
                ("]".into(), Token::Plain),
            ]
        );
        assert_eq!(
            tokens(r#"h = { "A" = "B" }"#, "toml"),
            vec![
                (r#"h = { "A" = "#.into(), Token::Plain),
                ("\"B\"".into(), Token::String),
                (" }".into(), Token::Plain),
            ]
        );
    }
}
