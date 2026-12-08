//! The `dashboard-<id>` pages (`DashboardPage.tsx`): a user dashboard of
//! rows of widget and page panels, with an editor to arrange them.
//!
//! The dashboards live in `VRCX_dashboardConfigs`, which the session keeps
//! (`dashboards_raw`) and the nav reads; every change goes back through
//! `Session::set_nav_config`, so the nav follows.

mod editor;
mod feed_widget;
mod game_log_widget;
mod instance_widget;
mod model;
mod panels;
pub(crate) mod selector;
mod widget;
mod workspace;

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, Global, SharedString,
    Subscription, Task, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::{Map, Value};
use vrcx_0_contracts::resolve_config_key;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::layout::Empty;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::overlay::Tooltip;
use vrcx_0_native_kit::page::page_scaffold;
use vrcx_0_native_kit::panels::{ResizablePanelGroup, ResizableState, ToastKind};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, radius_xl, text, theme};

use self::editor::Editor;
use self::model::{
    clone_dashboard_rows, dashboards_json, load_dashboards, row_key, widget_panel_value, Category,
    Dashboard, Direction, Panel, Row,
};
use self::panels::{Frame, Panels};
use self::widget::Updater;
use crate::entity::actions;
use crate::entity::modal::{self, Confirm};
use crate::nav;
use crate::session::Session;

/// Where the panels' split sizes are kept (react-resizable-panels'
/// `autoSaveId` storage in the WebView).
const LAYOUTS_KEY: &str = "VRCX_dashboardPanelLayouts";
const SAVE_DELAY: Duration = Duration::from_millis(400);
/// `minSize` of a row, and of a panel in a split row.
const ROW_MIN: f32 = 10.;
const PANEL_MIN: f32 = 20.;

/// `dashboardStore.editingDashboardId`: the dashboard to open in the
/// editor once its page shows.
#[derive(Default)]
struct PendingEdit(Option<String>);

impl Global for PendingEdit {}

/// `setEditingDashboardId`: the page of `id` opens in the editor.
pub fn request_edit(id: &str, cx: &mut App) {
    cx.set_global(PendingEdit(Some(id.to_string())));
}

