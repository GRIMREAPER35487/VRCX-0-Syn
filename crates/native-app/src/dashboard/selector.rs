//! `DashboardPanelSelectorDialog` and `DashboardWidgetConfigEditor`
//! (`DashboardViewParts.tsx`): the dialog that picks a panel and the
//! widget settings the editor's aside shows.

use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, FontWeight, SharedString, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Switch};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::model::{
    column_label, filter_list, known_instance_columns, next_filter_config,
    next_instance_column_config, panel_definition, panel_description, panel_label,
    panel_select_options, Config, INSTANCE_COLUMNS,
};
use super::widget::translator;
use super::{feed_widget, game_log_widget};
use crate::dialogs::host::{self, DialogSpec};

const DIALOG_ID: &str = "dashboard-panel-selector";
/// `sm:max-w-2xl`.
const DIALOG_WIDTH: f32 = 672.;

/// What a config editor calls with the edited config.
pub type OnConfig = Rc<dyn Fn(Config, &mut Window, &mut App)>;

// ------------------------------------------------------------ Selector

#[allow(clippy::type_complexity)]
struct PanelSelector {
    current: String,
    on_select: Rc<dyn Fn(String, &mut Window, &mut App)>,
}

/// Opens the selector for a panel showing `current_key` (`__none__` when
/// empty). `on_select` gets the chosen key, `__none__` for "not
/// configured".
pub fn open(
    current_key: String,
    on_select: impl Fn(String, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|_| PanelSelector {
        current: current_key,
        on_select: Rc::new(on_select),
    });
    host::open(
        DIALOG_ID,
        view,
        DialogSpec::popover(|viewport| DIALOG_WIDTH.min(f32::from(viewport.width) - 32.)),
        window,
        cx,
    );
}

impl PanelSelector {
    /// One option button: `h-auto justify-start p-3 text-left`.
    #[allow(clippy::too_many_arguments)]
    fn tile(
        &self,
        id: SharedString,
        title: SharedString,
        description: Option<SharedString>,
        selected: bool,
        dashed: bool,
        value: String,
        cx: &App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let on_select = self.on_select.clone();
        let muted = p.get("muted-foreground");
        let mut tile = div()
            .id(id)
            .flex()
            .flex_col()
            .items_start()
            .justify_start()
            .gap(px(2.))
            .p(px(12.))
            .min_w_0()
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("input"))
            .bg(if selected {
                p.get("secondary")
            } else {
                p.get("background")
            })
            .text_size(px(text::SM))
            .cursor_pointer()
            .hover(|s| s.bg(p.get("accent")))
            .on_click(move |_, window, cx| {
                on_select(value.clone(), window, cx);
                host::close(DIALOG_ID, window, cx);
            });
        if dashed {
            tile = tile.border_dashed().text_color(muted);
        }
        tile.child(
            div()
                .max_w_full()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .children(description.map(|d| {
            div()
                .max_w_full()
                .text_size(px(text::XS))
                .text_color(muted)
                .line_clamp(2)
                .child(d)
        }))
        .into_any_element()
    }
}

impl Render for PanelSelector {
    fn render(&mut self, _window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let tr = translator(cx);
        let options = panel_select_options(&self.current, &tr);
        let mut tiles = vec![self.tile(
            "dashboard-selector-none".into(),
            t("view.dashboard.label.not_configured", cx),
            None,
            false,
            true,
            "__none__".into(),
            cx,
        )];
        for option in options {
            let definition = panel_definition(&option.value);
            let (label, description) = match definition {
                Some(def) => (
                    panel_label(Some(def), &tr),
                    panel_description(Some(def), &tr),
                ),
                None => (option.label.clone(), option.value.clone()),
            };
            tiles.push(self.tile(
                SharedString::from(format!("dashboard-selector-{}", option.value)),
                label.into(),
                Some(description.into()),
                option.value == self.current,
                false,
                option.value,
                cx,
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .line_height(px(text::BASE))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("view.dashboard.action.select_panel", cx)),
            )
            .child(
                div()
                    .p(px(4.))
                    .child(div().grid().grid_cols(2).gap(px(8.)).children(tiles)),
            )
    }
}

// ------------------------------------------------------------ Config editor

/// The small uppercase heading over a group of options.
fn caption(label: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .text_size(px(text::XS))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme(cx).palette().get("muted-foreground"))
        .child(label.into().to_uppercase())
        .into_any_element()
}

