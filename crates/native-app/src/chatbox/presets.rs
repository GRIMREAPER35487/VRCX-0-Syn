//! The line presets and symbols (`chatboxPresets.ts`).

use super::model::{MemoryFormat, ProgressStyle};

/// A preset's template: literal text, or a localized string with one
/// parameter (`localized(key, values)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    Literal(&'static str),
    /// `t('view.tools.chatbox.presets.<key>', { <param>: <value> })`.
    Localized {
        key: &'static str,
        param: &'static str,
        value: &'static str,
    },
}

/// A translation function: key and `{name}` values.
pub type Translate<'a> = dyn Fn(&str, &[(&str, String)]) -> String + 'a;

impl Template {
    /// `preset.template(t)`.
    pub fn render(&self, t: &Translate<'_>) -> String {
        match self {
            Self::Literal(text) => (*text).to_string(),
            Self::Localized { key, param, value } => t(
                &format!("view.tools.chatbox.presets.{key}"),
                &[(*param, (*value).to_string())],
            ),
        }
    }
}

/// `Partial<ChatboxFormats>`: only the fields the presets set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresetFormats {
    pub hour12: Option<bool>,
    pub cpu_decimals: Option<u8>,
    pub memory: Option<MemoryFormat>,
    pub memory_decimals: Option<u8>,
    pub vram: Option<MemoryFormat>,
    pub vram_decimals: Option<u8>,
    pub progress: Option<ProgressStyle>,
}

/// No format overrides.
pub const NO_FORMATS: PresetFormats = PresetFormats {
    hour12: None,
    cpu_decimals: None,
    memory: None,
    memory_decimals: None,
    vram: None,
    vram_decimals: None,
    progress: None,
};

/// `ChatboxPreset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub id: &'static str,
    pub template: Template,
    pub formats: PresetFormats,
}

/// `ChatboxPresetGroup`: `id` is the suffix of
/// `view.tools.chatbox.preset_groups.*`.
#[derive(Clone, Copy, Debug)]
pub struct PresetGroup {
    pub id: &'static str,
    pub presets: &'static [Preset],
}

const fn literal(id: &'static str, template: &'static str) -> Preset {
    Preset {
        id,
        template: Template::Literal(template),
        formats: NO_FORMATS,
    }
}

const fn with_formats(id: &'static str, template: &'static str, formats: PresetFormats) -> Preset {
    Preset {
        id,
        template: Template::Literal(template),
        formats,
    }
}

const fn localized(
    id: &'static str,
    key: &'static str,
    param: &'static str,
    value: &'static str,
) -> Preset {
    Preset {
        id,
        template: Template::Localized { key, param, value },
        formats: NO_FORMATS,
    }
}

/// `CHATBOX_PRESET_GROUPS`.
pub static PRESET_GROUPS: [PresetGroup; 5] = [
    PresetGroup {
        id: "time",
        presets: &[
            literal("time", "{time}"),
            literal("time-watch", "⌚ {time}"),
            literal("time-brackets", "【{time}】"),
            with_formats(
                "time-12h",
                "{time}",
                PresetFormats {
                    hour12: Some(true),
                    ..NO_FORMATS
                },
            ),
        ],
    },
    PresetGroup {
        id: "music",
        presets: &[
            literal(
                "music-note",
                "♪ {track}\n{progress} {position} / {duration}",
            ),
            localized("music-label", "now_playing", "track", "{track}"),
            literal("music-compact", "♪ {title} - {artist}"),
            literal("music-album", "♪ {track}\n「{album}」"),
            with_formats(
                "music-quotes",
                "「{title}」\n{progress}",
                PresetFormats {
                    progress: Some(ProgressStyle::Blocks),
                    ..NO_FORMATS
                },
            ),
        ],
    },
    PresetGroup {
        id: "system",
        presets: &[
            literal("stats-dot", "CPU {cpu} · RAM {memory}"),
            with_formats(
                "stats-bar",
                "CPU {cpu} | RAM {memory}",
                PresetFormats {
                    memory: Some(MemoryFormat::UsedOfTotal),
                    memory_decimals: Some(1),
                    ..NO_FORMATS
                },
            ),
            with_formats(
                "stats-brackets",
                "[CPU {cpu}] [RAM {memory}]",
                PresetFormats {
                    cpu_decimals: Some(1),
                    ..NO_FORMATS
                },
            ),
            literal("stats-gpu", "GPU {gpu} · {gputemp}"),
            with_formats(
                "stats-vram",
                "GPU {gpu} | VRAM {vram}",
                PresetFormats {
                    vram: Some(MemoryFormat::UsedOfTotal),
                    vram_decimals: Some(1),
                    ..NO_FORMATS
                },
            ),
            literal("stats-all", "CPU {cpu} · GPU {gpu} · RAM {memory}"),
        ],
    },
    PresetGroup {
        id: "session",
        presets: &[
            localized("session-label", "game_session", "duration", "{session}"),
            literal("session-timer", "⏱ {session}"),
        ],
    },
    PresetGroup {
        id: "heart_rate",
        presets: &[
            literal("heart-rate", "❤ {heartrate}"),
            literal("heart-rate-bpm", "❤ {heartrate} bpm"),
        ],
    },
];

/// `CHATBOX_PRESETS`: every preset, in group order.
pub fn all_presets() -> impl Iterator<Item = &'static Preset> {
    PRESET_GROUPS.iter().flat_map(|group| group.presets.iter())
}

/// `CHATBOX_SYMBOLS`.
pub const SYMBOLS: [&str; 18] = [
    "♪", "♫", "⌚", "⏱", "❤", "✦", "★", "☆", "✿", "·", "|", "…", "【】", "「」", "『』", "《》",
    "( )", "[ ]",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_every_preset_once_in_group_order() {
        let ids: Vec<&str> = all_presets().map(|p| p.id).collect();
        assert_eq!(ids.len(), 4 + 5 + 6 + 2 + 2);
        assert_eq!(ids[0], "time");
        assert_eq!(ids[ids.len() - 1], "heart-rate-bpm");
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len());
    }

    #[test]
    fn renders_literal_and_localized_templates() {
        let t =
            |key: &str, params: &[(&str, String)]| format!("{key}:{}={}", params[0].0, params[0].1);
        let find = |id: &str| all_presets().find(|p| p.id == id).unwrap();
        assert_eq!(find("time-watch").template.render(&t), "⌚ {time}");
        assert_eq!(
            find("music-label").template.render(&t),
            "view.tools.chatbox.presets.now_playing:track={track}"
        );
        assert_eq!(
            find("session-label").template.render(&t),
            "view.tools.chatbox.presets.game_session:duration={session}"
        );
    }

    #[test]
    fn sets_only_the_formats_a_preset_names() {
        let find = |id: &str| all_presets().find(|p| p.id == id).unwrap();
        assert_eq!(find("time-12h").formats.hour12, Some(true));
        assert_eq!(find("stats-bar").formats.memory_decimals, Some(1));
        assert_eq!(
            find("music-quotes").formats.progress,
            Some(ProgressStyle::Blocks)
        );
        assert_eq!(find("time").formats, NO_FORMATS);
    }
}
