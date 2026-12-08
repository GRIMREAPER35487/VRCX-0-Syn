//! `FeedColumnsManagerDialog`: the draft of the saved columns on the left
//! (add, delete, pick one), the picked column's title, friend scope,
//! excluded favourite groups and feed types on the right. The draft is
//! saved when the dialog closes, however it closes (`handleOpenChange`);
//! "Restore preset" puts the four preset columns in the draft.
//!
//! It opens on the app's dialog stack ([`crate::dialogs::host`]).

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription,
    Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::forms::{field, field_group, label};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::{hint_tooltip, Select};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, radius_xl, text, theme};

use super::columns::{
    confirm_restore_preset, describe, group_options, new_column, preset_columns, Column,
    FeedColumns, Groups, MAX_COLUMNS,
};
use super::TYPES;
use crate::dialogs::host;

type Toggle = Box<dyn Fn(&mut Window, &mut App)>;
type Apply = std::rc::Rc<dyn Fn(&mut Column, Vec<String>)>;

const DIALOG_ID: &str = "feed-columns-manager";
/// `sm:max-w-2xl`.
const DIALOG_WIDTH: f32 = 672.;

pub struct ColumnsManager {
    draft: Vec<Column>,
    selected: String,
    title: Entity<InputState>,
    groups: Vec<(String, String)>,
    _sub: Subscription,
}

/// `toggleValue`.
fn toggle(values: &[String], value: &str) -> Vec<String> {
    if values.iter().any(|v| v == value) {
        values.iter().filter(|v| *v != value).cloned().collect()
    } else {
        let mut next = values.to_vec();
        next.push(value.to_string());
        next
    }
}

impl ColumnsManager {
    fn new(
        draft: Vec<Column>,
        selected: String,
        groups: Vec<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let selected = if draft.iter().any(|c| c.id == selected) {
            selected
        } else {
            draft.first().map(|c| c.id.clone()).unwrap_or_default()
        };
        let title = draft
            .iter()
            .find(|c| c.id == selected)
            .map(|c| c.title.clone())
            .unwrap_or_default();
        let input = input_state("", &title, window, cx);
        let sub = cx.subscribe_in(&input, window, |this, input, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                let value = input.read(cx).value().to_string();
                this.edit(|c| c.title = value, cx);
            }
        });
        Self {
            draft,
            selected,
            title: input,
            groups,
            _sub: sub,
        }
    }

    fn current(&self) -> Option<&Column> {
        self.draft
            .iter()
            .find(|c| c.id == self.selected)
            .or_else(|| self.draft.first())
    }

    /// `updateSelectedColumn`.
    fn edit(&mut self, f: impl FnOnce(&mut Column), cx: &mut Context<Self>) {
        let selected = self.current().map(|c| c.id.clone());
        if let Some(column) = self
            .draft
            .iter_mut()
            .find(|c| Some(&c.id) == selected.as_ref())
        {
            let before = column.clone();
            f(column);
            if *column == before {
                return;
            }
        }
        cx.notify();
    }

    fn select(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = id;
        let title = self.current().map(|c| c.title.clone()).unwrap_or_default();
        if self.title.read(cx).value() != title.as_str() {
            self.title
                .update(cx, |s, cx| s.set_value(title, window, cx));
        }
        cx.notify();
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft.len() >= MAX_COLUMNS {
            return;
        }
        let column = new_column(&t("view.feed.columns.new_column", cx));
        let id = column.id.clone();
        self.draft.push(column);
        self.select(id, window, cx);
    }

    fn delete(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft.len() <= 1 {
            let this = cx.entity().downgrade();
            confirm_restore_preset(
                move |window, cx| {
                    let _ = this.update(cx, |d, cx| d.restore(window, cx));
                },
                window,
                cx,
            );
            return;
        }
        self.draft.retain(|c| c.id != id);
        if self.selected == id {
            let first = self.draft[0].id.clone();
            self.select(first, window, cx);
        } else {
            cx.notify();
        }
    }

    /// `restorePresetColumns`.
    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.draft = preset_columns();
        let first = self.draft[0].id.clone();
        self.select(first, window, cx);
    }

    fn first_group(&self) -> Vec<String> {
        self.groups.iter().take(1).map(|(k, _)| k.clone()).collect()
    }
}

