//! `useGroupModerationColumns.tsx`: the columns of a moderation tab's
//! table.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{div, prelude::*, App, Entity, FontWeight, SharedString, WeakEntity};
use serde_json::Value;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::data_table::{Column, DataTableState};
use vrcx_0_native_kit::dates::DateFilter;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::overlay::Tooltip;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, text_features, theme};

use super::perms::Tab;
use super::rows::{
    actions_for, row_date, row_label, row_note, row_roles, row_status, row_user_id,
    status_label_key, status_tone,
};
use super::ui::status_badge;
use super::workspace::Workspace;
use crate::entity::actions;
use crate::entity::text::TimestampText;
use crate::session::Session;

/// `GROUP_MODERATION_DEFAULT_PAGE_SIZE`.
pub const DEFAULT_PAGE_SIZE: usize = 25;
/// `GROUP_MODERATION_DEFAULT_PAGE_SIZES`.
const DEFAULT_PAGE_SIZES: [usize; 4] = [10, 25, 50, 100];

/// `useGroupModerationTable`'s `pageSizes`: the positive numbers of the
/// `tablePageSizes` preference, else the defaults.
pub fn page_sizes(session: &Entity<Session>, cx: &App) -> Vec<usize> {
    let options: Vec<usize> = session
        .read(cx)
        .preferences
        .get("tablePageSizes")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_f64)
                .filter(|n| n.is_finite() && *n > 0.)
                .map(|n| n as usize)
                .collect()
        })
        .unwrap_or_default();
    if options.is_empty() {
        DEFAULT_PAGE_SIZES.to_vec()
    } else {
        options
    }
}

/// `useGroupModerationTable`'s preferred page size effect: once the
/// preferences are hydrated, `tablePageSize` (when positive) becomes the
/// tables' page size, one time only. Applied now when they already are;
/// otherwise the returned subscription applies it when they arrive.
pub fn apply_preferred_page_size<V: 'static, R: 'static>(
    session: &Entity<Session>,
    tables: Vec<Entity<DataTableState<R>>>,
    cx: &mut gpui::Context<V>,
) -> Option<gpui::Subscription> {
    fn apply<R: 'static>(
        session: &Entity<Session>,
        tables: &[Entity<DataTableState<R>>],
        cx: &mut App,
    ) {
        let preferred = session
            .read(cx)
            .preferences
            .get("tablePageSize")
            .and_then(Value::as_f64)
            .filter(|n| *n > 0.);
        if let Some(size) = preferred {
            for table in tables {
                table.update(cx, |t, cx| {
                    if t.rows_per_page() != size as usize {
                        t.set_page_size(size as usize);
                        cx.notify();
                    }
                });
            }
        }
    }
    let hydrated = |session: &Entity<Session>, cx: &App| session.read(cx).preferences.is_object();
    if hydrated(session, cx) {
        apply(session, &tables, cx);
        return None;
    }
    let applied = std::cell::Cell::new(false);
    Some(cx.observe(session, move |_, session, cx| {
        if !applied.get() && hydrated(&session, cx) {
            applied.set(true);
            apply(&session, &tables, cx);
        }
    }))
}

/// What the cells read while they are drawn.
#[derive(Default)]
pub struct Shared {
    pub group: Value,
    pub selected: HashMap<Tab, HashSet<String>>,
    pub action_key: String,
}

impl Shared {
    pub fn is_selected(&self, tab: Tab, user_id: &str) -> bool {
        !user_id.is_empty() && self.selected.get(&tab).is_some_and(|s| s.contains(user_id))
    }
}

