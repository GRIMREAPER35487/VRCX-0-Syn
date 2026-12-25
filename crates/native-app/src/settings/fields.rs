//! The reusable setting rows and cards (`SettingsField.tsx`,
//! `SettingsViewParts.tsx`, `components/layout/SettingsCard.tsx`).
//!
//! A tab view builds a [`card`] per manifest card and puts a [`Row`] in it
//! for every setting. A row is the label (with its restart badge and
//! description) on the left and the control on the right; given the
//! manifest `setting_id` it also shows the modified mark and reset button,
//! the "requires <parent>" lock, and the search-result highlight.
//!
//! ```ignore
//! fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
//!     let p = &self.prefs;
//!     tab_page("settings-system", [
//!         card("system.startup", t("view.settings.general.application.startup_header", cx), cx)
//!             .row(switch_row(p, "system.startup.start-minimized",
//!                 t("view.settings.general.application.minimized", cx),
//!                 "isStartAsMinimizedState", cx))
//!             .into_any_element(),
//!     ])
//! }
//! ```
//!
//! Helpers named `*_row` return a [`Row`]; add it with [`Card::row`]. Those
//! that take a preference key (`switch_row`, `select_row`, `segmented_row`)
//! read and write it through [`Prefs`] (config key and format as the TSX);
//! the `_with` / state-based ones take the value and a callback instead.

use std::rc::Rc;

use gpui::{
    canvas, div, prelude::*, AnyElement, App, Bounds, ElementId, Entity, InteractiveElement,
    Pixels, SharedString, Window,
};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode, ScrollbarThumbStyle};
use vrcx_0_native_kit::components::{
    icon, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Switch, ToggleGroup,
};
use vrcx_0_native_kit::forms::{field_description, label, NumberField};
use vrcx_0_native_kit::i18n::{current_locale, t, t_with};
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::smooth_parts;
use vrcx_0_native_kit::theme::{radius_xl, text, theme};

use super::manifest;
use super::state::{self, Prefs};

/// An input keeps the placeholder it was given: whether the language changed
/// since `seen`, so a view can set its placeholders again.
pub(crate) fn locale_changed(seen: &mut &'static str, cx: &App) -> bool {
    let locale = current_locale(cx);
    std::mem::replace(seen, locale) != locale
}

/// A reset callback.
pub type Callback = Rc<dyn Fn(&mut Window, &mut App)>;
/// A callback that takes the new bool value.
pub type BoolCallback = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Tailwind's `lg` breakpoint, in CSS px.
const LG: f32 = 1024.;

/// `lg:grid-cols-[minmax(0,1fr)_240px]`: the control column.
const CONTROL_WIDTH: f32 = 240.;
/// The narrowest a label column beside its control gets.
const LABEL_MIN_WIDTH: f32 = 200.;
/// `SettingsTabContent`'s `max-w-[820px]`.
pub const TAB_MAX_WIDTH: f32 = 820.;

// -------------------------------------------------------------------- Row

/// `Field` of `SettingsField.tsx`: label and description beside a control.
#[derive(IntoElement)]
pub struct Row {
    prefs: Prefs,
    setting_id: Option<&'static str>,
    label: SharedString,
    description: Option<SharedString>,
    control: Option<AnyElement>,
    error: Option<SharedString>,
    disabled: bool,
    on_reset: Option<Callback>,
    control_width: f32,
    fit_control: bool,
}

impl Row {
    /// A row for the setting `setting_id` (a manifest id such as
    /// `interface.appearance.zoom`; `None` for a row outside the manifest,
    /// which then has no modified mark, lock or highlight).
    pub fn new(
        prefs: &Prefs,
        setting_id: Option<&'static str>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            prefs: prefs.clone(),
            setting_id,
            label: label.into(),
            description: None,
            control: None,
            error: None,
            disabled: false,
            on_reset: None,
            control_width: CONTROL_WIDTH,
            fit_control: false,
        }
    }
    /// `description`.
    pub fn description(mut self, text: impl Into<SharedString>) -> Self {
        self.description = Some(text.into());
        self
    }
    /// The control (`children`), right-aligned in the control column.
    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }
    /// `error`: shown under the description in the error colour.
    pub fn error(mut self, error: impl Into<SharedString>) -> Self {
        self.error = Some(error.into());
        self
    }
    /// `disabled`: dims the row and blocks its control.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// `onReset`: the reset button's action. It shows while the setting's
    /// preference differs from its default (never for bools, as in the TSX).
    pub fn on_reset(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_reset = Some(Rc::new(f));
        self
    }
    /// A control column other than 240px (`lg:grid-cols-[..._320px]`).
    pub fn control_width(mut self, width: f32) -> Self {
        self.control_width = width;
        self
    }
    /// Lets the control column grow to a control with long labels (a toggle
    /// group), up to the row's width.
    fn fit_control(mut self) -> Self {
        self.fit_control = true;
        self
    }
}

