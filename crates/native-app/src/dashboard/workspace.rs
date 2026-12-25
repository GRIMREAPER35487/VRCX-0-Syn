//! `DashboardEditorWorkspace` and `DashboardAddRowControl`: the editor's
//! canvas of rows (each panel an inert live preview that selects on click)
//! beside the settings of the selected panel.

use std::rc::Rc;

use gpui::{
    div, point, prelude::*, AnyElement, App, BoxShadow, Context, Div, FontWeight, Hsla,
    ScrollEvent, ScrollHandle, SharedString, Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::{hint_tooltip, Tooltip};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use super::model::{
    create_panel_value, panel_config, panel_definition, panel_description, panel_label, row_key,
    widget_panel_value, Category, Config, Direction, Panel, Row,
};
use super::panels::Frame;
use super::selector::{self, widget_config_editor};
use super::widget::translator;
use super::DashboardPage;

/// `lg:` breakpoint of the two-column layout.
const WIDE: f32 = 1024.;
/// `w-80`.
const ASIDE_WIDTH: f32 = 320.;

/// A row's layout: one panel, or two split either way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Single,
    Split(Direction),
}

/// The scroll offset after a wheel move of `delta`; offsets run from 0 down
/// to `-max`.
fn wheel_offset(offset: f32, delta: f32, max: f32) -> f32 {
    (offset + delta).clamp(-max.max(0.), 0.)
}

