//! `QuickSearchDialog` (`src/components/sidebar/QuickSearchDialog.tsx`) with
//! `QuickSearchProvider` (`components/layout/QuickSearchProvider.tsx`): the
//! Ctrl+K palette. With no query it lists recently opened results and what
//! can be searched; with one it lists direct access, pages and tools,
//! friends, own and favorite avatars and worlds, own and joined groups
//! (`appQuickSearchQuery`, local rows first, then the remote ones) and
//! settings. Choosing a result opens it.
//!
//! It opens on the app's dialog stack ([`super::host`]) as a popover dialog.

use std::rc::Rc;
use std::time::Duration;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, KeyDownEvent, ScrollHandle,
    SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_application::social::{
    QuickSearchEntityType, QuickSearchMatchedField, QuickSearchQueryInput, QuickSearchQueryOutput,
    QuickSearchResult,
};
use vrcx_0_native_kit::components::{icon, spinner_sized};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_sm, text, theme};

use crate::entity::actions::{self, WorldTarget};
use crate::entity::user::{hex, image_url};
use crate::entity::AppSession;
use crate::nav;
use crate::session::Session;
use crate::settings::manifest;
use crate::tools::defs::TOOLS;

const DIALOG_ID: &str = "quick-search";
/// `sm:max-w-2xl`.
const DIALOG_WIDTH: f32 = 672.;
/// `NAV_RESULT_LIMIT`.
const NAV_RESULT_LIMIT: usize = 6;
/// `USER_QUERY_MIN_LENGTH`.
const USER_QUERY_MIN_LENGTH: usize = 1;
/// `HISTORY_LIMIT`.
const HISTORY_LIMIT: usize = 5;
/// `SETTINGS_QUERY_MIN_LENGTH`.
const SETTINGS_QUERY_MIN_LENGTH: usize = 2;
/// `SETTINGS_RESULT_LIMIT`.
const SETTINGS_RESULT_LIMIT: usize = 5;
/// `useQuickSearchResults`'s debounce.
const SEARCH_DELAY: Duration = Duration::from_millis(250);

/// Jumps to a page (a nav key); the shell sets its route.
pub type Navigate = Rc<dyn Fn(&str, &mut App)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Friend,
    Avatar,
    World,
    Group,
}

impl From<QuickSearchEntityType> for Kind {
    fn from(value: QuickSearchEntityType) -> Self {
        match value {
            QuickSearchEntityType::Friend => Kind::Friend,
            QuickSearchEntityType::Avatar => Kind::Avatar,
            QuickSearchEntityType::World => Kind::World,
            QuickSearchEntityType::Group => Kind::Group,
        }
    }
}

/// One result row (`QuickSearchResult`), also what the history keeps.
#[derive(Clone)]
struct Entry {
    id: String,
    kind: Kind,
    name: String,
    image_url: String,
    memo: String,
    note: String,
    matched_name: bool,
    user_colour: String,
}

impl Entry {
    fn from_result(row: &QuickSearchResult, endpoint: &str) -> Self {
        Self {
            id: row.id.clone(),
            kind: row.entity_type.into(),
            name: row.name.clone(),
            image_url: image_url(&row.image_url, 64, endpoint),
            memo: row.memo.clone(),
            note: row.note.clone(),
            matched_name: row.matched_field == QuickSearchMatchedField::Name,
            user_colour: row.user_colour.clone(),
        }
    }
}

/// `quickSearchHistory.ts`: the last results opened, per account, kept in
/// `quick-search-history.json` next to the image cache.
#[derive(Default)]
struct History {
    /// The file's `accounts`, loaded on first use.
    accounts: std::collections::HashMap<String, Vec<Entry>>,
    loaded: bool,
}

impl gpui::Global for History {}

const HISTORY_FILE_NAME: &str = "quick-search-history.json";
const HISTORY_VERSION: u64 = 1;

/// `accountKey`: `JSON.stringify([endpoint, userId])`.
fn account_key(session: &Session) -> String {
    serde_json::to_string(&[session.endpoint.trim(), session.user_id.trim()]).unwrap_or_default()
}

fn history_path(session: &Session) -> Option<std::path::PathBuf> {
    session
        .backend
        .as_ref()
        .map(|b| b.image_cache_dir.with_file_name(HISTORY_FILE_NAME))
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Friend => "friend",
        Kind::Avatar => "avatar",
        Kind::World => "world",
        Kind::Group => "group",
    }
}

fn kind_from_name(name: &str) -> Option<Kind> {
    match name {
        "friend" => Some(Kind::Friend),
        "avatar" => Some(Kind::Avatar),
        "world" => Some(Kind::World),
        "group" => Some(Kind::Group),
        _ => None,
    }
}

