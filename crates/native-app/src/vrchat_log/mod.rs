//! The `tool-vrchat-log` page (`VrchatLogPage.tsx` and
//! `useVrchatLogController`): a viewer over VRChat's `output_log_*.txt`
//! files. The toolbar picks the file, filters by level, category and text
//! and follows the newest file; the table shows the newest page of matching
//! entries, older ones load on request and a follow tick appends what the
//! game writes.
//!
//! Reads go through the desktop host's `vrchat_log` module
//! (`app_vrchat_log_files_list`, `app_vrchat_log_entries_read`,
//! `app_vrchat_log_tail_read`).

mod helpers;
mod table;
mod toolbar;

use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, AnyElement, Context, Entity, FocusHandle, FontWeight, ListOffset, ListState,
    Pixels, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_host_desktop::host_capabilities::current_host_capabilities;
use vrcx_0_host_desktop::vrchat_log::{
    self as host, VrchatLogEntriesReadInput, VrchatLogEntriesReadOutput, VrchatLogEntryOutput,
    VrchatLogFileOutput, VrchatLogLevelCountOutput, VrchatLogTailReadInput,
};
use vrcx_0_native_kit::components::{spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::page::{empty_state, page_body, page_scaffold};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use self::helpers::{
    build_matcher, entry_key, entry_to_text, merge_categories, merge_entries, newest_page_start,
    normalize_prefs, older_offset_after, older_page, prefs_json, tail_plan, toggle_category,
    toggle_level, top_entry, Prefs, TailPlan, FOLLOW_INTERVAL_MS, LOG_ROW_HEIGHT, PAGE_LIMIT,
    PREFS_KEY, SEARCH_DEBOUNCE_MS, TAIL_LIMIT,
};
use crate::entity::actions;
use crate::revisions::{ConfigSeen, Visit};
use crate::session::Session;

/// How long a page may go unpainted before the follow tick treats it as
/// hidden (the page stays alive when another route is shown).
const HIDDEN_AFTER: Duration = Duration::from_millis(2500);

/// What a files load is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FilesMode {
    /// The first load: restores the saved file, then lets the viewer work.
    Init,
    /// The refresh button: the entries reload too.
    Refresh,
    /// After a failed read: the list updates, the entries only when the
    /// selected file changed.
    Fallback,
}

/// The read a filter set produces (`buildReadInput`).
#[derive(Clone)]
struct ReadParams {
    file_name: String,
    query: Option<String>,
    case_sensitive: bool,
    regex: bool,
    levels: Vec<String>,
    categories: Option<Vec<String>>,
}

impl ReadParams {
    fn input(&self, offset: u32, limit: u32) -> VrchatLogEntriesReadInput {
        VrchatLogEntriesReadInput {
            file_name: self.file_name.clone(),
            offset: Some(offset),
            limit: Some(limit),
            query: self.query.clone(),
            query_case_sensitive: Some(self.case_sensitive),
            query_regex: Some(self.regex),
            levels: Some(self.levels.clone()),
            categories: self.categories.clone(),
        }
    }
}

/// What a follow tick read.
struct TailOutcome {
    files: Vec<VrchatLogFileOutput>,
    plan: TailPlan,
    response: Option<VrchatLogEntriesReadOutput>,
}

/// The top visible entry, to keep in place while rows change around it.
type Anchor = Option<(String, Pixels)>;

pub struct VrchatLogPage {
    session: Entity<Session>,
    focus: FocusHandle,
    search: Entity<InputState>,
    /// The saved viewer state is being (or was) read.
    started: bool,
    /// `prefsLoaded`.
    prefs_loaded: bool,
    /// `vrchatPathStatus.available`, and its `reason`.
    path_available: bool,
    path_reason: Option<String>,
    files: Vec<VrchatLogFileOutput>,
    selected_file: String,
    entries: Rc<Vec<VrchatLogEntryOutput>>,
    /// `selectedLineNumbers`.
    selected: Rc<HashSet<u32>>,
    levels: Vec<String>,
    selected_categories: Vec<String>,
    known_categories: Vec<String>,
    search_query: String,
    /// `debouncedSearchQuery`: what the reads use.
    debounced_query: String,
    search_generation: u64,
    case_sensitive: bool,
    regex: bool,
    level_counts: Vec<VrchatLogLevelCountOutput>,
    follow_latest: bool,
    tail_ready: bool,
    older_offset: Option<u32>,
    total_entries: u32,
    is_files_loading: bool,
    is_entries_loading: bool,
    is_loading_more: bool,
    error: String,
    /// `requestRef`: a newer read supersedes older ones.
    request: u64,
    last_line_number: u32,
    last_file_size: u64,
    last_file_modified_at: Option<String>,
    tail_busy: bool,
    last_paint: Instant,
    list: ListState,
    /// The saved viewer state, which the other log view writes too.
    saved_seen: ConfigSeen,
    /// VRChat writes new files; a paused viewer lists them when opened again.
    visit: Visit,
    _subs: Vec<Subscription>,
}

