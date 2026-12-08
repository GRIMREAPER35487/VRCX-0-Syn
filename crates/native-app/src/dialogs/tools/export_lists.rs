//! The export list dialogs (`ExportListDialogs.tsx`): Discord names,
//! the friends list (CSV or JSON) and the own avatars list. Each shows its
//! text in a read-only mono textarea (`ToolTextarea`, `toolsDialogUtils.ts`
//! and `ToolsDialogControls.tsx`); nothing is written or sent.
//!
//! The helpers at the top (`csv_escape`, the friend id and memo readers, the
//! dialog header and the read-only textarea) are shared with the sibling tool
//! dialogs (`note_export`, `profile_backup`, `offline_record`).

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, Focusable as _, FontWeight, SharedString,
    Window,
};
use gpui_component::input::{Textarea, TextareaState};
use serde_json::{json, Value};
use vrcx_0_core::entity_profile::replace_bio_symbols;
use vrcx_0_core::OwnerId;
use vrcx_0_native_kit::extras::MONO;
use vrcx_0_native_kit::forms::field_description;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::TEXT_ENTRY_CONTEXT;
use vrcx_0_native_kit::page::{toolbar_segmented, SegmentOption};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::super::host;
use crate::entity::actions::toast;
use crate::session::Session;

const DIALOG: &str = "tool-export-list";

// ------------------------------------------------------------ Shared helpers

/// `needsCsvQuotes` (`shared/utils/csv.ts`).
pub(super) fn needs_csv_quotes(value: &str) -> bool {
    value.contains(',') || value.contains('"') || value.chars().any(|c| (c as u32) <= 31)
}

/// `formatCsvField` / `csvEscape`.
pub(super) fn csv_escape(value: &str) -> String {
    if needs_csv_quotes(value) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// `getFriendIds`: the signed-in user's own `friends` list when it has
/// entries, else the roster order.
pub(super) fn friend_ids(session: &Session) -> Vec<String> {
    let direct: Vec<String> = session
        .current_user
        .get("friends")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|id| id.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if direct.is_empty() {
        session.roster.order().to_vec()
    } else {
        direct
    }
}

/// `getCurrentUserId`.
pub(super) fn current_user_id(session: &Session) -> String {
    if !session.user_id.is_empty() {
        return session.user_id.to_string();
    }
    session
        .current_user
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// `getUserMemoMap`: the stored user memos by user id.
pub(super) fn memo_map(host: &crate::settings::advanced_ops::Host) -> Vec<(String, String)> {
    host.local_data()
        .memo_list_users()
        .map(|rows| {
            rows.into_iter()
                .filter(|row| !row.user_id.is_empty())
                .map(|row| (row.user_id, row.memo))
                .collect()
        })
        .unwrap_or_default()
}

/// `getProfileBioMap`: the stored profile bios of the user's friends.
fn bio_map(host: &crate::settings::advanced_ops::Host, user_id: &str) -> Vec<(String, String)> {
    if user_id.is_empty() {
        return Vec::new();
    }
    host.local_data()
        .profile_bio_list(OwnerId::new(user_id.to_string()))
        .map(|rows| rows.into_iter().map(|r| (r.user_id, r.bio)).collect())
        .unwrap_or_default()
}

/// `DialogHeader`: `DialogTitle` (`text-base font-medium`) over the muted
/// `DialogDescription`.
pub(super) fn dialog_header(
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    cx: &App,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(text::BASE))
                .font_weight(FontWeight::MEDIUM)
                .child(title.into()),
        )
        .children(description.map(|d| field_description(d, cx)))
        .into_any_element()
}

/// `JSON.stringify(value, null, 4)`.
pub(super) fn pretty_json(value: &Value) -> String {
    use serde::Serialize;
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    if value.serialize(&mut serializer).is_err() {
        return String::new();
    }
    String::from_utf8(out).unwrap_or_default()
}

/// The dialog width: `sm:max-w-*` less the viewport margins.
pub(super) fn max_width(max: f32, viewport: gpui::Size<gpui::Pixels>) -> f32 {
    max.min(f32::from(viewport.width) - 32.)
}

fn export_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    max_width(768., viewport)
}

/// State of a read-only `ToolTextarea` of `rows` rows.
pub(super) fn tool_textarea_state(
    rows: usize,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextareaState> {
    cx.new(|cx| TextareaState::new(window, cx).auto_grow(rows, rows))
}

/// Puts `value` into the textarea when it differs (the text is loaded
/// after the dialog opens).
pub(super) fn sync_textarea(
    state: &Entity<TextareaState>,
    value: &str,
    window: &mut Window,
    cx: &mut App,
) {
    if state.read(cx).value().as_ref() != value {
        let value = value.to_string();
        state.update(cx, |s, cx| s.set_value(value, window, cx));
    }
}

/// `ToolTextarea`: read-only, `font-mono text-xs`, a click selects it all.
pub(super) fn tool_textarea(
    id: &'static str,
    state: &Entity<TextareaState>,
    window: &mut Window,
    cx: &App,
) -> impl IntoElement {
    let t = theme(cx);
    let p = t.palette().clone();
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    let bg = if t.is_dark() {
        p.get("input/30")
    } else {
        gpui::transparent_black()
    };
    let border = if focused {
        p.get("ring")
    } else {
        p.get("input")
    };
    let select = state.clone();
    div()
        .id(id)
        .key_context(TEXT_ENTRY_CONTEXT)
        .w_full()
        .on_click(move |_, window, cx| {
            select.update(cx, |s, cx| s.select_all(window, cx));
        })
        .child(
            Textarea::new(state)
                .readonly(true)
                .w_full()
                .font_family(MONO)
                .text_size(px(text::XS))
                .bg(bg)
                .border_color(border),
        )
}

// ------------------------------------------------------------------ Dialogs

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    DiscordNames,
    FriendsList,
    AvatarsList,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Csv,
    Json,
}