/// `parseEntry`: bad entries are dropped.
fn parse_entry(value: &serde_json::Value) -> Option<Entry> {
    let id = value.get("id")?.as_str()?;
    let kind = kind_from_name(value.get("type")?.as_str()?)?;
    let name = value.get("name")?.as_str()?;
    if id.trim().is_empty() || id.trim().starts_with("fvrt_") {
        return None;
    }
    let image_url = match value.get("imageUrl") {
        None | Some(serde_json::Value::Null) => "",
        Some(v) => v.as_str()?,
    };
    Some(Entry {
        id: id.to_string(),
        kind,
        name: name.to_string(),
        image_url: image_url.to_string(),
        memo: String::new(),
        note: String::new(),
        matched_name: true,
        user_colour: String::new(),
    })
}

/// `parseHistoryFile`: an unknown version or shape is an empty history.
fn parse_history_file(text: &str) -> std::collections::HashMap<String, Vec<Entry>> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return Default::default();
    };
    if value.get("version").and_then(serde_json::Value::as_u64) != Some(HISTORY_VERSION) {
        return Default::default();
    }
    let Some(accounts) = value.get("accounts").and_then(serde_json::Value::as_object) else {
        return Default::default();
    };
    accounts
        .iter()
        .filter_map(|(account, entries)| {
            let entries = entries.as_array()?;
            let parsed: Vec<Entry> = entries
                .iter()
                .filter_map(parse_entry)
                .take(HISTORY_LIMIT)
                .collect();
            Some((account.clone(), parsed))
        })
        .collect()
}

fn history_file_text(accounts: &std::collections::HashMap<String, Vec<Entry>>) -> String {
    let accounts: serde_json::Map<String, serde_json::Value> = accounts
        .iter()
        .map(|(account, entries)| {
            let rows = entries
                .iter()
                .map(|e| {
                    serde_json::json!({
                        "id": e.id,
                        "type": kind_name(e.kind),
                        "name": e.name,
                        "imageUrl": e.image_url,
                    })
                })
                .collect::<Vec<_>>();
            (account.clone(), serde_json::Value::Array(rows))
        })
        .collect();
    serde_json::json!({ "version": HISTORY_VERSION, "accounts": accounts }).to_string()
}

fn ensure_loaded(path: Option<&std::path::Path>, cx: &mut App) {
    let history = cx.default_global::<History>();
    if history.loaded {
        return;
    }
    history.loaded = true;
    if let Some(text) = path.and_then(|p| std::fs::read_to_string(p).ok()) {
        history.accounts = parse_history_file(&text);
    }
}

/// `promoteQuickSearchHistoryEntry`.
fn promote(entries: &mut Vec<Entry>, entry: &Entry) {
    entries.retain(|e| e.kind != entry.kind || e.id != entry.id);
    entries.insert(
        0,
        Entry {
            memo: String::new(),
            note: String::new(),
            matched_name: true,
            user_colour: String::new(),
            ..entry.clone()
        },
    );
    entries.truncate(HISTORY_LIMIT);
}

fn remember(account: &str, path: Option<std::path::PathBuf>, entry: &Entry, cx: &mut App) {
    if entry.id.trim().starts_with("fvrt_") {
        return;
    }
    ensure_loaded(path.as_deref(), cx);
    let history = cx.default_global::<History>();
    promote(
        history.accounts.entry(account.to_string()).or_default(),
        entry,
    );
    if let Some(path) = path {
        let text = history_file_text(&history.accounts);
        // `recordQuickSearchHistory`: failures are ignored.
        cx.background_executor()
            .spawn(async move {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(&path, text);
            })
            .detach();
    }
}

fn recent(account: &str, path: Option<std::path::PathBuf>, cx: &mut App) -> Vec<Entry> {
    ensure_loaded(path.as_deref(), cx);
    cx.default_global::<History>()
        .accounts
        .get(account)
        .cloned()
        .unwrap_or_default()
}

/// `normalizeSearchQuery`: trimmed and lower-cased.
fn normalize(value: &str) -> String {
    value.trim().to_lowercase()
}

/// Whether a normalized query is too short to search (the overview shows).
fn is_overview(query: &str) -> bool {
    query.chars().count() < USER_QUERY_MIN_LENGTH
}

/// A page the palette can jump to (`QuickSearchNavCommand`).
#[derive(Clone)]
struct NavCommand {
    key: String,
    icon: String,
    label: String,
}

