//! A multiple-choice combobox (`combobox.tsx` with `multiple`:
//! `ComboboxChips`, `ComboboxChip`, `ComboboxChipsInput`): the chosen
//! values as chips in a wrapping field with a text input after them that
//! filters the list. Choosing a value toggles it and keeps the list open;
//! Backspace in an empty input removes the last chip; each chip has a
//! remove button. The list drops below the field, or sits under it for
//! good with [`ChipsCombobox::inline`] (`inline open`, the friend picker).

use std::collections::HashSet;
use std::rc::Rc;

use crate::scale::px;
use gpui::{
    anchored, canvas, deferred, div, prelude::*, Anchor, AnyElement, App, Bounds, Context,
    ElementId, Entity, Focusable as _, FontWeight, KeyDownEvent, Pixels, SharedString,
    Subscription, Window,
};
use gpui_component::input::{IndentInline, Input, InputEvent, InputState, OutdentInline};
use gpui_component::Sizable as _;

use crate::components::{icon, text_sm, text_xs, Ring};
use crate::theme::{radius_lg, radius_md, radius_sm, theme};

type ChangeFn = Rc<dyn Fn(Vec<SharedString>, &mut Window, &mut App)>;
type QueryFn = Rc<dyn Fn(String, QueryReason, &mut Window, &mut App)>;
type CommitFn = Rc<dyn Fn(&mut Window, &mut App)>;
type PrefixFn = Rc<dyn Fn(&ChipItem, &mut App) -> AnyElement>;

/// Why the typed text changed (`onInputValueChange`'s `details.reason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryReason {
    /// Typing (`input-change`).
    Typed,
    /// Cleared by picking a choice (`input-clear` with `isItemPress`).
    Picked,
}

/// One choice: its value and its label (`itemToStringLabel`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChipItem {
    pub value: SharedString,
    pub label: SharedString,
}