impl RenderOnce for Row {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        // `lg:`: below 1024 CSS px the control stacks under the text,
        // start-aligned (`justify-self-start`).
        let wide = css(window.viewport_size().width) >= LG;
        let entry = self.setting_id.and_then(manifest::entry);
        let pref_key = entry.and_then(|e| e.pref_key);
        let modified = pref_key.is_some_and(|k| self.prefs.is_modified(k, cx));
        let blocked_by = entry.and_then(|e| self.prefs.blocking_ancestor(e, cx));
        let disabled = self.disabled || blocked_by.is_some();
        let highlighted =
            self.setting_id.is_some() && state::highlighted(cx).as_deref() == self.setting_id;
        let default_is_bool = pref_key
            .and_then(state::def)
            .is_some_and(|d| matches!(d.default, state::PrefDefault::Bool(_)));
        let show_reset = modified && self.on_reset.is_some() && !default_is_bool;
        let restart = entry.is_some_and(|e| e.requires_restart);

        let mut title = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(8.))
            .gap_y(px(4.));
        title = title.child(label(self.label.clone(), cx));
        if restart {
            title = title.child(
                Badge::new(t("view.settings.field.restart_required", cx))
                    .variant(BadgeVariant::Outline),
            );
        }
        // In the wide layout a control that does not fit beside the label's
        // minimum width wraps under it.
        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .when(wide, |c| c.min_w(px(LABEL_MIN_WIDTH)))
            .when(!wide, |c| c.min_w_0().w_full())
            .gap(px(4.))
            .child(title)
            .children(self.description.map(|d| field_description(d, cx)))
            .children(blocked_by.map(|parent| {
                field_description(
                    t_with(
                        "view.settings.field.requires_parent",
                        &[("name", t(parent.label_key, cx).to_string())],
                        cx,
                    ),
                    cx,
                )
            }))
            .children(
                self.error
                    .map(|e| vrcx_0_native_kit::forms::field_error(e, cx)),
            );

        let reset = show_reset.then(|| {
            let on_reset = self.on_reset.clone();
            let id: ElementId = (ElementId::from(self.setting_id.unwrap_or("row")), "reset").into();
            Button::new(id, "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("rotate-ccw")
                .title(t("view.settings.field.reset", cx))
                .disabled(disabled)
                .on_click(move |_, window, cx| {
                    if let Some(f) = &on_reset {
                        f(window, cx);
                    }
                })
        });

        // A disabled control sits under an occluding layer, dimmed.
        let control = div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .when(wide, |d| d.justify_end().ml_auto())
            .gap(px(8.))
            .map(|d| {
                if self.fit_control {
                    // Stacked, the control has the row's whole width.
                    if wide {
                        d.min_w(px(self.control_width))
                    } else {
                        d.w_full()
                    }
                } else {
                    d.w(px(self.control_width))
                }
            })
            .max_w_full()
            .when(disabled, |d| d.opacity(0.5))
            .children(reset)
            .children(self.control)
            .when(disabled, |d| {
                d.child(div().absolute().top_0().left_0().size_full().occlude())
            });

        let row = div()
            .id(SharedString::from(
                self.setting_id.unwrap_or("settings-row"),
            ))
            .relative()
            .flex()
            .when(wide, |r| r.flex_row().flex_wrap().items_center())
            .when(!wide, |r| r.flex_col().items_start())
            .gap(px(12.))
            .w_full()
            .py(px(12.))
            .rounded(px(4.))
            .border_2()
            .border_color(if highlighted {
                p.get("ring")
            } else {
                gpui::transparent_black()
            });
        // A row opened from search scrolls itself into view once.
        let row = row.when(highlighted && state::scroll_pending(cx), |r| {
            r.child(
                canvas(scroll_to_row, |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
        });
        row.when(modified, |r| {
            r.child(
                div()
                    .absolute()
                    .left(px(-16.))
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .w(px(2.))
                            .h(px(16.))
                            .rounded_r_full()
                            .bg(p.alpha("primary", 45.)),
                    ),
            )
        })
        .child(content)
        .child(control)
    }
}