#[derive(Clone)]
enum RowKind {
    /// A disabled overview hint: icon, label and scope.
    Hint(&'static str, SharedString, SharedString),
    /// The clipboard holds something direct access opens.
    Clipboard(String),
    Direct(String),
    Nav(NavCommand),
    Entity(Entry),
    Setting(manifest::Entry),
}

#[derive(Clone)]
struct Row {
    heading: SharedString,
    kind: RowKind,
}

impl Row {
    fn selectable(&self) -> bool {
        !matches!(self.kind, RowKind::Hint(..))
    }

    /// What the row is, to find it again in a rebuilt list.
    fn key(&self) -> (SharedString, String) {
        let id = match &self.kind {
            RowKind::Hint(icon, ..) => icon.to_string(),
            RowKind::Clipboard(_) => "clipboard".to_string(),
            RowKind::Direct(_) => "direct".to_string(),
            RowKind::Nav(command) => command.key.clone(),
            RowKind::Entity(entry) => format!("{}:{}", kind_name(entry.kind), entry.id),
            RowKind::Setting(setting) => setting.id.to_string(),
        };
        (self.heading.clone(), id)
    }
}

/// The row to highlight: the one the user chose while it is still listed,
/// else the first that can be picked.
fn selection(rows: &[Row], chosen: Option<&(SharedString, String)>) -> usize {
    chosen
        .and_then(|key| rows.iter().position(|r| r.key() == *key))
        .or_else(|| rows.iter().position(Row::selectable))
        .unwrap_or(0)
}

/// `useNavCommands`: every page (in the menu or not) and every tool whose
/// label, description or key holds the query.
fn nav_commands(
    query: &str,
    stored_dashboards: &str,
    translate: impl Fn(&str) -> String,
) -> Vec<NavCommand> {
    if query.is_empty() {
        return Vec::new();
    }
    let pages = nav::all_definitions(stored_dashboards)
        .into_iter()
        .filter(|d| !nav::is_tool_key(&d.key))
        .map(|d| {
            let label = if d.custom_label {
                d.label
            } else {
                translate(&d.label)
            };
            let keywords = format!("{label} {}", d.key);
            let command = NavCommand {
                key: d.key,
                icon: nav::kebab(&d.icon),
                label,
            };
            (keywords, command)
        });
    let tools = TOOLS.iter().map(|tool| {
        let label = translate(tool.title_key);
        let keywords = format!(
            "{label} {} {} {}",
            translate(tool.description_key),
            tool.key,
            tool.category.key()
        );
        let command = NavCommand {
            key: format!("tool-{}", tool.key),
            icon: nav::kebab(tool.nav_icon),
            label,
        };
        (keywords, command)
    });
    pages
        .chain(tools)
        .filter(|(keywords, _)| keywords.to_lowercase().contains(query))
        .map(|(_, command)| command)
        .take(NAV_RESULT_LIMIT)
        .collect()
}

#[derive(Default)]
struct Found {
    friends: Vec<Entry>,
    own_avatars: Vec<Entry>,
    favorite_avatars: Vec<Entry>,
    own_worlds: Vec<Entry>,
    favorite_worlds: Vec<Entry>,
    own_groups: Vec<Entry>,
    joined_groups: Vec<Entry>,
}

impl Found {
    fn from_output(output: &QuickSearchQueryOutput, endpoint: &str) -> Self {
        let map = |rows: &[QuickSearchResult]| {
            rows.iter()
                .map(|r| Entry::from_result(r, endpoint))
                .collect()
        };
        Self {
            friends: map(&output.friends),
            own_avatars: map(&output.own_avatars),
            favorite_avatars: map(&output.favorite_avatars),
            own_worlds: map(&output.own_worlds),
            favorite_worlds: map(&output.favorite_worlds),
            own_groups: map(&output.own_groups),
            joined_groups: map(&output.joined_groups),
        }
    }
}

struct QuickSearch {
    session: Entity<Session>,
    navigate: Navigate,
    input: Entity<InputState>,
    query: String,
    /// `retryInput`: the text a failed direct access came from.
    retry: String,
    clipboard: Option<String>,
    found: Found,
    searching_remote: bool,
    error: String,
    /// Each search bumps it; older answers are dropped.
    request: u64,
    rows: Vec<Row>,
    selected: usize,
    /// The user moved the highlight since the query last changed.
    picked: bool,
    /// The query `rows` were built for.
    built_query: String,
    scroll: ScrollHandle,
    scroll_to_selected: bool,
    focused: bool,
    _input: Subscription,
}

impl QuickSearch {
    fn new(
        session: Entity<Session>,
        navigate: Navigate,
        query: String,
        retry: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = t("side_panel.search_input_placeholder", cx);
        let input = input_state(&placeholder, &query, window, cx);
        let sub = cx.subscribe_in(&input, window, |this, input, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.query = input.read(cx).value().to_string();
                // `dismissClipboard`.
                this.clipboard = None;
                this.search(cx);
            }
        });
        let mut this = Self {
            session,
            navigate,
            input,
            query,
            retry,
            clipboard: None,
            found: Found::default(),
            searching_remote: false,
            error: String::new(),
            request: 0,
            rows: Vec::new(),
            selected: 0,
            picked: false,
            built_query: String::new(),
            scroll: ScrollHandle::new(),
            scroll_to_selected: false,
            focused: false,
            _input: sub,
        };
        if this.retry.is_empty() {
            this.detect_clipboard(cx);
        }
        this.search(cx);
        this
    }

    /// `useClipboardDirectAccess`: offers a link or id on the clipboard.
    fn detect_clipboard(&mut self, cx: &mut Context<Self>) {
        let text = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        let text = text.trim();
        if !text.is_empty() && super::direct_access::detect(text) {
            self.clipboard = Some(text.to_string());
        }
    }

    /// `useQuickSearchResults`: local rows after a short debounce, then the
    /// remote ones.
    fn search(&mut self, cx: &mut Context<Self>) {
        self.request += 1;
        let request = self.request;
        let query = normalize(&self.query);
        if is_overview(&query) {
            self.found = Found::default();
            self.searching_remote = false;
            self.error.clear();
            self.rebuild(cx);
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.rebuild(cx);
            return;
        };
        let endpoint = self.session.read(cx).endpoint.clone();
        self.searching_remote = true;
        self.error.clear();
        self.rebuild(cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_DELAY).await;
            if this.update(cx, |d, _| d.request != request).unwrap_or(true) {
                return;
            }
            for include_remote in [false, true] {
                let input = QuickSearchQueryInput {
                    query: query.clone(),
                    include_remote,
                };
                let result = backend
                    .call_async(move |h| async move {
                        h.quick_search(input).await.map_err(|e| e.to_string())
                    })
                    .await
                    .unwrap_or_else(|| Err("Search failed.".to_string()));
                let endpoint = endpoint.clone();
                let done = this
                    .update(cx, |d, cx| {
                        if d.request != request {
                            return true;
                        }
                        match &result {
                            Ok(output) => {
                                d.found = Found::from_output(output, &endpoint);
                                d.error.clear();
                            }
                            Err(e) => {
                                d.found = Found::default();
                                d.error = e.clone();
                            }
                        }
                        if include_remote || result.is_err() {
                            d.searching_remote = false;
                        }
                        d.rebuild(cx);
                        result.is_err()
                    })
                    .unwrap_or(true);
                if done {
                    return;
                }
            }
        })
        .detach();
    }

    /// The flat list the dialog shows, as `QuickSearchDialog` orders it.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        // The slower results keep the row the user moved to.
        self.picked &= self.built_query == self.query;
        let chosen = self
            .picked
            .then(|| self.rows.get(self.selected).map(Row::key))
            .flatten();
        self.built_query = self.query.clone();
        let query = normalize(&self.query);
        let direct_input = self.query.trim().to_string();
        let mut rows: Vec<Row> = Vec::new();
        let mut group = |heading: SharedString, kinds: Vec<RowKind>| {
            rows.extend(kinds.into_iter().map(|kind| Row {
                heading: heading.clone(),
                kind,
            }));
        };
        let direct_header = t("prompt.direct_access_omni.header", cx);
        let account = account_key(self.session.read(cx));
        let history_file = history_path(self.session.read(cx));
        if is_overview(&query) {
            if let Some(text) = self.clipboard.clone() {
                group(direct_header.clone(), vec![RowKind::Clipboard(text)]);
            }
            group(
                t("side_panel.search_recent", cx),
                recent(&account, history_file, cx)
                    .into_iter()
                    .map(RowKind::Entity)
                    .collect(),
            );
            group(
                direct_header,
                vec![RowKind::Hint(
                    "link",
                    t("side_panel.search_direct_access", cx),
                    t("side_panel.search_scope_direct_access", cx),
                )],
            );
            let hint =
                |icon, label: &str, scope: &str| RowKind::Hint(icon, t(label, cx), t(scope, cx));
            group(
                t("side_panel.search_categories", cx),
                vec![
                    hint(
                        "compass",
                        "side_panel.search_pages_and_tools",
                        "side_panel.search_scope_pages_and_tools",
                    ),
                    hint(
                        "users",
                        "side_panel.search_friends",
                        "side_panel.search_scope_all",
                    ),
                    hint(
                        "person-standing",
                        "side_panel.search_avatars",
                        "side_panel.search_scope_avatars",
                    ),
                    hint(
                        "globe",
                        "side_panel.search_worlds",
                        "side_panel.search_scope_worlds",
                    ),
                    hint(
                        "users-round",
                        "side_panel.search_groups",
                        "side_panel.search_scope_joined",
                    ),
                ],
            );
        } else {
            let can_direct = !direct_input.is_empty()
                && (super::direct_access::detect(&direct_input)
                    || (!self.retry.is_empty() && direct_input == self.retry));
            if can_direct {
                group(direct_header, vec![RowKind::Direct(direct_input)]);
            }
            let dashboards = &self.session.read(cx).dashboards_raw;
            let commands = nav_commands(&query, dashboards, |key| t(key, cx).to_string());
            group(
                t("side_panel.search_pages_and_tools", cx),
                commands.into_iter().map(RowKind::Nav).collect(),
            );
            let f = &self.found;
            let lists: [(&str, &Vec<Entry>); 7] = [
                ("side_panel.friends", &f.friends),
                ("side_panel.search_own_avatars", &f.own_avatars),
                ("side_panel.search_fav_avatars", &f.favorite_avatars),
                ("side_panel.search_own_worlds", &f.own_worlds),
                ("side_panel.search_fav_worlds", &f.favorite_worlds),
                ("side_panel.search_own_groups", &f.own_groups),
                ("side_panel.search_joined_groups", &f.joined_groups),
            ];
            for (title, items) in lists {
                group(
                    t(title, cx),
                    items.iter().cloned().map(RowKind::Entity).collect(),
                );
            }
            if query.chars().count() >= SETTINGS_QUERY_MIN_LENGTH {
                group(
                    t("view.settings.header", cx),
                    manifest::search(&self.query, cx)
                        .into_iter()
                        .take(SETTINGS_RESULT_LIMIT)
                        .map(RowKind::Setting)
                        .collect(),
                );
            }
        }
        self.rows = rows;
        self.selected = selection(&self.rows, chosen.as_ref());
        self.scroll_to_selected = true;
        cx.notify();
    }

    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let next = if down {
            (self.selected + 1..self.rows.len()).find(|&i| self.rows[i].selectable())
        } else {
            (0..self.selected)
                .rev()
                .find(|&i| self.rows[i].selectable())
        };
        if let Some(i) = next {
            self.picked = true;
            self.selected = i;
            self.scroll_to_selected = true;
            cx.notify();
        }
    }
}