impl ChipItem {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

/// The combobox's choices, the chosen values (in the order chosen), the
/// typed query and the list's highlight.
pub struct ChipsComboboxState {
    placeholder: SharedString,
    items: Vec<ChipItem>,
    selected: Vec<SharedString>,
    open: bool,
    highlighted: Option<usize>,
    auto_highlight: bool,
    filter: bool,
    input: Entity<InputState>,
    on_change: Option<ChangeFn>,
    on_query: Option<QueryFn>,
    on_commit: Option<CommitFn>,
    _input: Subscription,
}

impl ChipsComboboxState {
    pub fn new(
        placeholder: &str,
        items: Vec<ChipItem>,
        selected: Vec<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = crate::input::input_state(placeholder, "", window, cx);
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::Change) {
                this.open = true;
                this.highlighted =
                    (this.auto_highlight && !this.matches(cx).is_empty()).then_some(0);
                if let Some(f) = this.on_query.clone() {
                    let text = this.input.read(cx).value().to_string();
                    outside(window, cx, move |window, cx| {
                        f(text, QueryReason::Typed, window, cx)
                    });
                }
                cx.notify();
            }
        });
        let mut this = Self {
            placeholder: placeholder.to_string().into(),
            items,
            selected,
            open: false,
            highlighted: None,
            auto_highlight: false,
            filter: true,
            input,
            on_change: None,
            on_query: None,
            on_commit: None,
            _input: sub,
        };
        this.sync_placeholder(window, cx);
        this
    }
    /// Replaces the placeholder (the app's language changed).
    pub fn set_placeholder(
        &mut self,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.placeholder = text.into();
        self.sync_placeholder(window, cx);
    }
    /// `ComboboxChipsInput` shows its placeholder only while nothing is
    /// chosen.
    fn sync_placeholder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = if self.selected.is_empty() {
            self.placeholder.clone()
        } else {
            SharedString::default()
        };
        self.input
            .update(cx, |s, cx| s.set_placeholder(text, window, cx));
    }
    /// `autoHighlight`: the first match is highlighted as you type.
    pub fn auto_highlight(mut self, on: bool) -> Self {
        self.auto_highlight = on;
        self
    }
    /// `filter={null}`: the list shows the items as given (the caller
    /// filters them on [`on_query`](Self::on_query)).
    pub fn no_filter(mut self) -> Self {
        self.filter = false;
        self
    }
    pub fn selected(&self) -> &[SharedString] {
        &self.selected
    }
    /// The value changed outside (a new `value` prop).
    pub fn set_selected(
        &mut self,
        selected: Vec<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = selected;
        self.sync_placeholder(window, cx);
        cx.notify();
    }
    pub fn set_items(&mut self, items: Vec<ChipItem>) {
        self.items = items;
    }
    pub fn on_change(&mut self, f: impl Fn(Vec<SharedString>, &mut Window, &mut App) + 'static) {
        self.on_change = Some(Rc::new(f));
    }
    /// `onInputValueChange`: the typed text, after typing or after a pick
    /// cleared it.
    pub fn on_query(&mut self, f: impl Fn(String, QueryReason, &mut Window, &mut App) + 'static) {
        self.on_query = Some(Rc::new(f));
    }
    /// Enter with no choice highlighted (the input's own `onKeyDown`).
    pub fn on_commit(&mut self, f: impl Fn(&mut Window, &mut App) + 'static) {
        self.on_commit = Some(Rc::new(f));
    }
    /// The typed text, as typed.
    pub fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }
    /// Sets the typed text without raising [`on_query`](Self::on_query)
    /// (a controlled `inputValue`).
    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).value() != text {
            self.input
                .update(cx, |s, cx| s.set_value(text.to_string(), window, cx));
            cx.notify();
        }
    }
    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    fn query(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_lowercase()
    }

    /// Indices of the choices the list shows: those whose label contains
    /// the query, case-blind (all of them with [`no_filter`](Self::no_filter)).
    fn matches(&self, cx: &App) -> Vec<usize> {
        if self.filter {
            filter_items(&self.items, &self.query(cx))
        } else {
            (0..self.items.len()).collect()
        }
    }

    fn label_of(&self, value: &SharedString) -> SharedString {
        self.items
            .iter()
            .find(|i| &i.value == value)
            .map(|i| i.label.clone())
            .unwrap_or_else(|| value.clone())
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_placeholder(window, cx);
        // Deferred, as `on_query`: this state is mid-update here, and the
        // owner may update it back (new items for the new scope).
        if let Some(f) = self.on_change.clone() {
            let selected = self.selected.clone();
            outside(window, cx, move |window, cx| f(selected, window, cx));
        }
        cx.notify();
    }

    /// Toggles choice `item` and clears the query (Base UI clears the
    /// input after a pick in multiple mode).
    fn toggle(&mut self, item: usize, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.items[item].value.clone();
        if let Some(pos) = self.selected.iter().position(|v| *v == value) {
            self.selected.remove(pos);
        } else {
            self.selected.push(value);
        }
        let had_text = !self.input.read(cx).value().is_empty();
        self.input.update(cx, |s, cx| s.set_value("", window, cx));
        self.changed(window, cx);
        if had_text {
            if let Some(f) = self.on_query.clone() {
                outside(window, cx, move |window, cx| {
                    f(String::new(), QueryReason::Picked, window, cx)
                });
            }
        }
    }

    fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.open = open;
        // Enter must not pick a row of a list that is no longer shown.
        if !open {
            self.highlighted = None;
        }
        cx.notify();
    }

    fn remove(&mut self, value: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.selected.retain(|v| v != value);
        self.changed(window, cx);
    }

    fn step(&mut self, down: bool, cx: &App) {
        let n = self.matches(cx).len();
        if n == 0 {
            return;
        }
        self.highlighted = Some(match (self.highlighted, down) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        });
    }
}

/// Draws a [`ChipsComboboxState`].
#[derive(IntoElement)]
pub struct ChipsCombobox {
    id: ElementId,
    state: Entity<ChipsComboboxState>,
    inline: bool,
    disabled: bool,
    show_remove: bool,
    max_chips_height: Option<f32>,
    list_height: f32,
    empty: SharedString,
    remove_label: SharedString,
    leading: Option<AnyElement>,
    trailing: Option<AnyElement>,
    addon: Option<AnyElement>,
    footer: Option<AnyElement>,
    prefix: Option<PrefixFn>,
    roomy: bool,
    chip_width: f32,
    width: Option<f32>,
}

