//! Shared pieces of the Chatbox page: the shadcn `Card` at `size="sm"`,
//! `SettingsCard`, a text field kept in step with its stored value
//! (`useSyncedDraft`), and a compact multi-line field.

use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Div, Entity, Focusable, FontWeight, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState, Textarea, TextareaState};
use vrcx_0_native_kit::components::{icon, Ring};
use vrcx_0_native_kit::input::{input_state, TEXT_ENTRY_CONTEXT};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_xl, text, theme};

use super::model::char_count;

/// `Card size="sm"`: `rounded-xl py-3 gap-3 ring-1 ring-foreground/10
/// bg-card text-sm`. Add [`card_title`] and [`card_content`] rows.
pub fn card_sm(cx: &App) -> Div {
    let p = theme(cx).palette();
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(12.))
        .py(px(12.))
        .overflow_hidden()
        .rounded(radius_xl())
        .border_1()
        .border_color(p.get("foreground/10"))
        .bg(p.get("card"))
        .text_color(p.get("card-foreground"))
        .text_size(px(text::SM))
        .line_height(px(text::SM_LINE))
}

/// `CardHeader` with a `CardTitle` (`font-heading text-sm leading-snug
/// font-medium`), `px-3`.
pub fn card_title(title: impl Into<SharedString>) -> Div {
    div().flex().flex_col().px(px(12.)).child(
        div()
            .text_size(px(text::SM))
            .line_height(px(19.))
            .font_weight(FontWeight::MEDIUM)
            .child(title.into()),
    )
}

/// `CardContent`: `px-3`.
pub fn card_content() -> Div {
    div().flex().flex_col().px(px(12.))
}

/// What `SettingsCard` takes besides its body.
#[allow(clippy::type_complexity)]
pub struct SettingsCardSpec {
    pub id: &'static str,
    pub open: bool,
    pub title: SharedString,
    pub description: SharedString,
    pub action: Option<AnyElement>,
    /// Called with the new open state when the header is clicked.
    pub on_toggle: Rc<dyn Fn(bool, &mut Window, &mut App)>,
}

/// `SettingsCard`: a collapsible card with a title, a description, an
/// action at the header's right and a `bg-surface-panel` body
/// (`bodyClassName="flex flex-col gap-3 py-3"`).
pub fn settings_card(spec: SettingsCardSpec, body: impl IntoElement, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let open = spec.open;
    let on_toggle = spec.on_toggle;
    let header = div()
        .id(SharedString::from(format!("{}-header", spec.id)))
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
        .on_click(move |_, window, cx| on_toggle(!open, window, cx))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(text::SM))
                        .line_height(px(19.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(spec.title),
                )
                .child(
                    div()
                        .text_size(px(text::SM))
                        .line_height(px(text::SM_LINE))
                        .text_color(p.get("muted-foreground"))
                        .child(spec.description),
                ),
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
                .children(spec.action.map(|a| div().flex_none().pr(px(16.)).child(a))),
        )
        .when(open, |card| {
            card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .w_full()
                    .px(px(16.))
                    .py(px(12.))
                    .bg(p.get("surface-panel"))
                    .border_t_1()
                    .border_color(p.get("stroke-subtle"))
                    .child(body),
            )
        })
        .into_any_element()
}

/// A one-line field that follows a stored value (`useSyncedDraft`): its
/// text is replaced whenever the stored value changes, and kept while it
/// does not.
pub struct Synced {
    pub input: Entity<InputState>,
    source: String,
}

impl Synced {
    pub fn new(placeholder: &str, value: &str, window: &mut Window, cx: &mut App) -> Self {
        Self {
            input: input_state(placeholder, value, window, cx),
            source: value.to_string(),
        }
    }

    /// Call every render with the stored value.
    pub fn sync(&mut self, value: &str, window: &mut Window, cx: &mut App) {
        if self.source != value {
            self.source = value.to_string();
            let value = value.to_string();
            self.input
                .update(cx, |input, cx| input.set_value(value, window, cx));
        }
    }

    /// Puts `value` in the field now (the committed form of the draft).
    pub fn set(&self, value: &str, window: &mut Window, cx: &mut App) {
        let value = value.to_string();
        self.input
            .update(cx, |input, cx| input.set_value(value, window, cx));
    }

    pub fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }
}

/// `maxLength` on a one-line field: text over `max` characters is cut back
/// on every edit. Keep the subscription.
pub fn limit_input<V: 'static>(
    input: &Entity<InputState>,
    max: usize,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Subscription {
    cx.subscribe_in(
        input,
        window,
        move |_, input, event: &InputEvent, window, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let value = input.read(cx).value().to_string();
            if char_count(&value) > max {
                let cut: String = value.chars().take(max).collect();
                input.update(cx, |input, cx| input.set_value(cut, window, cx));
            }
        },
    )
}

/// `maxLength` on a multi-line field, the caret kept at the end.
pub fn limit_area<V: 'static>(
    area: &Entity<TextareaState>,
    max: impl Fn(&V) -> Option<usize> + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Subscription {
    cx.subscribe_in(
        area,
        window,
        move |view, area, event: &InputEvent, window, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let Some(max) = max(view) else {
                return;
            };
            let value = area.read(cx).value().to_string();
            if char_count(&value) > max {
                let cut: String = value.chars().take(max).collect();
                let end = cut.len();
                area.update(cx, |area, cx| {
                    area.set_value(cut, window, cx);
                    area.set_selected_range(end..end, cx);
                });
            }
        },
    )
}

/// `Textarea` at `min-h-*` (the kit's `text_area` is `min-h-16`): the
/// field's fill, border and focus ring; `mono` is `font-mono`.
pub fn compact_area(
    state: &Entity<TextareaState>,
    min_height: f32,
    mono: bool,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    let t = theme(cx);
    let p = t.palette().clone();
    let fill = if t.is_dark() {
        p.get("input/30")
    } else {
        gpui::transparent_black()
    };
    let area = Textarea::new(state)
        .w_full()
        .min_h(px(min_height))
        .bg(fill)
        .border_color(if focused {
            p.get("ring")
        } else {
            p.get("input")
        });
    div()
        .relative()
        .w_full()
        .key_context(TEXT_ENTRY_CONTEXT)
        .when(focused, |el| {
            el.child(Ring::standard(&p).outline_around(radius_lg()))
        })
        .when(mono, |el| el.font_family("Consolas"))
        .child(area)
}
