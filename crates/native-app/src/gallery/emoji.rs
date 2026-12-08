//! The emoji pieces the gallery shares with the Inventory page:
//! `EmojiUploadSettings` and its file-name parsing and upload params
//! (`inventoryHelpers.ts`), `emojiAnimationStyles.ts`, the sprite-sheet
//! layout of `shared/utils/gallery.ts`, the animated emoji image
//! (`GalleryEmojiImage.tsx`) and the settings form
//! (`GalleryEmojiUploadSettings.tsx`).
//!
//! `pub(crate)` for the Inventory page; the gallery page itself uploads no
//! emoji.
#![allow(dead_code)]

use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Instant;

use gpui::{
    div, img, prelude::*, relative, AnyElement, App, Context, Entity, ImageSource, ObjectFit,
    SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::{json, Value};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::forms::{field, label, NumberField};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::{image_state_hinted, ImageState};
use vrcx_0_native_kit::input::input_state;
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

/// `emojiAnimationStyleNames`.
pub const STYLE_NAMES: [&str; 27] = [
    "Aura",
    "Bats",
    "Bees",
    "Bounce",
    "Cloud",
    "Confetti",
    "Crying",
    "Dislike",
    "Fire",
    "Idea",
    "Lasers",
    "Like",
    "Magnet",
    "Mistletoe",
    "Money",
    "Noise",
    "Orbit",
    "Pizza",
    "Rain",
    "Rotate",
    "Shake",
    "Snow",
    "Snowball",
    "Spin",
    "Splash",
    "Stop",
    "ZZZ",
];

/// `emojiAnimationStyleValues`: the API's lower-case style.
pub fn style_value(name: &str) -> String {
    name.to_ascii_lowercase()
}

/// `resolveEmojiStyleName`: the listed name that matches, else `Stop`.
pub fn resolve_style_name(raw: &str) -> &'static str {
    let lower = raw.to_lowercase();
    STYLE_NAMES
        .iter()
        .find(|name| name.to_lowercase() == lower)
        .copied()
        .unwrap_or("Stop")
}

/// `EmojiUploadSettings`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiUploadSettings {
    pub is_animated: bool,
    pub animation_style: String,
    pub fps: i32,
    pub frames: i32,
    pub loop_ping_pong: bool,
}

impl Default for EmojiUploadSettings {
    /// The page's starting state (`useState`): 15 fps, 4 frames, `Stop`.
    fn default() -> Self {
        Self {
            is_animated: false,
            animation_style: "Stop".into(),
            fps: 15,
            frames: 4,
            loop_ping_pong: false,
        }
    }
}

/// `buildEmojiUploadParams`: the `EmojiUploadParams` JSON.
pub fn build_emoji_upload_params(settings: &EmojiUploadSettings) -> Value {
    let style = style_value(resolve_style_name(&settings.animation_style));
    if !settings.is_animated {
        return json!({ "tag": "emoji", "animationStyle": style, "maskTag": "square" });
    }
    // `settings.frames || 4`: zero falls back, then the clamp.
    let frames = if settings.frames == 0 {
        4
    } else {
        settings.frames
    };
    let fps = if settings.fps == 0 { 15 } else { settings.fps };
    let mut params = json!({
        "tag": "emojianimated",
        "animationStyle": style,
        "maskTag": "square",
        "frames": frames.clamp(2, 64),
        "framesOverTime": fps.clamp(1, 64),
    });
    if settings.loop_ping_pong {
        params["loopStyle"] = json!("pingpong");
    }
    params
}

/// `parseInt`: the leading integer of the text.
fn parse_int(value: &str) -> Option<i32> {
    let value = value.trim_start();
    let end = value
        .char_indices()
        .take_while(|(i, c)| c.is_ascii_digit() || (*i == 0 && (*c == '-' || *c == '+')))
        .map(|(i, c)| i + c.len_utf8())
        .last()?;
    value[..end].parse().ok()
}