struct ExportDialog {
    session: Entity<Session>,
    kind: Kind,
    csv: String,
    json: String,
    format: Format,
    loading: bool,
    area: Entity<TextareaState>,
}

/// Opens the export dialog for `key` (`export-discord-names`,
/// `export-friends-list` or `export-avatars-list`).
pub fn open(session: &Entity<Session>, key: &str, window: &mut Window, cx: &mut App) {
    let kind = match key {
        "export-discord-names" => Kind::DiscordNames,
        "export-friends-list" => Kind::FriendsList,
        "export-avatars-list" => Kind::AvatarsList,
        _ => return,
    };
    let area = tool_textarea_state(15, window, cx);
    let dialog = cx.new(|_| ExportDialog {
        session: session.clone(),
        kind,
        csv: String::new(),
        json: String::new(),
        format: Format::Csv,
        loading: false,
        area,
    });
    host::open(
        DIALOG,
        dialog.clone(),
        host::DialogSpec::popover(export_width),
        window,
        cx,
    );
    dialog.update(cx, |d, cx| d.load(cx));
}

/// The discord name in `text` (`discordRegex`:
/// `/(?:discord|dc|dis)(?: |=|:|˸|;)(.*)/i`, group 1 trimmed).
fn discord_name_in(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = chars.iter().map(|c| c.to_ascii_lowercase()).collect();
    let is_separator = |c: char| matches!(c, ' ' | '=' | ':' | '\u{02f8}' | ';');
    for start in 0..chars.len() {
        for word in ["discord", "dc", "dis"] {
            let word: Vec<char> = word.chars().collect();
            let end = start + word.len();
            if end < chars.len() && lower[start..end] == word[..] && is_separator(chars[end]) {
                let rest: String = chars[end + 1..]
                    .iter()
                    .take_while(|c| !matches!(**c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
                    .collect();
                return Some(rest.trim().to_string());
            }
        }
    }
    None
}

/// The first non-empty discord name of the status text, then the bio.
fn discord_name(status_description: &str, bio: &str) -> Option<String> {
    [status_description.to_string(), replace_bio_symbols(bio)]
        .iter()
        .filter_map(|text| discord_name_in(text))
        .find(|name| !name.is_empty())
}

impl ExportDialog {
    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let kind = self.kind;
        let (ids, user, names): (Vec<String>, String, Vec<(String, String, String)>) = {
            let s = self.session.read(cx);
            let ids = friend_ids(s);
            let names = ids
                .iter()
                .map(|id| {
                    let friend = s.roster.friends.get(id);
                    (
                        id.clone(),
                        friend.map(|f| f.display_name.clone()).unwrap_or_default(),
                        friend
                            .map(|f| f.status_description.clone())
                            .unwrap_or_default(),
                    )
                })
                .collect();
            (ids, current_user_id(s), names)
        };
        self.loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| match kind {
            Kind::DiscordNames => {
                let bios = backend
                    .call(move |h| bio_map(h, &user))
                    .await
                    .unwrap_or_default();
                let bios: std::collections::HashMap<String, String> = bios.into_iter().collect();
                let mut lines = vec!["DisplayName,DiscordName".to_string()];
                for (id, display_name, status) in &names {
                    let bio = bios.get(id).map(String::as_str).unwrap_or("");
                    if let Some(name) = discord_name(status, bio) {
                        let shown = if display_name.is_empty() {
                            id
                        } else {
                            display_name
                        };
                        lines.push(format!("{},{}", csv_escape(shown), csv_escape(&name)));
                    }
                }
                let _ = this.update(cx, |d, cx| {
                    d.csv = lines.join("\n");
                    d.loading = false;
                    cx.notify();
                });
            }
            Kind::FriendsList => {
                let memos = backend.call(memo_map).await;
                let _ = this.update(cx, |d, cx| match memos {
                    Some(memos) => {
                        let memos: std::collections::HashMap<String, String> =
                            memos.into_iter().collect();
                        let mut lines = vec!["UserID,DisplayName,LocalNote".to_string()];
                        for (id, display_name, _) in &names {
                            let memo = memos.get(id).cloned().unwrap_or_default();
                            let memo = memo.replace('\n', " ");
                            lines.push(format!(
                                "{},{},{}",
                                csv_escape(id),
                                csv_escape(display_name),
                                csv_escape(&memo)
                            ));
                        }
                        d.csv = lines.join("\n");
                        d.json = pretty_json(&json!({ "friends": ids }));
                        d.loading = false;
                        cx.notify();
                    }
                    None => {
                        d.loading = false;
                        cx.notify();
                        toast(
                            ToastKind::Error,
                            t("host.tools_dialogs.toast.failed_to_export_friends_list", cx),
                            cx,
                        );
                    }
                });
            }
            Kind::AvatarsList => {
                let avatars = backend
                    .call_async(|h| async move {
                        let input = serde_json::from_value(json!({
                            "currentAvatarId": "",
                            "previousAvatarSwapTime": 0.0,
                        }))
                        .map_err(|e| e.to_string())?;
                        let rows = h
                            .avatars()
                            .my_avatars(input)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok::<Vec<(String, String)>, String>(
                            rows.iter()
                                .map(|row| {
                                    let get = |k: &str| match row.get(k) {
                                        Some(Value::String(s)) => s.clone(),
                                        Some(Value::Null) | None => String::new(),
                                        Some(other) => other.to_string(),
                                    };
                                    (get("id"), get("name"))
                                })
                                .collect(),
                        )
                    })
                    .await;
                let _ = this.update(cx, |d, cx| {
                    d.loading = false;
                    match avatars {
                        Some(Ok(rows)) => {
                            let mut lines = vec!["AvatarID,AvatarName".to_string()];
                            for (id, name) in rows {
                                lines.push(format!("{},{}", csv_escape(&id), csv_escape(&name)));
                            }
                            d.csv = lines.join("\n");
                        }
                        _ => toast(
                            ToastKind::Error,
                            t("host.tools_dialogs.toast.failed_to_export_avatar_list", cx),
                            cx,
                        ),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn text(&self) -> &str {
        match (self.kind, self.format) {
            (Kind::FriendsList, Format::Json) => &self.json,
            _ => &self.csv,
        }
    }
}

impl Render for ExportDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, description) = match self.kind {
            Kind::DiscordNames => (
                "dialog.discord_names.header",
                "dialog.discord_names.description",
            ),
            Kind::FriendsList => (
                "dialog.export_friends_list.header",
                "dialog.export_friends_list.description",
            ),
            Kind::AvatarsList => (
                "dialog.export_own_avatars.header",
                "dialog.export_own_avatars.description",
            ),
        };
        let description = if self.kind == Kind::AvatarsList && self.loading {
            t("common.loading", cx)
        } else {
            t(description, cx)
        };
        let content = self.text().to_string();
        sync_textarea(&self.area, &content, window, cx);

        let mut body = div().flex().flex_col().gap(px(8.));
        if self.kind == Kind::FriendsList {
            let this = cx.entity();
            let options = [
                SegmentOption::new(t("dialog.export_friends_list.csv", cx)),
                SegmentOption::new(t("dialog.export_friends_list.json", cx)),
            ];
            let selected = match self.format {
                Format::Csv => 0,
                Format::Json => 1,
            };
            body = body.child(div().flex().child(toolbar_segmented(
                "export-friends-format",
                &options,
                Some(selected),
                false,
                move |index, _, cx| {
                    this.update(cx, |d, cx| {
                        d.format = if index == 0 {
                            Format::Csv
                        } else {
                            Format::Json
                        };
                        cx.notify();
                    });
                },
            )));
        }
        body = body.child(tool_textarea("export-list-text", &self.area, window, cx));
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(dialog_header(t(title, cx), Some(description), cx))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_fields_quote_commas_quotes_and_control_characters() {
        assert_eq!(csv_escape("plain"), "plain");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_escape("line\nbreak"), "\"line\nbreak\"");
        assert_eq!(csv_escape(""), "");
    }

    #[test]
    fn discord_names_come_from_the_status_first_and_the_bio_otherwise() {
        assert_eq!(
            discord_name("Discord: status#0001", "dc bio#0002").as_deref(),
            Some("status#0001")
        );
        assert_eq!(
            discord_name("busy", "my DISCORD=bio#0002 ").as_deref(),
            Some("bio#0002")
        );
        assert_eq!(discord_name("busy", "nothing here"), None);
        // A status with the keyword but no name falls through to the bio.
        assert_eq!(
            discord_name("discord: ", "dis;fallback").as_deref(),
            Some("fallback")
        );
    }

    #[test]
    fn the_discord_pattern_accepts_the_look_alike_colon() {
        assert_eq!(discord_name_in("dc\u{02f8}name").as_deref(), Some("name"));
        assert_eq!(discord_name_in("discordname"), None);
        assert_eq!(
            discord_name_in("dc:first\nsecond").as_deref(),
            Some("first")
        );
    }

    #[test]
    fn bios_are_restored_before_matching() {
        // `replaceBioSymbols` turns the full-width colon look-alike back.
        assert_eq!(
            discord_name("", "discord\u{02f8} ＠name").as_deref(),
            Some("@name")
        );
    }
}
