//! `ChatboxLineEditor`: one line's template, the variable, symbol and
//! preset menus under it, and the format controls for the variables it
//! uses.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, Focusable, SharedString, Subscription,
    Window,
};
use gpui_component::input::{InputEvent, TextareaState};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Switch, SwitchSize};
use vrcx_0_native_kit::i18n::{on_locale_change, t, t_with};
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuItem, Popover, Select};
use vrcx_0_native_kit::page::on_search_commit;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::model::{
    apply_preset, insert_at_cursor, template_variables, variable_label_key, Formats, Line,
    MemoryFormat, MemoryUnit, ProgressStyle, TemperatureUnit,
};
use super::presets::{Preset, PRESET_GROUPS, SYMBOLS};
use super::ui::{compact_area, limit_area, Synced};
use super::PageHandle;

/// The samples of the presets by preset id (`usePresetSamples`).
pub type Samples = Rc<HashMap<String, String>>;

/// `parseInt` then `Math.min(parsed, max)` for `FormatCharLimit.commit`:
/// zero (unlimited) unless a positive whole number was entered.
pub fn committed_char_limit(text: &str, max: u32) -> u32 {
    match super::connection::parse_int(text) {
        Some(parsed) if parsed > 0 => (parsed as u64).min(u64::from(max)) as u32,
        _ => 0,
    }
}

/// `Array.from({ length: maxDecimals + 1 }, String)`.
pub fn decimal_options(max_decimals: u32) -> Vec<String> {
    (0..=max_decimals).map(|n| n.to_string()).collect()
}

/// The localized text of a preset template.
pub fn render_preset(preset: &Preset, cx: &App) -> String {
    preset
        .template
        .render(&|key, params| t_with(key, params, cx).to_string())
}

