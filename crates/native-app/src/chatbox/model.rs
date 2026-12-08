//! The Chatbox data model and its pure helpers: the `ChatboxConfig` family
//! of types the runtime stores (`bindings`), and `chatboxConfig.ts`
//! (line / page creation, template variables, reordering, the next-page
//! countdown) with `chatboxStatusLabel.ts`.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::presets::{Preset, PresetFormats};

// ------------------------------------------------------------------ Config

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemoryFormat {
    Percent,
    Used,
    UsedOfTotal,
    Total,
}

impl MemoryFormat {
    pub const ALL: [Self; 4] = [Self::Percent, Self::Used, Self::UsedOfTotal, Self::Total];

    /// The suffix of `view.tools.chatbox.formats.memory_*`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Percent => "percent",
            Self::Used => "used",
            Self::UsedOfTotal => "usedOfTotal",
            Self::Total => "total",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemoryUnit {
    Gb,
    Mb,
}

impl MemoryUnit {
    pub const ALL: [Self; 2] = [Self::Gb, Self::Mb];

    /// `value.toUpperCase()`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Gb => "GB",
            Self::Mb => "MB",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TemperatureUnit {
    Celsius,
    Fahrenheit,
}

impl TemperatureUnit {
    pub const ALL: [Self; 2] = [Self::Celsius, Self::Fahrenheit];

    /// `TEMPERATURE_SYMBOLS`.
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Celsius => "°C",
            Self::Fahrenheit => "°F",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProgressStyle {
    Line,
    Blocks,
    Dots,
}

impl ProgressStyle {
    pub const ALL: [Self; 3] = [Self::Line, Self::Blocks, Self::Dots];