/// The columns of `tab`'s table (`select` for the selectable tabs; sorting
/// only where the rows are all loaded).
pub fn columns(
    tab: Tab,
    selectable: bool,
    sortable: bool,
    ws: &WeakEntity<Workspace>,
    shared: &Rc<RefCell<Shared>>,
    cx: &gpui::App,
) -> Vec<Column<Value>> {
    let mut columns: Vec<Column<Value>> = Vec::new();
    if selectable {
        let (ws, shared) = (ws.clone(), shared.clone());
        columns.push(
            Column::new("select", "", 36., |_: &Value| SharedString::default())
                .min(36.)
                .max(36.)
                .unsortable()
                .fixed()
                .always_shown()
                .cell(move |row, _, _, _| {
                    let user_id = row_user_id(row);
                    let selected = shared.borrow().is_selected(tab, &user_id);
                    let ws = ws.clone();
                    let id = user_id.clone();
                    Checkbox::new(format!("gm-select-{}-{user_id}", tab.value()), selected)
                        .disabled(user_id.is_empty())
                        .on_change(move |checked, _, cx| {
                            let id = id.clone();
                            let _ = ws.update(cx, |w, cx| w.toggle_row(tab, &id, checked, cx));
                        })
                        .into_any_element()
                }),
        );
    }

    let user_label = t("dialog.group.label.user", cx);
    let status_label = t("dialog.group.label.status", cx);
    let date_label = t("dialog.group.label.date", cx);
    let detail_label = format!(
        "{} / {}",
        t("dialog.group_member_moderation.roles", cx),
        t("dialog.group_member_moderation.description", cx)
    );

    {
        let mut column = Column::new("user", user_label, 220., |r: &Value| {
            SharedString::from(row_label(r))
        })
        .min(140.)
        .primary()
        .cell(|row, _, _, _| {
            let user_id = row_user_id(row);
            let label = row_label(row);
            if user_id.is_empty() {
                return div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(SharedString::from(label))
                    .into_any_element();
            }
            let (open_id, open_label) = (user_id.clone(), label.clone());
            div()
                .id(SharedString::from(format!("gm-user-{user_id}")))
                .truncate()
                .cursor_pointer()
                .font_weight(FontWeight::MEDIUM)
                .on_click(move |_, window, cx| {
                    actions::open_user((open_id.clone(), open_label.clone()), window, cx)
                })
                .child(SharedString::from(label))
                .into_any_element()
        });
        if !sortable {
            column = column.unsortable();
        }
        columns.push(column);
    }

    {
        let group = shared.clone();
        let group_text = shared.clone();
        columns.push(
            Column::new("detail", detail_label, 280., move |r: &Value| {
                let g = &group_text.borrow().group;
                let roles = row_roles(r, g);
                SharedString::from(if roles.is_empty() { row_note(r) } else { roles })
            })
            .min(140.)
            .stretch()
            .unsortable()
            .always_shown()
            .cell(move |row, _, _, cx| {
                let roles = row_roles(row, &group.borrow().group);
                let detail = if roles.is_empty() {
                    row_note(row)
                } else {
                    roles
                };
                let muted = theme(cx).palette().get("muted-foreground");
                if detail.is_empty() {
                    return div()
                        .text_size(px(text::XS))
                        .text_color(muted)
                        .child("—")
                        .into_any_element();
                }
                Tooltip::new(
                    format!("gm-detail-{}", row_user_id(row)),
                    div()
                        .truncate()
                        .text_size(px(text::XS))
                        .text_color(muted)
                        .child(SharedString::from(detail.clone())),
                    detail,
                )
                .into_any_element()
            }),
        );
    }

    {
        let mut column = Column::new("status", status_label, 140., |r: &Value| {
            SharedString::from(row_status(r))
        })
        .min(100.)
        .cell(|row, _, _, cx| {
            let status = row_status(row);
            let label = match status_label_key(&status) {
                Some(key) => t(key, cx).to_string(),
                None => status.clone(),
            };
            status_badge(&status, &label, status_tone(&status))
        });
        if !sortable {
            column = column.unsortable();
        }
        columns.push(column);
    }

    {
        let mut column = Column::new("date", date_label, 170., |r: &Value| {
            SharedString::from(row_date(r))
        })
        .min(120.)
        .compare(|a, b| {
            let parse = |r: &Value| {
                chrono::DateTime::parse_from_rfc3339(&row_date(r))
                    .ok()
                    .map(|d| d.timestamp_millis())
            };
            match (parse(a), parse(b)) {
                (Some(l), Some(r)) => l.cmp(&r),
                _ => std::cmp::Ordering::Equal,
            }
        })
        .cell(|row, _, _, _| {
            let date = row_date(row);
            if date.is_empty() {
                return div().text_size(px(text::XS)).child("—").into_any_element();
            }
            div()
                .text_size(px(text::XS))
                .font_features(text_features(&["tnum"]))
                .child(
                    TimestampText::new(format!("gm-date-{}", row_user_id(row)), date)
                        .format(DateFilter::Long)
                        .tooltip(false),
                )
                .into_any_element()
        });
        if !sortable {
            column = column.unsortable();
        }
        columns.push(column);
    }

    {
        let (ws, shared) = (ws.clone(), shared.clone());
        columns.push(
            Column::new(
                "actions",
                t("dialog.group.label.actions", cx),
                220.,
                |_: &Value| SharedString::default(),
            )
            .min(140.)
            .unsortable()
            .fixed()
            .always_shown()
            .cell(move |row, _, _, cx| {
                let user_id = row_user_id(row);
                let actions = actions_for(tab, row);
                if actions.is_empty() {
                    return div().into_any_element();
                }
                let running = shared.borrow().action_key.clone();
                let mut buttons = div().flex().justify_end().gap(px(8.));
                for action in actions {
                    let key = format!("{}:{}:{user_id}", tab.value(), action.key.value());
                    let label = t(action.label_key, cx);
                    let shown = if running == key {
                        SharedString::from("...")
                    } else {
                        label
                    };
                    let variant = if action.key.danger() {
                        ButtonVariant::Destructive
                    } else if action.destructive {
                        ButtonVariant::Outline
                    } else {
                        ButtonVariant::Secondary
                    };
                    let (ws, row) = (ws.clone(), row.clone());
                    buttons = buttons.child(
                        Button::new(format!("gm-action-{key}"), shown)
                            .variant(variant)
                            .size(ButtonSize::Sm)
                            .disabled(!running.is_empty())
                            .on_click(move |_, window, cx| {
                                let row = row.clone();
                                let _ = ws
                                    .update(cx, |w, cx| w.run_action(tab, action, row, window, cx));
                            }),
                    );
                }
                buttons.into_any_element()
            }),
        );
    }
    columns
}
