//! The tools page's drawing (`ToolsPageContent.tsx`): the search toolbar,
//! the section rail, the quick access card with its recent tools, and one
//! card per category with its tool rows.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    canvas, div, prelude::*, AnyElement, App, Bounds, Context, Div, Entity, FontWeight, Pixels,
    SharedString, Stateful, WeakEntity, Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use vrcx_0_native_kit::components::{
    dashed_border, icon, Button, ButtonSize, ButtonVariant, Expandable, Switch, SwitchSize,
};
use vrcx_0_native_kit::dates::{format_date_time, DateOptions, FormatStyle};
use vrcx_0_native_kit::i18n::{t, t_count, t_with};
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuItem, Tipped};
use vrcx_0_native_kit::page::{page_scaffold, page_toolbar, page_toolbar_row, ToolbarSearch};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::sortable::{
    Draggable, Droppable, SortableArea, SortableItem, SortableState,
};
use vrcx_0_native_kit::theme::{
    radius_lg, radius_md, radius_xl, text, text_features, theme, Palette,
};

use super::defs::{self, Category, Tool, QUICK_ACCESS_DROP_ID, TOOL_CATALOG_DROP_ID};
use super::status::{self, Summaries, Summary, Tone};
use super::{trigger_tool, ToolsPage, UNOPENED_BUNDLES};
use crate::entity::text::date_prefs;
use crate::session::Session;
use crate::settings::state::{card_open, set_card_open};

/// `SECTION_SCROLL_OFFSET`.
pub(super) const SECTION_SCROLL_OFFSET: f32 = 8.;
const QUICK_ACCESS_SECTION_ID: &str = "tools-section-quick-access";
/// `max-w-5xl`.
const PAGE_MAX_WIDTH: f32 = 1024.;
/// `grid-cols-[11rem_minmax(0,1fr)] gap-6`.
const RAIL_WIDTH: f32 = 176.;
const COLUMN_GAP: f32 = 24.;
/// `repeat(auto-fill, minmax(10rem, 1fr))` with `gap-3 p-3`.
const TILE_MIN: f32 = 160.;
const TILE_GAP: f32 = 12.;
const TILE_PADDING: f32 = 12.;
/// How close to a row the pointer has to be for its hover-only menu button
/// to be drawn, so it is there by the time the pointer is.
const POINTER_MARGIN: f32 = 80.;

fn category_section_id(category: Category) -> String {
    format!("tools-section-{}", category.key())
}

/// What every piece of the page shares while it is drawn.
struct Ctx {
    page: WeakEntity<ToolsPage>,
    session: Entity<Session>,
    p: Palette,
    editing: bool,
    menu_opened: Rc<Cell<Option<&'static str>>>,
}

impl Ctx {
    /// Whether a part of `key`'s row is drawn that need not be otherwise:
    /// Tab must find the controls out of view, and a menu that opened keeps
    /// its trigger.
    fn kept(&self, key: &'static str) -> impl Fn(&Window) -> bool + 'static {
        let opened = self.menu_opened.clone();
        move |window| window.last_input_was_keyboard() || opened.get() == Some(key)
    }
}

/// One tool with its labels and state.
struct Item<'a> {
    tool: &'static Tool,
    title: SharedString,
    description: SharedString,
    status: Option<&'a Summary>,
    pinned: bool,
    quick: bool,
    open: bool,
}

/// A line of the rail.
struct RailItem {
    id: String,
    icon: Option<&'static str>,
    title: SharedString,
}

fn tool_icon(tool: &Tool) -> String {
    crate::nav::kebab(tool.nav_icon)
}

// ------------------------------------------------------------- pieces

/// A box, sized by the caller, that lays `el` out and draws it only when
/// `wanted` says so: every scroll frame draws the page again.
fn drawn_if(
    el: impl IntoElement,
    wanted: impl FnOnce(Bounds<Pixels>, &Window) -> bool + 'static,
) -> impl IntoElement + Styled {
    let el = el.into_any_element();
    canvas(
        move |bounds, window, cx| {
            wanted(bounds, window).then(|| {
                let mut el = div()
                    .flex()
                    .flex_col()
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .child(el)
                    .into_any_element();
                el.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
                el
            })
        },
        |_, el, window, cx| {
            if let Some(mut el) = el {
                el.paint(window, cx);
            }
        },
    )
}