    /// `PROGRESS_SAMPLES`.
    pub fn sample(self) -> &'static str {
        match self {
            Self::Line => "━━━●─────",
            Self::Blocks => "▰▰▰▰▱▱▱▱",
            Self::Dots => "●●●●○○○○",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Formats {
    pub hour12: bool,
    pub show_seconds: bool,
    pub cpu_decimals: u8,
    pub memory: MemoryFormat,
    pub memory_decimals: u8,
    pub memory_unit: MemoryUnit,
    pub media_max_chars: u32,
    pub gpu_decimals: u8,
    pub vram: MemoryFormat,
    pub vram_decimals: u8,
    pub vram_unit: MemoryUnit,
    pub temperature_unit: TemperatureUnit,
    pub progress: ProgressStyle,
}

impl Default for Formats {
    fn default() -> Self {
        Self {
            hour12: false,
            show_seconds: false,
            cpu_decimals: 0,
            memory: MemoryFormat::Percent,
            memory_decimals: 0,
            memory_unit: MemoryUnit::Gb,
            media_max_chars: 0,
            gpu_decimals: 0,
            vram: MemoryFormat::Percent,
            vram_decimals: 0,
            vram_unit: MemoryUnit::Gb,
            temperature_unit: TemperatureUnit::Celsius,
            progress: ProgressStyle::Line,
        }
    }
}

impl Formats {
    /// `{ ...formats, ...partial }`.
    pub fn with(mut self, partial: &PresetFormats) -> Self {
        if let Some(v) = partial.hour12 {
            self.hour12 = v;
        }
        if let Some(v) = partial.cpu_decimals {
            self.cpu_decimals = v;
        }
        if let Some(v) = partial.memory {
            self.memory = v;
        }
        if let Some(v) = partial.memory_decimals {
            self.memory_decimals = v;
        }
        if let Some(v) = partial.vram {
            self.vram = v;
        }
        if let Some(v) = partial.vram_decimals {
            self.vram_decimals = v;
        }
        if let Some(v) = partial.progress {
            self.progress = v;
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub id: String,
    pub template: String,
    pub formats: Formats,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub id: String,
    pub enabled: bool,
    pub seconds: u32,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Afk {
    pub text: String,
    pub show_duration: bool,
    pub auto_when_headset_removed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Messages {
    pub typing_indicator: bool,
    pub notify_sound: bool,
    pub quick_phrases: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub enabled: bool,
    pub status_enabled: bool,
    pub pages: Vec<Page>,
    pub afk: Afk,
    pub messages: Messages,
    pub osc_host: String,
    pub osc_port: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub max_chars: u32,
    pub max_pages: u32,
    pub max_lines_per_page: u32,
    pub max_template_chars: u32,
    pub max_decimals: u32,
    pub max_afk_text_chars: u32,
    pub max_quick_phrases: u32,
    pub min_page_seconds: u32,
    pub max_page_seconds: u32,
}

/// `ChatboxEditorMeta`: the editor state without its config.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub limits: Limits,
    pub variables: Vec<String>,
    pub default_formats: Formats,
}

/// `ChatboxEditorState`.
#[derive(Clone, Debug, Deserialize)]
pub struct EditorState {
    pub config: Config,
    #[serde(flatten)]
    pub meta: Meta,
}

// ------------------------------------------------------------------ Status

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Activity {
    Off,
    Status,
    Manual,
    Afk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PauseReason {
    Disabled,
    GameNotRunning,
    Isolated,
}

impl PauseReason {
    /// `PAUSE_HINT_KEYS`.
    pub fn hint_key(self) -> &'static str {
        match self {
            Self::Disabled => "view.tools.chatbox.composer.disabled",
            Self::GameNotRunning => "view.tools.chatbox.composer.game_not_running",
            Self::Isolated => "view.tools.chatbox.composer.isolated",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub activity: Activity,
    pub pause_reason: Option<PauseReason>,
    pub preview: String,
    pub page_id: Option<String>,
    pub page_number: Option<u32>,
    pub page_count: u32,
    pub page_duration_seconds: Option<u32>,
    pub page_elapsed_seconds: Option<u32>,
    pub manual_afk: bool,
    pub vr_mode: bool,
}

/// `chatboxStatusLabelKey`.
pub fn status_label_key(status: &Status) -> &'static str {
    match status.pause_reason {
        Some(PauseReason::Disabled) => return "view.tools.chatbox.status.off",
        Some(PauseReason::Isolated) => return "view.tools.chatbox.status.isolated",
        Some(PauseReason::GameNotRunning) => return "view.tools.chatbox.status.game_not_running",
        None => {}
    }
    match status.activity {
        Activity::Off => "view.tools.chatbox.status.off",
        Activity::Status => "view.tools.chatbox.status.showing",
        Activity::Manual => "view.tools.chatbox.status.manual",
        Activity::Afk => "view.tools.chatbox.status.afk",
    }
}

/// `secondsUntilNextPage`: the countdown from when the status arrived
/// (`since_received` is `now - receivedAt`).
pub fn seconds_until_next_page(status: &Status, since_received: Duration) -> Option<u32> {
    if status.activity != Activity::Status || status.page_count < 2 || status.pause_reason.is_some()
    {
        return None;
    }
    let (duration, elapsed) = (status.page_duration_seconds?, status.page_elapsed_seconds?);
    let elapsed = u64::from(elapsed) + since_received.as_secs();
    Some(u64::from(duration).saturating_sub(elapsed) as u32)
}

// -------------------------------------------------------------- Heart rate

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HeartRatePhase {
    Unavailable,
    Off,
    Waiting,
    Connected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HeartRateProblem {
    Incompatible,
    PermissionDenied,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeartRateStatus {
    pub enabled: bool,
    pub phase: HeartRatePhase,
    pub device_name: Option<String>,
    pub bpm: Option<u16>,
    pub problem: Option<HeartRateProblem>,
    pub send_parameters: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartRateParameters {
    pub value: Vec<String>,
    pub beat: Vec<String>,
    pub connected: Vec<String>,
    pub percent: Vec<String>,
}

/// `appHeartRateParametersGet`'s `HeartRateParametersEditor`.
#[derive(Clone, Debug, Deserialize)]
pub struct HeartRateParametersEditor {
    pub parameters: HeartRateParameters,
    pub defaults: HeartRateParameters,
}

// -------------------------------------------------------------------- Send

/// `appChatboxSend`'s `ChatboxSendOutcome`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "result", rename_all = "camelCase")]
pub enum SendOutcome {
    Sent {
        #[allow(dead_code)]
        text: String,
    },
    Empty,
    Paused {
        reason: PauseReason,
    },
}

// ----------------------------------------------------------------- Helpers

/// `CHATBOX_VARIABLE_LABEL_KEYS`.
pub fn variable_label_key(variable: &str) -> Option<&'static str> {
    Some(match variable {
        "time" => "view.tools.chatbox.variables.time",
        "track" => "view.tools.chatbox.variables.track",
        "title" => "view.tools.chatbox.variables.title",
        "artist" => "view.tools.chatbox.variables.artist",
        "album" => "view.tools.chatbox.variables.album",
        "progress" => "view.tools.chatbox.variables.progress",
        "position" => "view.tools.chatbox.variables.position",
        "duration" => "view.tools.chatbox.variables.duration",
        "cpu" => "view.tools.chatbox.variables.cpu",
        "memory" => "view.tools.chatbox.variables.memory",
        "gpu" => "view.tools.chatbox.variables.gpu",
        "vram" => "view.tools.chatbox.variables.vram",
        "gputemp" => "view.tools.chatbox.variables.gputemp",
        "session" => "view.tools.chatbox.variables.session",
        "heartrate" => "view.tools.chatbox.variables.heartrate",
        _ => return None,
    })
}

/// `crypto.randomUUID()`: a version 4 UUID from the clock, a counter and
/// the standard hasher's random keys (ids only need to be unique).
pub fn random_id() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(nanos);
    hasher.write_u64(count);
    let high = hasher.finish();
    hasher.write_u64(high ^ count.rotate_left(17));
    let low = hasher.finish();
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&high.to_be_bytes());
    bytes[8..].copy_from_slice(&low.to_be_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        hex[0..4].concat(),
        hex[4..6].concat(),
        hex[6..8].concat(),
        hex[8..10].concat(),
        hex[10..16].concat()
    )
}

/// `createChatboxLine`.
pub fn create_line(
    default_formats: &Formats,
    preset: Option<&Preset>,
    render_preset: &dyn Fn(&Preset) -> String,
) -> Line {
    Line {
        id: random_id(),
        template: preset.map(render_preset).unwrap_or_default(),
        formats: match preset {
            Some(preset) => default_formats.with(&preset.formats),
            None => *default_formats,
        },
    }
}

/// `applyChatboxPreset`: the preset's template and only its formats.
pub fn apply_preset(
    line: &Line,
    preset: &Preset,
    render_preset: &dyn Fn(&Preset) -> String,
) -> Line {
    Line {
        id: line.id.clone(),
        template: render_preset(preset),
        formats: line.formats.with(&preset.formats),
    }
}

/// `createChatboxPage`.
pub fn create_page() -> Page {
    Page {
        id: random_id(),
        enabled: true,
        seconds: 8,
        lines: Vec::new(),
    }
}

/// `templateVariables`: the known `{name}` variables a template uses.
pub fn template_variables(template: &str, known: &[String]) -> HashSet<String> {
    let mut found = HashSet::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let name_len = after
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(after.len());
        if name_len > 0 && after[name_len..].starts_with('}') {
            let name = &after[..name_len];
            if known.iter().any(|candidate| candidate == name) {
                found.insert(name.to_string());
            }
        }
        rest = after;
    }
    found
}

/// `insertAtCursor` over byte offsets (the editor's selection is in bytes):
/// the text with `insertion` replacing the selection, and the new cursor.
pub fn insert_at_cursor(
    text: &str,
    insertion: &str,
    selection_start: usize,
    selection_end: usize,
) -> (String, usize) {
    let start = selection_start.min(text.len());
    let end = selection_end.clamp(start, text.len());
    let start = floor_boundary(text, start);
    let end = floor_boundary(text, end);
    (
        format!("{}{}{}", &text[..start], insertion, &text[end..]),
        start + insertion.len(),
    )
}

fn floor_boundary(text: &str, mut index: usize) -> usize {
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// `chatboxCharCount`: code points, as the chatbox limit counts them.
pub fn char_count(text: &str) -> usize {
    text.chars().count()
}

/// `moveById`: the item with `active_id` moved to where `over_id` is.
fn move_by_id<T>(items: &mut Vec<T>, id: impl Fn(&T) -> &str, active_id: &str, over_id: &str) {
    let from = items.iter().position(|item| id(item) == active_id);
    let to = items.iter().position(|item| id(item) == over_id);
    if let (Some(from), Some(to)) = (from, to) {
        if from != to {
            let moved = items.remove(from);
            items.insert(to, moved);
        }
    }
}

impl Config {
    /// `updateChatboxPage`.
    pub fn update_page(&mut self, page_id: &str, update: impl FnOnce(&mut Page)) {
        if let Some(page) = self.pages.iter_mut().find(|page| page.id == page_id) {
            update(page);
        }
    }

    /// `updateChatboxLine`: `update` returns the new line, or `None` to
    /// remove it.
    pub fn update_line(
        &mut self,
        page_id: &str,
        line_id: &str,
        update: impl FnOnce(Line) -> Option<Line>,
    ) {
        self.update_page(page_id, |page| {
            let Some(index) = page.lines.iter().position(|line| line.id == line_id) else {
                return;
            };
            let line = page.lines.remove(index);
            if let Some(next) = update(line) {
                page.lines.insert(index, next);
            }
        });
    }

    /// `moveChatboxPage`.
    pub fn move_page(&mut self, active_id: &str, over_id: &str) {
        move_by_id(&mut self.pages, |page| &page.id, active_id, over_id);
    }

    /// `moveChatboxLine`.
    pub fn move_line(&mut self, page_id: &str, active_id: &str, over_id: &str) {
        self.update_page(page_id, |page| {
            move_by_id(&mut page.lines, |line| &line.id, active_id, over_id);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chatbox::presets::{Template, NO_FORMATS};

    fn line(id: &str, template: &str) -> Line {
        Line {
            id: id.into(),
            template: template.into(),
            formats: Formats::default(),
        }
    }

    fn page(id: &str, lines: Vec<Line>) -> Page {
        Page {
            id: id.into(),
            enabled: true,
            seconds: 5,
            lines,
        }
    }

    fn config(pages: Vec<Page>) -> Config {
        Config {
            enabled: true,
            status_enabled: true,
            pages,
            afk: Afk {
                text: String::new(),
                show_duration: true,
                auto_when_headset_removed: true,
            },
            messages: Messages {
                typing_indicator: true,
                notify_sound: false,
                quick_phrases: Vec::new(),
            },
            osc_host: "127.0.0.1".into(),
            osc_port: 9000,
        }
    }

    fn status(f: impl FnOnce(&mut Status)) -> Status {
        let mut status = Status {
            activity: Activity::Status,
            pause_reason: None,
            preview: "hi".into(),
            page_id: Some("a".into()),
            page_number: Some(1),
            page_count: 2,
            page_duration_seconds: Some(8),
            page_elapsed_seconds: Some(3),
            manual_afk: false,
            vr_mode: false,
        };
        f(&mut status);
        status
    }

    fn ids(pages: &[Page]) -> Vec<&str> {
        pages.iter().map(|p| p.id.as_str()).collect()
    }

    #[test]
    fn moves_a_page_to_the_position_of_the_page_it_was_dropped_on() {
        let mut moved = config(vec![
            page("a", vec![]),
            page("b", vec![]),
            page("c", vec![]),
        ]);
        moved.move_page("a", "c");
        assert_eq!(ids(&moved.pages), ["b", "c", "a"]);
    }

    #[test]
    fn keeps_the_config_when_the_drop_target_is_unknown() {
        let original = config(vec![page("a", vec![]), page("b", vec![])]);
        let mut moved = original.clone();
        moved.move_page("a", "missing");
        assert_eq!(moved, original);
    }

    #[test]
    fn reorders_lines_inside_one_page_only() {
        let start = config(vec![
            page("a", vec![line("1", ""), line("2", ""), line("3", "")]),
            page("b", vec![line("x", "")]),
        ]);
        let mut moved = start.clone();
        moved.move_line("a", "3", "1");
        let order: Vec<&str> = moved.pages[0].lines.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(order, ["3", "1", "2"]);
        assert_eq!(moved.pages[1], start.pages[1]);
    }

    #[test]
    fn applies_sequential_updates_on_top_of_each_other() {
        let mut result = config(vec![page("a", vec![line("l1", ""), line("l2", "{time}")])]);
        result.update_line("a", "l1", |mut current| {
            current.template = "hello".into();
            Some(current)
        });
        result.update_page("a", |current| current.seconds = 12);
        assert_eq!(result.pages[0].seconds, 12);
        assert_eq!(
            result.pages[0].lines,
            vec![line("l1", "hello"), line("l2", "{time}")]
        );
    }

    #[test]
    fn removes_only_the_line_with_the_matching_id() {
        let mut result = config(vec![page("a", vec![line("l1", ""), line("l2", "")])]);
        result.update_line("a", "l1", |_| None);
        let order: Vec<&str> = result.pages[0]
            .lines
            .iter()
            .map(|l| l.id.as_str())
            .collect();
        assert_eq!(order, ["l2"]);
    }

    #[test]
    fn finds_only_the_known_variables_a_template_uses() {
        let known: Vec<String> = ["time", "track", "cpu", "memory"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let found = template_variables("CPU {cpu} · {nope}\n{memory} {cpu} { time }", &known);
        let expected: HashSet<String> = ["cpu", "memory"].iter().map(|s| s.to_string()).collect();
        assert_eq!(found, expected);
    }

    #[test]
    fn inserts_at_the_cursor_and_replaces_the_selection() {
        assert_eq!(
            insert_at_cursor("CPU  RAM", "{cpu}", 4, 4),
            ("CPU {cpu} RAM".to_string(), 9)
        );
        // The cursor is a byte offset: "♪" is three bytes.
        assert_eq!(
            insert_at_cursor("a XX b", "♪", 2, 4),
            ("a ♪ b".to_string(), 5)
        );
    }

    #[test]
    fn applies_a_preset_template_and_merges_only_its_formats() {
        let mut current = line("l1", "old");
        current.formats.hour12 = true;
        let preset = Preset {
            id: "bar",
            template: Template::Literal("RAM {memory}"),
            formats: PresetFormats {
                memory: Some(MemoryFormat::UsedOfTotal),
                ..NO_FORMATS
            },
        };
        let next = apply_preset(&current, &preset, &|p| p.template.render(&|k, _| k.into()));
        assert_eq!(next.template, "RAM {memory}");
        assert_eq!(
            next.formats,
            Formats {
                hour12: true,
                memory: MemoryFormat::UsedOfTotal,
                ..Formats::default()
            }
        );
    }

    #[test]
    fn counts_characters_the_way_the_chatbox_limit_does() {
        assert_eq!(char_count("あい😀"), 3);
    }

    #[test]
    fn counts_down_to_the_next_page_from_when_the_status_arrived() {
        assert_eq!(
            seconds_until_next_page(&status(|_| {}), Duration::from_millis(2500)),
            Some(3)
        );
        assert_eq!(
            seconds_until_next_page(&status(|_| {}), Duration::from_millis(59_000)),
            Some(0)
        );
    }

    #[test]
    fn has_no_countdown_while_paused_held_off_or_on_a_single_page() {
        let zero = Duration::ZERO;
        assert_eq!(
            seconds_until_next_page(
                &status(|s| s.pause_reason = Some(PauseReason::GameNotRunning)),
                zero
            ),
            None
        );
        assert_eq!(
            seconds_until_next_page(&status(|s| s.activity = Activity::Manual), zero),
            None
        );
        assert_eq!(
            seconds_until_next_page(&status(|s| s.page_count = 1), zero),
            None
        );
    }

    #[test]
    fn labels_a_pause_by_its_reason_before_the_activity() {
        assert_eq!(
            status_label_key(&status(|s| s.pause_reason = Some(PauseReason::Isolated))),
            "view.tools.chatbox.status.isolated"
        );
        assert_eq!(
            status_label_key(&status(|s| s.activity = Activity::Afk)),
            "view.tools.chatbox.status.afk"
        );
    }

    #[test]
    fn creates_lines_from_presets_with_their_formats() {
        let preset = Preset {
            id: "t",
            template: Template::Literal("{time}"),
            formats: PresetFormats {
                hour12: Some(true),
                ..NO_FORMATS
            },
        };
        let made = create_line(&Formats::default(), Some(&preset), &|p| {
            p.template.render(&|k, _| k.into())
        });
        assert_eq!(made.template, "{time}");
        assert!(made.formats.hour12);
        let blank = create_line(&Formats::default(), None, &|_| String::new());
        assert_eq!(blank.template, "");
        assert_ne!(made.id, blank.id);
        assert_eq!(made.id.len(), 36);
    }

    #[test]
    fn reads_the_runtime_payloads() {
        let state: EditorState = serde_json::from_value(serde_json::json!({
            "config": {
                "enabled": true, "statusEnabled": false, "pages": [],
                "afk": {"text": "", "showDuration": true, "autoWhenHeadsetRemoved": false},
                "messages": {"typingIndicator": true, "notifySound": false, "quickPhrases": []},
                "oscHost": "127.0.0.1", "oscPort": 9000
            },
            "limits": {
                "maxChars": 144, "maxPages": 20, "maxLinesPerPage": 9,
                "maxTemplateChars": 256, "maxDecimals": 2, "maxAfkTextChars": 64,
                "maxQuickPhrases": 12, "minPageSeconds": 3, "maxPageSeconds": 300
            },
            "variables": ["time", "gputemp"],
            "defaultFormats": serde_json::to_value(Formats::default()).unwrap()
        }))
        .unwrap();
        assert_eq!(state.meta.limits.max_chars, 144);
        assert_eq!(state.meta.default_formats, Formats::default());
        let outcome: SendOutcome =
            serde_json::from_value(serde_json::json!({"result": "paused", "reason": "isolated"}))
                .unwrap();
        assert_eq!(
            outcome,
            SendOutcome::Paused {
                reason: PauseReason::Isolated
            }
        );
    }
}
