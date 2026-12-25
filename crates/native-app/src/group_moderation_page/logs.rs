//! `GroupModerationLogsPanel.tsx` and `GroupModerationLogsExportDialog.tsx`:
//! the audit logs of the group with type, date, moderator and user filters,
//! a JSON download and the CSV export.
//! `GroupModerationLogsContextMenu.tsx` is the row menu.

use std::rc::Rc;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{
    div, prelude::*, AnyElement, Context, Entity, FontWeight, SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::data_table::{
    log_filter_entries, Column, ColumnLabel, DataTable, DataTableState, LogFilterCommands,
    LogFilterTarget,
};
use vrcx_0_native_kit::date_range_filter::DateRangeFilter;
use vrcx_0_native_kit::dates::{to_iso_range_end, to_iso_range_start, DateFilter};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::overlay::{DropdownMenu, MenuEntry, MenuItem};
use vrcx_0_native_kit::page::{empty_state, loading_state, ToolbarSearch};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, text_features, theme};

use super::fetch::{fetch_log_types, fetch_logs, fetch_staff_rows, LogFilters};
use super::files::save_json;
use super::rows::{
    build_audit_log_csv, describe_log_diff, filter_logs, format_log_data, format_log_type_name,
    log_target_user_id, log_user_name, staff_moderators, toggle_log_type, EXPORT_COLUMNS,
};
use crate::dialogs::host;
use crate::entity::actions::{self, copy_text};
use crate::entity::location::Location;
use crate::entity::text::TimestampText;
use crate::feed::table_store::TableStore;
use crate::session::Session;

const EXPORT_DIALOG: &str = "group-moderation-logs-export";

/// `GroupModerationHistoryUser`.
pub type HistoryUser = (String, String);

/// A row's string field; empty when missing.
fn field<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The readable name of a log type, the raw type when it has none.
fn type_label(kind: &str) -> String {
    let name = format_log_type_name(kind);
    if name.is_empty() {
        kind.to_string()
    } else {
        name
    }
}

pub struct LogsPanel {
    session: Entity<Session>,
    group_id: String,
    group_name: String,
    types: Vec<String>,
    /// Shared with the JSON button, the row menu and the export dialog.
    rows: Rc<Vec<Value>>,
    /// How many rows the search keeps.
    shown: usize,
    loading: bool,
    error: String,
    request: u64,
    types_request: u64,
    types_loaded: bool,
    /// What the rows were loaded for (`None`: stale).
    loaded: Option<(LogFilters, u64)>,
    reload: u64,
    /// The next load is an automatic reload: the rows stay shown.
    quiet: bool,
    selected_types: Vec<String>,
    date_from: String,
    date_to: String,
    target: Option<HistoryUser>,
    /// The moderator whose actions are shown (`actorUser`).
    actor: Option<HistoryUser>,
    staff_role_ids: Vec<String>,
    /// The group's staff, offered in the moderator filter.
    moderators: Vec<HistoryUser>,
    moderators_request: u64,
    search: Entity<InputState>,
    query: String,
    table: Entity<DataTableState<Value>>,
    /// The saved layout and sorting (`group-moderation:logs`).
    store: TableStore,
    active: bool,
    _subs: Vec<Subscription>,
}