/// The trigger of a tool's menu, noting on the page when the menu opens.
#[derive(IntoElement)]
struct MenuTrigger {
    trigger: Tipped<Button>,
    key: &'static str,
    opened: Rc<Cell<Option<&'static str>>>,
}

impl Expandable for MenuTrigger {
    fn expanded(mut self, expanded: bool) -> Self {
        if expanded {
            self.opened.set(Some(self.key));
        }
        self.trigger = self.trigger.expanded(expanded);
        self
    }
}

impl RenderOnce for MenuTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.trigger
    }
}

/// `ToolStatusLabel`.
fn status_label(ctx: &Ctx, summary: &Summary) -> Option<AnyElement> {
    if summary.label.is_empty() {
        return None;
    }
    let p = &ctx.p;
    let (color, dot) = match summary.tone {
        Tone::Active => (p.get("primary"), p.get("primary")),
        Tone::Warning => (p.get("status-askme"), p.get("status-askme")),
        Tone::Neutral => (p.get("muted-foreground"), p.alpha("muted-foreground", 70.)),
    };
    Some(
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(6.))
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .whitespace_nowrap()
            .font_features(text_features(&["tnum"]))
            .text_color(color)
            .when(summary.toggle.is_none(), |d| {
                d.child(div().size(px(6.)).flex_none().rounded_full().bg(dot))
            })
            .child(div().truncate().child(summary.label.clone()))
            .into_any_element(),
    )
}

/// `ToolStatusToggle`.
fn status_toggle(ctx: &Ctx, key: &str, summary: &Summary) -> Option<AnyElement> {
    let toggle = summary.toggle.as_ref()?;
    let page = ctx.page.clone();
    let action = toggle.action.clone();
    Some(
        Switch::new(
            SharedString::from(format!("tools-switch-{key}")),
            toggle.enabled,
        )
        .size(SwitchSize::Sm)
        .disabled(ctx.editing)
        .on_change(move |checked, window, cx| {
            let action = action.clone();
            let _ = page.update(cx, |page, cx| {
                page.set_status_enabled(action, checked, window, cx)
            });
        })
        .into_any_element(),
    )
}

/// `ToolEditQuickAccessButton`.
fn edit_button(ctx: &Ctx, item: &Item, remove: bool, cx: &App) -> AnyElement {
    let label = if remove {
        t("view.tools.quick_access.remove", cx)
    } else {
        t("view.tools.quick_access.add", cx)
    };
    let page = ctx.page.clone();
    let key = item.tool.key;
    let id = SharedString::from(format!("tools-edit-{}-{key}", remove as u8));
    Tipped::new(
        SharedString::from(format!("{id}-tip")),
        Button::new(id, "")
            .variant(ButtonVariant::Secondary)
            .size(ButtonSize::IconXs)
            .icon(if remove { "minus" } else { "plus" })
            .on_click(move |_, _, cx| {
                let _ = page.update(cx, |page, cx| {
                    if remove {
                        page.remove_quick_access(key, cx);
                    } else {
                        page.add_quick_access(key, cx);
                    }
                });
            }),
        label,
    )
    .intent()
    .into_any_element()
}

/// `ToolActionsMenu`.
fn actions_menu(ctx: &Ctx, item: &Item, group: &str, cx: &App) -> AnyElement {
    let key = item.tool.key;
    let p = &ctx.p;
    let trigger = Button::new(SharedString::from(format!("tools-more-{group}-{key}")), "")
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::IconXs)
        .text_color(p.get("muted-foreground"))
        .icon("more-horizontal");
    let trigger = Tipped::new(
        SharedString::from(format!("tools-more-tip-{group}-{key}")),
        trigger,
        t("view.tools.quick_access.actions", cx),
    )
    .intent();
    let (page, quick) = (ctx.page.clone(), item.quick);
    let mut menu = DropdownMenu::new(
        SharedString::from(format!("tools-menu-{group}-{key}")),
        MenuTrigger {
            trigger,
            key,
            opened: ctx.menu_opened.clone(),
        },
    )
    .align(Align::End)
    .width(224.)
    .entry(
        MenuItem::new(t("view.tools.quick_access.tools_page_shortcut", cx))
            .icon("star")
            .checked(quick)
            .on_select(move |_, cx| {
                let _ = page.update(cx, |page, cx| {
                    if quick {
                        page.remove_quick_access(key, cx);
                    } else {
                        page.add_quick_access(key, cx);
                    }
                });
            }),
    );
    if item.tool.nav_eligible {
        let (page, pinned) = (ctx.page.clone(), item.pinned);
        menu = menu.entry(
            MenuItem::new(t("view.tools.quick_access.sidebar_shortcut", cx))
                .icon("panel-left")
                .checked(pinned)
                .on_select(move |_, cx| {
                    let _ = page.update(cx, |page, cx| {
                        if pinned {
                            page.unpin_tool(key, cx);
                        } else {
                            page.pin_tool(key, cx);
                        }
                    });
                }),
        );
    }
    // `invisible group-hover/tool:visible`.
    div()
        .opacity(0.)
        .group_hover(SharedString::from(group.to_string()), |s| s.opacity(1.))
        .child(menu)
        .into_any_element()
}