pub struct DashboardPage {
    session: Entity<Session>,
    /// The route's dashboard id.
    id: String,
    /// `dashboards_raw` as parsed.
    raw: String,
    dashboards: Vec<Dashboard>,
    editor: Editor,
    panels: Panels,
    /// The selected panel (row, panel) of the editor.
    selected: Option<(usize, usize)>,
    /// Which add-row control shows its options.
    add_open: Option<usize>,
    /// A panel whose selector opens on the next frame (after add-row).
    pending_selector: Option<(usize, usize)>,
    name_input: Entity<InputState>,
    name_synced: bool,
    /// Split states by layout id, and the sizes last stored for each.
    layouts: HashMap<String, Entity<ResizableState>>,
    known_layouts: HashMap<String, Vec<f32>>,
    layouts_requested: bool,
    layouts_loaded: bool,
    save_task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl DashboardPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("view.dashboard.label.dashboard_name", cx))
        });
        let subs = vec![
            cx.observe(&session, |page, _, cx| {
                page.sync(cx);
                cx.notify();
            }),
            cx.subscribe_in(
                &name_input,
                window,
                |page, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) && page.name_synced {
                        page.editor.edit_name = input.read(cx).value().to_string();
                        cx.notify();
                    }
                },
            ),
        ];
        let mut page = Self {
            panels: Panels::new(session.clone()),
            session,
            id: String::new(),
            raw: String::new(),
            dashboards: Vec::new(),
            editor: Editor::default(),
            selected: None,
            add_open: None,
            pending_selector: None,
            name_input,
            name_synced: false,
            layouts: HashMap::new(),
            known_layouts: HashMap::new(),
            layouts_requested: false,
            layouts_loaded: false,
            save_task: None,
            _subs: subs,
        };
        page.sync(cx);
        page
    }

    /// The route's dashboard id, set before each render.
    pub fn set_dashboard(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.id != id {
            self.id = id.to_string();
            // `previousDashboardIdRef`: a page change leaves editing.
            self.editor.is_editing = false;
            self.selected = None;
            self.add_open = None;
            self.pending_selector = None;
            let current = self.current().cloned();
            self.editor.reset(current.as_ref());
        }
        self.consume_edit_request(cx);
    }

    fn current(&self) -> Option<&Dashboard> {
        self.dashboards.iter().find(|d| d.id == self.id)
    }

    fn loaded(&self, cx: &App) -> bool {
        !self.session.read(cx).nav.is_empty()
    }

    /// `useDashboardStoreState`: the stored dashboards, parsed again when
    /// they change; the draft follows the dashboard while not editing.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let raw = self.session.read(cx).dashboards_raw.clone();
        if raw != self.raw {
            self.raw = raw;
            self.dashboards = load_dashboards(&self.raw);
            let current = self.current().cloned();
            if current.is_none() {
                self.editor.is_editing = false;
            }
            if !self.editor.is_editing {
                self.editor.reset(current.as_ref());
            }
        }
        if !self.layouts_requested && self.loaded(cx) {
            self.read_layouts(cx);
        }
        self.consume_edit_request(cx);
    }

    /// `consumeEditingDashboardId`.
    fn consume_edit_request(&mut self, cx: &mut Context<Self>) {
        if self.id.is_empty() || !self.loaded(cx) || self.current().is_none() {
            return;
        }
        let wanted = cx
            .try_global::<PendingEdit>()
            .and_then(|p| p.0.clone())
            .is_some_and(|id| id == self.id);
        if wanted {
            cx.set_global(PendingEdit(None));
            self.begin_edit();
        }
    }

    // ------------------------------------------------------------ Storage

    /// Stores `dashboards` as the config (and the nav's copy of it).
    fn store(&mut self, dashboards: &[Dashboard], cx: &mut Context<Self>) {
        let json = dashboards_json(dashboards);
        self.session
            .update(cx, |s, cx| s.set_nav_config(None, Some(json), cx));
    }

    /// `updateDashboard(id, { name?, rows })`.
    fn update_current(
        &mut self,
        name: Option<String>,
        rows: Vec<Row>,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut dashboards = self.dashboards.clone();
        let Some(entry) = dashboards.iter_mut().find(|d| d.id == self.id) else {
            return false;
        };
        if let Some(name) = name {
            entry.name = name;
        }
        entry.rows = rows;
        self.store(&dashboards, cx);
        true
    }

    // ------------------------------------------------------------ Actions

    fn begin_edit(&mut self) {
        let current = self.current().cloned();
        self.editor.reset(current.as_ref());
        self.editor.is_editing = true;
        self.name_synced = false;
        self.selected = None;
        self.add_open = None;
    }

    /// `cancelEditing`.
    fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        self.editor.is_editing = false;
        let current = self.current().cloned();
        self.editor.reset(current.as_ref());
        self.selected = None;
        cx.notify();
    }

    /// `handleSave`.
    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(current) = self.current().cloned() else {
            return;
        };
        let fallback = t("dashboard.default_name", cx).to_string();
        let Some((name, rows)) = self.editor.saved(&current, &fallback) else {
            return;
        };
        self.editor.is_saving = true;
        if self.update_current(Some(name), rows, cx) {
            self.editor.is_editing = false;
            actions::toast(
                ToastKind::Success,
                t("view.dashboard.success.dashboard_saved", cx),
                cx,
            );
        } else {
            actions::toast(
                ToastKind::Error,
                t("view.dashboard.error.dashboard_not_found", cx),
                cx,
            );
        }
        self.editor.is_saving = false;
        cx.notify();
    }

    /// `updateLivePanel`: a widget's edited config, stored at once.
    fn update_live_panel(
        &mut self,
        row: usize,
        panel: usize,
        next: Option<Panel>,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.current() else {
            return;
        };
        if current.rows.get(row).is_none() {
            return;
        }
        let value = Value::Array(current.rows.iter().map(Row::to_value).collect());
        let mut rows = clone_dashboard_rows(&value);
        let Some(target) = rows.get_mut(row) else {
            return;
        };
        while target.panels.len() <= panel {
            target.panels.push(None);
        }
        target.panels[panel] = next;
        self.update_current(None, rows, cx);
        cx.notify();
    }

    /// `deleteCurrentDashboard`.
    fn delete_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.current().cloned() else {
            return;
        };
        let fallback = self
            .dashboards
            .iter()
            .find(|d| d.id != current.id)
            .map(|d| d.id.clone());
        let options = Confirm {
            title: t("view.dashboard.modal.delete_dashboard", cx).to_string(),
            description: t(
                "view.dashboard.modal.this_removes_the_dashboard_definition_from_the_s",
                cx,
            )
            .to_string(),
            destructive: true,
            confirm_text: t("common.actions.delete", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
        };
        let page = cx.weak_entity();
        modal::confirm(
            options,
            move |ok, window, cx| {
                if !ok {
                    return;
                }
                let _ = page.update(cx, |page, cx| {
                    let id = current.id.clone();
                    page.session.update(cx, |s, cx| {
                        let json = nav::remove_dashboard(&s.dashboards_raw, &id);
                        s.set_nav_config(None, Some(json), cx);
                    });
                    page.editor.is_editing = false;
                    let route = match fallback {
                        Some(id) => format!("dashboard-{id}"),
                        None => "feed".to_string(),
                    };
                    actions::navigate(route, window, cx);
                });
            },
            window,
            cx,
        );
    }

    /// `createNewDashboard`: an empty dashboard, opened in the editor.
    fn create_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = t("dashboard.default_name", cx).to_string();
        let id = self.session.update(cx, |s, cx| {
            let (id, json) = nav::add_dashboard(&s.dashboards_raw, &name);
            s.set_nav_config(None, Some(json), cx);
            id
        });
        request_edit(&id, cx);
        actions::navigate(format!("dashboard-{id}"), window, cx);
    }

    // ------------------------------------------------------------ Layouts

    /// The saved split sizes (`useDefaultLayout`'s storage).
    fn read_layouts(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.layouts_requested = true;
        cx.spawn(async move |this, cx| {
            let values = backend
                .call(|h| h.local_data().config_list_values())
                .await
                .and_then(Result::ok)
                .unwrap_or_default();
            let key = resolve_config_key(LAYOUTS_KEY);
            let saved: HashMap<String, Vec<f32>> = values
                .iter()
                .find(|e| e.key == key)
                .and_then(|e| serde_json::from_str::<Map<String, Value>>(&e.value).ok())
                .map(|map| {
                    map.into_iter()
                        .filter_map(|(id, sizes)| {
                            let sizes: Vec<f32> = sizes
                                .as_array()?
                                .iter()
                                .filter_map(|v| v.as_f64().map(|v| v as f32))
                                .collect();
                            Some((id, sizes))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let _ = this.update(cx, |page, cx| {
                page.known_layouts = saved;
                page.layouts_loaded = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// The split of layout `id` with `count` panels, restored when its
    /// saved sizes fit.
    fn layout_state(
        &mut self,
        id: &str,
        count: usize,
        min: f32,
        cx: &mut Context<Self>,
    ) -> Entity<ResizableState> {
        if let Some(state) = self.layouts.get(id) {
            return state.clone();
        }
        let sizes = self
            .known_layouts
            .get(id)
            .filter(|s| s.len() == count && s.iter().all(|v| v.is_finite() && *v >= 0.))
            .cloned()
            .unwrap_or_else(|| vec![100. / count.max(1) as f32; count]);
        let state = cx.new(|_| ResizableState::new(sizes.clone()).min_size(min));
        self.known_layouts.insert(id.to_string(), sizes);
        self.subscribe(&state, cx);
        self.layouts.insert(id.to_string(), state.clone());
        state
    }

    fn subscribe(&mut self, state: &Entity<ResizableState>, cx: &mut Context<Self>) {
        let sub = cx.observe(state, |page, _, cx| {
            page.layouts_changed(cx);
            cx.notify();
        });
        self._subs.push(sub);
    }

    /// `onLayoutChanged`: store the sizes that moved (debounced).
    fn layouts_changed(&mut self, cx: &mut Context<Self>) {
        let mut moved = false;
        for (id, state) in &self.layouts {
            let sizes = state.read(cx).sizes();
            let known = self.known_layouts.get(id);
            let same = known.is_some_and(|k| {
                k.len() == sizes.len() && k.iter().zip(&sizes).all(|(a, b)| (a - b).abs() < 0.05)
            });
            if !same {
                self.known_layouts.insert(id.clone(), sizes);
                moved = true;
            }
        }
        if !moved {
            return;
        }
        let map: Map<String, Value> = self
            .known_layouts
            .iter()
            .map(|(id, sizes)| {
                (
                    id.clone(),
                    Value::Array(
                        sizes
                            .iter()
                            .map(|s| Value::from(f64::from((s * 100.).round() / 100.)))
                            .collect(),
                    ),
                )
            })
            .collect();
        let json = Value::Object(map).to_string();
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let _ = this.update(cx, |page, cx| {
                page.session
                    .update(cx, |s, cx| s.set_config(vec![(LAYOUTS_KEY, json)], cx));
            });
        }));
    }

    // ------------------------------------------------------------ Render

    /// A `Card` of the loading and missing states: the dashboard icon and
    /// title, a description and `content`.
    fn status_card(
        &self,
        description: SharedString,
        content: Option<AnyElement>,
        cx: &App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        page_scaffold(false)
            .gap(px(24.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .gap(px(16.))
                    .py(px(16.))
                    .rounded(radius_xl())
                    .border_1()
                    .border_color(p.alpha("foreground", 10.))
                    .bg(p.get("card"))
                    .text_color(p.get("card-foreground"))
                    .text_size(px(text::SM))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .px(px(16.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .text_size(px(text::BASE))
                                    .line_height(px(22.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(icon("layout-dashboard", 20., p.get("card-foreground")))
                                    .child(t("dashboard.default_name", cx)),
                            )
                            .child(
                                div()
                                    .text_color(p.get("muted-foreground"))
                                    .child(description),
                            ),
                    )
                    .children(content.map(|c| div().px(px(16.)).child(c))),
            )
            .into_any_element()
    }

    /// The missing-dashboard card's buttons.
    fn missing_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let first = self.dashboards.first().map(|d| d.id.clone());
        let secondary = match first {
            Some(id) => Button::new(
                "dashboard-open-first",
                t("view.dashboard.action.open_first_dashboard", cx),
            )
            .variant(ButtonVariant::Outline)
            .on_click(move |_, window, cx| {
                actions::navigate(format!("dashboard-{id}"), window, cx);
            }),
            None => Button::new(
                "dashboard-back-to-feed",
                t("view.dashboard.action.back_to_feed", cx),
            )
            .variant(ButtonVariant::Outline)
            .on_click(|_, window, cx| actions::navigate("feed".into(), window, cx)),
        };
        div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(
                Button::new("dashboard-new", t("dashboard.new_dashboard", cx))
                    .icon("plus")
                    .on_click(cx.listener(|page, _, window, cx| page.create_new(window, cx))),
            )
            .child(secondary)
            .into_any_element()
    }

    /// The editing toolbar: the name, delete, Cancel and Save.
    fn edit_toolbar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        if !self.name_synced {
            let name = self.editor.edit_name.clone();
            self.name_input
                .update(cx, |input, cx| input.set_value(name, window, cx));
            self.name_synced = true;
        }
        let current = self.current().cloned();
        let dirty = self.editor.is_dirty(current.as_ref());
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("card"))
            .child(
                TextInput::new(&self.name_input)
                    .compact(32., text::SM, 20.)
                    .width(256.),
            )
            .child(Tooltip::new(
                "dashboard-delete-tip",
                Button::new("dashboard-delete", "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconSm)
                    .icon("trash-2")
                    .text_color(p.get("muted-foreground"))
                    .hover_text_color(p.get("destructive"))
                    .on_click(cx.listener(|page, _, window, cx| page.delete_current(window, cx))),
                t("common.actions.delete", cx),
            ))
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .gap(px(8.))
                    .child(
                        Button::new("dashboard-cancel", t("common.actions.cancel", cx))
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Sm)
                            .icon("x")
                            .on_click(cx.listener(|page, _, _, cx| page.cancel_edit(cx))),
                    )
                    .child(
                        Button::new("dashboard-save", t("common.actions.save", cx))
                            .size(ButtonSize::Sm)
                            .icon("save")
                            .disabled(self.editor.is_saving || !dirty)
                            .on_click(cx.listener(|page, _, _, cx| page.save(cx))),
                    ),
            )
            .into_any_element()
    }

    /// `DashboardReadRow`: one or two panels.
    fn read_row(
        &mut self,
        row_index: usize,
        row: &Row,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = row_key(row);
        let panels: Vec<Option<Panel>> = row.panels.iter().take(2).cloned().collect();
        let direction = if row.direction == Direction::Vertical {
            Direction::Vertical
        } else {
            Direction::Horizontal
        };
        let mut views = Vec::new();
        for (index, panel) in panels.iter().enumerate() {
            let updater: Option<Updater> = panel
                .as_ref()
                .and_then(|p| model::panel_definition(p.key()))
                .filter(|def| def.category == Category::Widget)
                .map(|def| {
                    let page = cx.weak_entity();
                    let key = def.key;
                    Rc::new(move |config: model::Config, _: &mut Window, cx: &mut App| {
                        let _ = page.update(cx, |page, cx| {
                            page.update_live_panel(
                                row_index,
                                index,
                                Some(widget_panel_value(key, &config)),
                                cx,
                            );
                        });
                    }) as Updater
                });
            let slot = format!("read-{}-{key}-{index}", self.id);
            let view =
                self.panels
                    .render(&slot, panel.as_ref(), updater, Frame::Docked, window, cx);
            views.push(
                div()
                    .size_full()
                    .min_h(px(180.))
                    .min_w_0()
                    .child(view)
                    .into_any_element(),
            );
        }
        let content: AnyElement = if views.len() == 2 {
            let id = format!("dashboard-{}-row-{key}", self.id);
            let state = self.layout_state(&id, 2, PANEL_MIN, cx);
            let mut group = ResizablePanelGroup::new(SharedString::from(id), &state);
            if direction == Direction::Vertical {
                group = group.vertical();
            }
            let second = views.pop();
            let first = views.pop();
            group
                .panel(first.unwrap_or_else(|| div().into_any_element()))
                .handle(false)
                .panel(second.unwrap_or_else(|| div().into_any_element()))
                .size_full()
                .min_h(px(180.))
                .into_any_element()
        } else {
            views
                .pop()
                .unwrap_or_else(|| div().size_full().min_h(px(180.)).into_any_element())
        };
        div()
            .relative()
            .size_full()
            .min_h(px(180.))
            .child(content)
            .into_any_element()
    }

    /// The read view: the rows in a vertical resizable group.
    fn read_view(
        &mut self,
        dashboard: &Dashboard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let count = dashboard.rows.len();
        let keys: Vec<String> = dashboard.rows.iter().map(row_key).collect();
        let id = format!("dashboard-{}-rows-{}", dashboard.id, keys.join("+"));
        let state = self.layout_state(&id, count, ROW_MIN, cx);
        let mut group = ResizablePanelGroup::new(SharedString::from(id), &state).vertical();
        for (index, row) in dashboard.rows.iter().enumerate() {
            let view = self.read_row(index, row, window, cx);
            group = group.panel(view);
            if index + 1 < count {
                group = group.handle(false);
            }
        }
        div()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .rounded(radius_md())
            .border_2()
            .border_color(p.get("border"))
            .bg(p.get("card"))
            .child(group.size_full())
            .into_any_element()
    }
}

impl Render for DashboardPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync(cx);
        if !self.loaded(cx) {
            return self.status_card(
                t("view.dashboard.loading.loading_dashboard_configuration", cx),
                None,
                cx,
            );
        }
        let Some(dashboard) = self.current().cloned() else {
            let description = if self.dashboards.is_empty() {
                t(
                    "view.dashboard.empty.no_dashboard_definitions_are_stored_yet",
                    cx,
                )
            } else {
                t(
                    "view.dashboard.empty.that_dashboard_no_longer_exists_in_the_stored_config",
                    cx,
                )
            };
            let buttons = self.missing_actions(cx);
            return self.status_card(description, Some(buttons), cx);
        };

        self.panels.begin();
        let editing = self.editor.is_editing;
        let toolbar = editing.then(|| self.edit_toolbar(window, cx));
        let body: AnyElement = if editing {
            self.render_workspace(window, cx)
        } else if !dashboard.rows.is_empty() {
            if self.layouts_loaded {
                self.read_view(&dashboard, window, cx)
            } else {
                div().flex_1().into_any_element()
            }
        } else {
            Empty::new(t("empty_state.dashboard_title", cx))
                .icon("layout-dashboard")
                .description(t("empty_state.dashboard_description", cx))
                .variant(EmptyVariant::Page)
                .bordered()
                .flex_1()
                .child(
                    Button::new(
                        "dashboard-start-editing",
                        t("dashboard.actions.start_editing", cx),
                    )
                    .variant(ButtonVariant::Link)
                    .on_click(cx.listener(|page, _, _, cx| {
                        page.begin_edit();
                        cx.notify();
                    })),
                )
                .into_any_element()
        };
        self.panels.end();

        page_scaffold(false)
            .gap(px(8.))
            .p(px(8.))
            .children(toolbar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(body),
            )
            .into_any_element()
    }
}