impl LogsPanel {
    pub fn new(
        session: Entity<Session>,
        group_id: String,
        group_name: String,
        staff_role_ids: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = |cx: &gpui::App| {
            t_with(
                "dialog.group.dynamic.search_value",
                &[(
                    "value",
                    t("dialog.group_member_moderation.logs", cx).to_lowercase(),
                )],
                cx,
            )
        };
        let search = vrcx_0_native_kit::input::input_state(&placeholder(cx), "", window, cx);
        vrcx_0_native_kit::i18n::on_locale_change(
            window,
            cx,
            move |logs: &mut Self, window, cx| {
                let text = placeholder(cx);
                logs.search
                    .update(cx, |input, cx| input.set_placeholder(text, window, cx));
            },
        );
        let columns = Self::columns(&session);
        let table = cx.new(|_| {
            DataTableState::new(columns, Vec::new()).same_row(|a: &Value, b: &Value| {
                a.get("id").is_some_and(|id| Some(id) == b.get("id"))
            })
        });
        table.update(cx, |t, _| t.set_page_size(super::table::DEFAULT_PAGE_SIZE));
        let preferred = super::table::apply_preferred_page_size(&session, vec![table.clone()], cx);
        let store = {
            let state = table.read(cx);
            TableStore::new("group-moderation:logs", &state.column_ids()[..], state)
                .without_page_size()
        };
        let saved_table = store.read(&session, cx);
        cx.spawn(async move |this, cx| {
            let Some(read) = saved_table else {
                return;
            };
            let saved = read.await;
            let _ = this.update(cx, |panel, cx| {
                panel.table.update(cx, |t, _| {
                    let size = t.rows_per_page();
                    panel.store.apply(&saved, &[size], size, t);
                });
                cx.notify();
            });
        })
        .detach();
        let mut subs = vec![
            cx.observe(&table, |panel, table, cx| {
                panel.store.changed(&table, &panel.session, cx);
                cx.notify();
            }),
            cx.subscribe_in(
                &search,
                window,
                |panel, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = input.read(cx).value().to_string();
                        if panel.query != value {
                            panel.query = value;
                            panel.table.update(cx, |table, _| table.first_page());
                            panel.sync_table(cx);
                            cx.notify();
                        }
                    }
                },
            ),
        ];
        subs.extend(preferred);
        Self {
            session,
            group_id,
            group_name,
            types: Vec::new(),
            rows: Rc::default(),
            shown: 0,
            loading: false,
            error: String::new(),
            request: 0,
            types_request: 0,
            types_loaded: false,
            loaded: None,
            reload: 0,
            quiet: false,
            selected_types: Vec::new(),
            date_from: String::new(),
            date_to: String::new(),
            target: None,
            actor: None,
            staff_role_ids,
            moderators: Vec::new(),
            moderators_request: 0,
            search,
            query: String::new(),
            table,
            store,
            active: false,
            _subs: subs,
        }
    }

    // ----------------------------------------------------------- Columns

    fn columns(session: &Entity<Session>) -> Vec<Column<Value>> {
        let session = session.clone();
        vec![
            Column::new(
                "created",
                ColumnLabel::Key("dialog.group_member_moderation.created_at"),
                180.,
                |r: &Value| SharedString::from(field(r, "created_at").to_string()),
            )
            .min(140.)
            .compare(|a, b| {
                let parse = |r: &Value| {
                    r.get("created_at")
                        .and_then(Value::as_str)
                        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                        .map(|d| d.timestamp_millis())
                };
                match (parse(a), parse(b)) {
                    (Some(l), Some(r)) => l.cmp(&r),
                    _ => std::cmp::Ordering::Equal,
                }
            })
            .cell(|row, _, _, cx| {
                let date = field(row, "created_at").to_string();
                let muted = theme(cx).palette().get("muted-foreground");
                div()
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .font_features(text_features(&["tnum"]))
                    .child(
                        TimestampText::new(format!("gm-log-date-{date}"), date)
                            .format(DateFilter::Long)
                            .tooltip(false),
                    )
                    .into_any_element()
            }),
            Column::new(
                "type",
                ColumnLabel::Key("dialog.group_member_moderation.type"),
                190.,
                |r: &Value| SharedString::from(field(r, "eventType").to_string()),
            )
            .min(120.)
            .cell(|row, _, _, _| {
                let kind = field(row, "eventType");
                let label = if kind.is_empty() {
                    "—".to_string()
                } else {
                    type_label(kind)
                };
                div()
                    .text_size(px(text::XS))
                    .child(SharedString::from(label))
                    .into_any_element()
            }),
            Column::new(
                "actor",
                ColumnLabel::Key("dialog.group_member_moderation.display_name"),
                180.,
                |r: &Value| {
                    let name = r
                        .get("actorDisplayName")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .or_else(|| r.get("actorId").and_then(Value::as_str))
                        .unwrap_or_default();
                    SharedString::from(name.to_string())
                },
            )
            .min(120.)
            .cell(|row, _, _, _| {
                let id = field(row, "actorId").trim().to_string();
                if id.is_empty() {
                    return div()
                        .font_weight(FontWeight::MEDIUM)
                        .child("—")
                        .into_any_element();
                }
                let title = row
                    .get("actorDisplayName")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(&id)
                    .trim()
                    .to_string();
                let (open_id, open_title) = (id.clone(), title.clone());
                div()
                    .id(SharedString::from(format!("gm-log-actor-{id}")))
                    .truncate()
                    .cursor_pointer()
                    .font_weight(FontWeight::MEDIUM)
                    .on_click(move |_, window, cx| {
                        actions::open_user((open_id.clone(), open_title.clone()), window, cx)
                    })
                    .child(SharedString::from(title))
                    .into_any_element()
            }),
            Column::new(
                "description",
                ColumnLabel::Key("dialog.group_member_moderation.description"),
                320.,
                |r: &Value| SharedString::from(field(r, "description").to_string()),
            )
            .min(160.)
            .stretch()
            .unsortable()
            .always_shown()
            .cell(move |row, _, _, cx| {
                let muted = theme(cx).palette().get("muted-foreground");
                let target = field(row, "targetId").trim().to_string();
                let description = Some(field(row, "description"))
                    .filter(|s| !s.is_empty())
                    .unwrap_or("—")
                    .to_string();
                let mut body = div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .text_size(px(text::XS))
                    .text_color(muted);
                if target.starts_with("wrld_") {
                    body = body.child(Location::new(
                        format!("gm-log-world-{target}"),
                        target,
                        &session,
                    ));
                }
                body.child(SharedString::from(description))
                    .into_any_element()
            }),
            Column::new(
                "data",
                ColumnLabel::Key("dialog.group_member_moderation.data"),
                320.,
                |r: &Value| SharedString::from(format_log_data(r.get("data"))),
            )
            .min(160.)
            .unsortable()
            .cell(|row, _, _, cx| {
                let muted = theme(cx).palette().get("muted-foreground");
                let data = row.get("data").cloned().unwrap_or(Value::Null);
                let body = div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .font_family("Consolas")
                    .text_size(px(text::XS))
                    .text_color(muted);
                match describe_log_diff(&data) {
                    Some(lines) => body
                        .children(lines.into_iter().map(SharedString::from))
                        .into_any_element(),
                    None => {
                        let data = format_log_data(Some(&data));
                        body.child(SharedString::from(if data.is_empty() {
                            "—".to_string()
                        } else {
                            data
                        }))
                        .into_any_element()
                    }
                }
            }),
        ]
    }

    // -------------------------------------------------------------- Data

    fn filters(&self) -> LogFilters {
        LogFilters {
            event_types: self.selected_types.clone(),
            start_date: to_iso_range_start(&self.date_from),
            end_date: to_iso_range_end(&self.date_to),
            target_ids: self.target.iter().map(|(id, _)| id.clone()).collect(),
            actor_ids: self.actor.iter().map(|(id, _)| id.clone()).collect(),
        }
    }

    fn sync_table(&mut self, cx: &mut Context<Self>) {
        let rows: Vec<Value> = filter_logs(&self.rows, &self.query)
            .into_iter()
            .cloned()
            .collect();
        self.shown = rows.len();
        self.table.update(cx, |table, _| table.set_rows(rows));
    }

    /// The effects keyed by the filters and the reload token: load while
    /// the tab is shown and what is loaded is stale.
    fn ensure_loaded(&mut self, cx: &mut Context<Self>) {
        if !self.active || self.group_id.is_empty() {
            return;
        }
        let quiet = std::mem::take(&mut self.quiet);
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        if !self.types_loaded {
            self.types_loaded = true;
            self.types_request += 1;
            let request = self.types_request;
            let group_id = self.group_id.clone();
            let task_backend = backend.clone();
            cx.spawn(async move |this, cx| {
                let types = task_backend
                    .call_async(move |h| async move { fetch_log_types(h, group_id).await })
                    .await
                    .and_then(Result::ok)
                    .unwrap_or_default();
                let _ = this.update(cx, |panel, cx| {
                    if panel.types_request == request {
                        panel.types = types;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        let filters = self.filters();
        // Only the reload token moved: the rows shown are still right.
        let reloading = self
            .loaded
            .as_ref()
            .is_some_and(|(loaded, _)| *loaded == filters);
        let key = (filters.clone(), self.reload);
        if self.loaded.as_ref() == Some(&key) {
            return;
        }
        self.loaded = Some(key);
        self.request += 1;
        let request = self.request;
        // A filter load still in flight keeps its spinner.
        self.loading = self.loading || !(quiet && reloading) || self.rows.is_empty();
        self.error.clear();
        let group_id = self.group_id.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move { fetch_logs(h, group_id, filters).await })
                .await
                .unwrap_or_else(|| Err("The runtime stopped.".to_string()));
            let _ = this.update(cx, |panel, cx| {
                if panel.request != request {
                    return;
                }
                panel.loading = false;
                match result {
                    Ok(rows) => panel.rows = Rc::new(rows),
                    Err(_) if reloading && !panel.rows.is_empty() => {}
                    Err(message) => {
                        panel.error = if message.is_empty() {
                            t_with(
                                "dialog.group.toast.value_failed",
                                &[(
                                    "value",
                                    t("dialog.group_member_moderation.logs", cx).to_string(),
                                )],
                                cx,
                            )
                            .to_string()
                        } else {
                            message
                        };
                        panel.rows = Rc::default();
                    }
                }
                panel.sync_table(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The tab became (in)active.
    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.active != active {
            self.active = active;
            if active {
                // The web's effect depends on `active`: each visit reads
                // the logs again (a kick or ban elsewhere adds to them).
                self.loaded = None;
                self.load_moderators(cx);
            }
            self.ensure_loaded(cx);
        }
    }

    /// The staff of the group, read each time the tab is shown.
    fn load_moderators(&mut self, cx: &mut Context<Self>) {
        if self.group_id.is_empty() || self.staff_role_ids.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.moderators_request += 1;
        let request = self.moderators_request;
        let (group_id, role_ids) = (self.group_id.clone(), self.staff_role_ids.clone());
        cx.spawn(async move |this, cx| {
            let Some(rows) = backend
                .call_async(move |h| async move { fetch_staff_rows(h, group_id, role_ids).await })
                .await
            else {
                return;
            };
            let _ = this.update(cx, |panel, cx| {
                if panel.moderators_request == request {
                    panel.moderators = staff_moderators(&rows);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The group's staff roles changed.
    pub fn set_staff(&mut self, role_ids: Vec<String>, cx: &mut Context<Self>) {
        if self.staff_role_ids != role_ids {
            self.staff_role_ids = role_ids;
            if self.active {
                self.load_moderators(cx);
            }
        }
    }

    /// The reload token: refetch with the same filters.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload += 1;
        self.ensure_loaded(cx);
    }

    /// [`Self::reload`] without the spinner over rows already shown.
    pub fn reload_quietly(&mut self, cx: &mut Context<Self>) {
        self.quiet = true;
        self.reload(cx);
    }

    /// `setLogsTargetUser`.
    pub fn set_target(&mut self, target: Option<HistoryUser>, cx: &mut Context<Self>) {
        self.target = target;
        self.ensure_loaded(cx);
        cx.notify();
    }

    /// `onActorUserChange`.
    pub fn set_actor(&mut self, actor: Option<HistoryUser>, cx: &mut Context<Self>) {
        if self.actor.as_ref().map(|a| &a.0) == actor.as_ref().map(|a| &a.0) {
            return;
        }
        self.actor = actor;
        self.ensure_loaded(cx);
        cx.notify();
    }

    fn set_types(&mut self, types: Vec<String>, cx: &mut Context<Self>) {
        self.selected_types = types;
        self.ensure_loaded(cx);
        cx.notify();
    }

    // ----------------------------------------------------------- Drawing

    fn type_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let label = if self.selected_types.is_empty() {
            t("dialog.group_member_moderation.filter_type", cx).to_string()
        } else {
            format!("{}/{}", self.selected_types.len(), self.types.len())
        };
        let mut menu = DropdownMenu::new(
            "gm-logs-types",
            Button::new("gm-logs-types-button", label)
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("list-filter")
                .disabled(self.loading),
        )
        .width(256.)
        .max_height(320.);
        for event_type in &self.types {
            let page = cx.weak_entity();
            let ty = event_type.clone();
            menu = menu.entry(
                MenuItem::new(type_label(event_type))
                    .checked(self.selected_types.contains(event_type))
                    .keep_open()
                    .on_select(move |_, cx| {
                        let ty = ty.clone();
                        let _ = page.update(cx, |panel, cx| {
                            let next = toggle_log_type(&panel.selected_types, &ty);
                            panel.set_types(next, cx);
                        });
                    }),
            );
        }
        menu.into_any_element()
    }

    fn moderator_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut menu = DropdownMenu::new(
            "gm-logs-moderators",
            Button::new(
                "gm-logs-moderators-button",
                t("dialog.group_member_moderation.filter_moderator", cx),
            )
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .icon("shield-user")
            .disabled(self.loading),
        )
        .width(224.)
        .max_height(320.);
        let selected = self.actor.as_ref().map(|(id, _)| id.as_str());
        for moderator in &self.moderators {
            let page = cx.weak_entity();
            let user = moderator.clone();
            menu = menu.entry(
                MenuItem::new(moderator.1.clone())
                    .checked(selected == Some(moderator.0.as_str()))
                    .on_select(move |_, cx| {
                        let user = user.clone();
                        let _ = page.update(cx, |panel, cx| panel.set_actor(Some(user), cx));
                    }),
            );
        }
        menu.into_any_element()
    }

    fn open_export(&self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows.clone();
        let dialog = cx.new(|_| ExportDialog::new(rows));
        host::open(
            EXPORT_DIALOG,
            dialog,
            host::DialogSpec::popover(|viewport| crate::dialogs::chrome::width(640., viewport)),
            window,
            cx,
        );
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let (reload_page, export_page, clear_page, range_page, actor_page) =
            (page.clone(), page.clone(), page.clone(), page.clone(), page);
        let no_rows = self.rows.is_empty();
        let file = format!("{}_logs.json", self.group_id);
        let rows_for_json = self.rows.clone();
        let week_start = self.session.read(cx).week_start();
        let left = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                Button::new("gm-logs-refresh", t("common.actions.refresh", cx))
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon("refresh-cw")
                    .disabled(self.loading)
                    .on_click(move |_, _, cx| {
                        let _ = reload_page.update(cx, |panel, cx| {
                            panel.reload += 1;
                            panel.ensure_loaded(cx);
                        });
                    }),
            )
            .child(
                Button::new("gm-logs-json", "JSON")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon("download")
                    .disabled(no_rows)
                    .on_click(move |_, _, cx| {
                        save_json(file.clone(), Value::Array(rows_for_json.to_vec()), cx);
                    }),
            )
            .child(
                Button::new(
                    "gm-logs-export",
                    t("dialog.group_member_moderation.export_logs", cx),
                )
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("download")
                .disabled(no_rows)
                .on_click(move |_, window, cx| {
                    let _ = export_page.update(cx, |panel, cx| panel.open_export(window, cx));
                }),
            )
            .children((!self.types.is_empty()).then(|| self.type_menu(cx)))
            .children((!self.moderators.is_empty()).then(|| self.moderator_menu(cx)))
            .children(self.actor.as_ref().map(|(_, name)| {
                Button::new("gm-logs-actor", short_name(name))
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Sm)
                    .icon("shield-user")
                    .icon_end("x")
                    .disabled(self.loading)
                    .title(t(
                        "dialog.group_member_moderation.clear_moderator_filter",
                        cx,
                    ))
                    .on_click(move |_, _, cx| {
                        let _ = actor_page.update(cx, |panel, cx| panel.set_actor(None, cx));
                    })
            }))
            .children(self.target.as_ref().map(|(_, name)| {
                Button::new("gm-logs-target", name.clone())
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Sm)
                    .icon_end("x")
                    .disabled(self.loading)
                    .title(t("dialog.group_member_moderation.clear_user_filter", cx))
                    .on_click(move |_, _, cx| {
                        let _ = clear_page.update(cx, |panel, cx| panel.set_target(None, cx));
                    })
            }))
            .child(
                div()
                    .text_size(px(text::SM))
                    .text_color(theme(cx).palette().get("muted-foreground"))
                    .font_features(text_features(&["tnum"]))
                    .child(format!("{}/{}", self.shown, self.rows.len())),
            );
        let right = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(ToolbarSearch::new("gm-logs-search", &self.search))
            .child(
                DateRangeFilter::new(
                    "gm-logs-dates",
                    self.date_from.clone(),
                    self.date_to.clone(),
                    t("dialog.group_member_moderation.date_range", cx),
                    chrono::Local::now().date_naive(),
                )
                .week_start(week_start)
                .on_change(move |from, to, _, cx| {
                    let _ = range_page.update(cx, |panel, cx| {
                        panel.date_from = from;
                        panel.date_to = to;
                        panel.ensure_loaded(cx);
                        cx.notify();
                    });
                }),
            );
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(left)
            .child(right)
            .into_any_element()
    }

    fn table_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let rows_for_menu = self.rows.clone();
        let (user_page, type_page, actor_page) = (page.clone(), page.clone(), page);
        let commands = LogFilterCommands {
            only_user: Some(Rc::new(move |user, _, cx| {
                let _ = user_page.update(cx, |panel, cx| panel.set_target(Some(user), cx));
            })),
            only_type: Some(Rc::new(move |ty, _, cx| {
                let _ = type_page.update(cx, |panel, cx| panel.set_types(vec![ty], cx));
            })),
            ..Default::default()
        };
        DataTable::new("gm-logs-table", &self.table)
            .page_sizes(super::table::page_sizes(&self.session, cx))
            .empty_text(t("dialog.group.empty.no_rows", cx))
            .row_menu(move |row, cx| {
                let user_id = log_target_user_id(row);
                let kind = field(row, "eventType").to_string();
                let target = LogFilterTarget {
                    user_name: if user_id.is_empty() {
                        String::new()
                    } else {
                        log_user_name(&rows_for_menu, &user_id)
                    },
                    user_id,
                    kind_label: type_label(&kind),
                    kind,
                    ..Default::default()
                };
                let mut entries = log_filter_entries(&target, &commands, cx);
                let actor_id = field(row, "actorId").trim().to_string();
                if !actor_id.is_empty() {
                    let name = field(row, "actorDisplayName").trim();
                    let name = if name.is_empty() {
                        actor_id.clone()
                    } else {
                        name.to_string()
                    };
                    if entries.is_empty() {
                        entries.push(MenuEntry::Label(t("table.filter_action.label", cx)));
                    }
                    let label = t_with(
                        "dialog.group_member_moderation.show_moderator_actions",
                        &[("value", name.clone())],
                        cx,
                    );
                    let page = actor_page.clone();
                    entries.insert(
                        1,
                        MenuItem::new(label)
                            .on_select(move |_, cx| {
                                let user = (actor_id.clone(), name.clone());
                                let _ =
                                    page.update(cx, |panel, cx| panel.set_actor(Some(user), cx));
                            })
                            .into(),
                    );
                }
                entries
            })
            .size_full()
            .into_any_element()
    }
}

impl Render for LogsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let logs_label = t("dialog.group_member_moderation.logs", cx).to_lowercase();
        let title = t_with(
            "dialog.group.dynamic.no_value",
            &[("value", logs_label)],
            cx,
        );
        let toolbar = self.toolbar(cx);
        let body: AnyElement = if self.loading {
            loading_state(
                "gm-logs-loading",
                t("common.loading", cx),
                EmptyVariant::Panel,
                cx,
            )
            .into_any_element()
        } else if !self.error.is_empty() {
            empty_state(title, Some(&self.error), EmptyVariant::Panel, cx).into_any_element()
        } else {
            self.table_view(cx)
        };
        let _ = &self.group_name;
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(12.))
            .pt(px(16.))
            .child(toolbar)
            .child(div().flex_1().min_h_0().child(body))
    }
}

/// The filter chip's `max-w-40 truncate`: a long name cut short.
fn short_name(name: &str) -> String {
    const MAX: usize = 24;
    if name.chars().count() <= MAX {
        name.to_string()
    } else {
        name.chars().take(MAX - 1).chain(['\u{2026}']).collect()
    }
}

// ------------------------------------------------------- Export dialog

/// `GroupModerationLogsExportDialog`.
struct ExportDialog {
    rows: Rc<Vec<Value>>,
    selected: Vec<String>,
    /// The CSV of `rows` in `selected`, built when the columns change.
    content: Rc<String>,
    preview: SharedString,
}

impl ExportDialog {
    fn new(rows: Rc<Vec<Value>>) -> Self {
        let mut dialog = Self {
            rows,
            selected: EXPORT_COLUMNS.iter().map(|c| c.key.to_string()).collect(),
            content: Rc::default(),
            preview: SharedString::default(),
        };
        dialog.rebuild();
        dialog
    }

    fn rebuild(&mut self) {
        let content = build_audit_log_csv(&self.rows, &self.selected);
        self.preview = preview_of(&content).into();
        self.content = Rc::new(content);
    }
}

/// The text of a long export is cut for the preview only.
fn preview_of(content: &str) -> String {
    const PREVIEW_LINES: usize = 200;
    let mut lines = content.lines();
    let mut preview = lines
        .by_ref()
        .take(PREVIEW_LINES)
        .collect::<Vec<_>>()
        .join("\n");
    if lines.next().is_some() {
        preview.push_str("\n…");
    }
    preview
}

impl Render for ExportDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let mut columns = div().flex().flex_col().gap(px(8.));
        for column in EXPORT_COLUMNS {
            let page = cx.weak_entity();
            let key = column.key;
            columns = columns.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(text::SM))
                    .child(
                        Checkbox::new(
                            format!("gm-export-{key}"),
                            self.selected.iter().any(|s| s == key),
                        )
                        .on_change(move |checked, _, cx| {
                            let _ = page.update(cx, |d, cx| {
                                d.selected.retain(|s| s != key);
                                if checked {
                                    d.selected.push(key.to_string());
                                }
                                // The columns keep their canonical order.
                                let order = |k: &String| {
                                    EXPORT_COLUMNS.iter().position(|c| c.key == k).unwrap_or(0)
                                };
                                d.selected.sort_by_key(order);
                                d.rebuild();
                                cx.notify();
                            });
                        }),
                    )
                    .child(t(column.label_key, cx)),
            );
        }
        let copy_content = self.content.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("dialog.group_member_moderation.export_logs", cx)),
            )
            .child(columns)
            .child(
                div()
                    .id("gm-export-preview")
                    .h(px(240.))
                    .smooth_scroll_y(window, cx)
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.get("border"))
                    .p(px(8.))
                    .font_family("Consolas")
                    .text_size(px(text::XS))
                    .child(self.preview.clone()),
            )
            .child(
                div().flex().child(
                    Button::new("gm-export-copy", t("common.actions.copy", cx))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .icon("copy")
                        .disabled(self.content.is_empty())
                        .on_click(move |_, _, cx| {
                            copy_text(
                                &copy_content,
                                t("dialog.group_member_moderation.export_logs_copied", cx),
                                cx,
                            );
                        }),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_long_export_preview_is_cut() {
        assert_eq!(preview_of("a\nb"), "a\nb");
        let long = vec!["x"; 201].join("\n");
        let preview = preview_of(&long);
        assert_eq!(preview.lines().count(), 201);
        assert!(preview.ends_with("x\n\u{2026}"));
    }
}
