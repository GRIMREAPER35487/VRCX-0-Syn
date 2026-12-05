//! The app's data table (`src/components/data-table`): sortable, resizable
//! columns, a column menu on the header, and either pages
//! (`DataTablePagination`) or one virtualised list for long logs.
//!
//! Keep a [`DataTableState`] in an entity (it owns the rows, columns, sort,
//! page and widths) and draw it with [`DataTable`]:
//!
//! ```ignore
//! let state = cx.new(|_| DataTableState::new(columns, rows).sort_by("date", true));
//! DataTable::new("log", &state).page_sizes([10, 25, 50])
//! ```
//!
//! Not drawn: the 100ms delay before a resize handle lights up, column
//! reordering by drag, and the web's window-wide ←/→ page keys (here they
//! work while focus is inside the table; call `previous_page`/`next_page`
//! from the app for the rest).

use std::cmp::Ordering;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    canvas, div, prelude::*, px, uniform_list, AnyElement, App, CursorStyle, ElementId, Entity,
    FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    ScrollHandle, SharedString, StyleRefinement, UniformListScrollHandle, Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};

use crate::components::{icon, tab_stop, text_xs, Activate, Ring};
use crate::layout::ScrollArea;
use crate::overlay::{ContextMenu, MenuItem, Select};
use crate::theme::{radius_md, radius_sm, text, text_features, theme, Palette};

/// `--vrcx-0-table-header-height`; its `border-b` comes after it, as the
/// web table draws it.
const HEADER_H: f32 = 32.;
/// A body row with its border.
const ROW_H: f32 = 40.;
/// `DataTableColumnResizeHandle`: ←/→ step (Shift doubles it).
const RESIZE_STEP: f32 = 16.;

/// GPUI sets `text-xs` (13/18) 1px lower in its line than Chrome does;
/// this lifts it back (without moving the layout).
const XS_NUDGE: f32 = -1.;

fn nudged(text: impl Into<SharedString>) -> impl IntoElement {
    div().relative().top(px(XS_NUDGE)).child(text.into())
}

type CellText<T> = Rc<dyn Fn(&T) -> SharedString>;
type Compare<T> = Rc<dyn Fn(&T, &T) -> Ordering>;

/// How a column's cells are set (`dataTableStyles.ts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CellKind {
    #[default]
    Plain,
    /// `DATA_TABLE_PRIMARY_CELL_CLASS_NAME`: `font-medium`.
    Primary,
}

/// One column: its header, size limits, how its cells read and sort.
pub struct Column<T> {
    id: SharedString,
    label: SharedString,
    size: f32,
    min: f32,
    max: f32,
    sortable: bool,
    desc_first: bool,
    kind: CellKind,
    text: CellText<T>,
    compare: Option<Compare<T>>,
}

impl<T> Column<T> {
    /// `size` is TanStack's `size`; cells show `text(row)`.
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        size: f32,
        text: impl Fn(&T) -> SharedString + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            size,
            min: 20.,
            max: f32::MAX,
            sortable: true,
            desc_first: false,
            kind: CellKind::Plain,
            text: Rc::new(text),
            compare: None,
        }
    }
    pub fn min(mut self, min: f32) -> Self {
        self.min = min;
        self
    }
    pub fn max(mut self, max: f32) -> Self {
        self.max = max;
        self
    }
    /// `enableSorting: false`: a plain header.
    pub fn unsortable(mut self) -> Self {
        self.sortable = false;
        self
    }
    /// The first click sorts descending (`descFirst`).
    pub fn desc_first(mut self) -> Self {
        self.desc_first = true;
        self
    }
    pub fn primary(mut self) -> Self {
        self.kind = CellKind::Primary;
        self
    }
    /// Sort by this instead of the cell text.
    pub fn compare(mut self, f: impl Fn(&T, &T) -> Ordering + 'static) -> Self {
        self.compare = Some(Rc::new(f));
        self
    }
    fn clamp(&self, width: f32) -> f32 {
        width.clamp(self.min, self.max).round()
    }
}

/// A column's sort direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Asc,
    Desc,
}