/// `DashboardFilterConfig`.
fn filter_config(
    id: &str,
    title: SharedString,
    filter_types: &'static [&'static str],
    config: &Config,
    on_config: &OnConfig,
    cx: &App,
) -> AnyElement {
    let filters = filter_list(config);
    let all = {
        let (on_config, config) = (on_config.clone(), config.clone());
        Button::new(
            SharedString::from(format!("{id}-filter-all")),
            t("view.dashboard.label.all", cx),
        )
        .size(ButtonSize::Sm)
        .variant(if filters.is_empty() {
            ButtonVariant::Default
        } else {
            ButtonVariant::Outline
        })
        .on_click(move |_, window, cx| {
            let mut next = config.clone();
            next.insert("filters".into(), Value::Array(Vec::new()));
            on_config(next, window, cx);
        })
    };
    let buttons = filter_types.iter().map(|filter_type| {
        let (on_config, config) = (on_config.clone(), config.clone());
        let filter_type: &'static str = filter_type;
        Button::new(
            SharedString::from(format!("{id}-filter-{filter_type}")),
            filter_type,
        )
        .size(ButtonSize::Sm)
        .variant(if super::model::filter_active(&config, filter_type) {
            ButtonVariant::Default
        } else {
            ButtonVariant::Outline
        })
        .on_click(move |_, window, cx| {
            on_config(
                next_filter_config(&config, filter_type, filter_types),
                window,
                cx,
            );
        })
    });
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(caption(title, cx))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .child(all)
                .children(buttons),
        )
        .into_any_element()
}

/// `DashboardSwitchConfig`: `bg-muted/10 rounded-md border px-3 py-2`.
fn switch_config(
    id: &str,
    label: SharedString,
    description: Option<SharedString>,
    checked: bool,
    on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette();
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .px(px(12.))
        .py(px(8.))
        .rounded(radius_md())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 10.))
        .child(
            div()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label),
                )
                .children(description.map(|d| {
                    div()
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .child(d)
                })),
        )
        .child(
            Switch::new(SharedString::from(format!("{id}-switch")), checked).on_change(on_change),
        )
        .into_any_element()
}

/// `DashboardInstanceColumnConfig`.
fn instance_column_config(id: &str, config: &Config, on_config: &OnConfig, cx: &App) -> AnyElement {
    let active = known_instance_columns(config);
    let tr = translator(cx);
    let buttons = INSTANCE_COLUMNS.iter().map(|column| {
        let (on_config, config) = (on_config.clone(), config.clone());
        let key = column.key;
        Button::new(
            SharedString::from(format!("{id}-column-{key}")),
            column_label(column, &tr),
        )
        .size(ButtonSize::Sm)
        .variant(if active.iter().any(|c| c == key) {
            ButtonVariant::Default
        } else {
            ButtonVariant::Outline
        })
        .disabled(column.required)
        .on_click(move |_, window, cx| {
            if let Some(next) = next_instance_column_config(&config, key) {
                on_config(next, window, cx);
            }
        })
    });
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(caption(t("view.dashboard.label.visible_columns", cx), cx))
        .child(div().flex().flex_wrap().gap(px(8.)).children(buttons))
        .into_any_element()
}

/// `DashboardWidgetConfigEditor`: the settings of a widget panel, `None`
/// for any other panel.
pub fn widget_config_editor(
    id: &str,
    panel_key: &str,
    config: &Config,
    on_config: OnConfig,
    cx: &App,
) -> Option<AnyElement> {
    let flag = |name: &str| config.get(name).and_then(Value::as_bool) == Some(true);
    let toggle = |name: &'static str| {
        let (on_config, config) = (on_config.clone(), config.clone());
        move |checked: bool, window: &mut Window, cx: &mut App| {
            let mut next = config.clone();
            next.insert(name.into(), Value::Bool(checked));
            on_config(next, window, cx);
        }
    };
    let column = |children: Vec<AnyElement>| {
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(children)
            .into_any_element()
    };
    match panel_key {
        "widget:feed" => Some(column(vec![
            filter_config(
                id,
                t("view.dashboard.label.feed_filters", cx),
                &feed_widget::FILTER_TYPES,
                config,
                &on_config,
                cx,
            ),
            switch_config(
                &format!("{id}-favorites-only"),
                t("view.feed.toolbar.grouped_friends_only", cx),
                None,
                flag("favoritesOnly"),
                toggle("favoritesOnly"),
                cx,
            ),
            switch_config(
                &format!("{id}-show-type"),
                t("view.dashboard.action.show_type_column", cx),
                Some(t(
                    "view.dashboard.description.matches_the_stored_feed_widget_config",
                    cx,
                )),
                flag("showType"),
                toggle("showType"),
                cx,
            ),
        ])),
        "widget:game-log" => Some(column(vec![
            filter_config(
                id,
                t("view.dashboard.label.game_log_filters", cx),
                &game_log_widget::FILTER_TYPES,
                config,
                &on_config,
                cx,
            ),
            switch_config(
                &format!("{id}-show-detail"),
                t("view.dashboard.action.show_detail", cx),
                Some(t(
                    "view.dashboard.description.expands_the_compact_game_log_description",
                    cx,
                )),
                flag("showDetail"),
                toggle("showDetail"),
                cx,
            ),
        ])),
        "widget:instance" => Some(instance_column_config(id, config, &on_config, cx)),
        _ => None,
    }
}