/// Scrolls the tab so the row laid out at `row` is in the middle.
fn scroll_to_row(row: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let Some(handle) = state::take_scroll(cx) else {
        return;
    };
    let view = handle.bounds();
    let offset = handle.offset();
    let y = centred_offset(
        offset.y.into(),
        (view.top().into(), view.size.height.into()),
        (row.top().into(), row.size.height.into()),
        handle.max_offset().y.into(),
    );
    handle.set_offset(gpui::point(offset.x, gpui::px(y)));
    window.on_next_frame(|window, _| window.refresh());
}

/// The vertical scroll offset (0 at the top, down to `-max`) that puts a row
/// in the middle of the view. `view` and `row` are (top, height) on screen; a
/// row taller than the view keeps its top visible.
fn centred_offset(offset: f32, view: (f32, f32), row: (f32, f32), max: f32) -> f32 {
    let margin = ((view.1 - row.1) / 2.).max(0.);
    (offset + view.0 + margin - row.0).clamp(-max.max(0.), 0.)
}

// ------------------------------------------------------------ Row helpers

/// A click handler that resets `key` to its default.
pub fn reset_to(prefs: &Prefs, key: &'static str) -> impl Fn(&mut Window, &mut App) + 'static {
    let prefs = prefs.clone();
    move |_, cx| prefs.reset(key, cx)
}

/// `text` cut to `max` columns with an ellipsis, a wide (CJK) character
/// taking two. For a kit button label, which does not truncate by itself.
pub fn clip_label(text: &str, max: usize) -> String {
    let columns = |c: char| if c >= '\u{2e80}' { 2 } else { 1 };
    if text.chars().map(columns).sum::<usize>() <= max {
        return text.to_string();
    }
    let mut used = 0;
    let kept: String = text
        .chars()
        .take_while(|c| {
            used += columns(*c);
            used < max
        })
        .collect();
    format!("{}\u{2026}", kept.trim_end())
}

/// `(value, i18n key)` pairs as select options with translated labels.
pub fn options(items: &[(&str, &str)], cx: &App) -> Vec<(String, SharedString)> {
    items
        .iter()
        .map(|(value, key)| (value.to_string(), t(key, cx)))
        .collect()
}

fn control_id(setting_id: &'static str) -> ElementId {
    (ElementId::from(setting_id), "control").into()
}

/// Splits (value, label) options into the values and the labels.
fn split_options(options: Vec<(String, SharedString)>) -> (Vec<String>, Vec<SharedString>) {
    options.into_iter().unzip()
}

/// A switch row bound to a bool preference. `setting_id` is the manifest
/// id; the pref's default drives the modified mark.
pub fn switch_row(
    prefs: &Prefs,
    setting_id: &'static str,
    label: impl Into<SharedString>,
    pref_key: &'static str,
    cx: &App,
) -> Row {
    let checked = prefs.bool(pref_key, cx);
    let write = prefs.clone();
    switch_row_with(prefs, setting_id, label, checked, move |value, _, cx| {
        write.set_bool(pref_key, value, cx);
    })
}

/// A switch row for a preference stored inverted (`hideNicknames` shows as
/// "Nicknames": checked = not hidden).
pub fn switch_row_inverted(
    prefs: &Prefs,
    setting_id: &'static str,
    label: impl Into<SharedString>,
    pref_key: &'static str,
    cx: &App,
) -> Row {
    let checked = !prefs.bool(pref_key, cx);
    let write = prefs.clone();
    let reset = prefs.clone();
    switch_row_with(prefs, setting_id, label, checked, move |value, _, cx| {
        write.set_bool(pref_key, !value, cx);
    })
    .on_reset(move |_, cx| reset.reset(pref_key, cx))
}

/// A switch row with its own value and callback.
pub fn switch_row_with(
    prefs: &Prefs,
    setting_id: &'static str,
    label: impl Into<SharedString>,
    checked: bool,
    on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Row {
    Row::new(prefs, Some(setting_id), label)
        .control(Switch::new(control_id(setting_id), checked).on_change(on_change))
}

/// A select row (`Select`) over `options` as (value, label); `current` is
/// the selected value. `on_change` gets the picked value.
pub fn select_row(
    prefs: &Prefs,
    setting_id: &'static str,
    label: impl Into<SharedString>,
    options: Vec<(String, SharedString)>,
    current: &str,
    on_change: impl Fn(&str, &mut Window, &mut App) + 'static,
) -> Row {
    let selected = options.iter().position(|(v, _)| v == current).unwrap_or(0);
    let (values, labels) = split_options(options);
    Row::new(prefs, Some(setting_id), label).control(
        Select::new(control_id(setting_id), labels, selected, 224.).on_change(
            move |index, window, cx| {
                if let Some(value) = values.get(index) {
                    on_change(value, window, cx);
                }
            },
        ),
    )
}

/// `SegmentedPreference` row: a joined toggle group; picks one value.
pub fn segmented_row(
    prefs: &Prefs,
    setting_id: &'static str,
    label: impl Into<SharedString>,
    options: Vec<(String, SharedString)>,
    current: &str,
    on_change: impl Fn(&str, &mut Window, &mut App) + 'static,
) -> Row {
    let selected = options.iter().position(|(v, _)| v == current);
    let (values, labels) = split_options(options);
    Row::new(prefs, Some(setting_id), label)
        .fit_control()
        .control(
            ToggleGroup::new(control_id(setting_id), labels)
                .selected(selected)
                .separators()
                .wrap()
                .on_select(move |index, window, cx| {
                    if let Some(value) = values.get(index) {
                        on_change(value, window, cx);
                    }
                }),
        )
}

/// One item of [`multi_toggle_row`]: label, state and what a click sets.
pub struct ToggleItem {
    pub label: SharedString,
    pub checked: bool,
    pub on_change: BoolCallback,
}

/// A multi-select toggle group (`ProfileDecorationField`): each item is its
/// own bool. A wider control column than the default fits the items.
pub fn multi_toggle_row(
    prefs: &Prefs,
    setting_id: &'static str,
    label: impl Into<SharedString>,
    items: Vec<ToggleItem>,
) -> Row {
    let labels: Vec<SharedString> = items.iter().map(|i| i.label.clone()).collect();
    let checked: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, i)| i.checked)
        .map(|(ix, _)| ix)
        .collect();
    let states: Vec<bool> = items.iter().map(|i| i.checked).collect();
    let actions: Vec<_> = items.into_iter().map(|i| i.on_change).collect();
    Row::new(prefs, Some(setting_id), label)
        .control_width(380.)
        .fit_control()
        .control(
            ToggleGroup::new(control_id(setting_id), labels)
                .selected_many(checked)
                .separators()
                .wrap()
                .on_select(move |index, window, cx| {
                    if let (Some(action), Some(was)) = (actions.get(index), states.get(index)) {
                        action(!*was, window, cx);
                    }
                }),
        )
}