/// `parseEmojiUploadSettings`: a file name such as
/// `cat_animationStyleBounce_16frames_20fps_loopStylepingpong.png` carries
/// the settings.
pub fn parse_emoji_upload_settings(
    file_name: &str,
    current: Option<&EmojiUploadSettings>,
) -> EmojiUploadSettings {
    let current = current.cloned().unwrap_or_default();
    let mut next = EmojiUploadSettings {
        animation_style: if current.animation_style.is_empty() {
            "Stop".into()
        } else {
            current.animation_style
        },
        fps: if current.fps == 0 { 15 } else { current.fps },
        frames: if current.frames == 0 {
            4
        } else {
            current.frames
        },
        ..current
    };
    // `fileName.replace(/\.[^/.]+$/, '')`.
    let stem = match file_name.rfind('.') {
        Some(dot) if dot + 1 < file_name.len() && !file_name[dot + 1..].contains('/') => {
            &file_name[..dot]
        }
        _ => file_name,
    };
    for value in stem.split('_') {
        if let Some(name) = value.strip_suffix("animationStyle") {
            next.is_animated = false;
            next.animation_style = resolve_style_name(name).to_string();
        } else if let Some(frames) = value.strip_suffix("frames") {
            if let Some(frames) = parse_int(frames) {
                next.is_animated = true;
                next.frames = frames.clamp(2, 64);
            }
        } else if let Some(fps) = value.strip_suffix("fps") {
            if let Some(fps) = parse_int(fps) {
                next.fps = fps.clamp(1, 64);
            }
        } else if let Some(style) = value.strip_suffix("loopStyle") {
            next.loop_ping_pong = style.eq_ignore_ascii_case("pingpong");
        }
    }
    next
}

/// `getEmojiFrameLayout`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameLayout {
    pub frame_count: usize,
    pub frames_per_line: usize,
    pub frame_size: f32,
}

pub fn emoji_frame_layout(frame_count: i64) -> FrameLayout {
    let frame_count = frame_count.clamp(1, 64) as usize;
    let mut frames_per_line = 2;
    if frame_count > 4 {
        frames_per_line = 4;
    }
    if frame_count > 16 {
        frames_per_line = 8;
    }
    FrameLayout {
        frame_count,
        frames_per_line,
        frame_size: 1024. / frames_per_line as f32,
    }
}

/// `buildEmojiKeyframes`: where in the sheet each frame sits, as the
/// percentages `background-position` takes.
pub fn emoji_frame_positions(frame_count: i64) -> Vec<(f32, f32)> {
    let layout = emoji_frame_layout(frame_count);
    let max_index = layout.frames_per_line - 1;
    (0..layout.frame_count)
        .map(|index| {
            let column = index % layout.frames_per_line;
            let row = index / layout.frames_per_line;
            let at = |n: usize| {
                if max_index > 0 {
                    n as f32 / max_index as f32 * 100.
                } else {
                    0.
                }
            };
            (at(column), at(row))
        })
        .collect()
}

/// The frame showing `elapsed_ms` into the animation: each of the `count`
/// frames lasts `1000 / fps`, a ping-pong loop plays back and forth
/// (`animation-direction: alternate`).
pub fn emoji_frame_at(elapsed_ms: f64, count: usize, fps: f64, ping_pong: bool) -> usize {
    let fps = fps.clamp(1., 64.);
    let step = (elapsed_ms.max(0.) / (1000. / fps)).floor() as usize;
    if ping_pong && count > 0 {
        let at = step % (count * 2);
        if at < count {
            at
        } else {
            count * 2 - 1 - at
        }
    } else if count > 0 {
        step % count
    } else {
        0
    }
}

fn clock() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