/// Rows, columns and the table's view of them.
pub struct DataTableState<T> {
    columns: Rc<Vec<Column<T>>>,
    rows: Rc<Vec<T>>,
    /// Rows in display order (indices into `rows`).
    order: Rc<Vec<usize>>,
    sort: Option<(usize, Sort)>,
    initial_sort: Option<(usize, Sort)>,
    widths: Vec<f32>,
    hidden: Vec<bool>,
    page: usize,
    page_size: usize,
    /// A resize drag: column, pointer x and width when it began.
    resizing: Option<(usize, Pixels, f32)>,
}

impl<T: 'static> DataTableState<T> {
    pub fn new(columns: Vec<Column<T>>, rows: Vec<T>) -> Self {
        let widths = columns.iter().map(|c| c.size).collect();
        let hidden = vec![false; columns.len()];
        let mut s = Self {
            columns: Rc::new(columns),
            rows: Rc::new(rows),
            order: Rc::new(Vec::new()),
            sort: None,
            initial_sort: None,
            widths,
            hidden,
            page: 0,
            page_size: 10,
            resizing: None,
        };
        s.reorder();
        s
    }

    /// Starts sorted by column `id`.
    pub fn sort_by(mut self, id: &str, desc: bool) -> Self {
        self.sort = self
            .column_index(id)
            .map(|c| (c, if desc { Sort::Desc } else { Sort::Asc }));
        self.initial_sort = self.sort;
        self.reorder();
        self
    }

    pub fn page_size(mut self, size: usize) -> Self {
        self.page_size = size.max(1);
        self
    }

    pub fn set_rows(&mut self, rows: Vec<T>) {
        self.rows = Rc::new(rows);
        self.reorder();
        self.page = self.page.min(self.page_count() - 1);
    }

    pub fn rows(&self) -> &[T] {
        &self.rows
    }

    fn column_index(&self, id: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.id == id)
    }

    pub fn sorting(&self) -> Option<(SharedString, Sort)> {
        self.sort.map(|(c, s)| (self.columns[c].id.clone(), s))
    }

    /// `DataTableSortButton`: none → asc → desc → none (`descFirst`:
    /// none → desc → asc → none). Sorting returns to the first page.
    pub fn cycle_sort(&mut self, column: usize) {
        let desc_first = self.columns[column].desc_first;
        let current = self.sort.filter(|(c, _)| *c == column).map(|(_, s)| s);
        let next = match (current, desc_first) {
            (None, false) | (Some(Sort::Desc), true) => Some(Sort::Asc),
            (None, true) | (Some(Sort::Asc), false) => Some(Sort::Desc),
            _ => None,
        };
        self.sort = next.map(|s| (column, s));
        self.page = 0;
        self.reorder();
    }

    fn reorder(&mut self) {
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        if let Some((c, dir)) = self.sort {
            let col = &self.columns[c];
            let rows = &self.rows;
            // Stable, like TanStack's: equal rows keep their order.
            order.sort_by(|&a, &b| {
                let o = match &col.compare {
                    Some(f) => f(&rows[a], &rows[b]),
                    None => (col.text)(&rows[a]).cmp(&(col.text)(&rows[b])),
                };
                if dir == Sort::Desc {
                    o.reverse()
                } else {
                    o
                }
            });
        }
        self.order = Rc::new(order);
    }

    pub fn page_count(&self) -> usize {
        self.rows.len().div_ceil(self.page_size).max(1)
    }
    pub fn page(&self) -> usize {
        self.page
    }
    pub fn set_page_size(&mut self, size: usize) {
        self.page_size = size.max(1);
        self.page = 0;
    }
    pub fn previous_page(&mut self) -> bool {
        let can = self.page > 0;
        if can {
            self.page -= 1;
        }
        can
    }
    pub fn next_page(&mut self) -> bool {
        let can = self.page + 1 < self.page_count();
        if can {
            self.page += 1;
        }
        can
    }

    pub fn width(&self, column: usize) -> f32 {
        self.widths[column]
    }
    pub fn set_width(&mut self, column: usize, width: f32) {
        self.widths[column] = self.columns[column].clamp(width);
    }
    pub fn set_hidden(&mut self, column: usize, hidden: bool) {
        // One column always stays.
        if hidden && self.hidden.iter().filter(|h| !**h).count() <= 1 {
            return;
        }
        self.hidden[column] = hidden;
    }
    /// `TableColumnVisibilityMenu`'s reset: sizes, visibility and sort.
    pub fn reset_layout(&mut self) {
        self.widths = self.columns.iter().map(|c| c.size).collect();
        self.hidden.iter_mut().for_each(|h| *h = false);
        self.sort = self.initial_sort;
        self.reorder();
    }

    fn visible(&self) -> Vec<usize> {
        (0..self.columns.len())
            .filter(|c| !self.hidden[*c])
            .collect()
    }
}