/// A number row over a field state ([`number_state`]); commit with
/// [`on_commit`] in the view. `min`/`max`/`step` as `NumberField`.
pub fn number_row(
    prefs: &Prefs,
    setting_id: Option<&'static str>,
    label: impl Into<SharedString>,
    state: &Entity<InputState>,
    min: f64,
    max: f64,
    step: f64,
) -> Row {
    let id = setting_id.unwrap_or("number");
    Row::new(prefs, setting_id, label).control(
        NumberField::new(control_id(id), state)
            .min(min)
            .max(max)
            .step(step)
            .width(144.),
    )
}

/// A row whose control is one outline `sm` button (`Configure`, `Open`...).
pub fn button_row(
    prefs: &Prefs,
    setting_id: Option<&'static str>,
    label: impl Into<SharedString>,
    button_label: impl Into<SharedString>,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Row {
    let id = setting_id.unwrap_or("button");
    Row::new(prefs, setting_id, label).control(
        Button::new((ElementId::from(id), "button"), button_label)
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .on_click(move |_, window, cx| on_click(window, cx)),
    )
}

// --------------------------------------------------------- Field state

/// A one-line field state holding `value` (create once, in the view's
/// `new`, and keep it).
pub fn text_state(
    placeholder: &str,
    value: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    vrcx_0_native_kit::input::input_state(placeholder, value, window, cx)
}

/// A number field's state holding `value`.
pub fn number_state(value: i64, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    vrcx_0_native_kit::input::input_state("", &value.to_string(), window, cx)
}

/// Calls `commit` with the field's trimmed text on Enter and on blur
/// (`NumberField`'s `onValueCommitted`, an input's `onBlur`). Keep the
/// subscription in the view.
pub fn on_commit<V: 'static>(
    state: &Entity<InputState>,
    window: &mut Window,
    cx: &mut gpui::Context<V>,
    commit: impl Fn(&mut V, String, &mut Window, &mut gpui::Context<V>) + 'static,
) -> gpui::Subscription {
    vrcx_0_native_kit::page::on_search_commit(state, true, window, cx, commit)
}