/// `useQuickSearchSelectResult` and the other `onSelect`s: closes the
/// dialog, then opens the row.
fn choose(this: &Entity<QuickSearch>, row: usize, window: &mut Window, cx: &mut App) {
    let (kind, navigate, account, history_file) = {
        let d = this.read(cx);
        let Some(row) = d.rows.get(row) else {
            return;
        };
        (
            row.kind.clone(),
            d.navigate.clone(),
            account_key(d.session.read(cx)),
            history_path(d.session.read(cx)),
        )
    };
    match kind {
        RowKind::Hint(..) => {}
        RowKind::Clipboard(text) | RowKind::Direct(text) => {
            super::host::close(DIALOG_ID, window, cx);
            actions::direct_access(text, window, cx);
        }
        RowKind::Nav(command) => {
            super::host::close(DIALOG_ID, window, cx);
            navigate(&command.key, cx);
        }
        RowKind::Setting(setting) => {
            super::host::close(DIALOG_ID, window, cx);
            // `navigate(getSettingDeepLinkPath(entry.id))`.
            crate::route_params::navigate_with(
                "settings",
                &[("tab", setting.tab), ("setting", setting.id)],
                window,
                cx,
            );
        }
        RowKind::Entity(entry) => {
            super::host::close(DIALOG_ID, window, cx);
            let title = entry.name.clone();
            match entry.kind {
                Kind::Friend => actions::open_user((entry.id.clone(), title), window, cx),
                Kind::World => actions::open_world(
                    WorldTarget {
                        target: entry.id.clone(),
                        title,
                        ..Default::default()
                    },
                    window,
                    cx,
                ),
                Kind::Group => actions::open_group((entry.id.clone(), title), window, cx),
                Kind::Avatar => actions::open_avatar(
                    crate::entity::actions::AvatarTarget {
                        avatar_id: entry.id.clone(),
                        title,
                        seed: None,
                    },
                    window,
                    cx,
                ),
            }
            remember(&account, history_file, &entry, cx);
        }
    }
}