fn selected_keys(groups: &Option<Groups>) -> Vec<String> {
    match groups {
        Some(Groups::Keys(keys)) => keys.clone(),
        _ => Vec::new(),
    }
}

impl Render for ColumnsManager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity().downgrade();

        let header = div()
            .text_size(px(text::BASE))
            .line_height(px(text::BASE))
            .font_weight(FontWeight::MEDIUM)
            .child(t("view.feed.columns.manage", cx));

        // The list of draft columns.
        let at_max = self.draft.len() >= MAX_COLUMNS;
        let add = {
            let this = this.clone();
            hint_tooltip(
                "feed-columns-add-tip",
                Button::new("feed-columns-add", "")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::IconSm)
                    .icon("plus")
                    .disabled(at_max)
                    .on_click(move |_, window, cx| {
                        let _ = this.update(cx, |d, cx| d.add(window, cx));
                    }),
                t("view.feed.columns.add", cx),
            )
        };
        let current_id = self.current().map(|c| c.id.clone()).unwrap_or_default();
        let rows: Vec<AnyElement> = self
            .draft
            .iter()
            .map(|column| {
                let id = column.id.clone();
                let on = id == current_id;
                let (pick, drop) = (this.clone(), this.clone());
                let (pick_id, drop_id) = (id.clone(), id.clone());
                let hover = p.get("accent");
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .min_w(px(0.))
                    .child(
                        div()
                            .id(SharedString::from(format!("feed-columns-row-{id}")))
                            .flex_1()
                            .min_w(px(0.))
                            .px(px(8.))
                            .py(px(6.))
                            .rounded(radius_md())
                            .cursor_pointer()
                            .when(on, |el| el.bg(p.get("secondary")))
                            .when(!on, |el| el.hover(move |s| s.bg(hover)))
                            .on_click(move |_, window, cx| {
                                let id = pick_id.clone();
                                let _ = pick.update(cx, |d, cx| d.select(id, window, cx));
                            })
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(text::SM))
                                    .line_height(px(text::SM_LINE))
                                    .child(column.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.))
                                    .line_height(px(18.))
                                    .text_color(p.get("muted-foreground"))
                                    .child(describe(column, cx)),
                            ),
                    )
                    .child(hint_tooltip(
                        SharedString::from(format!("feed-columns-del-tip-{id}")),
                        Button::new(SharedString::from(format!("feed-columns-del-{id}")), "")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::IconSm)
                            .icon("trash-2")
                            .on_click(move |_, window, cx| {
                                let id = drop_id.clone();
                                let _ = drop.update(cx, |d, cx| d.delete(&id, window, cx));
                            }),
                        t("common.actions.delete", cx),
                    ))
                    .into_any_element()
            })
            .collect();
        let list = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(288.))
            .h_full()
            .gap(px(4.))
            .p(px(4.))
            .rounded(px(10.))
            .border_1()
            .border_color(p.get("border"))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .px(px(4.))
                    .py(px(2.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.get("muted-foreground"))
                            .child(t("view.feed.columns.manage", cx)),
                    )
                    .child(add),
            )
            .child(
                div().flex_1().min_h(px(0.)).child(
                    ScrollArea::new("feed-columns-list")
                        .size_full()
                        .child(div().flex().flex_col().gap(px(4.)).p(px(4.)).children(rows)),
                ),
            );

        // The picked column's fields.
        let form = self.current().cloned().map(|column| {
            let scope_index = match &column.scope.favorites {
                None => 0,
                Some(Groups::All) => 1,
                Some(Groups::Keys(_)) => 2,
            };
            let exclude_index = match &column.scope.excluded {
                None => 0,
                Some(Groups::All) => 1,
                Some(Groups::Keys(keys)) if !keys.is_empty() => 2,
                Some(Groups::Keys(_)) => 0,
            };
            let first = self.first_group();
            let selected_groups = selected_keys(&column.scope.favorites);
            let selected_excluded = selected_keys(&column.scope.excluded);

            let scope_select = {
                let this = this.clone();
                let (keys, first) = (selected_groups.clone(), first.clone());
                Select::new(
                    "feed-columns-scope",
                    [
                        t("view.feed.columns.all_friends", cx),
                        t("view.feed.columns.all_favorites", cx),
                        t("view.feed.columns.selected_favorites", cx),
                    ],
                    scope_index,
                    330.,
                )
                .on_change(move |i, _, cx| {
                    let (keys, first) = (keys.clone(), first.clone());
                    let _ = this.update(cx, |d, cx| {
                        d.edit(
                            |c| {
                                c.scope.favorites = match i {
                                    0 => None,
                                    1 => Some(Groups::All),
                                    _ => Some(Groups::Keys(if keys.is_empty() {
                                        first
                                    } else {
                                        keys
                                    })),
                                }
                            },
                            cx,
                        )
                    });
                })
            };
            let exclude_select = {
                let this = this.clone();
                let (keys, first) = (selected_excluded.clone(), first.clone());
                Select::new(
                    "feed-columns-exclude",
                    [
                        t("view.feed.columns.exclude_none", cx),
                        t("view.feed.columns.exclude_all_favorites", cx),
                        t("view.feed.columns.exclude_selected_favorites", cx),
                    ],
                    exclude_index,
                    330.,
                )
                .on_change(move |i, _, cx| {
                    let (keys, first) = (keys.clone(), first.clone());
                    let _ = this.update(cx, |d, cx| {
                        d.edit(
                            |c| {
                                c.scope.excluded = match i {
                                    0 => None,
                                    1 => Some(Groups::All),
                                    _ => Some(Groups::Keys(if keys.is_empty() {
                                        first
                                    } else {
                                        keys
                                    })),
                                }
                            },
                            cx,
                        )
                    });
                })
            };

            let cx_ref: &App = cx;
            let check = |id: String, checked: bool, text_label: SharedString, on: Toggle| {
                let on = std::rc::Rc::new(on);
                let click = on.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w(px(0.))
                    .child(
                        Checkbox::new(SharedString::from(format!("{id}-box")), checked)
                            .on_change(move |_, window, cx| on(window, cx)),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("{id}-label")))
                            .truncate()
                            .cursor_pointer()
                            .child(label(text_label, cx_ref))
                            .on_click(move |_, window, cx| click(window, cx)),
                    )
            };

            let group_grid = |prefix: &str, chosen: Vec<String>, apply: Apply| -> AnyElement {
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(8.))
                    .gap_y(px(8.))
                    .children(self.groups.iter().map(|(key, name)| {
                        let this = this.clone();
                        let (chosen, key2, apply) = (chosen.clone(), key.clone(), apply.clone());
                        let on = chosen.iter().any(|k| k == key);
                        div().w(px(160.)).child(check(
                            format!("feed-columns-{prefix}-{key}"),
                            on,
                            name.clone().into(),
                            Box::new(move |_, cx| {
                                let next = toggle(&chosen, &key2);
                                let apply = apply.clone();
                                let _ = this.update(cx, |d, cx| d.edit(|c| apply(c, next), cx));
                            }),
                        ))
                    }))
                    .into_any_element()
            };

            let fieldset = |legend: SharedString, body: AnyElement| {
                field().child(label(legend, cx_ref)).child(body)
            };
            let favorite_groups = (scope_index == 2).then(|| {
                fieldset(
                    t("view.feed.columns.favorite_groups", cx),
                    group_grid(
                        "fav",
                        selected_groups.clone(),
                        std::rc::Rc::new(|c: &mut Column, keys: Vec<String>| {
                            c.scope.favorites = Some(Groups::Keys(keys))
                        }),
                    ),
                )
            });
            let excluded_groups = (exclude_index == 2).then(|| {
                fieldset(
                    t("view.feed.columns.excluded_favorite_groups", cx),
                    group_grid(
                        "excl",
                        selected_excluded.clone(),
                        std::rc::Rc::new(|c: &mut Column, keys: Vec<String>| {
                            c.scope.excluded = (!keys.is_empty()).then_some(Groups::Keys(keys))
                        }),
                    ),
                )
            });
            let types = fieldset(
                t("view.feed.columns.types", cx),
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(8.))
                    .gap_y(px(8.))
                    .children(TYPES.iter().map(|(name, _)| {
                        let this = this.clone();
                        let kind = (*name).to_string();
                        let types = column.types.clone();
                        let on = types.contains(&kind);
                        div().w(px(104.)).child(check(
                            format!("feed-columns-type-{name}"),
                            on,
                            t(&format!("view.feed.filters.{name}"), cx),
                            Box::new(move |_, cx| {
                                let next = toggle(&types, &kind);
                                if !next.is_empty() {
                                    let _ = this.update(cx, |d, cx| d.edit(|c| c.types = next, cx));
                                }
                            }),
                        ))
                    }))
                    .into_any_element(),
            );

            field_group()
                .child(
                    field()
                        .child(label(t("view.feed.columns.title", cx), cx))
                        .child(TextInput::new(&self.title)),
                )
                .child(
                    field()
                        .child(label(t("view.feed.columns.scope", cx), cx))
                        .child(scope_select),
                )
                .child(
                    field()
                        .child(label(t("view.feed.columns.exclude_favorites", cx), cx))
                        .child(exclude_select),
                )
                .children(favorite_groups)
                .children(excluded_groups)
                .child(types)
        });

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .min_w(px(0.))
            .child(header)
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .h(px(384.))
                    .min_w(px(0.))
                    .child(list)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .h_full()
                            .children(form.map(|form| {
                                ScrollArea::new("feed-columns-form")
                                    .size_full()
                                    .child(div().px(px(4.)).child(form))
                            })),
                    ),
            )
    }
}