/// Draws a [`DataTableState`]. Size it like a div; the table takes the
/// height left over by the pagination row.
#[derive(IntoElement)]
pub struct DataTable<T: 'static> {
    id: ElementId,
    state: Entity<DataTableState<T>>,
    page_sizes: Vec<usize>,
    virtualized: bool,
    style: StyleRefinement,
}

impl<T: 'static> DataTable<T> {
    pub fn new(id: impl Into<ElementId>, state: &Entity<DataTableState<T>>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            page_sizes: vec![10, 25, 50, 100],
            virtualized: false,
            style: StyleRefinement::default(),
        }
    }
    /// The "Rows per page" choices.
    pub fn page_sizes(mut self, sizes: impl IntoIterator<Item = usize>) -> Self {
        self.page_sizes = sizes.into_iter().collect();
        self
    }
    /// Every row in one scrolling list (only the rows on screen are
    /// drawn), without pagination.
    pub fn virtualized(mut self) -> Self {
        self.virtualized = true;
        self
    }
}

impl<T: 'static> Styled for DataTable<T> {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

fn keyed(id: &ElementId, name: &'static str) -> ElementId {
    ElementId::NamedChild(Arc::new(id.clone()), name.into())
}

/// A body cell or header cell box: fixed width, `px-3`, clipped.
fn cell_box(width: f32) -> gpui::Div {
    div()
        .flex_none()
        .w(px(width))
        .px(px(12.))
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
}

/// One body row: `h-10`, the cells, and the row's `border-b` (not on the
/// last row) drawn under, not over, the row's hover surface.
fn body_row<T: 'static>(
    s: &DataTableState<T>,
    columns: &[usize],
    position: usize,
    last: bool,
    p: &Palette,
) -> AnyElement {
    let row = &s.rows[s.order[position]];
    let line = div()
        .id(position)
        .flex()
        .items_center()
        .h(px(if last { ROW_H } else { ROW_H - 1. }))
        .hover({
            let bg = p.get("vrcx-0-table-row-hover-surface");
            move |st| st.bg(bg)
        })
        .children(columns.iter().map(|&c| {
            let col = &s.columns[c];
            cell_box(s.widths[c])
                .when(col.kind == CellKind::Primary, |el| {
                    el.font_weight(FontWeight::MEDIUM)
                })
                .child((col.text)(row))
        }));
    div()
        .child(line)
        .when(!last, |el| {
            el.child(div().h(px(1.)).bg(p.get("vrcx-0-table-divider")))
        })
        .into_any_element()
}