/// Calls `change` with the field's text on every edit.
pub fn on_change<V: 'static>(
    state: &Entity<InputState>,
    window: &mut Window,
    cx: &mut gpui::Context<V>,
    change: impl Fn(&mut V, String, &mut Window, &mut gpui::Context<V>) + 'static,
) -> gpui::Subscription {
    cx.subscribe_in(
        state,
        window,
        move |view, input, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                let text = input.read(cx).value().to_string();
                change(view, text, window, cx);
            }
        },
    )
}

// ------------------------------------------------- Headings and cards

/// `SettingsSectionHeading`: a title (and description) over a rule.
pub fn section_heading(
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(4.))
        .pt(px(8.))
        .pb(px(8.))
        .border_b_1()
        .border_color(p.get("stroke-subtle"))
        .child(label(title, cx))
        .children(description.map(|d| field_description(d, cx)))
        .into_any_element()
}

/// A plain muted paragraph (`text-muted-foreground text-sm`) for a card body.
pub fn description(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    field_description(text, cx).into_any_element()
}

/// `SettingsCard`: a collapsible section. `card_id` is the manifest card id
/// (its open state is remembered per id for the session).
#[derive(IntoElement)]
pub struct Card {
    card_id: &'static str,
    title: SharedString,
    description: Option<SharedString>,
    action: Option<AnyElement>,
    default_open: bool,
    gap: f32,
    children: Vec<(AnyElement, bool)>,
}

/// Starts a [`Card`]; `title` is usually `t(manifest::card(id).title_key)`.
pub fn card(card_id: &'static str, title: impl Into<SharedString>, _cx: &App) -> Card {
    Card {
        card_id,
        title: title.into(),
        description: None,
        action: None,
        default_open: true,
        gap: 0.,
        children: Vec::new(),
    }
}

impl Card {
    pub fn description(mut self, text: impl Into<SharedString>) -> Self {
        self.description = Some(text.into());
        self
    }
    /// `action`: an element at the header's right.
    pub fn action(mut self, element: impl IntoElement) -> Self {
        self.action = Some(element.into_any_element());
        self
    }
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }
    /// `bodyClassName="flex flex-col gap-N"`: the gap between children.
    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }
    /// A [`Row`]: separated from a previous row by a rule.
    pub fn row(mut self, row: Row) -> Self {
        self.children.push((row.into_any_element(), true));
        self
    }
    /// Any other child (a heading, a paragraph, a custom block).
    pub fn child(mut self, element: impl IntoElement) -> Self {
        self.children.push((element.into_any_element(), false));
        self
    }
    /// Adds `row` only when `condition` holds.
    pub fn row_if(self, condition: bool, row: impl FnOnce() -> Row) -> Self {
        if condition {
            self.row(row())
        } else {
            self
        }
    }
}