/// `GalleryEmojiImage`: an animated emoji's sprite sheet played frame by
/// frame (`frames > 1`), else the plain image, contained. `fps` is
/// `framesOverTime` (15 when absent).
pub fn emoji_image(
    id: impl Into<gpui::ElementId>,
    url: impl Into<SharedString>,
    frames: i64,
    fps: Option<i64>,
    ping_pong: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let url: SharedString = url.into();
    let id = id.into();
    if url.is_empty() {
        return div().into_any_element();
    }
    let state = image_state_hinted(&url, None, window, cx);
    let image = match state {
        ImageState::Ready(image, opacity) => Some((image, opacity)),
        _ => None,
    };
    let Some((image, opacity)) = image else {
        return div().size_full().into_any_element();
    };
    if frames <= 1 {
        return img(ImageSource::Render(image))
            .id(id)
            .size_full()
            .object_fit(ObjectFit::Contain)
            .opacity(opacity)
            .into_any_element();
    }
    let layout = emoji_frame_layout(frames);
    let fps = fps.filter(|f| *f != 0).unwrap_or(15).clamp(1, 64) as f64;
    let elapsed = clock().elapsed().as_secs_f64() * 1000.;
    let frame = emoji_frame_at(elapsed, layout.frame_count, fps, ping_pong);
    let (column, row) = (
        frame % layout.frames_per_line,
        frame / layout.frames_per_line,
    );
    let scale = layout.frames_per_line as f32;
    window.request_animation_frame();
    let p = theme(cx).palette().clone();
    div()
        .id(id.clone())
        .relative()
        .size_full()
        .overflow_hidden()
        .bg(p.get("muted"))
        .opacity(opacity)
        .child(
            img(ImageSource::Render(image))
                .id((id, "sheet"))
                .absolute()
                .left(relative(-(column as f32)))
                .top(relative(-(row as f32)))
                .w(relative(scale))
                .h(relative(scale))
                .object_fit(ObjectFit::Fill),
        )
        .into_any_element()
}

/// `onCreateAnimatedEmoji`'s link.
pub const ANIMATED_EMOJI_URL: &str = "https://vrcemoji.com";

type OnChange = Rc<dyn Fn(EmojiUploadSettings, &mut App)>;

/// `GalleryEmojiUploadSettings`: the animation style, the animated switch
/// and, when animated, the fps, frame count, ping-pong and the generator
/// link. `compact` stacks the fields with no frame around them.
pub struct EmojiSettingsForm {
    settings: EmojiUploadSettings,
    fps: Entity<InputState>,
    frames: Entity<InputState>,
    compact: bool,
    on_change: OnChange,
    _subs: Vec<Subscription>,
}

impl EmojiSettingsForm {
    pub fn new(
        settings: EmojiUploadSettings,
        compact: bool,
        on_change: impl Fn(EmojiUploadSettings, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let fps = input_state("", &settings.fps.to_string(), window, cx);
        let frames = input_state("", &settings.frames.to_string(), window, cx);
        let subs = vec![
            cx.subscribe(&fps, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    // `value ?? 0`: an empty field is 0.
                    let value = parse_int(input.read(cx).value().as_ref()).unwrap_or(0);
                    this.update(cx, |s| s.fps = value);
                }
            }),
            cx.subscribe(&frames, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = parse_int(input.read(cx).value().as_ref()).unwrap_or(0);
                    this.update(cx, |s| s.frames = value);
                }
            }),
        ];
        Self {
            settings,
            fps,
            frames,
            compact,
            on_change: Rc::new(on_change),
            _subs: subs,
        }
    }

    pub fn settings(&self) -> &EmojiUploadSettings {
        &self.settings
    }

    /// Shows settings from outside (a picked file's name set them).
    pub fn set_settings(
        &mut self,
        settings: EmojiUploadSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (fps, frames) = (settings.fps.to_string(), settings.frames.to_string());
        self.fps
            .update(cx, |s, cx| s.set_value(fps.clone(), window, cx));
        self.frames
            .update(cx, |s, cx| s.set_value(frames.clone(), window, cx));
        self.settings = settings;
        cx.notify();
    }

    fn update(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut EmojiUploadSettings)) {
        change(&mut self.settings);
        (self.on_change)(self.settings.clone(), cx);
        cx.notify();
    }
}