impl<T: 'static> RenderOnce for DataTable<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let id = self.id.clone();
        let entity = self.state.clone();
        let s = entity.read(cx);
        let visible = s.visible();
        let total: f32 = visible.iter().map(|&c| s.widths[c]).sum();
        let sort = s.sort;
        let resizing = s.resizing.map(|(c, _, _)| c);
        let (columns, widths, hidden) = (s.columns.clone(), s.widths.clone(), s.hidden.clone());
        let count = s.order.len();
        // This page's rows (the virtual list draws its rows as they show).
        let page_rows: Vec<AnyElement> = if self.virtualized {
            Vec::new()
        } else {
            let start = s.page * s.page_size;
            let end = (start + s.page_size).min(count);
            (start..end)
                .map(|i| body_row(s, &visible, i, i + 1 == end, &p))
                .collect()
        };

        // ---- Header: `h-8`, `text-xs font-medium`, sticky above the rows.
        let header_cells: Vec<AnyElement> = visible
            .iter()
            .map(|&c| {
                let col = &columns[c];
                let content = if col.sortable {
                    sort_button(&id, c, col.label.clone(), sort, &entity, &p, window, cx)
                        .into_any_element()
                } else {
                    div()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(col.label.clone())
                        .into_any_element()
                };
                cell_box(widths[c])
                    .relative()
                    .h_full()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .pr(px(8.))
                            .min_w(px(0.))
                            .relative()
                            .top(px(XS_NUDGE))
                            .child(content),
                    )
                    .child(resize_handle(
                        &id,
                        c,
                        resizing == Some(c),
                        &entity,
                        &p,
                        window,
                        cx,
                    ))
                    .into_any_element()
            })
            .collect();
        let mut menu = ContextMenu::new(
            keyed(&id, "columns"),
            div()
                .flex()
                .h(px(HEADER_H))
                .text_color(p.get("vrcx-0-table-header-foreground"))
                .font_weight(FontWeight::MEDIUM)
                .map(text_xs)
                .children(header_cells),
        )
        .label("Columns");
        for (c, col) in columns.iter().enumerate() {
            let e = entity.clone();
            let shown = !hidden[c];
            menu = menu.entry(MenuItem::new(col.label.clone()).checked(shown).on_select(
                move |_, cx| {
                    e.update(cx, |s, cx| {
                        s.set_hidden(c, shown);
                        cx.notify();
                    })
                },
            ));
        }
        let e = entity.clone();
        let menu = menu
            .separator()
            .entry(MenuItem::new("Reset layout").on_select(move |_, cx| {
                e.update(cx, |s, cx| {
                    s.reset_layout();
                    cx.notify();
                })
            }));
        let header = div()
            .flex_none()
            .child(menu)
            .child(div().h(px(1.)).bg(p.get("vrcx-0-table-divider")));

        // ---- Body.
        let body =
            if self.virtualized {
                let handle = window
                    .use_keyed_state(keyed(&id, "list"), cx, |_, _| {
                        UniformListScrollHandle::new()
                    })
                    .read(cx)
                    .clone();
                let e = entity.clone();
                let cols = visible.clone();
                let pal = p.clone();
                let list = uniform_list(keyed(&id, "rows"), count, move |range, _, cx| {
                    let s = e.read(cx);
                    range
                        .map(|i| body_row(s, &cols, i, i + 1 == count, &pal))
                        .collect::<Vec<_>>()
                })
                .size_full()
                .track_scroll(&handle);
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.))
                    .child(list)
                    .child(div().absolute().inset_0().child(scrollbar(
                        &handle,
                        keyed(&id, "vbar"),
                        &p,
                    )))
                    .into_any_element()
            } else {
                let handle = window
                    .use_keyed_state(keyed(&id, "body"), cx, |_, _| ScrollHandle::new())
                    .read(cx)
                    .clone();
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.))
                    .child(
                        div()
                            .id(keyed(&id, "viewport"))
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&handle)
                            .children(page_rows),
                    )
                    .child(div().absolute().inset_0().child(scrollbar(
                        &handle,
                        keyed(&id, "vbar"),
                        &p,
                    )))
                    .into_any_element()
            };

        // `DataTableSurface` > `DataTableScrollArea`: the table keeps its
        // columns' width and scrolls sideways when the surface is narrower.
        let surface = ScrollArea::new(keyed(&id, "surface"))
            .horizontal()
            .flex_1()
            .min_h(px(0.))
            .bg(p.get("vrcx-0-main-content-surface"))
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w(px(total))
                    .h_full()
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .text_color(p.get("content-primary"))
                    .child(header)
                    .child(body),
            );

        // The pointer drives a resize anywhere in the window.
        let drag = entity.clone();
        let tracker = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let e = drag.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, _, _, cx| {
                    let Some((c, x0, w0)) = e.read(cx).resizing else {
                        return;
                    };
                    e.update(cx, |s, cx| {
                        s.set_width(c, w0 + f32::from(ev.position.x - x0));
                        cx.notify();
                    });
                });
                let e = drag.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                    if e.read(cx).resizing.is_some() {
                        e.update(cx, |s, cx| {
                            s.resizing = None;
                            cx.notify();
                        });
                    }
                });
            },
        )
        .absolute()
        .size_0();

        let keys = entity.clone();
        let mut root = div()
            .id(self.id.clone())
            .relative()
            .flex()
            .flex_col()
            .gap(px(12.))
            .font_features(text_features(&["tnum"]))
            .when(resizing.is_some(), |el| {
                el.cursor(CursorStyle::ResizeColumn)
            })
            .child(surface)
            .child(tracker)
            .on_key_down(move |ev: &KeyDownEvent, _, cx| {
                let m = &ev.keystroke.modifiers;
                if ev.is_held || m.alt || m.control || m.platform || m.shift {
                    return;
                }
                let moved = match ev.keystroke.key.as_str() {
                    "left" => keys.update(cx, |s, _| s.previous_page()),
                    "right" => keys.update(cx, |s, _| s.next_page()),
                    _ => return,
                };
                if moved {
                    keys.update(cx, |_, cx| cx.notify());
                    cx.stop_propagation();
                }
            });
        root.style().refine(&self.style);
        if !self.virtualized {
            root = root.child(pagination(&id, &entity, &self.page_sizes, &p, window, cx));
        }
        root
    }
}