fn row_icon(name: &'static str, size: f32, p: &vrcx_0_native_kit::theme::Palette) -> gpui::Svg {
    icon(name, size, p.get("popover-foreground"))
}

impl gpui::Render for QuickSearch {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focused {
            self.focused = true;
            self.input.update(cx, |s, cx| s.focus(window, cx));
        }
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let overview = is_overview(&normalize(&self.query));

        let spinner = self.searching_remote.then(|| {
            spinner_sized("quick-search-spinner", 16., p.get("muted-foreground")).into_any_element()
        });
        let field = TextInput::new(&self.input)
            .fill(p.alpha("input", 30.), p.alpha("input", 30.))
            .prefix(icon("search", 16., p.alpha("muted-foreground", 50.)))
            .suffix(spinner.unwrap_or_else(|| div().into_any_element()));

        let mut list: Vec<AnyElement> = Vec::new();
        let mut selected_child = 0;
        let mut last_heading: Option<SharedString> = None;
        for (i, row) in self.rows.iter().enumerate() {
            if last_heading.as_ref() != Some(&row.heading) {
                last_heading = Some(row.heading.clone());
                list.push(
                    div()
                        .px(px(8.))
                        .py(px(6.))
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.get("muted-foreground"))
                        .child(row.heading.clone())
                        .into_any_element(),
                );
            }
            if i == self.selected {
                selected_child = list.len();
            }
            list.push(self.render_row(i, row, &p, &this, cx));
        }
        let empty = self.rows.is_empty();
        if self.scroll_to_selected {
            self.scroll_to_selected = false;
            // The smooth-scroll canvas is the container's child 0.
            self.scroll.scroll_to_item(selected_child + 1);
        }
        let viewport_h = css(window.viewport_size().height);
        let body = if empty {
            (!self.searching_remote).then(|| {
                div()
                    .py(px(24.))
                    .flex()
                    .justify_center()
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .child(t("side_panel.search_no_results", cx))
                    .into_any_element()
            })
        } else {
            Some(
                div()
                    .id("quick-search-list")
                    .flex()
                    .flex_col()
                    .p(px(4.))
                    .smooth_scroll_y_with(&self.scroll, window, cx)
                    // `max-h-[min(400px,50vh)]`, none on the overview.
                    .when(!overview, |el| el.max_h(px(400f32.min(viewport_h * 0.5))))
                    .children(list)
                    .into_any_element(),
            )
        };
        let error = (!self.error.is_empty()).then(|| {
            div()
                .px(px(8.))
                .pb(px(8.))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .text_color(p.get("destructive"))
                .child(SharedString::from(self.error.clone()))
        });

        let keys = this;
        div()
            .flex()
            .flex_col()
            .overflow_hidden()
            .capture_key_down(move |ev: &KeyDownEvent, window, cx| {
                let m = &ev.keystroke.modifiers;
                match ev.keystroke.key.as_str() {
                    "down" | "up" => {
                        let down = ev.keystroke.key == "down";
                        keys.update(cx, |d, cx| d.step(down, cx));
                    }
                    "enter" if !m.control && !m.platform && !m.alt && !m.shift => {
                        let row = keys.read(cx).selected;
                        choose(&keys, row, window, cx);
                    }
                    _ => return,
                }
                cx.stop_propagation();
            })
            .child(div().p(px(4.)).pb_0().child(field))
            .children(body)
            .children(error)
    }
}