impl ChipsCombobox {
    pub fn new(id: impl Into<ElementId>, state: &Entity<ChipsComboboxState>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            inline: false,
            disabled: false,
            show_remove: true,
            max_chips_height: None,
            list_height: 252.,
            empty: "No results.".into(),
            remove_label: "Remove".into(),
            leading: None,
            trailing: None,
            addon: None,
            footer: None,
            prefix: None,
            roomy: false,
            chip_width: 144.,
            width: None,
        }
    }
    /// Before the chips (a search icon or spinner).
    pub fn leading(mut self, element: impl IntoElement) -> Self {
        self.leading = Some(element.into_any_element());
        self
    }
    /// After the input, pushed right (`ml-auto`, a clear button).
    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing = Some(element.into_any_element());
        self
    }
    /// An `InputGroupAddon align="inline-end"` beside the chips, outside
    /// their wrap.
    pub fn addon(mut self, element: impl IntoElement) -> Self {
        self.addon = Some(element.into_any_element());
        self
    }
    /// Under the list, inside the popup.
    pub fn footer(mut self, element: impl IntoElement) -> Self {
        self.footer = Some(element.into_any_element());
        self
    }
    /// Drawn before each choice's label (an avatar); the rows get
    /// `gap-2.5 py-2 pl-2`.
    pub fn item_prefix(mut self, f: impl Fn(&ChipItem, &mut App) -> AnyElement + 'static) -> Self {
        self.prefix = Some(Rc::new(f));
        self.roomy = true;
        self
    }
    /// The chip label's `max-w-*` (144).
    pub fn chip_width(mut self, width: f32) -> Self {
        self.chip_width = width;
        self
    }
    /// A fixed width instead of the parent's.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// `inline open`: the list always shows, below the field.
    pub fn inline(mut self) -> Self {
        self.inline = true;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// `showRemove` on the chips.
    pub fn show_remove(mut self, show: bool) -> Self {
        self.show_remove = show;
        self
    }
    /// `max-h-*` on the chips, which then scroll.
    pub fn max_chips_height(mut self, height: f32) -> Self {
        self.max_chips_height = Some(height);
        self
    }
    /// The list's height limit.
    pub fn list_height(mut self, height: f32) -> Self {
        self.list_height = height;
        self
    }
    pub fn empty_text(mut self, text: impl Into<SharedString>) -> Self {
        self.empty = text.into();
        self
    }
    /// `removeLabel`, before each chip's name in its remove button's tooltip.
    pub fn remove_label(mut self, label: impl Into<SharedString>) -> Self {
        self.remove_label = label.into();
        self
    }
}