/// The 10px bar of `DataTableScrollArea` (a `bg-border` thumb).
fn scrollbar(
    handle: &(impl gpui_component::scroll::ScrollbarHandle + Clone),
    id: ElementId,
    p: &Palette,
) -> impl IntoElement {
    let thumb = p.get("border");
    Scrollbar::new(handle)
        .axis(ScrollbarAxis::Vertical)
        .id(id)
        .mode(ScrollbarMode::Always)
        .viewport_from_layout()
        .styles(move |s| {
            let t = move |t: gpui_component::scroll::ScrollbarThumbStyle| {
                t.bg(thumb).width(px(7.)).inset(px(1.)).radius(px(3.5))
            };
            s.track(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                .track_hover(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                .track_active(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                .thumb(t)
                .thumb_hover(t)
                .thumb_active(t)
        })
}

/// `DataTableSortButton`: a `ghost sm` button with `h-auto p-0 gap-1
/// text-xs font-medium text-muted-foreground hover:text-foreground`, the
/// label and an arrow (`ArrowUpDown` at 70% when unsorted).
#[allow(clippy::too_many_arguments)]
fn sort_button<T: 'static>(
    table: &ElementId,
    column: usize,
    label: SharedString,
    sort: Option<(usize, Sort)>,
    state: &Entity<DataTableState<T>>,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let key = ElementId::NamedChild(Arc::new(table.clone()), format!("sort-{column}").into());
    let group: SharedString = format!("sort-{column}").into();
    let (fg, hover) = (p.get("muted-foreground"), p.get("foreground"));
    let dir = sort.filter(|(c, _)| *c == column).map(|(_, s)| s);
    let arrow = match dir {
        Some(Sort::Asc) => {
            icon("arrow-up", 14., fg).group_hover(group.clone(), move |s| s.text_color(hover))
        }
        Some(Sort::Desc) => {
            icon("arrow-down", 14., fg).group_hover(group.clone(), move |s| s.text_color(hover))
        }
        None => icon("arrow-up-down", 14., fg).opacity(0.7),
    };
    let s = state.clone();
    let activate: Activate = Rc::new(move |_, cx| {
        s.update(cx, |s, cx| {
            s.cycle_sort(column);
            cx.notify();
        })
    });
    let click = activate.clone();
    let el = div()
        .id(key.clone())
        .group(group)
        .relative()
        .flex()
        .items_center()
        .gap(px(4.))
        .pr(px(6.))
        .min_w(px(0.))
        .border_1()
        .border_color(gpui::transparent_black())
        .rounded(radius_md())
        .text_color(fg)
        .hover(move |s| s.text_color(hover))
        .cursor_pointer()
        .child(
            div()
                .min_w(px(0.))
                .overflow_hidden()
                .text_ellipsis()
                .child(label),
        )
        .child(arrow)
        .on_click(move |_, w, cx| click(w, cx));
    tab_stop(
        el,
        &key,
        Ring::standard(p),
        radius_md(),
        Some(activate),
        window,
        cx,
    )
}

/// `DataTableColumnResizeHandle`: `absolute right-0 h-full w-1.5
/// cursor-col-resize`, a 2px line (`inset-block 6px`) in
/// `--vrcx-0-resize-accent` on hover, `-active` while dragging; ←/→ resize
/// by 16px (Shift: 32px).
fn resize_handle<T: 'static>(
    table: &ElementId,
    column: usize,
    active: bool,
    state: &Entity<DataTableState<T>>,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let key = ElementId::NamedChild(Arc::new(table.clone()), format!("resize-{column}").into());
    let group: SharedString = format!("resize-{column}").into();
    let hover = p.get("vrcx-0-resize-accent");
    let line = div()
        .absolute()
        .top(px(6.))
        .bottom(px(6.))
        .left(px(2.))
        .w(px(2.))
        .when(active, |el| el.bg(p.get("vrcx-0-resize-accent-active")))
        .when(!active, |el| {
            el.group_hover(group.clone(), move |s| s.bg(hover))
        });
    let (down, keys) = (state.clone(), state.clone());
    let el = div()
        .id(key.clone())
        .group(group)
        .absolute()
        .top_0()
        .right_0()
        .h_full()
        .w(px(6.))
        .cursor(CursorStyle::ResizeColumn)
        .child(line)
        .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, _, cx| {
            down.update(cx, |s, cx| {
                s.resizing = Some((column, e.position.x, s.widths[column]));
                cx.notify();
            });
            cx.stop_propagation();
        })
        // A press here must not also sort.
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_key_down(move |ev: &KeyDownEvent, _, cx| {
            let step = if ev.keystroke.modifiers.shift {
                2. * RESIZE_STEP
            } else {
                RESIZE_STEP
            };
            let delta = match ev.keystroke.key.as_str() {
                "left" => -step,
                "right" => step,
                _ => return,
            };
            keys.update(cx, |s, cx| {
                let w = s.widths[column];
                s.set_width(column, w + delta);
                cx.notify();
            });
            cx.stop_propagation();
        });
    tab_stop(el, &key, Ring::standard(p), px(0.), None, window, cx)
}