/// The `onClick` of a tool: `triggerTool`.
fn open_tool(ctx: &Ctx, key: &'static str) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) {
    let session = ctx.session.clone();
    move |_, window, cx| trigger_tool(&session, key, window, cx)
}

/// `QuickAccessTile`.
fn quick_tile(ctx: &Ctx, item: &Item, state: &Entity<SortableState>, cx: &App) -> AnyElement {
    let p = &ctx.p;
    let key = item.tool.key;
    let group = format!("tile-{key}");
    let dragging = state.read(cx).is_dragging(&defs::quick_access_drag_id(key));
    let status = item.status;
    let has_status = status.is_some_and(|s| !s.label.is_empty() || s.toggle.is_some());
    let mut tile = div()
        .id(SharedString::from(format!("tools-tile-{key}")))
        .group(SharedString::from(group.clone()))
        .relative()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(px(8.))
        .rounded(radius_lg())
        .p(px(12.))
        .text_size(px(text::SM))
        .line_height(px(text::SM_LINE))
        .bg(p.get("surface-interactive"))
        .hover(|s| s.bg(p.get("surface-interactive-hover")))
        .when(ctx.editing, |d| d.cursor_grab())
        .when(dragging, |d| d.opacity(0.5))
        .child({
            let block = div()
                .id(SharedString::from(format!("tools-tile-open-{key}")))
                .flex()
                .flex_col()
                .min_w_0()
                .gap(px(6.))
                .child(icon(&tool_icon(item.tool), 20., p.get("muted-foreground")))
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(item.title.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .text_color(p.get("muted-foreground"))
                        .child(item.description.clone()),
                );
            if ctx.editing {
                block
            } else {
                block.cursor_pointer().on_click(open_tool(ctx, key))
            }
        });
    if has_status || item.pinned {
        tile = tile.child(
            div()
                .mt_auto()
                .flex()
                .min_h(px(20.))
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .children(status.and_then(|s| status_label(ctx, s))),
                )
                .child(
                    div()
                        .ml_auto()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .when(item.pinned, |d| {
                            d.child(icon("panel-left", 16., p.get("muted-foreground")))
                        })
                        .children(status.and_then(|s| status_toggle(ctx, key, s))),
                ),
        );
    }
    tile = tile.child(
        div()
            .absolute()
            .top(px(8.))
            .right(px(8.))
            .child(if ctx.editing {
                edit_button(ctx, item, true, cx)
            } else {
                actions_menu(ctx, item, &group, cx)
            }),
    );
    SortableItem::new(state, defs::quick_access_drag_id(key), tile)
        .whole()
        .disabled(!ctx.editing)
        .into_any_element()
}