impl RenderOnce for Card {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let card = self;
        let p = theme(cx).palette().clone();
        let open = state::card_open(card.card_id, card.default_open, cx);
        let id = card.card_id;
        let default_open = card.default_open;
        let header = div()
            .id(SharedString::from(format!("{id}-header")))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(16.))
            .py(px(10.))
            .cursor_pointer()
            .hover(|s| s.bg(p.get("accent")))
            .on_click(move |_, _, cx| {
                let now = state::card_open(id, default_open, cx);
                state::set_card_open(id, !now, cx);
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .line_height(px(18.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(card.title),
                    )
                    .children(card.description.map(|d| field_description(d, cx))),
            )
            .child(icon(
                if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                16.,
                p.get("muted-foreground"),
            ));

        let mut body = div()
            .flex()
            .flex_col()
            .w_full()
            .px(px(16.))
            .py(px(10.))
            .gap(px(card.gap))
            .bg(p.get("surface-panel"))
            .border_t_1()
            .border_color(p.get("stroke-subtle"));
        let mut previous_row = false;
        for (child, is_row) in card.children {
            if is_row && previous_row {
                body = body.child(div().h(px(1.)).w_full().bg(p.get("stroke-subtle")));
            }
            previous_row = is_row;
            body = body.child(child);
        }

        div()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(radius_xl())
            .border_1()
            .border_color(p.get("stroke-subtle"))
            .bg(p.get("surface-raised"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(header)
                    .children(card.action.map(|a| div().flex_none().pr(px(16.)).child(a))),
            )
            .when(open, |c| c.child(body))
    }
}

/// `SettingsTabContent`: the tab's scrolling column (`max-w-[820px]`,
/// `gap-7`). Pass the cards.
pub fn tab_page(
    id: impl Into<ElementId>,
    children: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .w_full()
        .max_w(px(TAB_MAX_WIDTH))
        .child(TabScroll {
            id: id.into(),
            content: div()
                .flex()
                .flex_col()
                .gap(px(28.))
                .px(px(1.))
                .pt(px(4.))
                .pb(px(16.))
                .children(children)
                .into_any_element(),
        })
        .into_any_element()
}

/// The kit's vertical `ScrollArea`, with its handle shared so that a setting
/// opened from search can be scrolled to.
#[derive(IntoElement)]
struct TabScroll {
    id: ElementId,
    content: AnyElement,
}

impl RenderOnce for TabScroll {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let thumb = theme(cx).palette().get("border");
        let id = std::sync::Arc::new(self.id.clone());
        let (handle, glide) = smooth_parts(
            ElementId::NamedChild(id.clone(), "scroll".into()),
            window,
            cx,
        );
        state::set_tab_scroll(handle.clone(), cx);
        div()
            .id(self.id)
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id(ElementId::NamedChild(id.clone(), "viewport".into()))
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&handle)
                    .child(glide)
                    .child(self.content),
            )
            .child(
                div().absolute().inset_0().child(
                    Scrollbar::new(&handle)
                        .axis(ScrollbarAxis::Vertical)
                        .id(ElementId::NamedChild(id, "bar".into()))
                        .mode(ScrollbarMode::Always)
                        .viewport_from_layout()
                        .styles(|s| {
                            let t = move |t: ScrollbarThumbStyle| {
                                t.bg(thumb).width(px(7.)).inset(px(1.)).radius(px(3.5))
                            };
                            s.track(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                                .track_hover(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                                .track_active(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                                .thumb(t)
                                .thumb_hover(t)
                                .thumb_active(t)
                        }),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centres_a_row_within_the_scroll_range() {
        // A row 500 below the top of a 400-high view.
        assert_eq!(centred_offset(0., (100., 400.), (600., 40.), 1000.), -320.);
        // Near the ends the offset stays in range.
        assert_eq!(centred_offset(0., (100., 400.), (120., 40.), 1000.), 0.);
        assert_eq!(centred_offset(0., (100., 400.), (900., 40.), 300.), -300.);
    }

    #[test]
    fn a_long_button_label_is_clipped() {
        assert_eq!(clip_label("Geist", 8), "Geist");
        assert_eq!(clip_label("abcdefgh", 8), "abcdefgh");
        assert_eq!(clip_label("abcdefghi", 8), "abcdefg\u{2026}");
        assert_eq!(
            clip_label("\u{4e00}\u{4e8c}\u{4e09}", 5),
            "\u{4e00}\u{4e8c}\u{2026}"
        );
    }
}