/// `ChatboxPresetMenuItems` as menu entries: a label and items per group,
/// separators between groups. `pick` runs with the chosen preset.
#[allow(clippy::type_complexity)]
pub fn preset_menu(
    mut menu: DropdownMenu,
    samples: &Samples,
    pick: Rc<dyn Fn(&'static Preset, &mut Window, &mut App)>,
    cx: &App,
) -> DropdownMenu {
    for (index, group) in PRESET_GROUPS.iter().enumerate() {
        if index > 0 {
            menu = menu.separator();
        }
        menu = menu.label(t(
            &format!("view.tools.chatbox.preset_groups.{}", group.id),
            cx,
        ));
        for preset in group.presets {
            let label = samples
                .get(preset.id)
                .filter(|sample| !sample.is_empty())
                .cloned()
                .unwrap_or_else(|| render_preset(preset, cx));
            let pick = pick.clone();
            menu = menu
                .entry(MenuItem::new(label).on_select(move |window, cx| pick(preset, window, cx)));
        }
    }
    menu
}

/// What changes a line in the page's config.
#[derive(Clone)]
struct Target {
    page: PageHandle,
    page_id: String,
    line_id: String,
}

impl Target {
    /// `onUpdate((current) => …)`: `None` removes the line.
    fn line(&self, cx: &mut App, update: impl FnOnce(Line) -> Option<Line>) {
        let (page_id, line_id) = (self.page_id.clone(), self.line_id.clone());
        let _ = self.page.update(cx, |page, cx| {
            page.update_config(|config| config.update_line(&page_id, &line_id, update), cx)
        });
    }

    /// `setFormats`.
    fn formats(&self, cx: &mut App, update: impl FnOnce(&mut Formats)) {
        self.line(cx, |mut line| {
            update(&mut line.formats);
            Some(line)
        });
    }
}

pub struct LineEditor {
    target: Target,
    area: Entity<TextareaState>,
    /// The stored template the field was last set from.
    source: String,
    max_chars: usize,
    media_limit: Synced,
    pub samples: Samples,
    _subs: Vec<Subscription>,
}

impl LineEditor {
    pub fn new(
        page: PageHandle,
        page_id: String,
        line: &Line,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let max_template = page
            .read_with(cx, |page, _| {
                page.meta().map(|m| m.limits.max_template_chars)
            })
            .ok()
            .flatten()
            .unwrap_or(144);
        let placeholder = t("view.tools.chatbox.editor.template_placeholder", cx);
        let template = line.template.clone();
        let area = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(placeholder)
                .auto_grow(1, 6)
        });
        area.update(cx, |area, cx| area.set_value(template.clone(), window, cx));
        let media_limit = Synced::new(
            &t("view.tools.chatbox.formats.media_max_chars_unlimited", cx),
            &media_text(line.formats.media_max_chars),
            window,
            cx,
        );
        let subs = vec![
            limit_area(
                &area,
                |editor: &LineEditor| Some(editor.max_chars),
                window,
                cx,
            ),
            cx.subscribe_in(&area, window, |this, area, event: &InputEvent, _, cx| {
                // `onBlur`: the draft is saved when it differs.
                if matches!(event, InputEvent::Blur) {
                    let draft = area.read(cx).value().to_string();
                    this.commit(draft, cx);
                }
            }),
            on_search_commit(
                &media_limit.input,
                true,
                window,
                cx,
                |this, value, window, cx| this.commit_media_limit(value, window, cx),
            ),
        ];
        on_locale_change(window, cx, |this: &mut Self, window, cx| {
            let placeholder = t("view.tools.chatbox.editor.template_placeholder", cx);
            this.area
                .update(cx, |area, cx| area.set_placeholder(placeholder, window, cx));
            let unlimited = t("view.tools.chatbox.formats.media_max_chars_unlimited", cx);
            this.media_limit
                .input
                .update(cx, |input, cx| input.set_placeholder(unlimited, window, cx));
        });
        Self {
            target: Target {
                page,
                page_id,
                line_id: line.id.clone(),
            },
            area,
            source: template,
            max_chars: max_template as usize,
            media_limit,
            samples: Rc::new(HashMap::new()),
            _subs: subs,
        }
    }

    pub fn set_samples(&mut self, samples: &Samples) {
        if !Rc::ptr_eq(&self.samples, samples) {
            self.samples = samples.clone();
        }
    }

    fn line(&self, cx: &App) -> Option<Line> {
        let (page_id, line_id) = (&self.target.page_id, &self.target.line_id);
        self.target
            .page
            .read_with(cx, |page, _| {
                page.config()?
                    .pages
                    .iter()
                    .find(|page| &page.id == page_id)?
                    .lines
                    .iter()
                    .find(|line| &line.id == line_id)
                    .cloned()
            })
            .ok()
            .flatten()
    }

    /// `commit`: saves the template when it differs from the stored one.
    fn commit(&mut self, draft: String, cx: &mut Context<Self>) {
        let Some(line) = self.line(cx) else {
            return;
        };
        if draft != line.template {
            self.target.line(cx, |current| {
                Some(Line {
                    template: draft,
                    ..current
                })
            });
        }
    }

    /// `FormatCharLimit.commit`.
    fn commit_media_limit(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.line(cx) else {
            return;
        };
        let max = self
            .target
            .page
            .read_with(cx, |page, _| page.meta().map(|m| m.limits.max_chars))
            .ok()
            .flatten()
            .unwrap_or(144);
        let next = committed_char_limit(&value, max);
        self.media_limit.set(&media_text(next), window, cx);
        if next != line.formats.media_max_chars {
            self.target
                .formats(cx, |formats| formats.media_max_chars = next);
        }
    }

    /// `insert`: `insertion` replaces the selection, is saved, and the field
    /// takes focus with the cursor after it.
    fn insert(&mut self, insertion: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (draft, selection) = {
            let area = self.area.read(cx);
            (area.value().to_string(), area.selected_range())
        };
        let (next, cursor) = insert_at_cursor(&draft, insertion, selection.start, selection.end);
        self.source = next.clone();
        self.area.update(cx, |area, cx| {
            area.set_value(next.clone(), window, cx);
            area.set_selected_range(cursor..cursor, cx);
        });
        self.commit(next, cx);
        self.area.read(cx).focus_handle(cx).focus(window, cx);
    }

    /// `useSyncedDraft`: the field follows the stored template, unless it
    /// already shows it (the caret stays where it is).
    fn sync(&mut self, template: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.source == template {
            return;
        }
        self.source = template.to_string();
        if self.area.read(cx).value().as_ref() != template {
            let value = template.to_string();
            self.area
                .update(cx, |area, cx| area.set_value(value, window, cx));
        }
    }

    // ------------------------------------------------------------- Toolbar

    fn toolbar(&self, variables: &[String], cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let trigger = |id: &'static str, glyph: &'static str, key: &str, cx: &App| {
            Button::new(id, t(key, cx))
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Xs)
                .icon(glyph)
        };

        let mut variable_menu = DropdownMenu::new(
            SharedString::from(format!("chatbox-vars-{}", self.target.line_id)),
            trigger(
                "chatbox-insert-variable",
                "braces",
                "view.tools.chatbox.editor.insert_variable",
                cx,
            ),
        )
        .fit()
        .min_width(288.);
        for variable in variables {
            let label = variable_label_key(variable)
                .map(|key| t(key, cx))
                .unwrap_or_else(|| variable.clone().into());
            let (this, token) = (this.clone(), format!("{{{variable}}}"));
            variable_menu =
                variable_menu.entry(MenuItem::new(label).trailing_text(token.clone()).on_select(
                    move |window, cx| {
                        let token = token.clone();
                        this.update(cx, |this, cx| this.insert(&token, window, cx));
                    },
                ));
        }

        let symbols = {
            let this = this;
            Popover::new(
                SharedString::from(format!("chatbox-symbols-{}", self.target.line_id)),
                trigger(
                    "chatbox-insert-symbol",
                    "sparkles",
                    "view.tools.chatbox.editor.insert_symbol",
                    cx,
                ),
            )
            .fit()
            .align(Align::Start)
            .content(move |close, _, cx| {
                let p = theme(cx).palette().clone();
                div()
                    .flex()
                    .flex_wrap()
                    .w(px(6. * 36. + 5. * 4.))
                    .gap(px(4.))
                    .children(SYMBOLS.iter().enumerate().map(|(index, symbol)| {
                        let (this, close) = (this.clone(), close.clone());
                        let hover = p.get("accent");
                        div()
                            .id(SharedString::from(format!("chatbox-symbol-{index}")))
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(36.))
                            .h(px(28.))
                            .rounded(radius_md())
                            .cursor_pointer()
                            .text_size(px(text::SM))
                            .hover(move |s| s.bg(hover))
                            .on_click(move |_, window, cx| {
                                this.update(cx, |this, cx| this.insert(symbol, window, cx));
                                close(window, cx);
                            })
                            .child(*symbol)
                    }))
            })
        };

        let presets = {
            let target = self.target.clone();
            let menu = DropdownMenu::new(
                SharedString::from(format!("chatbox-presets-{}", self.target.line_id)),
                trigger(
                    "chatbox-line-presets",
                    "palette",
                    "view.tools.chatbox.editor.presets",
                    cx,
                ),
            )
            .fit()
            .min_width(256.);
            preset_menu(
                menu,
                &self.samples,
                Rc::new(move |preset, _, cx| {
                    let rendered = render_preset(preset, cx);
                    // The field follows the stored template on the next render.
                    target.line(cx, move |line| {
                        Some(apply_preset(&line, preset, &|_| rendered.clone()))
                    });
                }),
                cx,
            )
        };

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(4.))
            .gap_y(px(8.))
            .child(variable_menu)
            .child(symbols)
            .child(presets)
            .into_any_element()
    }

    // ------------------------------------------------------------- Formats

    fn format_controls(
        &self,
        line: &Line,
        limits_decimals: u32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let used = template_variables(&line.template, &self.known_variables(cx));
        let formats = line.formats;
        let target = self.target.clone();
        let id = |name: &str| SharedString::from(format!("chatbox-{name}-{}", self.target.line_id));
        let label = |key: &str, cx: &App| t(&format!("view.tools.chatbox.formats.{key}"), cx);
        let decimals = decimal_options(limits_decimals);

        let mut groups: Vec<(&'static str, Vec<AnyElement>)> = Vec::new();
        let mut time: Vec<AnyElement> = Vec::new();
        if used.contains("time") {
            let target = target.clone();
            time.push(format_switch(
                id("hour12"),
                label("hour12", cx),
                formats.hour12,
                move |next, cx| target.formats(cx, |f| f.hour12 = next),
                cx,
            ));
        }
        if used.contains("time") || used.contains("session") {
            let target = target.clone();
            time.push(format_switch(
                id("seconds"),
                label("show_seconds", cx),
                formats.show_seconds,
                move |next, cx| target.formats(cx, |f| f.show_seconds = next),
                cx,
            ));
            groups.push(("time", time));
        }
        if ["track", "title", "artist", "album"]
            .iter()
            .any(|variable| used.contains(*variable))
        {
            let muted = theme(cx).palette().get("muted-foreground");
            groups.push((
                "media-max-chars",
                vec![div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(muted)
                    .whitespace_nowrap()
                    .child(label("media_max_chars", cx))
                    .child(TextInput::new(&self.media_limit.input).width(96.).compact(
                        28.,
                        text::XS,
                        text::XS_LINE,
                    ))
                    .into_any_element()],
            ));
        }
        if used.contains("cpu") {
            groups.push((
                "cpu",
                vec![decimals_select(
                    id("cpu"),
                    label("cpu_decimals", cx),
                    &decimals,
                    formats.cpu_decimals,
                    target.clone(),
                    |f, v| f.cpu_decimals = v,
                    cx,
                )],
            ));
        }
        if used.contains("memory") {
            groups.push((
                "memory",
                memory_controls(
                    "memory",
                    &self.target,
                    id,
                    &decimals,
                    formats.memory,
                    formats.memory_decimals,
                    formats.memory_unit,
                    |f, v| f.memory = v,
                    |f, v| f.memory_decimals = v,
                    |f, v| f.memory_unit = v,
                    cx,
                ),
            ));
        }
        if used.contains("gpu") {
            groups.push((
                "gpu",
                vec![decimals_select(
                    id("gpu"),
                    label("gpu_decimals", cx),
                    &decimals,
                    formats.gpu_decimals,
                    target.clone(),
                    |f, v| f.gpu_decimals = v,
                    cx,
                )],
            ));
        }
        if used.contains("vram") {
            groups.push((
                "vram",
                memory_controls(
                    "vram",
                    &self.target,
                    id,
                    &decimals,
                    formats.vram,
                    formats.vram_decimals,
                    formats.vram_unit,
                    |f, v| f.vram = v,
                    |f, v| f.vram_decimals = v,
                    |f, v| f.vram_unit = v,
                    cx,
                ),
            ));
        }
        if used.contains("gputemp") {
            let target = target.clone();
            groups.push((
                "temperature-unit",
                vec![format_select(
                    id("temperature-unit"),
                    label("temperature_unit", cx),
                    TemperatureUnit::ALL
                        .iter()
                        .map(|unit| SharedString::from(unit.symbol()))
                        .collect(),
                    TemperatureUnit::ALL
                        .iter()
                        .position(|unit| *unit == formats.temperature_unit)
                        .unwrap_or(0),
                    88.,
                    move |index, cx| {
                        let unit = TemperatureUnit::ALL[index.min(1)];
                        target.formats(cx, |f| f.temperature_unit = unit)
                    },
                    cx,
                )],
            ));
        }
        if used.contains("progress") {
            let target = target;
            let control = format_select(
                id("progress"),
                label("progress", cx),
                ProgressStyle::ALL
                    .iter()
                    .map(|style| SharedString::from(style.sample()))
                    .collect(),
                ProgressStyle::ALL
                    .iter()
                    .position(|style| *style == formats.progress)
                    .unwrap_or(0),
                136.,
                move |index, cx| {
                    let style = ProgressStyle::ALL[index.min(2)];
                    target.formats(cx, |f| f.progress = style)
                },
                cx,
            );
            match groups.iter_mut().find(|(key, _)| *key == "media-max-chars") {
                Some((_, controls)) => controls.push(control),
                None => groups.push(("progress", vec![control])),
            }
        }

        if groups.is_empty() {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(8.))
                .pb(px(4.))
                .children(groups.into_iter().map(|(_, controls)| {
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(16.))
                        .gap_y(px(6.))
                        .children(controls)
                }))
                .into_any_element(),
        )
    }

    fn known_variables(&self, cx: &App) -> Vec<String> {
        self.target
            .page
            .read_with(cx, |page, _| page.meta().map(|m| m.variables.clone()))
            .ok()
            .flatten()
            .unwrap_or_default()
    }
}