impl RenderOnce for ChipsCombobox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let p = t.palette().clone();
        let dp = if self.inline {
            p.clone()
        } else {
            t.dark_palette().clone()
        };
        let dark = t.is_dark();
        // The list is as wide as the field (`w-(--anchor-width)`), no taller
        // than the room the window leaves (`max-h-(--available-height)`),
        // and opens upward when there is more room above.
        let field = window.use_keyed_state((self.id.clone(), "field"), cx, |_, _| {
            Bounds::<Pixels>::default()
        });
        let field_bounds = *field.read(cx);
        let field_width = crate::scale::css(field_bounds.size.width);
        let viewport = crate::scale::css(window.viewport_size().height);
        let mut prefixes: Vec<Option<AnyElement>> = match &self.prefix {
            Some(f) => {
                let items = self.state.read(cx).items.clone();
                items.iter().map(|i| Some(f(i, cx))).collect()
            }
            None => Vec::new(),
        };
        let (chips_scroll, chips_glide) =
            crate::smooth_scroll::smooth_parts((self.id.clone(), "chips-scroll"), window, cx);
        let (list_scroll, list_glide) =
            crate::smooth_scroll::smooth_parts((self.id.clone(), "list-scroll"), window, cx);
        let s = self.state.read(cx);
        let input = s.input.clone();
        let focus = input.read(cx).focus_handle(cx);
        let focused = focus.is_focused(window);
        let open = (self.inline || s.open) && !self.disabled;
        let matches = s.matches(cx);
        let chosen: HashSet<SharedString> = s.selected.iter().cloned().collect();
        let highlighted = s.highlighted;
        let has_chips = !s.selected.is_empty();
        let chip_width = self.chip_width;
        let row_h = if self.roomy { 36. } else { 28. };

        // `ComboboxChip`: `bg-muted h-[21px] rounded-sm px-1.5 text-xs
        // font-medium`, the remove button (`icon-xs ghost`, at half
        // opacity until hovered) taking the right padding.
        let chips: Vec<AnyElement> = s
            .selected
            .iter()
            .enumerate()
            .map(|(i, value)| {
                let label = s.label_of(value);
                let remove = (self.show_remove && !self.disabled).then(|| {
                    let state = self.state.clone();
                    let value = value.clone();
                    let fg = p.get("foreground");
                    div()
                        .id(("chip-remove", i))
                        .flex_none()
                        .flex()
                        .size(px(21.))
                        .items_center()
                        .justify_center()
                        .rounded(radius_md())
                        .opacity(0.5)
                        .cursor_pointer()
                        .hover(|s| s.opacity(1.))
                        .tooltip(crate::components::title_tip(format!(
                            "{} {label}",
                            self.remove_label
                        )))
                        .on_click(move |_, window, cx| {
                            state.update(cx, |s, cx| s.remove(&value, window, cx));
                        })
                        .child(icon("x", 12., fg))
                });
                text_xs(div())
                    .flex()
                    .flex_none()
                    .h(px(21.))
                    .items_center()
                    // `gap-1` less the button's `-ml-1` (a negative margin
                    // throws off Taffy's wrap measurement).
                    .pl(px(6.))
                    .when(remove.is_none(), |el| el.pr(px(6.)))
                    .rounded(radius_sm())
                    .bg(p.get("muted"))
                    .text_color(p.get("foreground"))
                    .font_weight(FontWeight::MEDIUM)
                    .whitespace_nowrap()
                    .child(div().max_w(px(chip_width)).truncate().child(label))
                    .children(remove)
                    .into_any_element()
            })
            .collect();

        // `ComboboxChipsInput`: `min-w-16 flex-1`, no frame of its own.
        let field_input = div()
            .flex_grow_1()
            .flex_basis(px(64.))
            .min_w(px(64.))
            .overflow_hidden()
            .child(
                Input::new(&input)
                    .appearance(false)
                    .with_size(gpui_component::Size::XSmall)
                    .disabled(self.disabled)
                    .text_size(px(14.)),
            );

        // `ComboboxChips`: `min-h-8 flex-wrap gap-1 rounded-lg border
        // px-2.5 py-1` (`px-1` once it holds chips), dark `bg-input/30`,
        // the field's ring while its input has focus.
        let border = if focused {
            p.get("ring")
        } else {
            p.get("input")
        };
        let chips_box = text_sm(div())
            .id((self.id.clone(), "chips"))
            .relative()
            .flex()
            .flex_1()
            .min_w(px(0.))
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .min_h(px(30.))
            .px(px(if has_chips && self.leading.is_none() {
                3.
            } else {
                9.
            }))
            .py(px(3.))
            .when_some(self.max_chips_height, |el, h| {
                el.max_h(px(h))
                    .overflow_y_scroll()
                    .track_scroll(&chips_scroll)
                    .child(chips_glide)
            })
            .children(
                self.leading
                    .map(|l| div().flex_none().flex().items_center().child(l)),
            )
            .children(chips)
            .child(field_input)
            .children(
                self.trailing
                    .map(|t| div().ml_auto().flex_none().flex().items_center().child(t)),
            )
            .on_click({
                let state = self.state.clone();
                move |_, window, cx| {
                    window.focus(&focus, cx);
                    state.update(cx, |s, cx| s.set_open(true, cx));
                }
            });
        let measure = canvas(
            move |bounds, _, cx| {
                if *field.read(cx) != bounds {
                    field.update(cx, |v, cx| {
                        *v = bounds;
                        cx.notify();
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let frame = div()
            .relative()
            .flex()
            .items_center()
            .map(|el| match self.width {
                Some(w) => el.w(px(w)),
                None => el.w_full(),
            })
            .rounded(radius_lg())
            .border_1()
            .border_color(border)
            .when(dark, |el| el.bg(p.alpha("input", 30.)))
            .when(self.disabled, |el| el.opacity(0.5))
            .child(measure)
            .child(chips_box)
            .children(self.addon.map(|a| {
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .pr(px(6.))
                    .child(a)
            }))
            .when(focused, |el| {
                el.child(Ring::standard(&p).outline_around(radius_lg()))
            });

        let list = open.then(|| {
            let rows: Vec<AnyElement> = matches
                .iter()
                .enumerate()
                .map(|(pos, &item)| {
                    let hover = self.state.clone();
                    let click = self.state.clone();
                    let fg = dp.get("popover-foreground");
                    let choice = s.items[item].clone();
                    let prefix = prefixes.get_mut(item).and_then(Option::take);
                    text_sm(div())
                        .id(("chips-item", item))
                        .relative()
                        .flex()
                        .items_center()
                        .w_full()
                        .when_else(
                            self.roomy,
                            |el| el.gap(px(10.)).pl(px(8.)).py(px(8.)),
                            |el| el.pl(px(6.)).py(px(4.)),
                        )
                        .pr(px(32.))
                        .rounded(radius_md())
                        .text_color(fg)
                        .cursor_pointer()
                        .when(highlighted == Some(pos), |el| {
                            el.bg(dp.alpha("foreground", 10.))
                        })
                        .children(prefix)
                        .child(div().truncate().child(choice.label.clone()))
                        .when(chosen.contains(&choice.value), |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .right(px(8.))
                                    .top_0()
                                    .bottom_0()
                                    .flex()
                                    .items_center()
                                    .child(icon("check", 16., fg)),
                            )
                        })
                        .on_hover(move |hovered, _, cx| {
                            if *hovered {
                                hover.update(cx, |s, cx| {
                                    s.highlighted = Some(pos);
                                    cx.notify();
                                });
                            }
                        })
                        .on_click(move |_, window, cx| {
                            click.update(cx, |s, cx| s.toggle(item, window, cx));
                        })
                        .into_any_element()
                })
                .collect();
            let empty = rows.is_empty().then(|| {
                text_sm(div())
                    .py(px(8.))
                    .flex()
                    .justify_center()
                    .text_color(dp.get("muted-foreground"))
                    .child(self.empty.clone())
            });
            let (up, max_h) = if self.inline {
                (false, self.list_height)
            } else {
                // Rows are 28px (`py-1` around a 20px line) in `p-1`.
                let want = (matches.len().max(1) as f32 * row_h + 8.).min(self.list_height);
                place_list(
                    crate::scale::css(field_bounds.top()),
                    crate::scale::css(field_bounds.bottom()),
                    viewport,
                    want,
                    self.list_height,
                )
            };
            let list = div()
                .id((self.id.clone(), "list"))
                .flex()
                .flex_col()
                .w_full()
                .max_h(px(max_h))
                .overflow_y_scroll()
                .track_scroll(&list_scroll)
                .child(list_glide)
                .p(px(if empty.is_some() { 0. } else { 4. }))
                .children(rows)
                .children(empty);
            let footer = self.footer;
            if self.inline {
                list.into_any_element()
            } else {
                let close = self.state.clone();
                div()
                    .absolute()
                    .when_else(up, |el| el.bottom_full(), |el| el.top_full())
                    .left_0()
                    .right_0()
                    .child(
                        deferred(
                            anchored()
                                .anchor(if up {
                                    Anchor::BottomLeft
                                } else {
                                    Anchor::TopLeft
                                })
                                .child(
                                    div()
                                        .id("chips-popup")
                                        .occlude()
                                        .when_else(up, |el| el.mb(px(6.)), |el| el.mt(px(6.)))
                                        .w(px(field_width))
                                        .rounded(radius_lg())
                                        .bg(dp.get("popover"))
                                        .text_color(dp.get("popover-foreground"))
                                        .shadow(crate::overlay::ring_shadow_md(&dp, true))
                                        .on_mouse_down_out(move |_, _, cx| {
                                            close.update(cx, |s, cx| s.set_open(false, cx))
                                        })
                                        .child(list)
                                        .children(footer),
                                ),
                        )
                        .with_priority(1),
                    )
                    .into_any_element()
            }
        });

        let keys = self.state.clone();
        let (tab, back_tab) = (self.state.clone(), self.state.clone());
        div()
            .id(self.id)
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .when(self.inline, |el| el.gap(px(8.)))
            // Tabbing away closes the list. Tab is a key binding, so no key
            // listener hears it; the input's action passes here first.
            .capture_action(move |_: &IndentInline, _, cx| {
                tab.update(cx, |s, cx| s.set_open(false, cx));
            })
            .capture_action(move |_: &OutdentInline, _, cx| {
                back_tab.update(cx, |s, cx| s.set_open(false, cx));
            })
            .capture_key_down(move |ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "down" | "up" => {
                        let down = ev.keystroke.key == "down";
                        keys.update(cx, |s, cx| {
                            s.step(down, cx);
                            s.set_open(true, cx);
                        });
                    }
                    "enter" => {
                        let item = {
                            let s = keys.read(cx);
                            s.highlighted.and_then(|h| s.matches(cx).get(h).copied())
                        };
                        match item {
                            Some(item) => keys.update(cx, |s, cx| s.toggle(item, window, cx)),
                            None => match keys.read(cx).on_commit.clone() {
                                Some(f) => {
                                    keys.update(cx, |s, cx| s.set_open(false, cx));
                                    f(window, cx);
                                }
                                None => return,
                            },
                        }
                    }
                    "backspace" => {
                        let last = {
                            let s = keys.read(cx);
                            (s.query(cx).is_empty() && s.input.read(cx).value().is_empty())
                                .then(|| s.selected.last().cloned())
                                .flatten()
                        };
                        match last {
                            Some(value) => keys.update(cx, |s, cx| s.remove(&value, window, cx)),
                            None => return,
                        }
                    }
                    "escape" if keys.read(cx).open => {
                        keys.update(cx, |s, cx| s.set_open(false, cx));
                    }
                    _ => return,
                }
                cx.stop_propagation();
            })
            .child(frame)
            .children(list)
    }
}