/// `ToolRow`.
fn tool_row(ctx: &Ctx, item: &Item, state: &Entity<SortableState>, cx: &App) -> AnyElement {
    let p = &ctx.p;
    let key = item.tool.key;
    let group = format!("row-{key}");
    let hover = p.get("vrcx-0-table-row-hover-surface");
    let dragging = state.read(cx).is_dragging(&defs::catalog_drag_id(key));
    let sub_items: &[status::Item] = if ctx.editing {
        &[]
    } else {
        item.status.map_or(&[], |s| s.items.as_slice())
    };
    let expandable = !sub_items.is_empty();
    let show_items = expandable && item.open;
    let status = item.status;

    let title_cell = {
        let cell = div()
            .id(SharedString::from(format!("tools-row-open-{key}")))
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .gap(px(12.))
            .child(div().w(px(20.)).flex_none().child(icon(
                &tool_icon(item.tool),
                16.,
                p.get("muted-foreground"),
            )))
            .child(
                div()
                    .w(px(256.))
                    .flex_none()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(item.title.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(p.get("muted-foreground"))
                    .child(item.description.clone()),
            );
        if ctx.editing {
            cell
        } else {
            cell.cursor_pointer().on_click(open_tool(ctx, key))
        }
    };

    let page = ctx.page.clone();
    let detail_cell: AnyElement = if ctx.editing {
        div().into_any_element()
    } else if expandable {
        let open = item.open;
        Button::new(SharedString::from(format!("tools-details-{key}")), "")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconXs)
            .text_color(p.alpha("muted-foreground", 50.))
            .icon(if open { "chevron-up" } else { "chevron-down" })
            .title(t("view.tools.status.show_details", cx))
            .on_click(move |_, _, cx| {
                let _ = page.update(cx, |page, cx| {
                    page.rows_open.insert(key.to_string(), !open);
                    cx.notify();
                });
            })
            .into_any_element()
    } else {
        icon("chevron-right", 16., p.alpha("muted-foreground", 50.)).into_any_element()
    };

    let row = div()
        .id(SharedString::from(format!("tools-row-{key}")))
        .group(SharedString::from(group.clone()))
        .flex()
        .items_center()
        .gap(px(12.))
        .h(px(36.))
        .px(px(16.))
        .text_size(px(text::SM))
        .line_height(px(text::SM_LINE))
        .when(!ctx.editing, |d| d.hover(|s| s.bg(hover)))
        .when(ctx.editing, |d| d.cursor_grab().bg(p.get("background")))
        .child(title_cell)
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_end()
                .gap(px(12.))
                .children(status.and_then(|s| status_label(ctx, s)))
                .children(status.and_then(|s| status_toggle(ctx, key, s)))
                .when(item.pinned, |d| {
                    d.child(icon("panel-left", 16., p.get("muted-foreground")))
                }),
        )
        .child({
            let slot = div()
                .flex()
                .flex_none()
                .size(px(24.))
                .items_center()
                .justify_center();
            if ctx.editing {
                slot.child(edit_button(ctx, item, false, cx))
                    .into_any_element()
            } else {
                let kept = ctx.kept(key);
                drawn_if(
                    slot.child(actions_menu(ctx, item, &group, cx)),
                    move |bounds, window| {
                        let y = window.mouse_position().y;
                        let margin = px(POINTER_MARGIN);
                        let near = y >= bounds.top() - margin && y <= bounds.bottom() + margin;
                        kept(window) || near
                    },
                )
                .flex_none()
                .size(px(24.))
                .into_any_element()
            }
        })
        .child(
            div()
                .flex()
                .flex_none()
                .size(px(24.))
                .items_center()
                .justify_center()
                .child(detail_cell),
        );

    // The rows out of view keep their boxes only.
    let in_view = |el: Stateful<Div>, height: f32| {
        let kept = ctx.kept(key);
        drawn_if(el, move |bounds, window| {
            kept(window) || bounds.intersects(&window.content_mask().bounds)
        })
        .flex_none()
        .w_full()
        .h(px(height))
        .into_any_element()
    };
    let mut container = div()
        .flex()
        .flex_col()
        .when(dragging, |d| d.opacity(0.5))
        .child(if ctx.editing {
            row.into_any_element()
        } else {
            in_view(row, 36.)
        });
    if show_items {
        let mut list = div()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(p.get("stroke-subtle"));
        for (index, sub) in sub_items.iter().enumerate() {
            let group = format!("item-{key}-{index}");
            let page = ctx.page.clone();
            let action = sub.action.clone();
            let click = open_tool(ctx, key);
            list = list.child(in_view(
                div()
                    .id(SharedString::from(format!("tools-item-{key}-{index}")))
                    .group(SharedString::from(group.clone()))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .h(px(32.))
                    .px(px(16.))
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .when(index > 0, |d| {
                        d.border_t_1().border_color(p.get("stroke-subtle"))
                    })
                    .hover(|s| s.bg(hover))
                    .child(
                        div()
                            .id(SharedString::from(format!("tools-item-open-{key}-{index}")))
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .items_center()
                            .gap(px(12.))
                            .cursor_pointer()
                            .on_click(click)
                            .child(div().w(px(20.)).flex_none())
                            .child(
                                div()
                                    .w(px(256.))
                                    .flex_none()
                                    .truncate()
                                    .text_color(if sub.enabled {
                                        p.get("foreground")
                                    } else {
                                        p.get("muted-foreground")
                                    })
                                    .child(sub.label.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(text::XS))
                                    .line_height(px(text::XS_LINE))
                                    .text_color(p.get("muted-foreground"))
                                    .child(sub.description.clone()),
                            ),
                    )
                    .child(
                        div().flex().flex_none().items_center().justify_end().child(
                            Switch::new(
                                SharedString::from(format!("tools-item-switch-{key}-{index}")),
                                sub.enabled,
                            )
                            .size(SwitchSize::Sm)
                            .on_change(move |checked, window, cx| {
                                let action = action.clone();
                                let _ = page.update(cx, |page, cx| {
                                    page.set_status_enabled(action, checked, window, cx)
                                });
                            }),
                        ),
                    )
                    .child(div().size(px(24.)).flex_none())
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .size(px(24.))
                            .items_center()
                            .justify_center()
                            .opacity(0.)
                            .group_hover(SharedString::from(group), |s| s.opacity(1.))
                            .child(icon("chevron-right", 16., p.alpha("muted-foreground", 50.))),
                    ),
                32.,
            ));
        }
        container = container.child(list);
    }
    Draggable::new(state, defs::catalog_drag_id(key), container)
        .disabled(!ctx.editing)
        .into_any_element()
}

