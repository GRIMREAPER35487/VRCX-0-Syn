//! The `moderation` page (`ModerationPage`): the type filter menu, search,
//! refresh and the column menu over the moderation table (date, type,
//! source, target and the delete action). Rows come from the moderation
//! snapshot (`refreshModerationSync` = `moderation_refresh`); deleting one
//! is `updateModerationSync` with `enabled: false`, then a refresh
//! (`useModerationRowActions`).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription,
    Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::{json, Value};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::data_table::{
    table_column_visibility_menu, Column, ColumnLabel, DataTable, DataTableState,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::{hint_tooltip, MenuItem, Tooltip};
use vrcx_0_native_kit::page::{
    loading_state, page_body, page_scaffold, page_toolbar, page_toolbar_row, toolbar_actions,
    toolbar_filter_menu, toolbar_refresh_button, toolbar_search_state, toolbar_status,
    toolbar_views, ToolbarSearch,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use crate::confusables::to_search_key;
use crate::entity::actions;
use crate::entity::modal::{confirm, Confirm};
use crate::entity::table_prefs;
use crate::entity::text::TimestampText;
use crate::feed::table_store::TableStore;
use crate::revisions::{self, ConfigSeen, Seen, Topic, Visit};
use crate::session::Session;

/// `moderationTypes` (`shared/constants/moderation.ts`).
const TYPES: [&str; 8] = [
    "block",
    "unblock",
    "mute",
    "unmute",
    "interactOn",
    "interactOff",
    "muteChat",
    "unmuteChat",
];
/// `MODERATION_TYPE_FILTERS_CONFIG_KEY`.
const TYPE_FILTERS_KEY: &str = "VRCX_playerModerationTableFilters";
/// The table's storage id (`getDataTableStorageKey('moderation')`) and the
/// columns it sorts by (`MODERATION_SORTING_COLUMN_IDS`).
const TABLE_ID: &str = "moderation";
const SORT_IDS: [&str; 5] = ["spacer", "created", "type", "action", "trailing"];

/// `RemoteModerationRow`.
#[derive(Clone, Debug, Default, PartialEq)]
struct ModerationRow {
    id: String,
    kind: String,
    source_user_id: String,
    source_display_name: String,
    target_user_id: String,
    target_display_name: String,
    created: String,
}

impl ModerationRow {
    fn from_value(v: &Value) -> Self {
        let s = |key: &str| {
            v.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        Self {
            id: s("id"),
            kind: s("type"),
            source_user_id: s("sourceUserId"),
            source_display_name: s("sourceDisplayName"),
            target_user_id: s("targetUserId"),
            target_display_name: s("targetDisplayName"),
            created: s("created"),
        }
    }

    /// `getModerationRowKey`.
    fn key(&self) -> String {
        if !self.id.is_empty() {
            return format!("{}:{}", self.id, self.kind);
        }
        [
            self.kind.as_str(),
            &self.source_user_id,
            &self.target_user_id,
            &self.created,
        ]
        .join(":")
    }

    fn source_label(&self) -> &str {
        if self.source_display_name.is_empty() {
            &self.source_user_id
        } else {
            &self.source_display_name
        }
    }

    fn target_label(&self) -> &str {
        if self.target_display_name.is_empty() {
            &self.target_user_id
        } else {
            &self.target_display_name
        }
    }
}

/// `matchesModerationSearch`.
fn matches_search(row: &ModerationRow, query: &str) -> bool {
    let query = to_search_key(query.trim());
    if query.is_empty() {
        return true;
    }
    to_search_key(&row.source_display_name).contains(&query)
        || to_search_key(&row.target_display_name).contains(&query)
}

/// `normalizeModerationSelectedTypes`.
fn normalize_types(value: Vec<String>) -> Vec<String> {
    value
        .into_iter()
        .filter(|v| TYPES.contains(&v.as_str()))
        .collect()
}

/// `parseModerationSelectedTypes`.
fn parse_types(saved: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(saved)
        .map(normalize_types)
        .unwrap_or_default()
}

/// `TYPE_LABELS`.
fn fallback_label(kind: &str) -> String {
    match kind {
        "block" => "Block",
        "unblock" => "Unblock",
        "mute" => "Mute",
        "unmute" => "Unmute",
        "interactOn" => "Interact On",
        "interactOff" => "Interact Off",
        "muteChat" => "Mute Chat",
        "unmuteChat" => "Unmute Chat",
        other => other,
    }
    .to_string()
}

/// `resolveModerationTypeLabel`.
fn type_label(kind: &str, cx: &App) -> String {
    if kind.is_empty() {
        return String::new();
    }
    let key = format!("view.moderation.filters.{kind}");
    let label = t(&key, cx).to_string();
    if !label.is_empty() && label != key {
        label
    } else {
        fallback_label(kind)
    }
}

/// `ModerationLoadStatus`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Idle,
    Running,
    Ready,
    Error,
}

/// `refreshModerationSync` as the backend call: the snapshot's rows. `force`
/// reads VRChat again instead of the snapshot kept for half an hour.
async fn refresh_rows(
    h: &DesktopRuntimeHostState,
    user_id: String,
    endpoint: String,
    force: bool,
) -> Result<Vec<ModerationRow>, String> {
    let input = serde_json::from_value(json!({ "userId": user_id, "endpoint": endpoint }))
        .map_err(|e| e.to_string())?;
    let out = if force {
        h.social().moderation_force_refresh(input).await
    } else {
        h.social().moderation_refresh(input).await
    }
    .map_err(|e| e.to_string())?;
    Ok(out
        .rows
        .iter()
        .filter_map(|r| serde_json::to_value(r).ok())
        .map(|v| ModerationRow::from_value(&v))
        .collect())
}

pub struct ModerationPage {
    session: Entity<Session>,
    search: Entity<InputState>,
    table: Entity<DataTableState<ModerationRow>>,
    /// `useModerationRows`.
    rows: Vec<ModerationRow>,
    load: Load,
    detail: String,
    request: u64,
    /// The user and endpoint the rows were requested for.
    loaded_for: Option<(String, String)>,
    /// `useModerationFilters`: the saved types are read first.
    selected_types: Vec<String>,
    filters_ready: bool,
    query: String,
    /// `deletingModerationKey`, shared with the action cells.
    deleting: Rc<RefCell<String>>,
    /// The saved column layout and sorting (`readModerationPersistedState`).
    store: TableStore,
    /// Writes of the types and the layout by the other instance of this
    /// page.
    config_seen: ConfigSeen,
    /// Blocks, mutes and the like changed elsewhere.
    moderation_seen: Seen,
    /// The page opened again: moderations made in game or on the website.
    visit: Visit,
    _subs: Vec<Subscription>,
}

impl ModerationPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = toolbar_search_state(None, window, cx);
        let deleting: Rc<RefCell<String>> = Rc::default();
        let columns = Self::columns(&session, &deleting, cx);
        let table = cx.new(|_| {
            DataTableState::new(columns, Vec::new())
                .sort_by("created", true)
                .order_lock(false)
                .same_row(|a, b| a.id == b.id)
        });
        let store = TableStore::new(TABLE_ID, &SORT_IDS, table.read(cx));
        let subs = vec![
            cx.observe(&session, |page, _, cx| page.on_session(cx)),
            cx.observe(&table, |page, table, cx| {
                page.store.changed(&table, &page.session, cx);
                page.config_seen.mark();
                cx.notify()
            }),
            cx.subscribe_in(&search, window, |page, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    if page.query != value {
                        page.query = value;
                        page.sync_table(cx);
                        cx.notify();
                    }
                }
            }),
        ];
        let config_seen = store.seen(&[TYPE_FILTERS_KEY]);
        let mut page = Self {
            session,
            search,
            table,
            rows: Vec::new(),
            load: Load::Idle,
            detail: String::new(),
            request: 0,
            loaded_for: None,
            selected_types: Vec::new(),
            filters_ready: false,
            query: String::new(),
            deleting,
            store,
            config_seen,
            moderation_seen: Seen::new(Topic::Moderation),
            visit: Visit::preloaded(Duration::from_secs(60)),
            _subs: subs,
        };
        page.on_session(cx);
        page
    }

    /// `useModerationColumns`.
    fn columns(
        session: &Entity<Session>,
        deleting: &Rc<RefCell<String>>,
        cx: &mut Context<Self>,
    ) -> Vec<Column<ModerationRow>> {
        let page = cx.entity().downgrade();
        let action_session = session.clone();
        let deleting = deleting.clone();
        vec![
            Column::new("spacer", "", 20., |_: &ModerationRow| {
                SharedString::default()
            })
            .min(0.)
            .max(20.)
            .unsortable()
            .fixed()
            .always_shown()
            .cell(|_, _, _, _| div().into_any_element()),
            // DELIBERATE: 140 (TSX 120): the short date ("Nov 24 12:02 AM")
            // runs a little wider here and was clipped at 120.
            Column::new(
                "created",
                ColumnLabel::Key("table.moderation.date"),
                140.,
                |r: &ModerationRow| SharedString::from(r.created.clone()),
            )
            .compare(|a, b| {
                let parse = |v: &str| {
                    chrono::DateTime::parse_from_rfc3339(v)
                        .ok()
                        .map(|d| d.timestamp_millis())
                };
                match (parse(&a.created), parse(&b.created)) {
                    (Some(l), Some(r)) if l != r => l.cmp(&r),
                    _ => a.id.cmp(&b.id),
                }
            })
            .cell(|row, _, _, _| {
                TimestampText::new(format!("mod-t-{}", row.key()), row.created.clone())
                    .into_any_element()
            }),
            Column::new(
                "type",
                ColumnLabel::Key("table.moderation.type"),
                140.,
                |r: &ModerationRow| SharedString::from(r.kind.clone()),
            )
            .cell(|row, _, _, cx| type_indicator(row, cx)),
            Column::new(
                "sourceDisplayName",
                ColumnLabel::Key("table.moderation.source"),
                120.,
                |r: &ModerationRow| SharedString::from(r.source_label().to_string()),
            )
            .unsortable()
            .primary()
            .cell(|row, _, _, cx| {
                user_button(
                    format!("mod-s-{}", row.key()),
                    &row.source_user_id,
                    row.source_label(),
                    false,
                    cx,
                )
            }),
            Column::new(
                "targetDisplayName",
                ColumnLabel::Key("table.moderation.target"),
                260.,
                |r: &ModerationRow| SharedString::from(r.target_label().to_string()),
            )
            .min(80.)
            .unsortable()
            .always_shown()
            .primary()
            .cell(|row, _, _, cx| {
                user_button(
                    format!("mod-g-{}", row.key()),
                    &row.target_user_id,
                    row.target_label(),
                    true,
                    cx,
                )
            }),
            Column::new(
                "action",
                ColumnLabel::Key("table.moderation.action"),
                80.,
                |r: &ModerationRow| SharedString::from(r.key()),
            )
            .min(80.)
            .max(80.)
            .unsortable()
            .cell(move |row, _, window, cx| {
                let key = row.key();
                let current = action_session.read(cx).user_id.to_string();
                let can_delete = !current.is_empty() && row.source_user_id == current;
                if !can_delete {
                    return div().into_any_element();
                }
                let deleting_now = *deleting.borrow() == key;
                let shift = window.modifiers().shift;
                let p = theme(cx).palette().clone();
                let (page, row) = (page.clone(), row.clone());
                let color = if shift {
                    p.get("destructive")
                } else {
                    p.get("muted-foreground")
                };
                let button = Button::new(format!("mod-del-{key}"), "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconXsMd)
                    .icon(if shift { "x" } else { "trash-2" })
                    .text_color(color)
                    .loading(deleting_now)
                    .disabled(deleting_now)
                    .on_click(move |_, window, cx| {
                        let skip = window.modifiers().shift;
                        let row = row.clone();
                        let _ = page.update(cx, |p, cx| p.delete_moderation(row, skip, window, cx));
                    });
                div()
                    .flex()
                    .justify_end()
                    .child(hint_tooltip(
                        format!("mod-del-tip-{key}"),
                        button,
                        t("common.actions.delete", cx),
                    ))
                    .into_any_element()
            }),
            Column::new("trailing", "", 5., |_: &ModerationRow| {
                SharedString::default()
            })
            .min(5.)
            .max(5.)
            .unsortable()
            .fixed()
            .always_shown()
            .cell(|_, _, _, _| div().into_any_element()),
        ]
    }

    fn user_and_endpoint(&self, cx: &App) -> Option<(String, String)> {
        let s = self.session.read(cx);
        (s.ready() && !s.user_id.is_empty()).then(|| (s.user_id.to_string(), s.endpoint.clone()))
    }

    /// Loads once signed in (after reading the saved type filters) and
    /// again for a new user or endpoint.
    fn on_session(&mut self, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        if !session.ready() || session.preferences.is_null() {
            return;
        }
        if !self.filters_ready {
            self.read_saved_state(cx);
            return;
        }
        let current = self.user_and_endpoint(cx);
        if self.loaded_for != current {
            self.refresh(false, cx);
        }
    }

    /// `useModerationFilters`' hydrate and the hidden columns.
    fn read_saved_state(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.filters_ready = true;
        let saved_table = self.store.read(&self.session, cx);
        cx.spawn(async move |this, cx| {
            let values = table_prefs::load_config(&backend).await;
            let get = |key: &str| table_prefs::config_value(&values, key);
            let types = parse_types(&get(TYPE_FILTERS_KEY).unwrap_or_else(|| "[]".into()));
            let saved = match saved_table {
                Some(read) => read.await,
                None => Value::Null,
            };
            let _ = this.update(cx, |page, cx| {
                page.selected_types = types;
                page.table.update(cx, |t, _| {
                    let size = t.rows_per_page();
                    page.store.apply(&saved, &[size], size, t);
                });
                page.on_session(cx);
                page.sync_table(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn save_types(&mut self, cx: &mut Context<Self>) {
        if !self.filters_ready {
            return;
        }
        let json = serde_json::to_string(&self.selected_types).unwrap_or_else(|_| "[]".into());
        self.session
            .update(cx, |s, cx| s.set_config(vec![(TYPE_FILTERS_KEY, json)], cx));
        self.config_seen.mark();
    }

    /// `toggle` of `ModerationTypeFilterDropdown`.
    fn toggle_type(&mut self, kind: &str, cx: &mut Context<Self>) {
        let mut next = self.selected_types.clone();
        match next.iter().position(|t| t == kind) {
            Some(i) => {
                next.remove(i);
            }
            None => next.push(kind.to_string()),
        }
        self.selected_types = normalize_types(next);
        self.save_types(cx);
        self.sync_table(cx);
        cx.notify();
    }

    /// `filteredRows`: the loaded rows the type filters and search keep.
    fn sync_table(&mut self, cx: &mut Context<Self>) {
        let active = &self.selected_types;
        let rows: Vec<ModerationRow> = self
            .rows
            .iter()
            .filter(|r| {
                (active.is_empty() || active.contains(&r.kind)) && matches_search(r, &self.query)
            })
            .cloned()
            .collect();
        self.table.update(cx, |t, _| t.set_rows(rows));
    }

    /// `useModerationRows`' effect and `refresh`. `force` is the Refresh
    /// button.
    fn refresh(&mut self, force: bool, cx: &mut Context<Self>) {
        self.request += 1;
        let request = self.request;
        let current = self.user_and_endpoint(cx);
        // Rows of the same account may stay while it loads.
        let keep = self.loaded_for == current;
        self.loaded_for = current.clone();
        let (Some((user, endpoint)), Some(backend)) =
            (current, self.session.read(cx).backend.clone())
        else {
            self.rows.clear();
            self.load = Load::Idle;
            self.detail =
                "No authenticated user is available for the moderation snapshot.".to_string();
            self.sync_table(cx);
            cx.notify();
            return;
        };
        self.load = Load::Running;
        self.detail.clear();
        self.visit.mark();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move { refresh_rows(&h, user, endpoint, force).await })
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                // Asked for by hand, so its failure is told.
                if let (true, Some(Err(message))) = (force, &result) {
                    let fallback = "view.moderation.error.moderation_snapshot_failed_to_load";
                    let text = actions::error_text(message, fallback, cx);
                    actions::toast(ToastKind::Error, text, cx);
                }
                match result {
                    Some(Ok(rows)) => {
                        page.rows = rows;
                        page.load = Load::Ready;
                    }
                    // A failed reload keeps what is shown.
                    _ if keep && !page.rows.is_empty() => page.load = Load::Ready,
                    _ => {
                        page.rows.clear();
                        page.load = Load::Error;
                    }
                }
                page.detail.clear();
                page.sync_table(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `handleDeleteModeration`: confirms (unless Shift was held), turns the
    /// moderation off and reloads the snapshot.
    fn delete_moderation(
        &mut self,
        row: ModerationRow,
        skip_confirm: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((owner, endpoint)) = self.user_and_endpoint(cx) else {
            return;
        };
        if row.source_user_id != owner {
            return;
        }
        let description = format!("Continue? Moderation {}", row.kind)
            .trim()
            .to_string();
        let page = cx.entity().downgrade();
        let run = move |cx: &mut App| {
            let _ = page.update(cx, |p, cx| p.run_delete(row, owner, endpoint, cx));
        };
        if skip_confirm {
            return run(cx);
        }
        let options = Confirm {
            details: String::new(),
            title: t("common.actions.confirm", cx).to_string(),
            description,
            confirm_text: t("common.actions.delete", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        confirm(
            options,
            move |ok, _, cx| {
                if ok {
                    run(cx)
                }
            },
            window,
            cx,
        );
    }

    /// The body of `handleDeleteModeration` after the confirmation: the
    /// signed-in user and endpoint must still be the ones it started for.
    fn run_delete(
        &mut self,
        row: ModerationRow,
        owner: String,
        endpoint: String,
        cx: &mut Context<Self>,
    ) {
        if self.user_and_endpoint(cx) != Some((owner.clone(), endpoint.clone())) {
            return;
        }
        if row.target_user_id.is_empty() || row.kind.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let key = row.key();
        *self.deleting.borrow_mut() = key.clone();
        cx.notify();
        let input = json!({
            "targetUserId": row.target_user_id,
            "targetDisplayName": row.target_label(),
            "type": row.kind,
            "enabled": false,
        });
        let (user, ep) = (owner.clone(), endpoint.clone());
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                    h.social()
                        .moderation_update(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok::<_, String>(refresh_rows(&h, user, ep, false).await)
                })
                .await;
            // The delete went through, whether or not the rows read back.
            let deleted = matches!(result, Some(Ok(_)));
            let result = result.map(|r| r.and_then(std::convert::identity));
            let _ = this.update(cx, |page, cx| {
                if deleted {
                    revisions::bump(Topic::Moderation, cx);
                    // The rows below are read after the delete.
                    if matches!(result, Some(Ok(_))) {
                        page.moderation_seen.mark();
                    }
                }
                {
                    let mut deleting = page.deleting.borrow_mut();
                    if *deleting == key {
                        deleting.clear();
                    }
                }
                // The user or endpoint changed while it ran: leave the
                // new session's rows alone.
                if page.user_and_endpoint(cx) == Some((owner, endpoint)) {
                    match result {
                        Some(Ok(rows)) => {
                            page.rows = rows;
                            page.detail = t_with(
                                "view.moderation.dynamic.deleted_value_for_value",
                                &[
                                    (
                                        "value",
                                        if row.kind.is_empty() {
                                            "moderation".to_string()
                                        } else {
                                            row.kind.clone()
                                        },
                                    ),
                                    ("value2", row.target_label().to_string()),
                                ],
                                cx,
                            )
                            .to_string();
                            page.sync_table(cx);
                        }
                        Some(Err(message)) => page.detail = message,
                        None => page.detail = "Failed to delete moderation.".to_string(),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// `ModerationTypeIndicator`: the type's icon and label, the label in a
/// tooltip.
fn type_indicator(row: &ModerationRow, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let amber: gpui::Hsla = gpui::rgb(0xf59e0b).into();
    let muted = p.get("muted-foreground");
    // `MODERATION_TYPE_META`.
    let meta = match row.kind.as_str() {
        "block" => Some(("ban", p.get("destructive"))),
        "unblock" => Some(("user-round-check", muted)),
        "mute" => Some(("volume-x", amber)),
        "unmute" => Some(("volume-2", muted)),
        "muteChat" => Some(("message-square-x", amber)),
        "unmuteChat" => Some(("message-square", muted)),
        "interactOff" => Some(("hand", amber)),
        "interactOn" => Some(("hand", muted)),
        _ => None,
    };
    let label = type_label(&row.kind, cx);
    Tooltip::new(
        format!("mod-ty-{}", row.key()),
        div()
            .flex()
            .w_full()
            .min_w(px(0.))
            .items_center()
            .gap(px(6.))
            .children(meta.map(|(name, color)| icon(name, 14., color)))
            .child(
                div()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(text::SM))
                    .text_color(p.get("content-primary").opacity(0.8))
                    .child(label.clone()),
            ),
        label,
    )
    .intent()
    .into_any_element()
}

/// The source and target cells: the name as a link that opens the user
/// (`onOpenUser`); `wrap` lets the target break over lines.
fn user_button(id: String, user_id: &str, label: &str, wrap: bool, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let (uid, title) = (user_id.to_string(), label.to_string());
    div()
        .id(SharedString::from(id))
        .w_full()
        .min_w(px(0.))
        .pr(px(10.))
        .text_size(px(text::SM))
        .font_weight(FontWeight::MEDIUM)
        .when(!wrap, |el| el.truncate())
        .when(user_id.is_empty(), |el| el.opacity(0.5))
        .when(!user_id.is_empty(), |el| {
            el.cursor_pointer()
                .hover(|s| s.text_color(p.get("content-primary")))
                .on_click(move |_, window, cx| {
                    actions::open_user((uid.clone(), title.clone()), window, cx)
                })
        })
        .child(label.to_string())
        .into_any_element()
}

// ---------------------------------------------------------------- Drawing

impl ModerationPage {
    /// `ModerationPageToolbar`.
    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.entity().downgrade();

        // `ModerationTypeFilterDropdown`.
        let mut types = toolbar_filter_menu("mod-types", self.selected_types.len(), cx);
        for kind in TYPES {
            let page = page.clone();
            types = types.entry(
                MenuItem::new(type_label(kind, cx))
                    .checked(self.selected_types.iter().any(|t| t == kind))
                    .keep_open()
                    .on_select(move |_, cx| {
                        let _ = page.update(cx, |p, cx| p.toggle_type(kind, cx));
                    }),
            );
        }

        let refresh = toolbar_refresh_button(
            "mod-refresh",
            self.load == Load::Running,
            self.user_and_endpoint(cx).is_none(),
            move |_, cx| {
                let _ = page.update(cx, |p, cx| p.refresh(true, cx));
            },
            cx,
        );
        let columns = table_column_visibility_menu("mod-columns", &self.table, cx);

        page_toolbar()
            .child(
                page_toolbar_row()
                    .child(toolbar_views().child(types))
                    .child(ToolbarSearch::new("mod-search", &self.search))
                    .child(toolbar_actions().child(refresh).children(columns)),
            )
            .when(!self.detail.is_empty(), |el| {
                el.child(toolbar_status(self.detail.clone(), cx))
            })
            .into_any_element()
    }

    /// `ModerationEmptyState`.
    fn empty_state(title: SharedString, description: SharedString) -> Empty {
        Empty::new(title)
            .variant(EmptyVariant::Table)
            .description(description)
    }

    /// `ModerationVirtualList`.
    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.session.read(cx);
        let striped = s.pref_bool("dataTableStriped", false);
        let compact = s.pref_str("tableDensity") == "compact";
        self.table.update(cx, |t, _| t.set_compact(compact));
        let count = self.table.read(cx).rows().len();
        let footer = format!(
            "{count} {} · {}",
            t(
                if count == 1 {
                    "view.moderation.label.moderation_row"
                } else {
                    "view.moderation.label.moderation_rows"
                },
                cx
            ),
            t("common.no_more", cx)
        );
        let muted = theme(cx).palette().get("muted-foreground");
        DataTable::new("moderation-table", &self.table)
            .virtualized()
            .unpaginated()
            .back_to_top(t("view.moderation.label.back_to_top", cx))
            .striped(striped)
            .empty(Self::empty_state(
                t(
                    "view.moderation.empty.no_moderation_rows_match_the_current_filters",
                    cx,
                ),
                t(
                    "view.moderation.label.broaden_the_type_filters_or_search_query_to_see_more_results",
                    cx,
                ),
            ))
            .footer_start(
                div()
                    .text_size(px(text::SM))
                    .text_color(muted)
                    .child(footer),
            )
            .size_full()
            .into_any_element()
    }
}

impl Render for ModerationPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.filters_ready && self.config_seen.changed() {
            self.read_saved_state(cx);
        }
        let changed = self.moderation_seen.changed();
        let reopened = self.visit.reopened() && self.load != Load::Running;
        if (changed || reopened) && self.loaded_for.is_some() {
            self.refresh(false, cx);
        }
        let toolbar = self.toolbar(cx);
        let is_loading = self.load == Load::Running && self.rows.is_empty();
        let is_error = self.load == Load::Error && self.rows.is_empty();
        let body = if is_loading {
            loading_state(
                "mod-loading",
                t(
                    "view.moderation.loading.loading_the_moderation_snapshot",
                    cx,
                ),
                EmptyVariant::Table,
                cx,
            )
            .into_any_element()
        } else if is_error {
            Self::empty_state(
                t(
                    "view.moderation.error.moderation_snapshot_failed_to_load",
                    cx,
                ),
                if self.detail.is_empty() {
                    "The moderation request did not complete.".into()
                } else {
                    self.detail.clone().into()
                },
            )
            .into_any_element()
        } else {
            self.list(cx)
        };
        // `useShiftKeyHeld`: the delete buttons turn into "skip the
        // confirmation" crosses while Shift is down.
        div()
            .size_full()
            .on_modifiers_changed(cx.listener(|_, _, _, cx| cx.notify()))
            .child(
                page_scaffold(false)
                    .child(toolbar)
                    .child(page_body().child(body)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, kind: &str) -> ModerationRow {
        ModerationRow {
            id: id.into(),
            kind: kind.into(),
            source_user_id: "usr_a".into(),
            source_display_name: "Alice".into(),
            target_user_id: "usr_b".into(),
            target_display_name: "Bob".into(),
            created: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn row_key_uses_id_then_the_fields() {
        assert_eq!(row("pmod_1", "block").key(), "pmod_1:block");
        assert_eq!(
            row("", "mute").key(),
            "mute:usr_a:usr_b:2026-01-01T00:00:00Z"
        );
    }

    #[test]
    fn search_matches_either_name() {
        let r = row("1", "block");
        assert!(matches_search(&r, ""));
        assert!(matches_search(&r, " ali "));
        assert!(matches_search(&r, "BOB"));
        assert!(!matches_search(&r, "carol"));
    }

    #[test]
    fn saved_types_keep_only_known_ones() {
        assert_eq!(parse_types(r#"["block","nope","mute"]"#), ["block", "mute"]);
        assert!(parse_types("not json").is_empty());
    }
}