impl QuickSearch {
    fn render_row(
        &self,
        index: usize,
        row: &Row,
        p: &vrcx_0_native_kit::theme::Palette,
        this: &Entity<Self>,
        cx: &App,
    ) -> AnyElement {
        let selectable = row.selectable();
        let on = index == self.selected && selectable;
        let two_line = |title: SharedString, sub: SharedString| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(title))
                .child(
                    div()
                        .truncate()
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .text_color(p.get("muted-foreground"))
                        .child(sub),
                )
                .into_any_element()
        };
        let one_line = |label: SharedString| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(label)
                .into_any_element()
        };
        let (lead, content, trail): (AnyElement, AnyElement, Option<SharedString>) = match &row.kind
        {
            RowKind::Hint(name, label, scope) => (
                row_icon(name, 16., p).into_any_element(),
                one_line(label.clone()),
                Some(scope.clone()),
            ),
            RowKind::Clipboard(text) => (
                row_icon("link", 16., p).into_any_element(),
                two_line(
                    t("side_panel.search_clipboard_detected", cx),
                    text.clone().into(),
                ),
                None,
            ),
            RowKind::Direct(text) => (
                row_icon("link", 16., p).into_any_element(),
                two_line(t("side_panel.search_open_direct", cx), text.clone().into()),
                None,
            ),
            RowKind::Nav(command) => (
                icon(&command.icon, 16., p.get("popover-foreground")).into_any_element(),
                one_line(command.label.clone().into()),
                None,
            ),
            RowKind::Entity(entry) => {
                let friend = entry.kind == Kind::Friend;
                let fallback = match entry.kind {
                    Kind::Friend => "user",
                    Kind::Avatar => "person-standing",
                    Kind::World => "globe",
                    Kind::Group => "users-round",
                };
                let lead = if entry.image_url.is_empty() {
                    row_icon(fallback, 16., p).into_any_element()
                } else {
                    div()
                        .size(px(24.))
                        .flex_none()
                        .overflow_hidden()
                        .when(friend, |el| el.rounded_full())
                        .when(!friend, |el| el.rounded(radius_sm()))
                        .child(
                            RemoteImage::new(entry.image_url.clone())
                                .size_hint(24.)
                                .rounded(if friend { 12. } else { 4. })
                                .fallback(row_icon(fallback, 16., p)),
                        )
                        .into_any_element()
                };
                let name: SharedString = if entry.name.is_empty() {
                    match entry.kind {
                        Kind::Friend => "User",
                        Kind::Avatar => "Avatar",
                        Kind::World => "World",
                        Kind::Group => "Group",
                    }
                    .into()
                } else {
                    entry.name.clone().into()
                };
                let content = if friend {
                    let colour = hex(&entry.user_colour);
                    let mut col = div().flex().flex_col().flex_1().min_w_0().child(
                        div()
                            .truncate()
                            .when_some(colour, |el, c| el.text_color(c))
                            .child(name),
                    );
                    let sub = |label: SharedString| {
                        div()
                            .truncate()
                            .text_size(px(text::XS))
                            .line_height(px(text::XS_LINE))
                            .text_color(p.get("muted-foreground"))
                            .child(label)
                    };
                    if !entry.matched_name && !entry.memo.is_empty() {
                        col = col.child(sub(format!(
                            "{}: {}",
                            t("dialog.user.info.memo", cx),
                            entry.memo
                        )
                        .into()));
                    }
                    if !entry.matched_name && !entry.note.is_empty() {
                        col = col.child(sub(format!(
                            "{}: {}",
                            t("dialog.user.info.note", cx),
                            entry.note
                        )
                        .into()));
                    }
                    col.into_any_element()
                } else {
                    one_line(name)
                };
                (lead, content, None)
            }
            RowKind::Setting(setting) => {
                let place: Vec<String> = [
                    manifest::tab_label_key(setting.tab),
                    manifest::card(setting.card_id).map(|c| c.title_key),
                ]
                .into_iter()
                .flatten()
                .map(|key| t(key, cx).to_string())
                .collect();
                (
                    row_icon("settings", 16., p).into_any_element(),
                    two_line(t(setting.label_key, cx), place.join(" · ").into()),
                    None,
                )
            }
        };

        let click = this.clone();
        let hover = this.clone();
        div()
            .id(("quick-search-row", index))
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(8.))
            .py(px(6.))
            .rounded(radius_sm())
            .text_size(px(text::SM))
            .line_height(px(text::SM_LINE))
            .text_color(p.get("popover-foreground"))
            .when(on, |el| el.bg(p.get("muted")))
            .when(!selectable, |el| el.opacity(0.7))
            .when(selectable, |el| {
                el.cursor_pointer()
                    .on_hover(move |hovered, _, cx| {
                        if *hovered {
                            hover.update(cx, |d, cx| {
                                d.picked = true;
                                if d.selected != index {
                                    d.selected = index;
                                    cx.notify();
                                }
                            });
                        }
                    })
                    .on_click(move |_, window, cx| choose(&click, index, window, cx))
            })
            .child(lead)
            .child(content)
            .children(trail.map(|scope| {
                div()
                    .max_w(gpui::relative(0.45))
                    .truncate()
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(p.get("muted-foreground"))
                    .child(scope)
            }))
            .into_any_element()
    }
}