impl Render for EmojiSettingsForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let settings = self.settings.clone();
        let selected = STYLE_NAMES
            .iter()
            .position(|name| *name == settings.animation_style)
            .unwrap_or(0);

        let style = {
            let this = this.clone();
            field()
                .min_w(px(224.))
                .child(label(
                    t("dialog.gallery_icons.emoji_animation_styles", cx),
                    cx,
                ))
                .child(
                    Select::new("gallery-emoji-style", STYLE_NAMES, selected, 224.).on_change(
                        move |index, _, cx| {
                            if let Some(name) = STYLE_NAMES.get(index) {
                                this.update(cx, |form, cx| {
                                    form.update(cx, |s| s.animation_style = name.to_string())
                                });
                            }
                        },
                    ),
                )
        };
        #[allow(clippy::type_complexity)]
        let checkbox_row = |id: &'static str,
                            checked: bool,
                            text: gpui::SharedString,
                            on: Rc<dyn Fn(bool, &mut App)>| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(36.))
                .child(Checkbox::new(id, checked).on_change(move |value, _, cx| on(value, cx)))
                .child(
                    div()
                        .text_size(px(text::SM))
                        .text_color(theme(cx).palette().get("foreground"))
                        .child(text),
                )
        };
        let animated = {
            let this = this.clone();
            checkbox_row(
                "gallery-emoji-animation-type",
                settings.is_animated,
                t("dialog.gallery_icons.emoji_animation_type", cx),
                Rc::new(move |value, cx| {
                    this.update(cx, |form, cx| form.update(cx, |s| s.is_animated = value));
                }),
            )
        };
        let mut children: Vec<AnyElement> =
            vec![style.into_any_element(), animated.into_any_element()];
        if settings.is_animated {
            let number =
                |id: &'static str, key: &str, state: &Entity<InputState>, min: f64, cx: &App| {
                    field()
                        .w(px(112.))
                        .child(label(t(key, cx), cx))
                        .child(NumberField::new(id, state).width(112.).min(min).max(64.))
                };
            let ping = {
                let this = this.clone();
                checkbox_row(
                    "gallery-emoji-loop-pingpong",
                    settings.loop_ping_pong,
                    t("dialog.gallery_icons.emoji_loop_pingpong", cx),
                    Rc::new(move |value, cx| {
                        this.update(cx, |form, cx| form.update(cx, |s| s.loop_ping_pong = value));
                    }),
                )
            };
            children.push(
                number(
                    "gallery-emoji-animation-fps",
                    "dialog.gallery_icons.emoji_animation_fps",
                    &self.fps,
                    1.,
                    cx,
                )
                .into_any_element(),
            );
            children.push(
                number(
                    "gallery-emoji-animation-frame-count",
                    "dialog.gallery_icons.emoji_animation_frame_count",
                    &self.frames,
                    2.,
                    cx,
                )
                .into_any_element(),
            );
            children.push(ping.into_any_element());
            children.push(
                Button::new(
                    "gallery-emoji-create",
                    t("dialog.gallery_icons.create_animated_emoji", cx),
                )
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("external-link")
                .on_click(|_, _, cx| cx.open_url(ANIMATED_EMOJI_URL))
                .into_any_element(),
            );
        }
        let _ = icon;
        if self.compact {
            div().flex().flex_col().gap(px(12.)).children(children)
        } else {
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_end()
                .gap(px(12.))
                .p(px(12.))
                .rounded(radius_lg())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.alpha("muted", 20.))
                .children(children)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_names_resolve_case_insensitively_and_default_to_stop() {
        assert_eq!(resolve_style_name("bOuNcE"), "Bounce");
        assert_eq!(resolve_style_name("zzz"), "ZZZ");
        assert_eq!(resolve_style_name("nope"), "Stop");
        assert_eq!(resolve_style_name(""), "Stop");
        assert_eq!(style_value("ZZZ"), "zzz");
        assert_eq!(STYLE_NAMES.len(), 27);
    }

    #[test]
    fn a_still_emoji_has_no_frame_params() {
        let settings = EmojiUploadSettings {
            animation_style: "Fire".into(),
            ..Default::default()
        };
        assert_eq!(
            build_emoji_upload_params(&settings),
            json!({"tag": "emoji", "animationStyle": "fire", "maskTag": "square"})
        );
    }

    #[test]
    fn an_animated_emoji_clamps_frames_and_fps() {
        let settings = EmojiUploadSettings {
            is_animated: true,
            animation_style: "Spin".into(),
            fps: 500,
            frames: 1,
            loop_ping_pong: true,
        };
        assert_eq!(
            build_emoji_upload_params(&settings),
            json!({
                "tag": "emojianimated",
                "animationStyle": "spin",
                "maskTag": "square",
                "frames": 2,
                "framesOverTime": 64,
                "loopStyle": "pingpong"
            })
        );
        let zero = EmojiUploadSettings {
            is_animated: true,
            fps: 0,
            frames: 0,
            ..Default::default()
        };
        let params = build_emoji_upload_params(&zero);
        assert_eq!(params["frames"], 4);
        assert_eq!(params["framesOverTime"], 15);
        assert!(params.get("loopStyle").is_none());
    }

    #[test]
    fn a_file_name_carries_the_upload_settings() {
        let parsed = parse_emoji_upload_settings(
            "cat_BounceanimationStyle_16frames_20fps_pingpongloopStyle.png",
            None,
        );
        assert!(parsed.is_animated);
        assert_eq!(parsed.animation_style, "Bounce");
        assert_eq!(parsed.frames, 16);
        assert_eq!(parsed.fps, 20);
        assert!(parsed.loop_ping_pong);

        // A style after the frames turns animation off again; numbers clamp.
        let parsed = parse_emoji_upload_settings("a_99frames_0fps_FireanimationStyle.gif", None);
        assert!(!parsed.is_animated);
        assert_eq!(parsed.frames, 64);
        assert_eq!(parsed.fps, 1);
        assert_eq!(parsed.animation_style, "Fire");

        let kept = EmojiUploadSettings {
            animation_style: "Rain".into(),
            fps: 9,
            ..Default::default()
        };
        let parsed = parse_emoji_upload_settings("plain.png", Some(&kept));
        assert_eq!(parsed, kept);
    }

    #[test]
    fn frame_layouts_grow_with_the_frame_count() {
        assert_eq!(emoji_frame_layout(1).frames_per_line, 2);
        assert_eq!(emoji_frame_layout(4).frames_per_line, 2);
        assert_eq!(emoji_frame_layout(5).frames_per_line, 4);
        assert_eq!(emoji_frame_layout(16).frames_per_line, 4);
        assert_eq!(emoji_frame_layout(17).frames_per_line, 8);
        assert_eq!(emoji_frame_layout(500).frame_count, 64);
        assert_eq!(emoji_frame_layout(-3).frame_count, 1);
        assert_eq!(emoji_frame_layout(16).frame_size, 256.);
    }

    #[test]
    fn frame_positions_walk_the_sheet_row_by_row() {
        let positions = emoji_frame_positions(4);
        assert_eq!(
            positions,
            vec![(0., 0.), (100., 0.), (0., 100.), (100., 100.)]
        );
        assert_eq!(emoji_frame_positions(6).len(), 6);
        let (x, y) = emoji_frame_positions(6)[5];
        assert!((x - 100. / 3.).abs() < 1e-3 && (y - 100. / 3.).abs() < 1e-3);
    }

    #[test]
    fn playback_loops_and_ping_pongs() {
        // 10 fps: a frame every 100 ms.
        assert_eq!(emoji_frame_at(0., 4, 10., false), 0);
        assert_eq!(emoji_frame_at(350., 4, 10., false), 3);
        assert_eq!(emoji_frame_at(450., 4, 10., false), 0);
        assert_eq!(emoji_frame_at(450., 4, 10., true), 3);
        assert_eq!(emoji_frame_at(750., 4, 10., true), 0);
        assert_eq!(emoji_frame_at(-5., 4, 10., true), 0);
    }

    #[test]
    fn parse_int_reads_the_leading_number() {
        assert_eq!(parse_int("16"), Some(16));
        assert_eq!(parse_int(" -4x"), Some(-4));
        assert_eq!(parse_int("x"), None);
        assert_eq!(parse_int(""), None);
    }
}