impl VrchatLogPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = vrcx_0_native_kit::input::localized_input_state(
            "view.tools.vrchat_log.search_placeholder",
            window,
            cx,
        );
        let status = current_host_capabilities().vrchat_path_discovery;
        let subs = vec![
            cx.subscribe_in(&search, window, |page, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    page.search_changed(text, cx);
                }
            }),
            cx.observe(&session, |_, _, cx| cx.notify()),
        ];
        let mut page = Self {
            session,
            focus: cx.focus_handle(),
            search,
            started: false,
            prefs_loaded: false,
            path_available: status.available,
            path_reason: status.reason,
            files: Vec::new(),
            selected_file: String::new(),
            entries: Rc::default(),
            selected: Rc::default(),
            levels: helpers::LOG_LEVELS.iter().map(|l| l.to_string()).collect(),
            selected_categories: Vec::new(),
            known_categories: Vec::new(),
            search_query: String::new(),
            debounced_query: String::new(),
            search_generation: 0,
            case_sensitive: false,
            regex: false,
            level_counts: Vec::new(),
            follow_latest: true,
            tail_ready: false,
            older_offset: None,
            total_entries: 0,
            is_files_loading: false,
            is_entries_loading: false,
            is_loading_more: false,
            error: String::new(),
            request: 0,
            last_line_number: 0,
            last_file_size: 0,
            last_file_modified_at: None,
            tail_busy: false,
            last_paint: Instant::now(),
            list: ListState::new(0, gpui::ListAlignment::Top, px(LOG_ROW_HEIGHT * 18.)),
            saved_seen: ConfigSeen::new(&[PREFS_KEY]),
            visit: Visit::new(Duration::from_secs(60)),
            _subs: subs,
        };
        page.spawn_follow_loop(cx);
        page
    }

    // -------------------------------------------------------- Start

    /// Reads the saved viewer state, then the files (`loadFiles` with the
    /// recent file name).
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.started || !self.path_available {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.started = true;
        cx.spawn_in(window, async move |this, cx| {
            let values = backend
                .call(|h| h.local_data().config_list_values())
                .await
                .and_then(Result::ok)
                .unwrap_or_default();
            let key = vrcx_0_contracts::resolve_config_key(PREFS_KEY);
            let saved: Option<serde_json::Value> = values
                .iter()
                .find(|e| e.key == key)
                .and_then(|e| serde_json::from_str(&e.value).ok());
            let _ = this.update_in(cx, |page, window, cx| {
                let prefs = normalize_prefs(saved.as_ref());
                // Read again, and nothing to change: keep the rows and the
                // place in them.
                if page.prefs_loaded && prefs == page.prefs() {
                    return;
                }
                page.levels = prefs.levels;
                page.selected_categories = prefs.categories;
                page.search_query = prefs.search_query.clone();
                page.debounced_query = prefs.search_query.clone();
                page.case_sensitive = prefs.case_sensitive;
                page.regex = prefs.regex;
                page.follow_latest = prefs.follow_latest;
                let query = prefs.search_query;
                page.search
                    .update(cx, |s, cx| s.set_value(query, window, cx));
                page.load_files(prefs.recent_file_name, FilesMode::Init, cx);
            });
        })
        .detach();
    }

    /// `useVrchatLogController`'s prefs effect: the saved viewer state.
    fn save_prefs(&mut self, cx: &mut Context<Self>) {
        if !self.prefs_loaded {
            return;
        }
        let json = prefs_json(&self.prefs());
        self.session
            .update(cx, |s, cx| s.set_config(vec![(PREFS_KEY, json)], cx));
        self.saved_seen.mark();
    }

    /// The viewer state as saved.
    fn prefs(&self) -> Prefs {
        Prefs {
            levels: self.levels.clone(),
            categories: self.selected_categories.clone(),
            search_query: self.search_query.clone(),
            case_sensitive: self.case_sensitive,
            regex: self.regex,
            follow_latest: self.follow_latest,
            recent_file_name: self.selected_file.clone(),
        }
    }

    // -------------------------------------------------------- Files

    /// `loadFiles`.
    fn load_files(&mut self, preferred: String, mode: FilesMode, cx: &mut Context<Self>) {
        self.is_files_loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async { host::files_list().map_err(|e| e.to_string()) })
                .await;
            let _ = this.update(cx, |page, cx| {
                page.files_loaded(result, preferred, mode, cx)
            });
        })
        .detach();
    }

    fn files_loaded(
        &mut self,
        result: Result<Vec<VrchatLogFileOutput>, String>,
        preferred: String,
        mode: FilesMode,
        cx: &mut Context<Self>,
    ) {
        self.is_files_loading = false;
        match result {
            Ok(files) => {
                let next = files
                    .iter()
                    .find(|f| f.file_name == preferred)
                    .or_else(|| files.iter().find(|f| f.latest))
                    .or_else(|| files.first())
                    .map(|f| f.file_name.clone())
                    .unwrap_or_default();
                let changed = next != self.selected_file;
                self.files = files;
                self.selected_file = next.clone();
                if self.files.is_empty() || changed {
                    self.reset_entries();
                    self.rebuild_list(None);
                }
                if mode == FilesMode::Init {
                    self.prefs_loaded = true;
                }
                if changed {
                    self.save_prefs(cx);
                }
                if !next.is_empty() && self.prefs_loaded && (changed || mode != FilesMode::Fallback)
                {
                    self.load_entries(true, 0, cx);
                }
            }
            Err(_) => {
                let message = t("view.tools.vrchat_log.error_load_files", cx).to_string();
                self.fail(message, cx);
                if mode == FilesMode::Init {
                    self.prefs_loaded = true;
                }
            }
        }
        cx.notify();
    }

    /// `setError(message)` and the error toast.
    fn fail(&mut self, message: String, cx: &mut Context<Self>) {
        self.error = message.clone();
        actions::toast(ToastKind::Error, message, cx);
    }

    /// `resetLogEntries`.
    fn reset_entries(&mut self) {
        self.entries = Rc::default();
        self.selected = Rc::default();
        self.known_categories.clear();
        self.level_counts.clear();
        self.tail_ready = false;
        self.total_entries = 0;
        self.older_offset = None;
        self.last_line_number = 0;
        self.last_file_size = 0;
        self.last_file_modified_at = None;
    }

    // -------------------------------------------------------- Entries

    fn read_params(&self) -> ReadParams {
        ReadParams {
            file_name: self.selected_file.clone(),
            query: Some(self.debounced_query.trim().to_string()).filter(|q| !q.is_empty()),
            case_sensitive: self.case_sensitive,
            regex: self.regex,
            levels: self.levels.clone(),
            categories: (!self.selected_categories.is_empty())
                .then(|| self.selected_categories.clone()),
        }
    }

    /// `loadEntries({ reset, offset })`: `reset` reads the newest page,
    /// otherwise the page before `offset`.
    fn load_entries(&mut self, reset: bool, offset: u32, cx: &mut Context<Self>) {
        if !self.path_available || self.selected_file.is_empty() {
            return;
        }
        if reset {
            self.tail_ready = false;
        }
        if self.levels.is_empty() {
            self.entries = Rc::default();
            self.total_entries = 0;
            self.level_counts.clear();
            self.older_offset = None;
            self.last_line_number = 0;
            self.tail_ready = false;
            self.rebuild_list(None);
            cx.notify();
            return;
        }
        self.request += 1;
        let request = self.request;
        self.error.clear();
        self.is_entries_loading = reset;
        self.is_loading_more = !reset;
        let params = self.read_params();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { read_entries(&params, reset, offset) })
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                page.entries_loaded(result, reset, cx);
                page.is_entries_loading = false;
                page.is_loading_more = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn entries_loaded(
        &mut self,
        result: Result<Option<(VrchatLogEntriesReadOutput, u32)>, String>,
        reset: bool,
        cx: &mut Context<Self>,
    ) {
        let (response, start) = match result {
            Ok(Some(read)) => read,
            Ok(None) => {
                // Nothing older.
                let anchor = self.anchor();
                self.older_offset = None;
                self.rebuild_list(anchor);
                return;
            }
            Err(_) => {
                let message = t("view.tools.vrchat_log.error_load_entries", cx).to_string();
                self.fail(message, cx);
                self.load_files(String::new(), FilesMode::Fallback, cx);
                return;
            }
        };
        if reset {
            self.known_categories = merge_categories(&self.known_categories, &response.entries);
            self.selected = Rc::default();
            self.older_offset = older_offset_after(start);
            self.entries = Rc::new(response.entries.clone());
            self.rebuild_list(None);
        } else {
            let anchor = self.anchor();
            let merged = merge_entries(&self.entries, &response.entries, false);
            self.known_categories = merge_categories(&self.known_categories, &response.entries);
            self.older_offset = older_offset_after(start);
            self.entries = Rc::new(merged);
            self.rebuild_list(anchor);
        }
        self.total_entries = response.total_entries;
        if let Some(counts) = response.level_counts {
            self.level_counts = counts;
        }
        if reset {
            self.last_line_number = response.last_line_number;
            self.last_file_size = response.file_size;
            self.last_file_modified_at = response.file_modified_at;
            self.tail_ready = true;
        }
    }

    /// The "Load older" row's click.
    fn load_older(&mut self, cx: &mut Context<Self>) {
        if let Some(offset) = self.older_offset {
            if !self.is_loading_more {
                self.load_entries(false, offset, cx);
            }
        }
    }

    /// The entries changed (a new read or a merge): the same filters.
    fn filters_changed(&mut self, cx: &mut Context<Self>) {
        self.save_prefs(cx);
        if self.prefs_loaded {
            self.load_entries(true, 0, cx);
        }
        cx.notify();
    }

    // -------------------------------------------------------- List

    /// The list item the "Load older" row takes.
    fn older_shift(&self) -> usize {
        usize::from(self.older_offset.is_some())
    }

    /// The top visible entry and how far into it the view is.
    fn anchor(&self) -> Anchor {
        let top = self.list.logical_scroll_top();
        let (ix, offset) = top_entry(top.item_ix, top.offset_in_item, self.older_shift());
        self.entries.get(ix).map(|e| (entry_key(e), offset))
    }

    /// Lays the list out again for the current rows: at the end while
    /// following, else with `anchor` kept where it was (or at the top).
    fn rebuild_list(&mut self, anchor: Anchor) {
        let shift = self.older_shift();
        self.list
            .reset_with_uniform_height(self.entries.len() + shift, px(LOG_ROW_HEIGHT));
        if self.follow_latest {
            self.list.scroll_to_end();
        } else if let Some((key, offset)) = anchor {
            if let Some(ix) = self.entries.iter().position(|e| entry_key(e) == key) {
                self.list.scroll_to(ListOffset {
                    item_ix: ix + shift,
                    offset_in_item: offset,
                });
            }
        }
    }

    // -------------------------------------------------------- Follow

    /// The follow effect's interval, for as long as the page lives.
    fn spawn_follow_loop(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(FOLLOW_INTERVAL_MS))
                .await;
            if this.update(cx, |page, cx| page.follow_tick(cx)).is_err() {
                break;
            }
        })
        .detach();
    }

    /// One follow tick: the files list, then what was appended to the
    /// newest file.
    fn follow_tick(&mut self, cx: &mut Context<Self>) {
        if !self.path_available
            || !self.prefs_loaded
            || !self.follow_latest
            || self.selected_file.is_empty()
            || self.levels.is_empty()
            || !self.tail_ready
            || self.tail_busy
        {
            return;
        }
        // The page stays alive under other routes; a page nobody paints
        // does not poll. Notifying makes a shown page paint again.
        cx.notify();
        if self.last_paint.elapsed() > HIDDEN_AFTER {
            return;
        }
        self.tail_busy = true;
        let request = self.request;
        let selected = self.selected_file.clone();
        let (last_size, last_modified) = (self.last_file_size, self.last_file_modified_at.clone());
        let after_line = self.last_line_number;
        let params = self.read_params();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    read_tail(&params, &selected, after_line, last_size, last_modified)
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                page.tail_busy = false;
                if page.request != request || !page.follow_latest {
                    return;
                }
                page.tail_loaded(result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn tail_loaded(&mut self, result: Result<TailOutcome, String>, cx: &mut Context<Self>) {
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(_) => {
                let message = t("view.tools.vrchat_log.error_tail", cx).to_string();
                self.error = message;
                self.load_files(String::new(), FilesMode::Fallback, cx);
                return;
            }
        };
        self.files = outcome.files;
        match outcome.plan {
            TailPlan::NoFiles => {
                self.selected_file.clear();
                self.reset_entries();
                self.rebuild_list(None);
                self.error.clear();
            }
            TailPlan::SwitchTo(name) => {
                self.reset_entries();
                self.rebuild_list(None);
                self.selected_file = name;
                self.save_prefs(cx);
                self.load_entries(true, 0, cx);
            }
            TailPlan::Idle => {}
            TailPlan::Read => {
                let Some(response) = outcome.response else {
                    return;
                };
                if response.file_name != self.selected_file {
                    return;
                }
                if response.reset_required || response.total_lines < self.last_line_number {
                    self.reset_entries();
                    self.rebuild_list(None);
                    self.load_entries(true, 0, cx);
                    return;
                }
                self.last_line_number = response.last_line_number;
                self.last_file_size = response.file_size;
                self.last_file_modified_at = response.file_modified_at.clone();
                // Whole-file counts, so the chips follow the log too.
                if let Some(counts) = response.level_counts.clone() {
                    self.level_counts = counts;
                }
                if response.entries.is_empty() {
                    return;
                }
                let existing: HashSet<String> = self.entries.iter().map(entry_key).collect();
                let added = response
                    .entries
                    .iter()
                    .filter(|e| !existing.contains(&entry_key(e)))
                    .count() as u32;
                self.total_entries += added;
                let anchor = self.anchor();
                let merged = merge_entries(&self.entries, &response.entries, true);
                let live: HashSet<u32> = merged.iter().map(|e| e.line_number).collect();
                if self.selected.iter().any(|line| !live.contains(line)) {
                    self.selected = Rc::new(
                        self.selected
                            .iter()
                            .copied()
                            .filter(|l| live.contains(l))
                            .collect(),
                    );
                }
                self.known_categories = merge_categories(&self.known_categories, &response.entries);
                self.entries = Rc::new(merged);
                self.rebuild_list(anchor);
            }
        }
    }

    // -------------------------------------------------------- Toolbar actions

    /// The file picker's choice.
    fn select_file(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(file) = self.files.get(index) else {
            return;
        };
        if file.file_name == self.selected_file {
            return;
        }
        self.selected_file = file.file_name.clone();
        self.filters_changed(cx);
    }

    fn toggle_follow(&mut self, cx: &mut Context<Self>) {
        self.follow_latest = !self.follow_latest;
        if self.follow_latest {
            self.list.scroll_to_end();
        }
        self.save_prefs(cx);
        cx.notify();
    }

    /// `refresh`: the files again, then the newest page.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let preferred = self.selected_file.clone();
        self.load_files(preferred, FilesMode::Refresh, cx);
    }

    fn toggle_level(&mut self, level: &str, checked: bool, cx: &mut Context<Self>) {
        self.levels = toggle_level(&self.levels, level, checked);
        self.filters_changed(cx);
    }

    fn toggle_category_filter(&mut self, category: &str, checked: bool, cx: &mut Context<Self>) {
        self.selected_categories = toggle_category(&self.selected_categories, category, checked);
        self.filters_changed(cx);
    }

    fn clear_categories(&mut self, cx: &mut Context<Self>) {
        self.selected_categories.clear();
        self.filters_changed(cx);
    }

    fn toggle_case(&mut self, cx: &mut Context<Self>) {
        self.case_sensitive = !self.case_sensitive;
        self.filters_changed(cx);
    }

    fn toggle_regex(&mut self, cx: &mut Context<Self>) {
        self.regex = !self.regex;
        self.filters_changed(cx);
    }

    /// The search field's text changed: the draft updates at once and the
    /// reads follow once typing settles (250ms).
    fn search_changed(&mut self, text: String, cx: &mut Context<Self>) {
        if text == self.search_query {
            return;
        }
        self.search_query = text.clone();
        self.search_generation += 1;
        let generation = self.search_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(SEARCH_DEBOUNCE_MS))
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.search_generation != generation || page.debounced_query == text {
                    return;
                }
                page.debounced_query = text;
                page.filters_changed(cx);
            });
        })
        .detach();
        cx.notify();
    }

    // -------------------------------------------------------- Selection and copy

    fn selected_count(&self) -> usize {
        self.selected.len()
    }

    /// `toggleEntrySelected`.
    fn toggle_selected(&mut self, line: u32, cx: &mut Context<Self>) {
        let mut next = (*self.selected).clone();
        if !next.remove(&line) {
            next.insert(line);
        }
        self.selected = Rc::new(next);
        cx.notify();
    }

    /// `clearSelectedEntries`.
    fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selected = Rc::default();
        cx.notify();
    }

    /// `toggleSelectAllEntries`.
    fn toggle_select_all(&mut self, cx: &mut Context<Self>) {
        self.selected = if self.selected.len() >= self.entries.len() {
            Rc::default()
        } else {
            Rc::new(self.entries.iter().map(|e| e.line_number).collect())
        };
        cx.notify();
    }

    /// `copyText`.
    fn copy_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if text.trim().is_empty() {
            return;
        }
        let message = t("view.tools.vrchat_log.copied", cx);
        actions::copy_text(text, message, cx);
    }

    /// `copySelectedEntries`.
    fn copy_selected(&mut self, cx: &mut Context<Self>) {
        let text = self
            .entries
            .iter()
            .filter(|e| self.selected.contains(&e.line_number))
            .map(entry_to_text)
            .collect::<Vec<_>>()
            .join("\n\n");
        if text.is_empty() {
            return;
        }
        let message = t("view.tools.vrchat_log.copied", cx);
        actions::copy_text(&text, message, cx);
    }

    // -------------------------------------------------------- Render

    /// `SelectionActionBar` with the Copy selected action.
    fn selection_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let page = cx.entity().downgrade();
        let all = self.selected.len() >= self.entries.len();
        let ghost = |id: &'static str, label| {
            Button::new(id, label)
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
        };
        let status = div()
            .px(px(6.))
            .whitespace_nowrap()
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.get("muted-foreground"))
            .child(t_with(
                "view.tools.vrchat_log.selected_count",
                &[("count", self.selected.len().to_string())],
                cx,
            ));
        let select_all = {
            let page = page.clone();
            ghost(
                "vrchat-log-select-all",
                t(
                    if all {
                        "view.tools.vrchat_log.deselect_all"
                    } else {
                        "view.tools.vrchat_log.select_all"
                    },
                    cx,
                ),
            )
            .on_click(move |_, _, cx| {
                let _ = page.update(cx, |p, cx| p.toggle_select_all(cx));
            })
        };
        let copy = {
            let page = page.clone();
            ghost(
                "vrchat-log-copy-selected",
                t("view.tools.vrchat_log.copy_selected", cx),
            )
            .icon("clipboard-copy")
            .on_click(move |_, _, cx| {
                let _ = page.update(cx, |p, cx| p.copy_selected(cx));
            })
        };
        let clear = hint_tooltip(
            "vrchat-log-clear-tip",
            Button::new("vrchat-log-clear", "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconXs)
                .icon("x")
                .on_click(move |_, _, cx| {
                    let _ = page.update(cx, |p, cx| p.clear_selection(cx));
                }),
            t("common.actions.clear", cx),
        );
        div()
            .absolute()
            .bottom(px(12.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .px(px(8.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .max_w_full()
                    .rounded_full()
                    .border_1()
                    .border_color(p.get("border"))
                    .bg(p.get("popover"))
                    .text_color(p.get("popover-foreground"))
                    .text_size(px(text::SM))
                    .shadow_lg()
                    .px(px(12.))
                    .py(px(6.))
                    .occlude()
                    .child(status)
                    .child(select_all)
                    .child(copy)
                    .child(clear),
            )
            .into_any_element()
    }

    /// The loading state, the empty states or the table.
    fn content(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        if self.is_entries_loading {
            let muted = p.get("muted-foreground");
            return div()
                .flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .text_size(px(text::SM))
                .text_color(muted)
                .child(spinner_sized("vrchat-log-loading", 16., muted))
                .child(t("view.tools.vrchat_log.loading", cx))
                .into_any_element();
        }
        if self.files.is_empty() {
            return Empty::new(t("view.tools.vrchat_log.no_files", cx))
                .icon("file-search")
                .variant(EmptyVariant::Bare)
                .description(t("view.tools.vrchat_log.no_files_description", cx))
                .h_full()
                .into_any_element();
        }
        if self.entries.is_empty() {
            return Empty::new(t("view.tools.vrchat_log.no_entries", cx))
                .icon("file-search")
                .variant(EmptyVariant::Bare)
                .description(t("view.tools.vrchat_log.no_entries_description", cx))
                .h_full()
                .into_any_element();
        }
        table::render(
            table::TableProps {
                list: self.list.clone(),
                entries: self.entries.clone(),
                selected: self.selected.clone(),
                matcher: build_matcher(&self.debounced_query, self.case_sensitive, self.regex),
                can_load_older: self.older_offset.is_some(),
                is_loading_more: self.is_loading_more,
                page: cx.entity().downgrade(),
            },
            window,
            cx,
        )
    }
}

/// The blocking reads of `loadEntries`: the newest page (after a
/// one-entry summary for the total), or the page before `offset`.
/// `Ok(None)`: nothing older.
fn read_entries(
    params: &ReadParams,
    reset: bool,
    offset: u32,
) -> Result<Option<(VrchatLogEntriesReadOutput, u32)>, String> {
    let read = |input| host::entries_read(input).map_err(|e| e.to_string());
    if reset {
        let summary = read(params.input(0, 1))?;
        let start = newest_page_start(summary.total_entries);
        let response = if summary.total_entries > 0 {
            read(params.input(start, PAGE_LIMIT))?
        } else {
            summary
        };
        Ok(Some((response, start)))
    } else {
        let Some((page_offset, limit)) = older_page(offset) else {
            return Ok(None);
        };
        let response = read(params.input(page_offset, limit))?;
        Ok(Some((response, page_offset)))
    }
}

/// The blocking part of a follow tick (`appVrchatLogFilesList`, then
/// `appVrchatLogTailRead` when the newest file changed).
fn read_tail(
    params: &ReadParams,
    selected: &str,
    after_line: u32,
    last_size: u64,
    last_modified: Option<String>,
) -> Result<TailOutcome, String> {
    let files = host::files_list().map_err(|e| e.to_string())?;
    let plan = tail_plan(&files, selected, last_size, last_modified.as_deref());
    let response = if plan == TailPlan::Read {
        Some(
            host::tail_read(VrchatLogTailReadInput {
                file_name: Some(selected.to_string()),
                after_line_number: Some(after_line),
                file_size: Some(last_size),
                limit: Some(TAIL_LIMIT),
                query: params.query.clone(),
                query_case_sensitive: Some(params.case_sensitive),
                query_regex: Some(params.regex),
                levels: Some(params.levels.clone()),
                categories: params.categories.clone(),
            })
            .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };
    Ok(TailOutcome {
        files,
        plan,
        response,
    })
}

impl Render for VrchatLogPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.last_paint = Instant::now();
        // The other log view wrote the saved state: read it again.
        if self.prefs_loaded && self.saved_seen.changed() {
            self.started = false;
        }
        self.start(window, cx);
        if self.visit.reopened() && self.prefs_loaded && !self.is_files_loading {
            self.load_files(self.selected_file.clone(), FilesMode::Fallback, cx);
        }
        let header = self.header(cx);

        if !self.path_available {
            return page_scaffold(false)
                .track_focus(&self.focus)
                .child(header)
                .child(
                    empty_state(
                        t("view.tools.vrchat_log.unavailable", cx),
                        self.path_reason.as_deref(),
                        EmptyVariant::Page,
                        cx,
                    )
                    .icon("file-search"),
                );
        }

        let p = theme(cx).palette().clone();
        let toolbar = self.toolbar(cx);
        let error = (!self.error.is_empty()).then(|| {
            div()
                .flex_none()
                .rounded(radius_md())
                .border_1()
                .border_color(p.alpha("destructive", 40.))
                .bg(p.alpha("destructive", 10.))
                .text_color(p.get("destructive-foreground"))
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .p(px(12.))
                .child(self.error.clone())
        });
        let content = self.content(window, cx);
        let bar = (self.selected_count() > 0).then(|| self.selection_bar(cx));
        page_scaffold(false)
            .track_focus(&self.focus)
            .pb_0()
            .child(header)
            .child(toolbar)
            .child(
                page_body().children(error).child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h(px(0.))
                        .overflow_hidden()
                        .rounded(radius_md())
                        .border_1()
                        .border_color(p.get("border"))
                        .bg(p.get("background"))
                        .child(content)
                        .children(bar),
                ),
            )
    }
}
