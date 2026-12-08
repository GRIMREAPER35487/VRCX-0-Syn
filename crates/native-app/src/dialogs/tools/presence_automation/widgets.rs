//! The shared layout of the rule dialogs (`AutomationRuleLayout.tsx`) and
//! the action fields (`PresenceRuleActionFields.tsx`): drawn from plain
//! values, with the handlers they call.

use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, ElementId, Entity, FontWeight, SharedString, Window};
use gpui_component::input::InputState;
use vrcx_0_native_kit::components::SelectTrigger;
use vrcx_0_native_kit::components::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Switch,
};
use vrcx_0_native_kit::forms::{field_description, label};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::layout::{Empty, ScrollArea};
use vrcx_0_native_kit::overlay::{hint_tooltip, Select};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use super::model::{update_array_value, Choice, I18N_ROOT, STATUS_OPTIONS};

pub type Handler = Rc<dyn Fn(&mut Window, &mut App)>;
pub type Changed<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;

/// `CHECKLIST_FILTER_THRESHOLD`.
const CHECKLIST_FILTER_THRESHOLD: usize = 12;

/// `bg-card/40 rounded-lg border`.
pub fn card(cx: &App) -> gpui::Div {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_col()
        .rounded(radius_lg())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.alpha("card", 40.))
}

fn muted(cx: &App) -> gpui::Hsla {
    theme(cx).palette().get("muted-foreground")
}

/// `RuleSummaryBadge`: nothing for an empty label.
fn summary_badge(label: &str) -> Option<AnyElement> {
    if label.is_empty() {
        return None;
    }
    Some(
        div()
            .max_w_full()
            .overflow_hidden()
            .child(Badge::new(label.to_string()).variant(BadgeVariant::Secondary))
            .into_any_element(),
    )
}

/// What `RuleList` shows besides its rows.
pub struct ListProps {
    pub id: &'static str,
    pub title: SharedString,
    pub description: SharedString,
    pub add_label: SharedString,
    pub disabled: bool,
    pub empty_title: SharedString,
    pub empty_description: SharedString,
    /// `lg:max-h-[calc(88vh-15rem)]`.
    pub max_height: f32,
}

fn add_button(id: SharedString, props: &ListProps, on_add: &Handler) -> Button {
    let on_add = on_add.clone();
    Button::new(id, props.add_label.clone())
        .icon("plus")
        .size(ButtonSize::Sm)
        .disabled(props.disabled)
        .on_click(move |_, window, cx| on_add(window, cx))
}

/// `RuleList`.
pub fn rule_list(
    props: ListProps,
    on_add: Handler,
    items: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let empty = items.is_empty();
    let header = div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(12.))
        .px(px(12.))
        .py(px(10.))
        .border_b_1()
        .border_color(p.get("border"))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .truncate()
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .child(props.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(text::XS))
                        .line_height(px(16.))
                        .text_color(muted(cx))
                        .child(props.description.clone()),
                ),
        )
        .child(div().flex_none().child(add_button(
            SharedString::from(format!("{}-add", props.id)),
            &props,
            &on_add,
        )));
    let body: AnyElement = if empty {
        Empty::new(props.empty_title.clone())
            .description(props.empty_description.clone())
            .bordered()
            .h(px(192.))
            .child(add_button(
                SharedString::from(format!("{}-add-empty", props.id)),
                &props,
                &on_add,
            ))
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(items)
            .into_any_element()
    };
    card(cx)
        .min_h_0()
        .child(header)
        .child(
            ScrollArea::new(SharedString::from(format!("{}-scroll", props.id)))
                .min_h(px(224.))
                .max_h(px(props.max_height.max(224.)))
                .child(div().p(px(8.)).child(body)),
        )
        .into_any_element()
}

/// What `RuleListItem` shows.
pub struct ItemProps {
    pub id: SharedString,
    pub selected: bool,
    pub title: String,
    pub description: String,
    pub badges: Vec<String>,
    pub enabled: bool,
    pub disabled: bool,
    pub remove_label: SharedString,
}