/// `DialogFooter` (`sm:justify-between`): Restore preset, Save.
fn footer(state: &Entity<ColumnsManager>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let state = state.downgrade();
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
        .child(
            Button::new(
                "feed-columns-restore",
                t("view.feed.columns.restore_preset", cx),
            )
            .variant(ButtonVariant::Outline)
            .icon("rotate-ccw")
            .on_click(move |_, window, cx| {
                let _ = state.update(cx, |d, cx| d.restore(window, cx));
            }),
        )
        .child(
            Button::new("feed-columns-save", t("common.actions.save", cx))
                .on_click(|_, window, cx| host::close(DIALOG_ID, window, cx)),
        )
        .into_any_element()
}

/// Opens the manager for the current columns and selection.
pub(super) fn open(columns: Entity<FeedColumns>, window: &mut Window, cx: &mut App) {
    let (draft, selected, groups) = {
        let c = columns.read(cx);
        (
            c.columns().to_vec(),
            c.selected().to_string(),
            group_options(c.session().read(cx)),
        )
    };
    let state = cx.new(|cx| ColumnsManager::new(draft, selected, groups, window, cx));
    let footer_state = state.clone();
    let mut spec =
        host::DialogSpec::popover(|viewport| DIALOG_WIDTH.min(f32::from(viewport.width) * 0.94))
            .footer(move |_, cx| footer(&footer_state, cx));
    let closing = state.clone();
    // `handleOpenChange(false)`: the draft is saved however the dialog closes.
    spec.on_close = Some(Box::new(move |_, cx| {
        let (draft, selected) = {
            let d = closing.read(cx);
            (d.draft.clone(), d.selected.clone())
        };
        columns.update(cx, |c, cx| c.commit(draft, selected, cx));
    }));
    host::open(DIALOG_ID, state, spec, window, cx);
}