/// The kit's `ScrollArea` (vertical) on a handle of the editor's own, which
/// the panels' inert layers scroll too.
fn editor_scroll(
    id: &'static str,
    handle: &ScrollHandle,
    content: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let thumb = theme(cx).palette().get("border");
    let smooth = smooth_wheel(
        SharedString::from(format!("{id}-smooth")),
        ScrollTarget::Handle(handle.clone()),
        window,
        cx,
    );
    let bar = Scrollbar::new(handle)
        .axis(ScrollbarAxis::Vertical)
        .id(SharedString::from(format!("{id}-bar")))
        .mode(ScrollbarMode::Always)
        .viewport_from_layout()
        .styles(|s| {
            let t = move |t: gpui_component::scroll::ScrollbarThumbStyle| {
                t.bg(thumb).width(px(7.)).inset(px(1.)).radius(px(3.5))
            };
            s.track(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                .track_hover(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                .track_active(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                .thumb(t)
                .thumb_hover(t)
                .thumb_active(t)
        });
    div()
        .relative()
        .child(
            div()
                .id(id)
                .size_full()
                .overflow_y_scroll()
                .track_scroll(handle)
                .child(content),
        )
        .child(smooth)
        .child(div().absolute().inset_0().child(bar))
}

/// `LayoutPreview`: the miniature of a layout, in `color`.
fn layout_preview(layout: Layout, color: Hsla) -> AnyElement {
    let bar = || div().flex_1().min_h_0().min_w_0().rounded(px(2.)).bg(color);
    match layout {
        Layout::Single => div()
            .w(px(24.))
            .h(px(14.))
            .rounded(px(3.))
            .bg(color)
            .into_any_element(),
        Layout::Split(direction) => {
            let mut el = div().flex().w(px(24.)).h(px(14.)).gap(px(2.));
            if direction == Direction::Vertical {
                el = el.flex_col();
            }
            el.child(bar()).child(bar()).into_any_element()
        }
    }
}

impl DashboardPage {
    // ------------------------------------------------------------ Add row

    /// `DashboardAddRowControl` at insert position `at`.
    fn add_row_control(&self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let label = t("view.dashboard.action.add_row", cx);
        if self.add_open != Some(at) {
            let group = SharedString::from(format!("dashboard-add-row-{at}"));
            let line = |group: SharedString| {
                div()
                    .h(px(1.))
                    .flex_1()
                    .bg(p.alpha("border", 80.))
                    .group_hover(group, |s| s.bg(p.alpha("primary", 40.)))
            };
            return div()
                .group(group.clone())
                .flex()
                .items_center()
                .gap(px(12.))
                .h(px(44.))
                .child(line(group.clone()))
                .child(
                    Button::new(format!("dashboard-add-row-button-{at}"), label)
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .icon("plus")
                        .on_click(cx.listener(move |page, _, _, cx| {
                            page.add_open = Some(at);
                            cx.notify();
                        })),
                )
                .child(line(group))
                .into_any_element();
        }

        let foreground = p.alpha("muted-foreground", 25.);
        let option = |id: &'static str,
                      tip: SharedString,
                      content: AnyElement,
                      count: usize,
                      direction: Direction,
                      cx: &mut Context<Self>| {
            let trigger = div()
                .id(SharedString::from(format!("{id}-{at}")))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .w(px(48.))
                .h(px(32.))
                .rounded(radius_lg())
                .border_1()
                .border_dashed()
                .border_color(p.get("input"))
                .bg(p.get("background"))
                .cursor_pointer()
                .hover(|s| s.bg(p.get("accent")))
                .child(content)
                .on_click(cx.listener(move |page, _, _, cx| {
                    page.add_row(count, direction, at, cx);
                }));
            Tooltip::new(SharedString::from(format!("{id}-tip-{at}")), trigger, tip)
                .into_any_element()
        };
        let slab = |w: f32, h: f32, radius: f32| {
            div().w(px(w)).h(px(h)).rounded(px(radius)).bg(foreground)
        };
        let full = option(
            "dashboard-add-full",
            t("dashboard.actions.add_full_row", cx),
            slab(28., 16., 3.).into_any_element(),
            1,
            Direction::Horizontal,
            cx,
        );
        let split = option(
            "dashboard-add-split",
            t("dashboard.actions.add_split_row", cx),
            div()
                .flex()
                .gap(px(2.))
                .child(slab(12., 16., 2.))
                .child(slab(12., 16., 2.))
                .into_any_element(),
            2,
            Direction::Horizontal,
            cx,
        );
        let vertical = option(
            "dashboard-add-vertical",
            t("dashboard.actions.add_vertical_row", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(slab(28., 6., 2.))
                .child(slab(28., 6., 2.))
                .into_any_element(),
            2,
            Direction::Vertical,
            cx,
        );
        let cancel = hint_tooltip(
            format!("dashboard-add-cancel-tip-{at}"),
            Button::new(format!("dashboard-add-cancel-{at}"), "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("x")
                .text_color(p.get("muted-foreground"))
                .on_click(cx.listener(|page, _, _, cx| {
                    page.add_open = None;
                    cx.notify();
                })),
            t("common.actions.cancel", cx),
        );
        div()
            .flex()
            .items_center()
            .justify_center()
            .min_h(px(48.))
            .px(px(12.))
            .py(px(8.))
            .rounded(radius_md())
            .border_1()
            .border_dashed()
            .border_color(p.get("border"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .child(label),
                    )
                    .child(full)
                    .child(split)
                    .child(vertical)
                    .child(cancel),
            )
            .into_any_element()
    }

    /// `onAddRow` of the workspace: the row, then the selector for its
    /// first panel.
    fn add_row(&mut self, count: usize, direction: Direction, at: usize, cx: &mut Context<Self>) {
        self.editor.add_row(count, direction, Some(at));
        self.add_open = None;
        self.selected = Some((at, 0));
        self.pending_selector = Some((at, 0));
        cx.notify();
    }

    // ------------------------------------------------------------ Rows

    /// `DashboardEditorCanvasPanel`.
    #[allow(clippy::too_many_arguments)]
    fn canvas_panel(
        &mut self,
        row: usize,
        index: usize,
        panel: Option<Panel>,
        selected: bool,
        scroll: &ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let row_id = self
            .editor
            .edit_rows
            .get(row)
            .map(row_key)
            .unwrap_or_default();
        let slot = format!("edit-{row_id}-{row}-{index}");
        let preview = self
            .panels
            .render(&slot, panel.as_ref(), None, Frame::Docked, window, cx);
        let mut el = div()
            .id(SharedString::from(format!(
                "dashboard-canvas-{row}-{index}"
            )))
            .relative()
            .flex_1()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .rounded(radius_lg())
            .border_1()
            .border_color(if selected {
                p.get("primary")
            } else {
                p.get("border")
            })
            .bg(p.get("card"));
        if selected {
            el = el.shadow(vec![BoxShadow {
                color: p.alpha("primary", 20.),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(2.),
                inset: false,
            }]);
        }
        el.child(div().size_full().min_h_0().child(preview))
            // The inert layer over the preview: a press selects the panel.
            .child(
                div()
                    .id(SharedString::from(format!(
                        "dashboard-canvas-hit-{row}-{index}"
                    )))
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .rounded(radius_lg())
                    // Over the live preview: its links and menus stay inert.
                    .occlude()
                    // It also hides the canvas from the wheel. The canvas'
                    // easing sits above it; what that leaves to the viewport
                    // (touchpads, shift, reduced motion) is applied here.
                    .on_scroll({
                        let scroll = scroll.clone();
                        cx.listener(move |_, ev: &ScrollEvent, _, cx| {
                            if ev.delta.precise() || ev.modifiers.shift || cx.reduce_motion() {
                                let delta = ev.delta.pixel_delta(gpui::px(100. / 3.));
                                let delta = f32::from(delta.y);
                                let offset = scroll.offset();
                                let max = f32::from(scroll.max_offset().y);
                                let y = wheel_offset(f32::from(offset.y), delta, max);
                                scroll.set_offset(point(offset.x, gpui::px(y)));
                                cx.notify();
                            }
                        })
                    })
                    .cursor_pointer()
                    .hover(|s| s.bg(p.alpha("accent", 40.)))
                    .on_click(cx.listener(move |page, _, window, cx| {
                        page.select_panel(row, index, window, cx);
                    })),
            )
            .into_any_element()
    }

    /// `selectPanel`: select it; an empty panel opens the selector.
    fn select_panel(
        &mut self,
        row: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = Some((row, index));
        let empty = self
            .editor
            .edit_rows
            .get(row)
            .and_then(|r| r.panels.get(index))
            .is_none_or(Option::is_none);
        if empty {
            self.open_selector(row, index, window, cx);
        }
        cx.notify();
    }

    /// `selectorTarget`: opens the panel selector for a panel.
    pub(super) fn open_selector(
        &mut self,
        row: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .editor
            .edit_rows
            .get(row)
            .and_then(|r| r.panels.get(index))
            .and_then(Option::as_ref)
            .map(|p| p.key().to_string())
            .unwrap_or_else(|| "__none__".into());
        let page = cx.weak_entity();
        selector::open(
            current,
            move |value, _, cx| {
                let _ = page.update(cx, |page, cx| {
                    page.editor
                        .update_panel(row, index, create_panel_value(&value));
                    page.selected = Some((row, index));
                    cx.notify();
                });
            },
            window,
            cx,
        );
    }

    /// One layout cell of a row's toggle group.
    fn layout_cell(
        &self,
        row: usize,
        layout: Layout,
        active: bool,
        tip: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let color = if active {
            p.alpha("foreground", 45.)
        } else {
            p.alpha("foreground", 25.)
        };
        let key = match layout {
            Layout::Single => "single",
            Layout::Split(d) => d.key(),
        };
        let cell = div()
            .id(SharedString::from(format!("dashboard-layout-{row}-{key}")))
            .flex()
            .items_center()
            .justify_center()
            .w(px(36.))
            .h(px(30.))
            .cursor_pointer()
            .bg(if active {
                p.alpha("input", 64.)
            } else {
                p.get("background")
            })
            .hover(|s| s.bg(p.get("accent")))
            .child(layout_preview(layout, color))
            .on_click(cx.listener(move |page, _, _, cx| {
                page.set_layout(row, layout, cx);
            }));
        Tooltip::new(
            SharedString::from(format!("dashboard-layout-tip-{row}-{key}")),
            cell,
            tip,
        )
        .into_any_element()
    }

    /// `setLayout` of `DashboardEditorRow`.
    fn set_layout(&mut self, row: usize, layout: Layout, cx: &mut Context<Self>) {
        let count = self
            .editor
            .edit_rows
            .get(row)
            .map_or(0, |r| r.panels.len().min(2));
        match layout {
            Layout::Single => {
                if count == 2 {
                    self.remove_panel(row, 1, cx);
                }
                return;
            }
            Layout::Split(direction) => {
                if count == 1 {
                    self.editor.update_panel(row, 1, None);
                }
                self.editor.set_direction(row, direction);
            }
        }
        cx.notify();
    }

    /// `onPanelRemove`: the panel goes, the selection falls back to the
    /// row's first.
    fn remove_panel(&mut self, row: usize, index: usize, cx: &mut Context<Self>) {
        self.editor.remove_panel(row, index);
        if self.selected == Some((row, index)) {
            self.selected = Some((row, 0));
        }
        cx.notify();
    }

    /// `DashboardEditorRow`.
    fn editor_row(
        &mut self,
        index: usize,
        scroll: &ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let Some(row): Option<Row> = self.editor.edit_rows.get(index).cloned() else {
            return div().into_any_element();
        };
        let panels: Vec<Option<Panel>> = row.panels.iter().take(2).cloned().collect();
        let direction = row.direction;
        let layout = if panels.len() == 1 {
            Layout::Single
        } else {
            Layout::Split(direction)
        };

        let toggle = div()
            .flex()
            .items_center()
            .h(px(32.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("input"))
            .overflow_hidden()
            .child(self.layout_cell(
                index,
                Layout::Single,
                layout == Layout::Single,
                t("dashboard.actions.add_full_row", cx),
                cx,
            ))
            .child(div().w(px(1.)).h_full().bg(p.get("input")))
            .child(self.layout_cell(
                index,
                Layout::Split(Direction::Horizontal),
                layout == Layout::Split(Direction::Horizontal),
                t("dashboard.actions.add_split_row", cx),
                cx,
            ))
            .child(div().w(px(1.)).h_full().bg(p.get("input")))
            .child(self.layout_cell(
                index,
                Layout::Split(Direction::Vertical),
                layout == Layout::Split(Direction::Vertical),
                t("dashboard.actions.add_vertical_row", cx),
                cx,
            ));
        let delete = Tooltip::new(
            format!("dashboard-row-delete-tip-{index}"),
            Button::new(format!("dashboard-row-delete-{index}"), "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("trash-2")
                .text_color(p.get("muted-foreground"))
                .hover_text_color(p.get("destructive"))
                .on_click(cx.listener(move |page, _, _, cx| {
                    page.editor.remove_row(index);
                    page.selected = None;
                    cx.notify();
                })),
            t("common.actions.delete", cx),
        );

        let selected = self.selected;
        let mut canvas = div().flex().h(px(448.)).min_h_0().gap(px(8.));
        if direction == Direction::Vertical && panels.len() == 2 {
            canvas = canvas.flex_col();
        }
        for (panel_index, panel) in panels.into_iter().enumerate() {
            let is_selected = selected == Some((index, panel_index));
            canvas = canvas.child(self.canvas_panel(
                index,
                panel_index,
                panel,
                is_selected,
                scroll,
                window,
                cx,
            ));
        }

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(8.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.alpha("muted", 5.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .min_h(px(32.))
                    .px(px(4.))
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.get("muted-foreground"))
                            .child(
                                format!("{} {}", t("view.dashboard.label.row", cx), index + 1)
                                    .to_uppercase(),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(toggle)
                            .child(delete),
                    ),
            )
            .child(canvas)
            .into_any_element()
    }

    // ------------------------------------------------------------ Aside

    /// The settings aside: the selected panel's label, Select panel / Clear
    /// and (for a widget) its config editor.
    fn settings_aside(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let selected = self.selected.filter(|&(row, index)| {
            self.editor
                .edit_rows
                .get(row)
                .is_some_and(|r| index < r.panels.len())
        });
        let panel: Option<Panel> = selected.and_then(|(row, index)| {
            self.editor
                .edit_rows
                .get(row)
                .and_then(|r| r.panels.get(index))
                .cloned()
                .flatten()
        });
        let heading = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .mb(px(16.))
            .child(icon("settings-2", 16., p.get("muted-foreground")))
            .child(
                div()
                    .text_size(px(text::SM))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("common.settings", cx)),
            );
        let body = match selected {
            Some((row, index)) => {
                let key = panel.as_ref().map(|p| p.key().to_string());
                let definition = key.as_deref().and_then(panel_definition);
                let tr = translator(cx);
                let title = match definition {
                    Some(def) => panel_label(Some(def), &tr),
                    None => t("view.dashboard.label.not_configured", cx).to_string(),
                };
                let description = definition.map(|d| panel_description(Some(d), &tr));
                drop(tr);
                let config: Config = panel_config(panel.as_ref());
                let editor = match (definition, key.as_deref()) {
                    (Some(def), Some(key)) if def.category == Category::Widget => {
                        let page = cx.weak_entity();
                        let widget_key = def.key;
                        widget_config_editor(
                            "dashboard-editor-config",
                            key,
                            &config,
                            Rc::new(move |next: Config, _: &mut Window, cx: &mut App| {
                                let _ = page.update(cx, |page, cx| {
                                    page.editor.update_panel(
                                        row,
                                        index,
                                        Some(widget_panel_value(widget_key, &next)),
                                    );
                                    cx.notify();
                                });
                            }),
                            cx,
                        )
                    }
                    _ => None,
                };
                let clear = key.is_some().then(|| {
                    Button::new("dashboard-editor-clear", t("common.actions.clear", cx))
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .text_color(p.get("muted-foreground"))
                        .hover_text_color(p.get("destructive"))
                        .on_click(cx.listener(move |page, _, _, cx| {
                            page.editor.update_panel(row, index, None);
                            cx.notify();
                        }))
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div()
                            .min_w_0()
                            .child(
                                div()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .text_size(px(text::SM))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(title),
                            )
                            .children(description.map(|d| {
                                div()
                                    .mt(px(4.))
                                    .text_size(px(text::XS))
                                    .text_color(p.get("muted-foreground"))
                                    .child(d)
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .child(
                                Button::new(
                                    "dashboard-editor-select",
                                    t("view.dashboard.action.select_panel", cx),
                                )
                                .variant(ButtonVariant::Outline)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(
                                    move |page, _, window, cx| {
                                        page.open_selector(row, index, window, cx);
                                    },
                                )),
                            )
                            .children(clear),
                    )
                    .children(editor)
                    .into_any_element()
            }
            None => div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .min_h(px(160.))
                .text_center()
                .text_size(px(text::SM))
                .text_color(p.get("muted-foreground"))
                .child(icon("settings-2", 20., p.alpha("muted-foreground", 50.)))
                .child(t("view.dashboard.success.panel_not_selected", cx))
                .into_any_element(),
        };
        div()
            .flex_none()
            .p(px(16.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("card"))
            .child(heading)
            .child(body)
            .into_any_element()
    }

    // ------------------------------------------------------------ Workspace

    /// `DashboardEditorWorkspace`.
    pub(super) fn render_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some((row, index)) = self.pending_selector.take() {
            self.open_selector(row, index, window, cx);
        }
        let scroll = window
            .use_keyed_state("dashboard-editor-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let mut canvas = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(1536.))
            .mx_auto()
            .pb(px(12.))
            .child(self.add_row_control(0, cx));
        for index in 0..self.editor.edit_rows.len() {
            let row = self.editor_row(index, &scroll, window, cx);
            canvas = canvas.child(row).child(self.add_row_control(index + 1, cx));
        }
        let aside = self.settings_aside(cx);
        let wide = css(window.viewport_size().width) >= WIDE;
        if wide {
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .gap(px(12.))
                .child(
                    editor_scroll("dashboard-editor-canvas", &scroll, canvas, window, cx)
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .pr(px(4.)),
                )
                .child(
                    ScrollArea::new("dashboard-editor-aside")
                        .w(px(ASIDE_WIDTH))
                        .flex_none()
                        .h_full()
                        .child(div().w_full().child(aside)),
                )
                .into_any_element()
        } else {
            let content = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .w_full()
                .child(canvas)
                .child(aside);
            editor_scroll("dashboard-editor-narrow", &scroll, content, window, cx)
                .flex_1()
                .min_h_0()
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::wheel_offset;

    #[test]
    fn the_wheel_stays_inside_the_canvas() {
        assert_eq!(wheel_offset(0., -40., 300.), -40.);
        assert_eq!(wheel_offset(0., 40., 300.), 0.);
        assert_eq!(wheel_offset(-290., -40., 300.), -300.);
        assert_eq!(wheel_offset(0., -40., 0.), 0.);
    }
}
