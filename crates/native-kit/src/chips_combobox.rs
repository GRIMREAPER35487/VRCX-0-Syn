//! A multiple-choice combobox (`combobox.tsx` with `multiple`:
//! `ComboboxChips`, `ComboboxChip`, `ComboboxChipsInput`): the chosen
//! values as chips in a wrapping field with a text input after them that
//! filters the list. Choosing a value toggles it and keeps the list open;
//! Backspace in an empty input removes the last chip; each chip has a
//! remove button. The list drops below the field, or sits under it for
//! good with [`ChipsCombobox::inline`] (`inline open`, the friend picker).

use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    anchored, canvas, deferred, div, prelude::*, px, Anchor, AnyElement, App, Bounds, Context,
    ElementId, Entity, Focusable as _, FontWeight, KeyDownEvent, Pixels, SharedString,
    Subscription, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::Sizable as _;

use crate::components::{icon, text_sm, text_xs, Ring};
use crate::theme::{radius_lg, radius_md, radius_sm, theme};

type ChangeFn = Rc<dyn Fn(Vec<SharedString>, &mut Window, &mut App)>;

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
    input: Entity<InputState>,
    on_change: Option<ChangeFn>,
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
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.open = true;
                this.highlighted =
                    (this.auto_highlight && !this.matches(cx).is_empty()).then_some(0);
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
            input,
            on_change: None,
            _input: sub,
        };
        this.sync_placeholder(window, cx);
        this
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

    fn query(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_lowercase()
    }

    /// Indices of the choices the list shows: those whose label contains
    /// the query, case-blind.
    fn matches(&self, cx: &App) -> Vec<usize> {
        filter_items(&self.items, &self.query(cx))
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
        if let Some(f) = self.on_change.clone() {
            f(self.selected.clone(), window, cx);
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
        self.input.update(cx, |s, cx| s.set_value("", window, cx));
        self.changed(window, cx);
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
        }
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
        let field_width = f32::from(field_bounds.size.width);
        let viewport = f32::from(window.viewport_size().height);
        let s = self.state.read(cx);
        let input = s.input.clone();
        let focus = input.read(cx).focus_handle(cx);
        let focused = focus.is_focused(window);
        let open = (self.inline || s.open) && !self.disabled;
        let matches = s.matches(cx);
        let chosen: HashSet<SharedString> = s.selected.iter().cloned().collect();
        let highlighted = s.highlighted;
        let has_chips = !s.selected.is_empty();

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
                    .child(div().max_w(px(144.)).truncate().child(label))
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
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .w_full()
            .min_h(px(32.))
            .px(px(if has_chips { 4. } else { 10. }))
            .py(px(4.))
            .rounded(radius_lg())
            .border_1()
            .border_color(border)
            .when(dark, |el| el.bg(p.alpha("input", 30.)))
            .when(self.disabled, |el| el.opacity(0.5))
            .when_some(self.max_chips_height, |el, h| {
                el.max_h(px(h)).overflow_y_scroll()
            })
            .children(chips)
            .child(field_input)
            .on_click({
                let focus = focus.clone();
                let state = self.state.clone();
                move |_, window, cx| {
                    window.focus(&focus, cx);
                    state.update(cx, |s, cx| {
                        s.open = true;
                        cx.notify();
                    });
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
            .w_full()
            .child(measure)
            .child(chips_box)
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
                    let choice = &s.items[item];
                    text_sm(div())
                        .id(("chips-item", item))
                        .relative()
                        .flex()
                        .items_center()
                        .w_full()
                        .pl(px(6.))
                        .pr(px(32.))
                        .py(px(4.))
                        .rounded(radius_md())
                        .text_color(fg)
                        .cursor_pointer()
                        .when(highlighted == Some(pos), |el| {
                            el.bg(dp.alpha("foreground", 10.))
                        })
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
                let want = (matches.len().max(1) as f32 * 28. + 8.).min(self.list_height);
                place_list(
                    f32::from(field_bounds.top()),
                    f32::from(field_bounds.bottom()),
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
                .p(px(if empty.is_some() { 0. } else { 4. }))
                .children(rows)
                .children(empty);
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
                                            close.update(cx, |s, cx| {
                                                s.open = false;
                                                cx.notify();
                                            })
                                        })
                                        .child(list),
                                ),
                        )
                        .with_priority(1),
                    )
                    .into_any_element()
            }
        });

        let keys = self.state.clone();
        div()
            .id(self.id)
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .when(self.inline, |el| el.gap(px(8.)))
            .capture_key_down(move |ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "down" | "up" => {
                        let down = ev.keystroke.key == "down";
                        keys.update(cx, |s, cx| {
                            s.open = true;
                            s.step(down, cx);
                            cx.notify();
                        });
                    }
                    "enter" => {
                        let item = {
                            let s = keys.read(cx);
                            s.highlighted.and_then(|h| s.matches(cx).get(h).copied())
                        };
                        match item {
                            Some(item) => keys.update(cx, |s, cx| s.toggle(item, window, cx)),
                            None => return,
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
                        keys.update(cx, |s, cx| {
                            s.open = false;
                            cx.notify();
                        });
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