/// `ToolSection`: a collapsible card whose id is remembered per section,
/// with the top of the section measured for the rail.
fn section(
    ctx: &Ctx,
    id: &str,
    title: SharedString,
    body: AnyElement,
    tops: &std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, f32>>>,
    cx: &App,
) -> AnyElement {
    let p = &ctx.p;
    let open = card_open(id, true, cx);
    let card_id = id.to_string();
    let header = div()
        .id(SharedString::from(format!("{id}-header")))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .px(px(16.))
        .py(px(10.))
        .cursor_pointer()
        .hover(|s| s.bg(p.get("accent")))
        .on_click(move |_, _, cx| {
            let now = card_open(&card_id, true, cx);
            set_card_open(&card_id, !now, cx);
        })
        .child(
            div()
                .min_w_0()
                .text_size(px(text::SM))
                .line_height(px(19.25))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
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
    let measure = {
        let tops = tops.clone();
        let id = id.to_string();
        canvas(
            move |bounds, _, _| {
                tops.borrow_mut().insert(id.clone(), css(bounds.origin.y));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(0.))
    };
    div()
        .relative()
        .flex_none()
        .w_full()
        .child(measure)
        .child(
            div()
                .flex()
                .flex_col()
                .w_full()
                .overflow_hidden()
                .rounded(radius_xl())
                .border_1()
                .border_color(p.get("stroke-subtle"))
                .bg(p.get("surface-raised"))
                .child(header)
                .when(open, |d| d.child(body)),
        )
        .into_any_element()
}

// -------------------------------------------------------------- page

impl ToolsPage {
    /// One tool with its labels and state.
    fn item<'a>(
        &self,
        tool: &'static Tool,
        statuses: &'a Summaries,
        pinned: &std::collections::HashSet<String>,
        open: bool,
        cx: &App,
    ) -> Item<'a> {
        let key = defs::normalize_pinned_key(tool.key);
        Item {
            tool,
            title: t(tool.title_key, cx),
            description: t(tool.description_key, cx),
            status: statuses.get(tool.key),
            pinned: pinned.contains(&key),
            quick: self.quick_access.contains(&key),
            open,
        }
    }

    /// The status cards: `useToolStatusSummaries`' value.
    fn summaries(&self, cx: &App) -> Summaries {
        let tr = |key: &str, count: Option<i64>, params: &[(&str, String)]| -> String {
            match count {
                Some(count) => t_count(key, count, params, cx).to_string(),
                None if params.is_empty() => t(key, cx).to_string(),
                None => t_with(key, params, cx).to_string(),
            }
        };
        let prefs = date_prefs(self.session.read(cx));
        let options = DateOptions::new()
            .date_style(FormatStyle::Medium)
            .time_style(FormatStyle::Short);
        let format = |value: &str| format_date_time(value, &options, &prefs, None, "");
        let built = status::build(&self.raw, &tr, &format);
        let user = self.session.read(cx).user_id.to_string();
        status::with_live(
            built,
            self.raw.offline_probe.as_ref(),
            &user,
            UNOPENED_BUNDLES.load(std::sync::atomic::Ordering::Relaxed),
            &tr,
        )
    }

    /// `useActiveScrollSection`'s `activeId`.
    fn active_section(&mut self, ids: &[String]) -> Option<String> {
        let first = ids.first()?;
        let top = -css(self.scroll.offset().y);
        let max = css(self.scroll.max_offset().y).max(0.);
        if let Some((id, target)) = self.pinned_section.clone() {
            if ids.contains(&id) && (top - target).abs() <= 1. {
                return Some(id);
            }
            self.pinned_section = None;
        }
        if top >= max - 1. {
            return ids.last().cloned();
        }
        let viewport = css(self.scroll.bounds().origin.y);
        let tops = self.section_tops.borrow();
        let mut current = first;
        for id in ids {
            if tops
                .get(id)
                .is_some_and(|y| y - viewport <= SECTION_SCROLL_OFFSET + 1.)
            {
                current = id;
            }
        }
        Some(current.clone())
    }

    /// The vertical tab strip of sections.
    fn rail(&self, items: &[RailItem], active: Option<&str>, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let dark = theme(cx).is_dark();
        let rows = items.iter().map(|item| {
            let is_active = active == Some(item.id.as_str());
            let id = item.id.clone();
            let color = if is_active {
                p.get("foreground")
            } else {
                p.get("muted-foreground")
            };
            div()
                .id(SharedString::from(format!("tools-rail-{}", item.id)))
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(30.))
                .px(px(10.))
                .rounded(radius_md())
                .cursor_pointer()
                .text_size(px(text::SM))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .when(is_active, |d| {
                    d.bg(if dark {
                        p.get("input")
                    } else {
                        p.get("background")
                    })
                })
                .when(!is_active, |d| {
                    d.hover(|s| s.text_color(p.get("foreground")))
                })
                .children(item.icon.map(|name| icon(name, 16., color)))
                .child(div().truncate().child(item.title.clone()))
                .on_click(cx.listener(move |page, _, _, cx| page.scroll_to_section(&id, cx)))
        });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .self_start()
            .w(px(RAIL_WIDTH))
            .gap(px(2.))
            .p(px(2.))
            .rounded(radius_lg())
            .bg(p.get("state-pressed-surface"))
            .children(rows)
            .into_any_element()
    }

    /// The quick access card's body: the tiles (or the empty hint) in the
    /// drop zone, and the recent tools with the edit toggle.
    fn quick_access_body(
        &self,
        ctx: &Ctx,
        tools: &[&'static Tool],
        recent: &[&'static Tool],
        statuses: &Summaries,
        pinned: &std::collections::HashSet<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = &ctx.p;
        let state = self.sortable.clone();
        let over = state.read(cx).is_over(QUICK_ACCESS_DROP_ID);
        let item = |tool: &'static Tool, cx: &App| self.item(tool, statuses, pinned, true, cx);
        let content: AnyElement = if tools.is_empty() {
            let page = ctx.page.clone();
            div()
                .id("tools-quick-empty")
                .flex()
                .min_h(px(64.))
                .w_full()
                .items_center()
                .justify_center()
                .px(px(16.))
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .text_color(p.get("muted-foreground"))
                .cursor_pointer()
                .hover(|s| s.text_color(p.get("foreground")))
                .on_click(move |_, _, cx| {
                    let _ = page.update(cx, |page, cx| {
                        page.editing = true;
                        cx.notify();
                    });
                })
                .child(t("view.tools.quick_access.empty", cx))
                .into_any_element()
        } else {
            let width = if self.zone_width > 0. {
                self.zone_width
            } else {
                600.
            };
            let inner = width - 2. * TILE_PADDING;
            let columns = (((inner + TILE_GAP) / (TILE_MIN + TILE_GAP)).floor() as usize).max(1);
            let tiles: Vec<AnyElement> = tools
                .iter()
                .map(|tool| {
                    div()
                        .min_w_0()
                        .child(quick_tile(ctx, &item(tool, cx), &state, cx))
                        .into_any_element()
                })
                .collect();
            div()
                .grid()
                .grid_cols(columns as u16)
                .gap(px(TILE_GAP))
                .p(px(TILE_PADDING))
                .children(tiles)
                .into_any_element()
        };

        let page = ctx.page.clone();
        let measure = canvas(
            move |bounds, _, cx| {
                let width = css(bounds.size.width);
                let _ = page.update(cx, |page, cx| {
                    if (page.zone_width - width).abs() > 0.5 {
                        page.zone_width = width;
                        cx.notify();
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let outline = if over {
            p.alpha("primary", 70.)
        } else {
            p.alpha("muted-foreground", 50.)
        };
        let zone = div()
            .relative()
            .when(ctx.editing, |d| {
                d.m(px(8.))
                    .overflow_hidden()
                    .rounded(radius_lg())
                    .when(over, |d| d.bg(p.alpha("primary", 5.)))
            })
            .child(measure)
            .child(content)
            .when(ctx.editing, |d| {
                d.child(dashed_border(2., outline, css(radius_lg()) + 1., 1.))
            });
        let zone = Droppable::new(&state, QUICK_ACCESS_DROP_ID, zone).disabled(!ctx.editing);

        let show_recent = !recent.is_empty();
        let page = ctx.page.clone();
        let editing = ctx.editing;
        let footer = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .px(px(16.))
            .py(px(8.))
            .border_t_1()
            .border_color(p.get("stroke-subtle"))
            .when(show_recent, |d| {
                d.child(
                    div()
                        .mr(px(6.))
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .text_color(p.get("muted-foreground"))
                        .child(t("view.tools.recent", cx)),
                )
            })
            .children(recent.iter().map(|tool| {
                let key = tool.key;
                let session = ctx.session.clone();
                Button::new(
                    SharedString::from(format!("tools-recent-{key}")),
                    t(tool.title_key, cx),
                )
                .variant(ButtonVariant::Secondary)
                .size(ButtonSize::Xs)
                .icon(tool_icon(tool))
                .on_click(move |_, window, cx| trigger_tool(&session, key, window, cx))
            }))
            .child(
                div().ml_auto().child(
                    Button::new(
                        "tools-quick-edit",
                        if editing {
                            t("view.tools.quick_access.done", cx)
                        } else {
                            t("view.tools.quick_access.edit", cx)
                        },
                    )
                    .variant(if editing {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Ghost
                    })
                    .size(ButtonSize::Xs)
                    .when(!editing, |b| b.text_color(p.get("muted-foreground")))
                    .on_click(move |_, _, cx| {
                        let _ = page.update(cx, |page, cx| {
                            page.editing = !page.editing;
                            cx.notify();
                        });
                    }),
                ),
            );
        div()
            .flex()
            .flex_col()
            .child(zone)
            .child(footer)
            .into_any_element()
    }

    pub(super) fn view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = window;
        let p = theme(cx).palette().clone();
        let ctx = Ctx {
            page: cx.weak_entity(),
            session: self.session.clone(),
            p: p.clone(),
            editing: self.editing,
            menu_opened: self.menu_opened.clone(),
        };
        let statuses = self.summaries(cx);
        let pinned = self.pinned(cx).clone();
        let filter = self.query.trim().to_lowercase();
        let filtering = !filter.is_empty();
        let show_quick_access = !filtering;
        let hide_pinned = !filtering && !self.editing;
        let listed_in_quick_access = |tool: &Tool| {
            if !hide_pinned {
                return false;
            }
            let key = defs::normalize_pinned_key(tool.key);
            (show_quick_access && self.quick_access.contains(&key)) || pinned.contains(&key)
        };

        let categories = defs::available_categories(&self.capabilities);
        let available = |key: &str| {
            categories
                .iter()
                .flat_map(|(_, tools)| tools.iter().copied())
                .find(|tool| tool.key == key)
        };
        let quick_tools: Vec<&'static Tool> = self
            .quick_access
            .iter()
            .filter_map(|key| available(key))
            .collect();
        let recent_tools: Vec<&'static Tool> = self
            .recent
            .iter()
            .filter_map(|key| available(key))
            .filter(|tool| !self.quick_access.contains(&tool.key.to_string()))
            .filter(|tool| !listed_in_quick_access(tool))
            .collect();
        let visible_categories: Vec<(Category, Vec<&'static Tool>)> = categories
            .iter()
            .map(|(category, tools)| {
                (
                    *category,
                    tools
                        .iter()
                        .copied()
                        .filter(|tool| {
                            !listed_in_quick_access(tool)
                                && (!filtering
                                    || format!(
                                        "{}\n{}",
                                        t(tool.title_key, cx),
                                        t(tool.description_key, cx)
                                    )
                                    .to_lowercase()
                                    .contains(&filter))
                        })
                        .collect::<Vec<_>>(),
                )
            })
            .filter(|(_, tools)| !tools.is_empty())
            .collect();
        let show_recent = !filtering && !self.editing && !recent_tools.is_empty();

        let mut rail_items = Vec::new();
        if show_quick_access {
            rail_items.push(RailItem {
                id: QUICK_ACCESS_SECTION_ID.to_string(),
                icon: Some("star"),
                title: t("view.tools.quick_access.header", cx),
            });
        }
        for (category, _) in &visible_categories {
            rail_items.push(RailItem {
                id: category_section_id(*category),
                icon: None,
                title: t(category.label_key(), cx),
            });
        }
        let rail_ids: Vec<String> = rail_items.iter().map(|item| item.id.clone()).collect();
        let active = self.active_section(&rail_ids);
        let rail = self.rail(&rail_items, active.as_deref(), cx);

        let state = self.sortable.clone();
        let tops = self.section_tops.clone();
        let mut content = Vec::<AnyElement>::new();
        if show_quick_access {
            let body = self.quick_access_body(
                &ctx,
                &quick_tools,
                if show_recent { &recent_tools } else { &[] },
                &statuses,
                &pinned,
                cx,
            );
            content.push(section(
                &ctx,
                QUICK_ACCESS_SECTION_ID,
                t("view.tools.quick_access.header", cx),
                body,
                &tops,
                cx,
            ));
        }

        let catalog_over = state.read(cx).is_over(TOOL_CATALOG_DROP_ID);
        let mut catalog = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .rounded(radius_xl())
            .when(self.editing && catalog_over, |d| {
                d.bg(p.alpha("primary", 5.))
            });
        if visible_categories.is_empty() {
            catalog = catalog.child(
                div()
                    .flex()
                    .min_h(px(128.))
                    .items_center()
                    .justify_center()
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .text_color(p.get("muted-foreground"))
                    .child(t("view.tools.filter_empty", cx)),
            );
        }
        for (category, tools) in &visible_categories {
            let mut list = div()
                .flex()
                .flex_col()
                .overflow_hidden()
                .rounded_b(radius_xl());
            for (index, tool) in tools.iter().enumerate() {
                let open = self.rows_open.get(tool.key).copied().unwrap_or(true);
                let item = self.item(tool, &statuses, &pinned, open, cx);
                let row = tool_row(&ctx, &item, &state, cx);
                list = list.child(
                    div()
                        .when(index > 0, |d| {
                            d.border_t_1().border_color(p.get("stroke-subtle"))
                        })
                        .child(row),
                );
            }
            catalog = catalog.child(section(
                &ctx,
                &category_section_id(*category),
                t(category.label_key(), cx),
                list.into_any_element(),
                &tops,
                cx,
            ));
        }
        content.push(
            Droppable::new(&state, TOOL_CATALOG_DROP_ID, catalog)
                .disabled(!self.editing)
                .into_any_element(),
        );

        let quick_ids: Vec<SharedString> = self
            .quick_access
            .iter()
            .filter(|key| available(key).is_some())
            .map(|key| SharedString::from(defs::quick_access_drag_id(key)))
            .collect();
        let dnd = SortableArea::new(&state, quick_ids)
            .flex()
            .flex_col()
            .gap(px(16.))
            .min_w_0()
            .children(content);

        // The scrolling column with its always-visible bar
        // (`overflow-y-auto`), the rail beside it.
        let handle = self.scroll.clone();
        let thumb = p.get("border");
        let scroller = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                div()
                    .id("tools-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&handle)
                    .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                    .child(div().pt(px(1.)).pb(px(24.)).child(dnd)),
            )
            .child(smooth_wheel(
                "tools-smooth",
                ScrollTarget::Handle(handle.clone()),
                window,
                cx,
            ))
            .child(
                div().absolute().inset_0().child(
                    Scrollbar::new(&handle)
                        .axis(ScrollbarAxis::Vertical)
                        .id("tools-bar")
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
                        }),
                ),
            );

        let page = cx.weak_entity();
        page_scaffold(false)
            .child(page_toolbar().child(page_toolbar_row().child(
                ToolbarSearch::new("tools-search", &self.search).on_clear(move |_, cx| {
                    let _ = page.update(cx, |page, cx| {
                        page.query.clear();
                        cx.notify();
                    });
                }),
            )))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .justify_center()
                    .mt(px(16.))
                    .child(
                        div()
                            .flex()
                            .w_full()
                            .max_w(px(PAGE_MAX_WIDTH))
                            .h_full()
                            .min_h_0()
                            .gap(px(COLUMN_GAP))
                            .child(rail)
                            .child(scroller),
                    ),
            )
    }
}