fn media_text(value: u32) -> String {
    if value == 0 {
        String::new()
    } else {
        value.to_string()
    }
}

fn decimal_value(options: &[String], index: usize) -> u8 {
    options
        .get(index)
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

/// `FormatSwitch`.
fn format_switch(
    id: SharedString,
    label: SharedString,
    checked: bool,
    on_change: impl Fn(bool, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(text::XS))
        .line_height(px(text::XS_LINE))
        .text_color(muted)
        .whitespace_nowrap()
        .child(label)
        .child(
            Switch::new(id, checked)
                .size(SwitchSize::Sm)
                .on_change(move |next, _, cx| on_change(next, cx)),
        )
        .into_any_element()
}

/// `FormatSelect`: a label and a small select.
fn format_select(
    id: SharedString,
    label: SharedString,
    options: Vec<SharedString>,
    selected: usize,
    width: f32,
    on_change: impl Fn(usize, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .text_size(px(text::XS))
        .line_height(px(text::XS_LINE))
        .text_color(muted)
        .whitespace_nowrap()
        .child(label)
        .child(
            Select::new(id, options, selected, width)
                .small()
                .on_change(move |index, _, cx| on_change(index, cx)),
        )
        .into_any_element()
}

/// A `FormatSelect` over the decimal counts `0..=maxDecimals`.
fn decimals_select(
    id: SharedString,
    label: SharedString,
    decimals: &[String],
    selected: u8,
    target: Target,
    set: fn(&mut Formats, u8),
    cx: &App,
) -> AnyElement {
    let options = decimals.to_vec();
    format_select(
        id,
        label,
        decimals.iter().map(SharedString::from).collect(),
        usize::from(selected),
        64.,
        move |index, cx| {
            let value = decimal_value(&options, index);
            target.formats(cx, |f| set(f, value))
        },
        cx,
    )
}

/// `memoryControls`: the format, its decimals and (unless a percentage)
/// the unit.
#[allow(clippy::too_many_arguments)]
fn memory_controls(
    key: &str,
    target: &Target,
    id: impl Fn(&str) -> SharedString,
    decimals: &[String],
    format: MemoryFormat,
    decimals_value: u8,
    unit: MemoryUnit,
    set_format: fn(&mut Formats, MemoryFormat),
    set_decimals: fn(&mut Formats, u8),
    set_unit: fn(&mut Formats, MemoryUnit),
    cx: &App,
) -> Vec<AnyElement> {
    let label = |name: &str| t(&format!("view.tools.chatbox.formats.{name}"), cx);
    let mut controls = vec![
        {
            let target = target.clone();
            format_select(
                id(key),
                label(key),
                MemoryFormat::ALL
                    .iter()
                    .map(|format| label(&format!("memory_{}", format.key())))
                    .collect(),
                MemoryFormat::ALL
                    .iter()
                    .position(|candidate| *candidate == format)
                    .unwrap_or(0),
                128.,
                move |index, cx| {
                    let value = MemoryFormat::ALL[index.min(3)];
                    target.formats(cx, |f| set_format(f, value))
                },
                cx,
            )
        },
        decimals_select(
            id(&format!("{key}-decimals")),
            label(&format!("{key}_decimals")),
            decimals,
            decimals_value,
            target.clone(),
            set_decimals,
            cx,
        ),
    ];
    if format != MemoryFormat::Percent {
        let target = target.clone();
        controls.push(format_select(
            id(&format!("{key}-unit")),
            label("memory_unit"),
            MemoryUnit::ALL
                .iter()
                .map(|unit| SharedString::from(unit.label()))
                .collect(),
            MemoryUnit::ALL
                .iter()
                .position(|candidate| *candidate == unit)
                .unwrap_or(0),
            72.,
            move |index, cx| {
                let value = MemoryUnit::ALL[index.min(1)];
                target.formats(cx, |f| set_unit(f, value))
            },
            cx,
        ));
    }
    controls
}

impl Render for LineEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(line) = self.line(cx) else {
            return div().into_any_element();
        };
        self.sync(&line.template, window, cx);
        self.media_limit
            .sync(&media_text(line.formats.media_max_chars), window, cx);
        let (variables, max_decimals) = self
            .target
            .page
            .read_with(cx, |page, _| {
                page.meta()
                    .map(|m| (m.variables.clone(), m.limits.max_decimals))
            })
            .ok()
            .flatten()
            .unwrap_or_default();
        let area = compact_area(&self.area, 36., true, window, cx);
        let toolbar = self.toolbar(&variables, cx);
        let formats = self.format_controls(&line, max_decimals, cx);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(4.))
            // A click on something that takes no focus does not blur the
            // field, so it saves here too; `commit` skips an unchanged draft
            // and a deleted line.
            .child(
                div()
                    .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                        if this.area.read(cx).focus_handle(cx).is_focused(window) {
                            let draft = this.area.read(cx).value().to_string();
                            this.commit(draft, cx);
                        }
                    }))
                    .child(area),
            )
            .child(toolbar)
            .children(formats)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_media_limit_is_a_positive_number_capped_at_the_maximum() {
        assert_eq!(committed_char_limit("20", 144), 20);
        assert_eq!(committed_char_limit("500", 144), 144);
        assert_eq!(committed_char_limit("0", 144), 0);
        assert_eq!(committed_char_limit("-3", 144), 0);
        assert_eq!(committed_char_limit("", 144), 0);
        assert_eq!(committed_char_limit("abc", 144), 0);
    }

    #[test]
    fn decimals_run_from_zero_to_the_maximum() {
        assert_eq!(decimal_options(2), ["0", "1", "2"]);
        assert_eq!(decimal_value(&decimal_options(3), 2), 2);
        assert_eq!(decimal_value(&decimal_options(3), 9), 0);
    }

    #[test]
    fn an_unlimited_media_limit_shows_an_empty_field() {
        assert_eq!(media_text(0), "");
        assert_eq!(media_text(30), "30");
    }
}