/// Indices of `items` whose label contains `query` (already lowercased and
/// trimmed), case-blind; all of them for an empty query.
pub fn filter_items(items: &[ChipItem], query: &str) -> Vec<usize> {
    (0..items.len())
        .filter(|&i| query.is_empty() || items[i].label.to_lowercase().contains(query))
        .collect()
}

/// Margin kept between the list and the window's edge.
const EDGE: f32 = 8.;

/// Whether the list opens upward, and its height limit: below the field
/// unless it needs `want` and there is more room above.
pub fn place_list(top: f32, bottom: f32, viewport: f32, want: f32, limit: f32) -> (bool, f32) {
    let below = viewport - bottom - 6. - EDGE;
    let above = top - 6. - EDGE;
    let up = below < want && above > below;
    (up, limit.min(if up { above } else { below }).max(0.))
}

/// Runs `f` once the current update is over, with no entity borrowed:
/// the owner's callbacks may update this state back (`defer_in` would
/// still hold it).
fn outside(window: &Window, cx: &mut App, f: impl FnOnce(&mut Window, &mut App) + 'static) {
    let handle = window.window_handle();
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, window, cx| f(window, cx));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_flips_up_only_when_there_is_more_room() {
        // Plenty below.
        assert_eq!(place_list(100., 132., 900., 200., 252.), (false, 252.));
        // Cramped below, roomy above: up, capped by the room above.
        assert_eq!(place_list(700., 732., 800., 200., 252.), (true, 252.));
        assert_eq!(place_list(150., 182., 230., 200., 252.), (true, 136.));
        // Cramped both ways, more below: down, shrunk.
        assert_eq!(place_list(50., 82., 200., 200., 252.), (false, 104.));
    }

    #[test]
    fn filters_by_label_case_blind() {
        let items = vec![
            ChipItem::new("eng", "English"),
            ChipItem::new("deu", "German"),
            ChipItem::new("jpn", "Japanese"),
        ];
        assert_eq!(filter_items(&items, ""), vec![0, 1, 2]);
        assert_eq!(filter_items(&items, "ge"), vec![1]);
        assert_eq!(filter_items(&items, "an"), vec![1, 2]);
        assert!(filter_items(&items, "xyz").is_empty());
    }
}