/// Opens the palette (`openQuickSearch`), with `query` in the field.
/// `retry` marks `query` as text direct access failed on (`retryInput`).
fn open_with(navigate: Navigate, query: String, retry: String, window: &mut Window, cx: &mut App) {
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    if !session.read(cx).ready() {
        return;
    }
    let state = cx.new(|cx| QuickSearch::new(session, navigate, query, retry, window, cx));
    let mut spec = super::host::DialogSpec::popover(|viewport| {
        DIALOG_WIDTH.min(f32::from(viewport.width) - 32.)
    });
    // `showCloseButton={false}`.
    spec.close_button = false;
    super::host::open(DIALOG_ID, state, spec, window, cx);
}

/// `openQuickSearch`: the title bar's pill and Ctrl+K.
pub fn open(navigate: Navigate, window: &mut Window, cx: &mut App) {
    open_with(navigate, String::new(), String::new(), window, cx);
}

/// `closeQuickSearch`.
pub(super) fn close(window: &mut Window, cx: &mut App) {
    super::host::close(DIALOG_ID, window, cx);
}

/// Opens the palette again with `text` after a failed direct access
/// (`setSearch({ open: true, query: value, retryInput: value })`). Jumping
/// to a page goes through the shell's `navigate` hook.
pub(super) fn reopen_with_retry(text: String, window: &mut Window, cx: &mut App) {
    let handle = window.window_handle();
    let navigate: Navigate = Rc::new(move |key: &str, cx: &mut App| {
        let key = key.to_string();
        // A row is chosen inside the window's own update: run after it.
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| actions::navigate(key, window, cx));
        });
    });
    open_with(navigate, text.clone(), text, window, cx);
}