/// A `ghost sm` `vrcx-0-quiet-control` page button: chevron, label and the
/// arrow key it answers to.
#[allow(clippy::too_many_arguments)]
fn page_button<T: 'static>(
    key: ElementId,
    label: &'static str,
    next: bool,
    enabled: bool,
    state: &Entity<DataTableState<T>>,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (fg, hover_fg, hover_bg) = (
        p.get("control-quiet-foreground"),
        p.get("control-quiet-hover-foreground"),
        p.get("control-quiet-hover-surface"),
    );
    let group: SharedString = format!("page-{label}").into();
    let chevron = icon(
        if next {
            "chevron-right"
        } else {
            "chevron-left"
        },
        14.,
        fg,
    )
    .when(enabled, |el| {
        el.group_hover(group.clone(), move |s| s.text_color(hover_fg))
    });
    // The app's Geist (a Latin subset) has no arrows: Chrome takes Arial's.
    let shortcut = kbd_arrow(if next { "→" } else { "←" }, p);
    let mut el = div()
        .id(key.clone())
        .group(group)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .h(px(28.))
        .pl(px(if next { 10. } else { 6. }))
        .pr(px(if next { 6. } else { 10. }))
        .rounded(radius_md())
        .border_1()
        .border_color(gpui::transparent_black())
        .text_size(px(12.8))
        .line_height(px(text::XS_LINE))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .map(|el| {
            if next {
                el.child(nudged(label)).child(shortcut).child(chevron)
            } else {
                el.child(chevron).child(nudged(label)).child(shortcut)
            }
        });
    if !enabled {
        return el.opacity(0.5).into_any_element();
    }
    let s = state.clone();
    let activate: Activate = Rc::new(move |_, cx| {
        s.update(cx, |s, cx| {
            if next {
                s.next_page()
            } else {
                s.previous_page()
            };
            cx.notify();
        })
    });
    let click = activate.clone();
    el = el
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
        .on_click(move |_, w, cx| click(w, cx));
    tab_stop(
        el,
        &key,
        Ring::standard(p),
        radius_md(),
        Some(activate),
        window,
        cx,
    )
    .into_any_element()
}