/// `RuleListItem`.
pub fn rule_item(
    props: ItemProps,
    on_select: Handler,
    on_enabled: Changed<bool>,
    on_remove: Handler,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let id = props.id.clone();
    let hover = p.alpha("accent", 25.);
    let body = div()
        .id(SharedString::from(format!("{id}-select")))
        .min_w_0()
        .flex_1()
        .cursor_pointer()
        .child(
            div()
                .truncate()
                .text_size(px(text::SM))
                .font_weight(FontWeight::MEDIUM)
                .child(props.title.clone()),
        )
        .when(!props.description.is_empty(), |el| {
            el.child(
                div()
                    .mt(px(2.))
                    .text_size(px(text::XS))
                    .line_height(px(16.))
                    .text_color(muted(cx))
                    .child(props.description.clone()),
            )
        })
        .child(
            div()
                .mt(px(6.))
                .flex()
                .flex_wrap()
                .min_w_0()
                .gap(px(4.))
                .children(props.badges.iter().filter_map(|b| summary_badge(b))),
        )
        .on_click(move |_, window, cx| on_select(window, cx));
    let remove = hint_tooltip(
        SharedString::from(format!("{id}-remove-tip")),
        Button::new(SharedString::from(format!("{id}-remove")), "")
            .icon("trash-2")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconXs)
            .disabled(props.disabled)
            .on_click(move |_, window, cx| on_remove(window, cx)),
        props.remove_label.clone(),
    );
    div()
        .flex()
        .items_start()
        .gap(px(8.))
        .p(px(8.))
        .rounded(radius_md())
        .border_1()
        .when(props.selected, |el| {
            el.border_color(p.alpha("primary", 50.))
                .bg(p.alpha("accent", 40.))
        })
        .when(!props.selected, |el| {
            el.border_color(p.get("border"))
                .bg(p.alpha("background", 40.))
                .hover(move |s| s.bg(hover))
        })
        .child(body)
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.))
                .child(
                    Switch::new(SharedString::from(format!("{id}-enabled")), props.enabled)
                        .disabled(props.disabled)
                        .on_change(move |value, window, cx| on_enabled(value, window, cx)),
                )
                .child(remove),
        )
        .into_any_element()
}

/// `RuleEditorPanel`.
pub fn editor_panel(title: String, description: String, body: AnyElement, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    card(cx)
        .min_w_0()
        .child(
            div()
                .px(px(12.))
                .py(px(10.))
                .border_b_1()
                .border_color(p.get("border"))
                .child(
                    div()
                        .truncate()
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(text::XS))
                        .line_height(px(16.))
                        .text_color(muted(cx))
                        .child(description),
                ),
        )
        .child(div().p(px(12.)).child(body))
        .into_any_element()
}

/// `AutomationSplitLayout`: the list `minmax(16rem, 20rem)` beside the
/// editor.
pub fn split_layout(list: AnyElement, editor: AnyElement) -> AnyElement {
    div()
        .flex()
        .gap(px(12.))
        .items_start()
        .child(div().flex_none().w(px(320.)).child(list))
        .child(div().flex_1().min_w_0().child(editor))
        .into_any_element()
}

/// `Field`: a label over its control.
pub fn field_block(title: impl Into<SharedString>, body: impl IntoElement, cx: &App) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(label(title, cx))
        .child(body)
}

/// `FieldDescription`.
pub fn hint(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    field_description(text, cx).into_any_element()
}

/// A `Select` of `options` (`selected` an index), or its static trigger
/// when disabled.
pub fn choice_select(
    id: &'static str,
    options: Vec<SharedString>,
    selected: usize,
    width: f32,
    disabled: bool,
    on_change: Changed<usize>,
) -> AnyElement {
    if disabled {
        let shown = options.get(selected).cloned().unwrap_or_default();
        return div()
            .opacity(0.5)
            .child(SelectTrigger::new(id, shown, width))
            .into_any_element();
    }
    Select::new(id, options, selected, width)
        .on_change(move |ix, window, cx| on_change(ix, window, cx))
        .into_any_element()
}

/// `CompactCheckList`: pills toggling `options`; a filter above 12 of them.
pub struct CheckList {
    pub id: String,
    pub values: Vec<String>,
    pub options: Vec<Choice>,
    pub disabled: bool,
    /// The filter field, shown when there are more than 12 options.
    pub filter: Option<(Entity<InputState>, String)>,
}

impl CheckList {
    pub fn filterable(options: usize) -> bool {
        options > CHECKLIST_FILTER_THRESHOLD
    }