/// `openDirectAccessFromClipboard` (Ctrl+D): the clipboard goes to direct
/// access, which brings the palette back with it when it can't open.
pub fn direct_access_from_clipboard(_navigate: Navigate, window: &mut Window, cx: &mut App) {
    super::direct_access::open_from_clipboard(window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, kind: Kind) -> Entry {
        Entry {
            id: id.into(),
            kind,
            name: id.into(),
            image_url: String::new(),
            memo: String::new(),
            note: String::new(),
            matched_name: true,
            user_colour: String::new(),
        }
    }

    #[test]
    fn pages_and_tools_are_found_whether_or_not_they_are_in_the_menu() {
        let keys = |query| -> Vec<String> {
            nav_commands(query, "", |k| k.to_string())
                .into_iter()
                .map(|c| c.key)
                .collect()
        };
        assert!(keys("registry-backup").contains(&"tool-registry-backup".to_string()));
        assert!(keys("gallery").contains(&"tool-gallery".to_string()));
        assert!(keys("feed").contains(&"feed".to_string()));
        assert!(keys("").is_empty());
    }

    #[test]
    fn the_chosen_row_stays_chosen_when_rows_arrive_above_it() {
        let row = |id: &str| Row {
            heading: "Friends".into(),
            kind: RowKind::Entity(entry(id, Kind::Friend)),
        };
        let chosen = row("usr_b").key();
        let rows = [row("usr_a"), row("usr_c"), row("usr_b")];
        assert_eq!(selection(&rows, Some(&chosen)), 2);
        assert_eq!(selection(&rows[..2], Some(&chosen)), 0);
        assert_eq!(selection(&rows, None), 0);
    }

    #[test]
    fn promote_moves_a_repeat_to_the_front_and_caps_the_list() {
        let mut list = Vec::new();
        for i in 0..7 {
            promote(&mut list, &entry(&format!("usr_{i}"), Kind::Friend));
        }
        assert_eq!(list.len(), HISTORY_LIMIT);
        promote(&mut list, &entry("usr_4", Kind::Friend));
        assert_eq!(list[0].id, "usr_4");
        assert_eq!(list.iter().filter(|e| e.id == "usr_4").count(), 1);
        // The same id of another kind is a different entry.
        promote(&mut list, &entry("usr_4", Kind::Avatar));
        assert_eq!(list.iter().filter(|e| e.id == "usr_4").count(), 2);
    }

    #[test]
    fn the_history_file_round_trips_and_drops_bad_entries() {
        let mut accounts = std::collections::HashMap::new();
        accounts.insert("a".to_string(), vec![entry("wrld_1", Kind::World)]);
        let back = parse_history_file(&history_file_text(&accounts));
        assert_eq!(back["a"][0].id, "wrld_1");
        assert!(back["a"][0].kind == Kind::World);
        let text = r#"{"version":1,"accounts":{"a":[{"id":"fvrt_x","type":"friend","name":"n"},
            {"id":"usr_1","type":"nope","name":"n"},{"id":"usr_2","type":"friend","name":"n"}]}}"#;
        let parsed = parse_history_file(text);
        assert_eq!(parsed["a"].len(), 1);
        assert_eq!(parsed["a"][0].id, "usr_2");
        assert!(parse_history_file(r#"{"version":2,"accounts":{}}"#).is_empty());
        assert!(parse_history_file("not json").is_empty());
    }
}