/// `KeyboardShortcut` for an arrow key: a `Kbd` (`h-5 min-w-5 px-1
/// rounded-sm bg-muted text-xs`) holding Arial's arrow.
fn kbd_arrow(glyph: &'static str, p: &Palette) -> impl IntoElement {
    text_xs(
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(20.))
            .min_w(px(20.))
            .px(px(4.))
            .rounded(radius_sm())
            .bg(p.get("muted"))
            .text_color(p.get("muted-foreground"))
            .font_family("Arial"),
    )
    .child(glyph)
}

/// `DataTablePagination`: "Rows per page" and its select, then Previous,
/// "page / pages" and Next, in `text-xs text-content-tertiary`.
fn pagination<T: 'static>(
    table: &ElementId,
    state: &Entity<DataTableState<T>>,
    sizes: &[usize],
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let s = state.read(cx);
    let (page, pages, size) = (s.page, s.page_count(), s.page_size);
    let selected = sizes.iter().position(|&n| n == size).unwrap_or(0);
    let sizes_owned: Vec<usize> = sizes.to_vec();
    let e = state.clone();
    let select = Select::new(
        keyed(table, "page-size"),
        sizes.iter().map(|n| SharedString::from(n.to_string())),
        selected,
        80.,
    )
    .small()
    .text_color(p.get("content-secondary"))
    .on_change(move |i, _, cx| {
        let n = sizes_owned[i];
        e.update(cx, |s, cx| {
            s.set_page_size(n);
            cx.notify();
        })
    });
    let prev = page_button(
        keyed(table, "prev"),
        "Previous",
        false,
        page > 0,
        state,
        p,
        window,
        cx,
    );
    let next = page_button(
        keyed(table, "next"),
        "Next",
        true,
        page + 1 < pages,
        state,
        p,
        window,
        cx,
    );
    div()
        .flex()
        .flex_wrap()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .text_color(p.get("content-tertiary"))
        .map(text_xs)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(nudged("Rows per page"))
                .child(select),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .child(prev)
                .child(
                    div()
                        .relative()
                        .top(px(XS_NUDGE))
                        .mx(px(4.))
                        .text_color(p.get("content-secondary"))
                        .font_weight(FontWeight::MEDIUM)
                        .child(format!("{} / {}", page + 1, pages)),
                )
                .child(next),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> DataTableState<(u32, &'static str)> {
        DataTableState::new(
            vec![
                Column::new("n", "N", 80., |r: &(u32, &str)| r.0.to_string().into())
                    .compare(|a, b| a.0.cmp(&b.0)),
                Column::new("name", "Name", 100., |r: &(u32, &str)| r.1.into()).min(60.),
            ],
            vec![(3, "c"), (1, "a"), (2, "b"), (10, "a")],
        )
        .page_size(3)
    }

    #[test]
    fn sort_cycles_asc_desc_none_and_is_stable() {
        let mut t = table();
        let order = |t: &DataTableState<(u32, &str)>| {
            t.order.iter().map(|&i| t.rows[i].0).collect::<Vec<_>>()
        };
        t.cycle_sort(0);
        assert_eq!(order(&t), [1, 2, 3, 10]);
        t.cycle_sort(0);
        assert_eq!(order(&t), [10, 3, 2, 1]);
        t.cycle_sort(0);
        assert_eq!(order(&t), [3, 1, 2, 10]);
        // Ties keep the rows' order.
        t.cycle_sort(1);
        assert_eq!(order(&t), [1, 10, 2, 3]);
    }

    #[test]
    fn pages_and_widths_clamp() {
        let mut t = table();
        assert_eq!(t.page_count(), 2);
        assert!(!t.previous_page());
        assert!(t.next_page());
        assert!(!t.next_page());
        t.set_width(1, 10.);
        assert_eq!(t.width(1), 60.);
        t.set_width(0, 90.4);
        assert_eq!(t.width(0), 90.);
        t.set_hidden(0, true);
        t.set_hidden(1, true);
        assert_eq!(t.visible(), [1]);
        t.reset_layout();
        assert_eq!((t.width(0), t.visible().len()), (80., 2));
    }
}