    pub fn into_element(self, on_change: Changed<Vec<String>>, cx: &App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let filterable = Self::filterable(self.options.len());
        let query = self
            .filter
            .as_ref()
            .map(|(_, q)| q.trim().to_lowercase())
            .unwrap_or_default();
        let visible: Vec<Choice> = if filterable && !query.is_empty() {
            self.options
                .iter()
                .filter(|(_, l)| l.to_lowercase().contains(&query))
                .cloned()
                .collect()
        } else {
            self.options.clone()
        };
        let id = self.id.clone();
        let chips = visible
            .into_iter()
            .enumerate()
            .map(|(ix, (value, text_label))| {
                let selected = self.values.contains(&value);
                let (values, on_change, disabled) =
                    (self.values.clone(), on_change.clone(), self.disabled);
                let chip_id = ElementId::Name(format!("{id}-{ix}").into());
                let (fg, bg, border) = if selected {
                    (
                        p.get("primary-foreground"),
                        p.get("primary"),
                        p.get("primary"),
                    )
                } else {
                    (muted(cx), gpui::transparent_black(), p.get("input"))
                };
                let hover_fg = p.get("foreground");
                div()
                    .id(chip_id)
                    .max_w_full()
                    .truncate()
                    .rounded_full()
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .text_color(fg)
                    .px(px(10.))
                    .py(px(4.))
                    .text_size(px(text::XS))
                    .when(disabled, |el| el.opacity(0.5))
                    .when(!disabled, |el| {
                        el.cursor_pointer()
                            .when(!selected, |el| el.hover(move |s| s.text_color(hover_fg)))
                    })
                    .when(!disabled, |el| {
                        el.on_click(move |_, window, cx| {
                            on_change(update_array_value(&values, &value, !selected), window, cx)
                        })
                    })
                    .child(text_label)
                    .into_any_element()
            });
        let chips = div()
            .flex()
            .flex_wrap()
            .content_start()
            .gap(px(6.))
            .children(chips);
        let list: AnyElement = if filterable {
            ScrollArea::new(SharedString::from(format!("{}-scroll", self.id)))
                .max_h(px(112.))
                .child(div().pr(px(4.)).child(chips))
                .into_any_element()
        } else {
            chips.into_any_element()
        };
        let mut out = div().flex().flex_col().min_w_0().gap(px(6.));
        if let (true, Some((state, _))) = (filterable, self.filter.as_ref()) {
            out = out.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .w(px(240.))
                            .child(TextInput::new(state).disabled(self.disabled)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(text::XS))
                            .text_color(muted(cx))
                            .child(format!("{}/{}", self.values.len(), self.options.len())),
                    ),
            );
        }
        out.child(list).into_any_element()
    }
}

/// The values `PresenceRuleActionFields` shows.
pub struct ActionValues {
    pub id_prefix: String,
    pub disabled: bool,
    /// The status, or `no-change`.
    pub status: String,
    pub description_enabled: bool,
    pub description: Entity<InputState>,
    pub description_len: usize,
    pub pronouns_enabled: bool,
    pub pronouns: Entity<InputState>,
    pub pronouns_len: usize,
}

/// The handlers of [`action_fields`].
pub struct ActionHandlers {
    pub on_status: Changed<String>,
    pub on_description_enabled: Changed<bool>,
    pub on_pronouns_enabled: Changed<bool>,
}

fn text_action_switch(
    id: String,
    title: SharedString,
    checked: bool,
    disabled: bool,
    on_change: Changed<bool>,
    cx: &App,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            Switch::new(SharedString::from(id), checked)
                .disabled(disabled)
                .on_change(move |value, window, cx| on_change(value, window, cx)),
        )
        .child(label(title, cx))
        .into_any_element()
}

fn text_action_input(
    state: &Entity<InputState>,
    len: usize,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .max_w(px(448.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(TextInput::new(state).disabled(disabled)),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(text::XS))
                .text_color(muted(cx))
                .child(format!("{len}/32")),
        )
        .into_any_element()
}

/// `PresenceRuleActionFields`.
pub fn action_fields(values: ActionValues, handlers: ActionHandlers, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let status_labels: Vec<SharedString> =
        std::iter::once(t(&format!("{I18N_ROOT}.do_not_change"), cx))
            .chain(STATUS_OPTIONS.iter().map(|s| {
                super::model::status_label_key(s)
                    .map(|k| t(k, cx))
                    .unwrap_or_else(|| SharedString::from(s.to_string()))
            }))
            .collect();
    let selected = STATUS_OPTIONS
        .iter()
        .position(|s| *s == values.status)
        .map_or(0, |i| i + 1);
    let on_status = handlers.on_status.clone();
    let status = choice_select(
        "presence-rule-status",
        status_labels,
        selected,
        240.,
        values.disabled,
        Rc::new(move |ix, window, cx| {
            let value = ix
                .checked_sub(1)
                .and_then(|i| STATUS_OPTIONS.get(i))
                .map_or("no-change", |s| *s);
            on_status(value.to_string(), window, cx)
        }),
    );
    let mut out = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .border_t_1()
        .border_color(p.get("border"))
        .pt(px(16.))
        .child(label(t(&format!("{I18N_ROOT}.status"), cx), cx))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(20.))
                .gap_y(px(12.))
                .child(status)
                .child(text_action_switch(
                    format!("{}-status-description-action", values.id_prefix),
                    t(&format!("{I18N_ROOT}.signature"), cx),
                    values.description_enabled,
                    values.disabled,
                    handlers.on_description_enabled.clone(),
                    cx,
                ))
                .child(text_action_switch(
                    format!("{}-pronouns-action", values.id_prefix),
                    t(&format!("{I18N_ROOT}.pronouns"), cx),
                    values.pronouns_enabled,
                    values.disabled,
                    handlers.on_pronouns_enabled.clone(),
                    cx,
                )),
        );
    if values.description_enabled {
        out = out.child(text_action_input(
            &values.description,
            values.description_len,
            values.disabled,
            cx,
        ));
    }
    if values.pronouns_enabled {
        out = out.child(text_action_input(
            &values.pronouns,
            values.pronouns_len,
            values.disabled,
            cx,
        ));
    }
    out.into_any_element()
}
