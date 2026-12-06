//! The app's data table (`src/components/data-table`): sortable, resizable
//! and movable columns, a column menu on each header, and either pages
//! (`DataTablePagination`) or one virtualised list for long logs. Rows can
//! be clicked, selected, expanded (the feed's detail row) and striped.
//!
//! Keep a [`DataTableState`] in an entity (it owns the rows, columns, sort,
//! page, widths, column order and expanded rows) and draw it with
//! [`DataTable`]:
//!
//! ```ignore
//! let state = cx.new(|_| DataTableState::new(columns, rows).sort_by("date", true));
//! DataTable::new("log", &state).page_sizes([10, 25, 50])
//! ```
//!
//! A dragged column's neighbours slide aside as it passes them (200ms, like
//! the header's `horizontalListSortingStrategy`), and
//! [`DataTableState::order_lock`] keeps `columnOrderLocked`.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, font, list, prelude::*, px, AnyElement, App, CursorStyle, ElementId, Entity,
    FocusHandle, FontWeight, Hsla, KeyDownEvent, ListAlignment, ListState, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollHandle, SharedString,
    StyleRefinement, Subscription, TextRun, Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};

use crate::components::{icon, tab_stop, text_xs, Activate, Ring};
use crate::layout::ScrollArea;
use crate::overlay::{ContextMenu, MenuItem, Select};
use crate::theme::{radius_lg, radius_md, radius_sm, text, text_features, theme, Palette, FONT};

/// `--vrcx-0-table-header-height`; its `border-b` comes after it, as the
/// web table draws it.
const HEADER_H: f32 = 32.;
/// `--vrcx-0-table-row-height`, the row with its border.
const ROW_H: f32 = 40.;
/// `DataTableEmptyRow`: `h-24`.
const EMPTY_H: f32 = 96.;
/// `DataTableColumnResizeHandle`: ←/→ step (Shift doubles it).
const RESIZE_STEP: f32 = 16.;
/// dnd-kit's pointer `activationConstraint: { distance: 6 }`.
const DRAG_START: f32 = 6.;
/// The resize line: `transition: background-color var(--motion-standard)
/// var(--ease-out-ui)`, `transition-delay: 100ms` on hover.
const LINE_FADE: Duration = Duration::from_millis(160);
const LINE_DELAY: Duration = Duration::from_millis(100);
/// dnd-kit's sortable transition: `transform 200ms ease`.
const SLIDE: Duration = Duration::from_millis(200);

/// GPUI sets `text-xs` (13/18) 1px lower in its line than Chrome does;
/// this lifts it back (without moving the layout).
const XS_NUDGE: f32 = -1.;

fn nudged(text: impl Into<SharedString>) -> impl IntoElement {
    div().relative().top(px(XS_NUDGE)).child(text.into())
}

type CellText<T> = Rc<dyn Fn(&T) -> SharedString>;
type Compare<T> = Rc<dyn Fn(&T, &T) -> Ordering>;
type RowClick<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;
type RowTest<T> = Rc<dyn Fn(&T) -> bool>;
type RowDetail<T> = Rc<dyn Fn(&T, &mut Window, &mut App) -> AnyElement>;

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
    movable: bool,
    hideable: bool,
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
            movable: true,
            hideable: true,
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
    /// `meta.disableReorder`: no grip, no Move left/right.
    pub fn fixed(mut self) -> Self {
        self.movable = false;
        self
    }
    /// `enableHiding: false`: always shown, not in the column list.
    pub fn always_shown(mut self) -> Self {
        self.hideable = false;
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

/// A column being dragged by its grip (pointer or keyboard).
#[derive(Clone, Copy, Debug)]
struct ColumnDrag {
    column: usize,
    /// Pointer x when it was pressed.
    x0: Pixels,
    /// How far the column has moved.
    dx: f32,
    /// Past the 6px threshold (or picked up from the keyboard).
    active: bool,
    keyboard: bool,
}

/// The resize line's fade: which handle, towards shown or hidden, since
/// when, and from what opacity.
#[derive(Clone, Copy, Debug)]
struct LineFade {
    column: usize,
    showing: bool,
    since: Instant,
    from: f32,
}

/// `cubic-bezier(0.23, 1, 0.32, 1)` (`--ease-out-ui`) at `t`.
fn ease_out_ui(t: f32) -> f32 {
    cubic_bezier((0.23, 1., 0.32, 1.), t)
}

/// CSS `ease` (`cubic-bezier(0.25, 0.1, 0.25, 1)`) at `t`.
fn ease(t: f32) -> f32 {
    cubic_bezier((0.25, 0.1, 0.25, 1.), t)
}

pub(crate) fn cubic_bezier((x1, y1, x2, y2): (f32, f32, f32, f32), t: f32) -> f32 {
    if t <= 0. {
        return 0.;
    }
    if t >= 1. {
        return 1.;
    }
    let bez = |a: f32, b: f32, s: f32| {
        3. * a * s * (1. - s).powi(2) + 3. * b * s * s * (1. - s) + s.powi(3)
    };
    // Solve x(s) = t by bisection, then return y(s).
    let (mut lo, mut hi) = (0_f32, 1_f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.;
        if bez(x1, x2, mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bez(y1, y2, (lo + hi) / 2.)
}

/// A column sliding from one drag offset to another.
#[derive(Clone, Copy)]
struct Slide {
    from: f32,
    to: f32,
    since: Instant,
}

impl Slide {
    /// The offset now, and whether it is still moving.
    fn at(&self) -> (f32, bool) {
        let t = self.since.elapsed().as_secs_f32() / SLIDE.as_secs_f32();
        if t >= 1. {
            (self.to, false)
        } else {
            (self.from + (self.to - self.from) * ease(t), true)
        }
    }
}

impl LineFade {
    /// Opacity now, and whether it is still changing.
    fn alpha(&self) -> (f32, bool) {
        let elapsed = self.since.elapsed();
        if self.showing {
            let t = elapsed.saturating_sub(LINE_DELAY).as_secs_f32() / LINE_FADE.as_secs_f32();
            let t = t.min(1.);
            (self.from + (1. - self.from) * ease_out_ui(t), t < 1.)
        } else {
            let t = (elapsed.as_secs_f32() / LINE_FADE.as_secs_f32()).min(1.);
            (self.from * (1. - ease_out_ui(t)), t < 1.)
        }
    }
}

/// Rows, columns and the table's view of them.
pub struct DataTableState<T> {
    columns: Rc<Vec<Column<T>>>,
    rows: Rc<Vec<T>>,
    /// Rows in display order (indices into `rows`).
    order: Rc<Vec<usize>>,
    sort: Option<(usize, Sort)>,
    widths: Vec<f32>,
    hidden: Vec<bool>,
    /// Columns in display order (indices into `columns`).
    column_order: Vec<usize>,
    /// Expanded rows (indices into `rows`).
    expanded: HashSet<usize>,
    page: usize,
    page_size: usize,
    /// A resize drag: column, pointer x and width when it began.
    resizing: Option<(usize, Pixels, f32)>,
    dragging: Option<ColumnDrag>,
    /// Columns sliding aside (or settling after a drop), by column.
    slides: RefCell<HashMap<usize, Slide>>,
    /// `meta.columnOrderLocked`; `None` when the table offers no lock.
    order_lock: Option<bool>,
    fade: Option<LineFade>,
    /// The virtual list's rows (variable height: expanded rows grow).
    list: ListState,
    /// The list width its row-height hints were given for (GPUI drops
    /// them whenever the list's width changes).
    hinted_width: std::cell::Cell<Option<Pixels>>,
}

impl<T: 'static> DataTableState<T> {
    pub fn new(columns: Vec<Column<T>>, rows: Vec<T>) -> Self {
        let widths = columns.iter().map(|c| c.size).collect();
        let hidden = vec![false; columns.len()];
        let column_order = (0..columns.len()).collect();
        let mut s = Self {
            columns: Rc::new(columns),
            rows: Rc::new(rows),
            order: Rc::new(Vec::new()),
            sort: None,
            widths,
            hidden,
            column_order,
            expanded: HashSet::new(),
            page: 0,
            page_size: 10,
            resizing: None,
            dragging: None,
            slides: RefCell::new(HashMap::new()),
            order_lock: None,
            fade: None,
            list: ListState::new(0, ListAlignment::Top, px(ROW_H * 4.)),
            hinted_width: std::cell::Cell::new(None),
        };
        s.reorder();
        s
    }

    /// Starts sorted by column `id`.
    pub fn sort_by(mut self, id: &str, desc: bool) -> Self {
        self.sort = self
            .column_index(id)
            .map(|c| (c, if desc { Sort::Desc } else { Sort::Asc }));
        self.reorder();
        self
    }

    /// Offers "Lock column order" in the header menu (the web shows it
    /// when the table keeps `columnOrderLocked`), starting `locked`.
    pub fn order_lock(mut self, locked: bool) -> Self {
        self.order_lock = Some(locked);
        self
    }
    pub fn order_locked(&self) -> bool {
        self.order_lock == Some(true)
    }
    pub fn set_order_locked(&mut self, locked: bool) {
        if self.order_lock.is_some() {
            self.order_lock = Some(locked);
            self.dragging = None;
        }
    }

    /// `canReorder`: not locked and more than one movable visible column.
    fn can_reorder(&self) -> bool {
        !self.order_locked()
            && self
                .visible()
                .iter()
                .filter(|&&c| self.columns[c].movable)
                .count()
                > 1
    }

    pub fn page_size(mut self, size: usize) -> Self {
        self.page_size = size.max(1);
        self
    }

    pub fn set_rows(&mut self, rows: Vec<T>) {
        self.rows = Rc::new(rows);
        self.expanded.clear();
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
    /// none → desc → asc → none).
    pub fn cycle_sort(&mut self, column: usize) {
        let desc_first = self.columns[column].desc_first;
        let current = self.sort.filter(|(c, _)| *c == column).map(|(_, s)| s);
        let next = match (current, desc_first) {
            (None, false) | (Some(Sort::Desc), true) => Some(Sort::Asc),
            (None, true) | (Some(Sort::Asc), false) => Some(Sort::Desc),
            _ => None,
        };
        self.set_sort(column, next);
    }

    /// Sorts by `column` (`None`: clears sorting). Returns to the first page.
    pub fn set_sort(&mut self, column: usize, sort: Option<Sort>) {
        self.sort = sort.map(|s| (column, s));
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
        self.list.reset_with_uniform_height(order.len(), px(ROW_H));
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
        if hidden && self.visible().len() <= 1 {
            return;
        }
        self.hidden[column] = hidden;
    }
    pub fn is_hidden(&self, column: usize) -> bool {
        self.hidden[column]
    }

    /// `moveColumnTo`: `column` takes `target`'s place in the column order.
    pub fn move_column(&mut self, column: usize, target: usize) {
        let from = self.column_order.iter().position(|&c| c == column);
        let to = self.column_order.iter().position(|&c| c == target);
        if let (Some(from), Some(to)) = (from, to) {
            if from != to {
                let c = self.column_order.remove(from);
                self.column_order.insert(to, c);
            }
        }
    }

    /// `getAdjacentReorderableColumnId`: the next movable visible column
    /// left (`-1`) or right (`1`) of `column`.
    fn adjacent(&self, column: usize, direction: isize) -> Option<usize> {
        let movable: Vec<usize> = self
            .visible()
            .into_iter()
            .filter(|&c| self.columns[c].movable)
            .collect();
        let i = movable.iter().position(|&c| c == column)? as isize + direction;
        (i >= 0).then(|| movable.get(i as usize).copied()).flatten()
    }

    /// `resetTableLayout`: visibility, column order and sizes (not sort).
    pub fn reset_layout(&mut self) {
        self.widths = self.columns.iter().map(|c| c.size).collect();
        self.hidden.iter_mut().for_each(|h| *h = false);
        self.column_order = (0..self.columns.len()).collect();
        self.slides.borrow_mut().clear();
    }

    /// Opens or closes the detail row under `row` (an index into `rows`).
    pub fn toggle_expanded(&mut self, row: usize) {
        if !self.expanded.remove(&row) {
            self.expanded.insert(row);
        }
        if let Some(position) = self.order.iter().position(|&r| r == row) {
            self.list.remeasure_items(position..position + 1);
        }
    }
    pub fn is_expanded(&self, row: usize) -> bool {
        self.expanded.contains(&row)
    }

    /// Visible columns in display order.
    fn visible(&self) -> Vec<usize> {
        self.column_order
            .iter()
            .copied()
            .filter(|&c| !self.hidden[c])
            .collect()
    }

    /// Where each visible column is drawn while one is dragged: its offset,
    /// and the column it would land on (dnd-kit's `closestCenter` and
    /// `horizontalListSortingStrategy`: the dragged column follows the
    /// pointer, the ones it passes step aside by its width).
    fn drag_layout(&self, visible: &[usize]) -> Option<(usize, usize, Vec<f32>)> {
        let d = self.dragging.filter(|d| d.active)?;
        let a = visible.iter().position(|&c| c == d.column)?;
        let mut lefts = Vec::with_capacity(visible.len());
        let mut x = 0.;
        for &c in visible {
            lefts.push(x);
            x += self.widths[c];
        }
        let w = self.widths[d.column];
        let center = lefts[a] + w / 2. + d.dx;
        let target = (0..visible.len())
            .filter(|&i| i == a || self.columns[visible[i]].movable)
            .min_by(|&i, &j| {
                let ci = (lefts[i] + self.widths[visible[i]] / 2. - center).abs();
                let cj = (lefts[j] + self.widths[visible[j]] / 2. - center).abs();
                ci.total_cmp(&cj)
            })
            .unwrap_or(a);
        let offsets = (0..visible.len())
            .map(|i| {
                if i == a {
                    d.dx
                } else if a < target && i > a && i <= target {
                    -w
                } else if target < a && i >= target && i < a {
                    w
                } else {
                    0.
                }
            })
            .collect();
        Some((a, target, offsets))
    }

    /// The keyboard drag's offset so the column sits on visible slot `to`.
    fn keyboard_dx(&self, visible: &[usize], column: usize, to: usize) -> f32 {
        let a = visible.iter().position(|&c| c == column).unwrap_or(0);
        let left = |i: usize| visible[..i].iter().map(|&c| self.widths[c]).sum::<f32>();
        let center = |i: usize| left(i) + self.widths[visible[i]] / 2.;
        center(to) - center(a)
    }

    /// Each visible column's drawn offset now, which one (by visible
    /// position) is lifted, and whether any is still sliding. Columns ease
    /// to their drag offsets over 200ms; the one under the pointer follows
    /// it at once (a keyboard-moved one slides too).
    fn offsets(&self, visible: &[usize]) -> (Option<usize>, Vec<f32>, bool) {
        let drag = self.drag_layout(visible);
        let pointer = self.dragging.is_some_and(|d| d.active && !d.keyboard);
        let mut slides = self.slides.borrow_mut();
        let mut moving = false;
        let offsets = visible
            .iter()
            .enumerate()
            .map(|(i, &c)| {
                let target = drag.as_ref().map_or(0., |d| d.2[i]);
                if pointer && drag.as_ref().is_some_and(|d| d.0 == i) {
                    slides.remove(&c);
                    return target;
                }
                match slides.get(&c) {
                    Some(s) if s.to == target => {}
                    None if target == 0. => return 0.,
                    current => {
                        let from = current.map_or(0., |s| s.at().0);
                        slides.insert(
                            c,
                            Slide {
                                from,
                                to: target,
                                since: Instant::now(),
                            },
                        );
                    }
                }
                let (x, m) = slides[&c].at();
                moving |= m;
                if !m && x == 0. {
                    slides.remove(&c);
                }
                x
            })
            .collect();
        (drag.map(|d| d.0), offsets, moving)
    }

    /// Ends a column drag, moving the column where it was dropped; every
    /// column then eases from where it was drawn into its new place.
    fn drop_column(&mut self) {
        let visible = self.visible();
        let (_, offsets, _) = self.offsets(&visible);
        let lefts = |visible: &[usize], widths: &[f32]| {
            let mut x = 0.;
            visible
                .iter()
                .map(|&c| {
                    let l = x;
                    x += widths[c];
                    (c, l)
                })
                .collect::<HashMap<usize, f32>>()
        };
        let before = lefts(&visible, &self.widths);
        if let Some((a, target, _)) = self.drag_layout(&visible) {
            if a != target {
                self.move_column(visible[a], visible[target]);
            }
        }
        self.dragging = None;
        let after = lefts(&self.visible(), &self.widths);
        let now = Instant::now();
        let mut slides = self.slides.borrow_mut();
        slides.clear();
        for (i, &c) in visible.iter().enumerate() {
            let from = before[&c] + offsets[i] - after[&c];
            if from != 0. {
                slides.insert(
                    c,
                    Slide {
                        from,
                        to: 0.,
                        since: now,
                    },
                );
            }
        }
    }

    fn line_alpha(&self, column: usize) -> (f32, bool) {
        match self.fade {
            Some(f) if f.column == column => f.alpha(),
            _ => (0., false),
        }
    }
    fn hover_line(&mut self, column: usize, hovered: bool) {
        let from = self.line_alpha(column).0;
        self.fade = Some(LineFade {
            column,
            showing: hovered,
            since: Instant::now(),
            from,
        });
    }
}

/// Row behaviour given to [`DataTable`], shared with the virtual list.
struct RowLook<T> {
    on_click: Option<RowClick<T>>,
    selected: Option<RowTest<T>>,
    detail: Option<RowDetail<T>>,
    striped: bool,
}

impl<T> Clone for RowLook<T> {
    fn clone(&self) -> Self {
        Self {
            on_click: self.on_click.clone(),
            selected: self.selected.clone(),
            detail: self.detail.clone(),
            striped: self.striped,
        }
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
    paginated: bool,
    look: RowLook<T>,
    empty: SharedString,
    keys_scope: Option<FocusHandle>,
    style: StyleRefinement,
}

impl<T: 'static> DataTable<T> {
    pub fn new(id: impl Into<ElementId>, state: &Entity<DataTableState<T>>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            page_sizes: vec![10, 25, 50, 100],
            virtualized: false,
            paginated: true,
            look: RowLook {
                on_click: None,
                selected: None,
                detail: None,
                striped: false,
            },
            empty: "No data".into(),
            keys_scope: None,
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
    /// Every row, without the pagination row (`DataTableView`).
    pub fn unpaginated(mut self) -> Self {
        self.paginated = false;
        self
    }
    /// Runs on a click on a row (`cursor-pointer`).
    pub fn on_row_click(mut self, f: impl Fn(&T, &mut Window, &mut App) + 'static) -> Self {
        self.look.on_click = Some(Rc::new(f));
        self
    }
    /// `data-state="selected"` on the rows this picks.
    pub fn selected(mut self, f: impl Fn(&T) -> bool + 'static) -> Self {
        self.look.selected = Some(Rc::new(f));
        self
    }
    /// A click on a row opens a detail row under it (`row.toggleExpanded`,
    /// `data-state="expanded"`) drawn by `f`.
    pub fn expandable(
        mut self,
        f: impl Fn(&T, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.look.detail = Some(Rc::new(f));
        self
    }
    /// Alternate rows on `--vrcx-0-table-row-striped-surface` (the app's
    /// striped-tables preference, `is-striped-table`).
    pub fn striped(mut self, striped: bool) -> Self {
        self.look.striped = striped;
        self
    }
    /// `DataTableEmptyRow`'s text when there are no rows.
    pub fn empty_text(mut self, text: impl Into<SharedString>) -> Self {
        self.empty = text.into();
        self
    }
    /// ←/→ turn pages while focus is nowhere or inside this (the page the
    /// table is on; by default the table itself), as
    /// `usePaginationKeyboardShortcuts` scopes them to the page.
    pub fn page_keys_scope(mut self, focus: &FocusHandle) -> Self {
        self.keys_scope = Some(focus.clone());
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
}

/// Width of `text` in the table's body font (Geist `text-sm`, kerned,
/// `tabular-nums`).
fn text_width(text: &str, weight: FontWeight, window: &Window) -> f32 {
    if text.is_empty() {
        return 0.;
    }
    let mut f = font(FONT);
    f.weight = weight;
    f.features = text_features(&["tnum"]);
    let run = TextRun {
        len: text.len(),
        font: f,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .shape_line(
                SharedString::from(text.to_string()),
                px(text::SM),
                &[run],
                None,
            )
            .width,
    )
}

/// `text-overflow: ellipsis` as Chrome does it: the longest start of the
/// text that fits with "…" after it, measured with kerning. (GPUI's own
/// truncation adds up unkerned letters and cuts a letter sooner.)
fn fit_text(text: SharedString, width: f32, weight: FontWeight, window: &Window) -> SharedString {
    if text_width(&text, weight, window) <= width {
        return text;
    }
    let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).skip(1).collect();
    let fits = |end: usize| text_width(&format!("{}…", &text[..end]), weight, window) <= width;
    let (mut lo, mut hi) = (0usize, ends.len());
    // Largest k with ends[..k] fitting (binary search on a monotone test).
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(ends[mid - 1]) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    match lo {
        0 => "…".into(),
        k => format!("{}…", &text[..ends[k - 1]]).into(),
    }
}

/// The parts of one drawn row of cells: each visible column's cell, moved
/// by the drag offsets; the dragged one is drawn last (above the others)
/// at 60% (`opacity-60 z-10`), with an empty slot where it was.
fn lay_out_cells(
    cells: Vec<(f32, AnyElement)>,
    (dragged, offsets): &(Option<usize>, Vec<f32>),
) -> Vec<AnyElement> {
    if dragged.is_none() && offsets.iter().all(|&x| x == 0.) {
        return cells.into_iter().map(|(_, el)| el).collect();
    }
    let mut out = Vec::with_capacity(cells.len() + 1);
    let mut lifted = None;
    let mut left = 0.;
    for (i, (width, el)) in cells.into_iter().enumerate() {
        if Some(i) == *dragged {
            out.push(div().flex_none().w(px(width)).into_any_element());
            lifted = Some(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(left + offsets[i]))
                    .flex()
                    .items_center()
                    .opacity(0.6)
                    .child(el)
                    .into_any_element(),
            );
        } else {
            out.push(
                div()
                    .flex_none()
                    .relative()
                    .left(px(offsets[i]))
                    .flex()
                    .items_center()
                    .h_full()
                    .child(el)
                    .into_any_element(),
            );
        }
        left += width;
    }
    out.extend(lifted);
    out
}

/// What a frame needs of the state, held apart from it so that drawing a
/// detail row (which needs `cx`) can read rows at the same time.
struct View<T> {
    columns: Rc<Vec<Column<T>>>,
    rows: Rc<Vec<T>>,
    order: Rc<Vec<usize>>,
    widths: Vec<f32>,
    visible: Vec<usize>,
    /// The lifted column (visible position) and every column's offset.
    drag: (Option<usize>, Vec<f32>),
    /// A column is sliding: draw again next frame.
    sliding: bool,
}

impl<T: 'static> DataTableState<T> {
    fn view(&self) -> View<T> {
        let visible = self.visible();
        let (lifted, offsets, sliding) = self.offsets(&visible);
        View {
            columns: self.columns.clone(),
            rows: self.rows.clone(),
            order: self.order.clone(),
            widths: self.widths.clone(),
            drag: (lifted, offsets),
            sliding,
            visible,
        }
    }
}

impl<T> View<T> {
    fn total(&self) -> f32 {
        self.visible.iter().map(|&c| self.widths[c]).sum()
    }
}

/// What the body draws, in order: data rows and the detail rows under the
/// expanded ones.
#[derive(Clone, Copy)]
enum BodyItem {
    Row(usize),
    Detail(usize),
}

/// One body item: a row (`h-10`) or its detail row, then the `border-b`
/// (not after the body's last child, `[&_tr:last-child]:border-0`), drawn
/// under the row's surface rather than over it. `child` is its place among
/// the body's children (`nth-child(even)` stripes).
#[allow(clippy::too_many_arguments)]
fn body_item<T: 'static>(
    v: &View<T>,
    state: &Entity<DataTableState<T>>,
    item: BodyItem,
    child: usize,
    last: bool,
    look: &RowLook<T>,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let total = v.total();
    // The header's border is counted in its 32px, so every row, the last
    // too, is 39px over its border.
    let h = ROW_H - 1.;
    let line = match item {
        BodyItem::Row(position) => {
            let index = v.order[position];
            let row = &v.rows[index];
            let selected = look.selected.as_ref().is_some_and(|f| f(row));
            let cells = v
                .visible
                .iter()
                .map(|&c| {
                    let col = &v.columns[c];
                    let weight = if col.kind == CellKind::Primary {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    };
                    let width = v.widths[c];
                    let text = fit_text((col.text)(row), width - 24., weight, window);
                    let cell = cell_box(width)
                        .font_weight(weight)
                        .child(text)
                        .into_any_element();
                    (width, cell)
                })
                .collect();
            let (bg, hover) = if selected {
                (
                    Some(p.get("vrcx-0-table-row-selected-surface")),
                    p.get("vrcx-0-table-row-selected-hover-surface"),
                )
            } else {
                (
                    (look.striped && child % 2 == 1)
                        .then(|| p.get("vrcx-0-table-row-striped-surface")),
                    p.get("vrcx-0-table-row-hover-surface"),
                )
            };
            let on_click = look.on_click.clone();
            let expands = look.detail.is_some();
            let e = state.clone();
            div()
                .id(("row", index))
                .relative()
                .flex()
                .items_center()
                .w(px(total))
                .h(px(h))
                .when_some(bg, |el, bg| el.bg(bg))
                .hover(move |st| st.bg(hover))
                .when(on_click.is_some() || expands, |el| {
                    el.cursor_pointer().on_click(move |_, window, cx| {
                        if expands {
                            e.update(cx, |s, cx| {
                                s.toggle_expanded(index);
                                cx.notify();
                            });
                        }
                        if let Some(f) = &on_click {
                            let rows = e.read(cx).rows.clone();
                            f(&rows[index], window, cx);
                        }
                    })
                })
                .children(lay_out_cells(cells, &v.drag))
                .into_any_element()
        }
        BodyItem::Detail(position) => {
            let index = v.order[position];
            let content = look.detail.as_ref().map(|f| f(&v.rows[index], window, cx));
            // `has-aria-expanded` / `data-[state=expanded]`: the same
            // surface hovered or not.
            div()
                .flex()
                .items_center()
                .w(px(total))
                .min_h(px(h))
                .px(px(12.))
                .py(px(8.))
                .bg(p.get("vrcx-0-table-row-expanded-surface"))
                .children(content)
                .into_any_element()
        }
    };
    let divider = p.get(if look.striped {
        "vrcx-0-table-striped-divider"
    } else {
        "vrcx-0-table-divider"
    });
    div()
        .flex_none()
        .child(line)
        .when(!last, |el| {
            el.child(div().w(px(total)).h(px(1.)).bg(divider))
        })
        .into_any_element()
}

/// Turns pages on ←/→ anywhere in the window, as
/// `usePaginationKeyboardShortcuts` does: not with a modifier, not when
/// something handled the key (a text field's caret, a slider, tabs, a
/// menu), and not while focus is outside `scope`.
fn page_keys<T: 'static>(
    state: &Entity<DataTableState<T>>,
    scope: FocusHandle,
    window: &Window,
    cx: &mut App,
) -> Subscription {
    let weak = state.downgrade();
    let home = window.window_handle();
    cx.observe_keystrokes(move |event, window, cx| {
        let k = &event.keystroke;
        let m = &k.modifiers;
        if window.window_handle() != home
            || event.action.is_some()
            || m.alt
            || m.control
            || m.platform
            || m.shift
            || !matches!(k.key.as_str(), "left" | "right")
        {
            return;
        }
        if window.focused(cx).is_some() && !scope.contains_focused(window, cx) {
            return;
        }
        let Some(state) = weak.upgrade() else {
            return;
        };
        state.update(cx, |s, cx| {
            let moved = if k.key == "left" {
                s.previous_page()
            } else {
                s.next_page()
            };
            if moved {
                cx.notify();
            }
        });
    })
}

impl<T: 'static> RenderOnce for DataTable<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let id = self.id.clone();
        let entity = self.state.clone();
        let look = self.look.clone();
        let v = entity.read(cx).view();
        let (sort, resizing, dragging, page, page_size, list_state) = {
            let s = entity.read(cx);
            (
                s.sort,
                s.resizing.map(|(c, _, _)| c),
                s.dragging,
                s.page,
                s.page_size,
                s.list.clone(),
            )
        };
        let fades: Vec<(f32, bool)> = (0..v.columns.len())
            .map(|c| entity.read(cx).line_alpha(c))
            .collect();
        if v.sliding || fades.iter().any(|f| f.1) {
            window.request_animation_frame();
        }
        let total = v.total();
        let count = v.order.len();

        let root_focus = window
            .use_keyed_state(keyed(&id, "focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let paged = self.paginated && !self.virtualized;
        if paged {
            let scope = self.keys_scope.clone().unwrap_or(root_focus.clone());
            let e = entity.clone();
            // Kept while the table is drawn; dropped with it.
            window.use_keyed_state(keyed(&id, "page-keys"), cx, move |window, cx| {
                page_keys(&e, scope, window, cx)
            });
        }

        // ---- Header: `h-8`, `text-xs font-medium`, sticky above the rows.
        let mut header_cells = Vec::new();
        let can_reorder = entity.read(cx).can_reorder();
        for &c in &v.visible {
            let col = &v.columns[c];
            let content = if col.sortable {
                sort_button(&id, c, col.label.clone(), sort, &entity, &p, window, cx)
                    .into_any_element()
            } else {
                div().child(col.label.clone()).into_any_element()
            };
            let group: SharedString = format!("{id}-head-{c}").into();
            let grip = (col.movable && can_reorder).then(|| {
                let lifted = dragging.is_some_and(|d| d.column == c && d.active);
                grip(&id, c, &group, lifted, &entity, &p, window, cx).into_any_element()
            });
            let cell = cell_box(v.widths[c])
                .id(ElementId::NamedChild(
                    Arc::new(id.clone()),
                    format!("head-{c}").into(),
                ))
                .group(group.clone())
                .relative()
                .h(px(HEADER_H))
                .flex()
                .items_center()
                .child(
                    // `flex min-w-0 items-center gap-2 pr-2` > head content
                    // (`flex-1 gap-1.5`): the label, then the grip.
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .pr(px(8.))
                        .w_full()
                        .min_w(px(0.))
                        .relative()
                        .top(px(XS_NUDGE))
                        .child(
                            div()
                                .flex()
                                .flex_1()
                                .min_w(px(0.))
                                .items_center()
                                .gap(px(6.))
                                .child(div().min_w(px(0.)).child(content))
                                .children(grip),
                        ),
                )
                .child(resize_handle(
                    &id,
                    c,
                    resizing == Some(c),
                    fades[c].0,
                    &entity,
                    &p,
                    window,
                    cx,
                ));
            let menu = column_menu(&id, c, &entity, cx).child_of(cell);
            header_cells.push((v.widths[c], menu.into_any_element()));
        }
        let header = layout_menu(
            ContextMenu::new(
                keyed(&id, "header-menu"),
                div()
                    .relative()
                    .flex()
                    .w(px(total))
                    .h(px(HEADER_H))
                    .text_color(p.get("vrcx-0-table-header-foreground"))
                    .font_weight(FontWeight::MEDIUM)
                    .map(text_xs)
                    .children(lay_out_cells(header_cells, &v.drag)),
            ),
            &entity,
            cx,
        );
        let header = div().flex_none().child(header).child(
            div()
                .w(px(total))
                .h(px(1.))
                .bg(p.get("vrcx-0-table-divider")),
        );

        // ---- Body.
        let (body, bar): (AnyElement, AnyElement) = if count == 0 {
            // `DataTableEmptyRow`: `h-24 text-center text-muted-foreground`.
            (
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(total))
                    .h(px(EMPTY_H - 1.))
                    .px(px(12.))
                    .text_color(p.get("muted-foreground"))
                    .child(self.empty.clone())
                    .into_any_element(),
                div().into_any_element(),
            )
        } else if self.virtualized {
            // Rows not yet drawn count as 40px, so the bar spans the whole
            // list; given again after each layout at a new width.
            let width = list_state.viewport_bounds().size.width;
            let hinted = &entity.read(cx).hinted_width;
            if width <= px(0.) || hinted.get() != Some(width) {
                if width > px(0.) {
                    hinted.set(Some(width));
                    list_state.clone().with_uniform_item_height(px(ROW_H));
                }
                window.request_animation_frame();
            }
            let e = entity.clone();
            let look = look.clone();
            let pal = p.clone();
            let rows = list(list_state.clone(), move |position, window, cx| {
                let (v, open) = {
                    let s = e.read(cx);
                    (s.view(), s.expanded.contains(&s.order[position]))
                };
                let open = open && look.detail.is_some();
                let last = position + 1 == v.order.len();
                let row = body_item(
                    &v,
                    &e,
                    BodyItem::Row(position),
                    position,
                    last && !open,
                    &look,
                    &pal,
                    window,
                    cx,
                );
                if !open {
                    return row;
                }
                let detail = body_item(
                    &v,
                    &e,
                    BodyItem::Detail(position),
                    position,
                    last,
                    &look,
                    &pal,
                    window,
                    cx,
                );
                div().child(row).child(detail).into_any_element()
            })
            .size_full();
            (
                rows.into_any_element(),
                scrollbar(&list_state, keyed(&id, "vbar"), &p).into_any_element(),
            )
        } else {
            let handle = window
                .use_keyed_state(keyed(&id, "body"), cx, |_, _| ScrollHandle::new())
                .read(cx)
                .clone();
            let (start, end) = if paged {
                (page * page_size, ((page + 1) * page_size).min(count))
            } else {
                (0, count)
            };
            let mut items = Vec::new();
            for position in start..end {
                items.push(BodyItem::Row(position));
                if look.detail.is_some() && entity.read(cx).expanded.contains(&v.order[position]) {
                    items.push(BodyItem::Detail(position));
                }
            }
            let n = items.len();
            let rows: Vec<AnyElement> = items
                .into_iter()
                .enumerate()
                .map(|(i, item)| body_item(&v, &entity, item, i, i + 1 == n, &look, &p, window, cx))
                .collect();
            (
                div()
                    .id(keyed(&id, "viewport"))
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&handle)
                    .children(rows)
                    .into_any_element(),
                scrollbar(&handle, keyed(&id, "vbar"), &p).into_any_element(),
            )
        };

        // `DataTableSurface` > `DataTableScrollArea`: the table keeps its
        // columns' width and scrolls sideways when the surface is narrower;
        // the vertical bar runs down the surface's right edge.
        let surface = div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .overflow_hidden()
            .bg(p.get("vrcx-0-main-content-surface"))
            .child(
                ScrollArea::new(keyed(&id, "surface"))
                    .horizontal()
                    .size_full()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .w(px(total))
                            .min_w_full()
                            .h_full()
                            .text_size(px(text::SM))
                            .line_height(px(text::SM_LINE))
                            .text_color(p.get("content-primary"))
                            .child(header)
                            .child(div().flex_1().min_h(px(0.)).child(body)),
                    ),
            )
            .child(div().absolute().inset_0().child(bar));

        // The pointer drives a resize or a column drag anywhere in the
        // window.
        let drag = entity.clone();
        let tracker = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let e = drag.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, _, _, cx| {
                    let (resizing, dragging) = {
                        let s = e.read(cx);
                        (s.resizing, s.dragging)
                    };
                    if let Some((c, x0, w0)) = resizing {
                        e.update(cx, |s, cx| {
                            s.set_width(c, w0 + f32::from(ev.position.x - x0));
                            cx.notify();
                        });
                    } else if let Some(d) = dragging.filter(|d| !d.keyboard) {
                        let dx = f32::from(ev.position.x - d.x0);
                        e.update(cx, |s, cx| {
                            if let Some(d) = s.dragging.as_mut() {
                                d.dx = dx;
                                d.active |= dx.abs() >= DRAG_START;
                            }
                            cx.notify();
                        });
                    }
                });
                let e = drag.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                    let (resizing, dragging) = {
                        let s = e.read(cx);
                        (
                            s.resizing.is_some(),
                            s.dragging.is_some_and(|d| !d.keyboard),
                        )
                    };
                    if resizing || dragging {
                        e.update(cx, |s, cx| {
                            s.resizing = None;
                            if dragging {
                                s.drop_column();
                            }
                            cx.notify();
                        });
                    }
                });
            },
        )
        .absolute()
        .size_0();

        let cursor = if resizing.is_some() {
            Some(CursorStyle::ResizeColumn)
        } else if dragging.is_some_and(|d| d.active && !d.keyboard) {
            Some(CursorStyle::ClosedHand)
        } else {
            None
        };
        let mut root = div()
            .id(self.id.clone())
            .track_focus(&root_focus)
            .relative()
            .flex()
            .flex_col()
            .gap(px(12.))
            .font_features(text_features(&["tnum"]))
            .when_some(cursor, |el, c| el.cursor(c))
            .child(surface)
            .child(tracker);
        root.style().refine(&self.style);
        if paged {
            root = root.child(pagination(&id, &entity, &self.page_sizes, &p, window, cx));
        }
        root
    }
}

/// The menu items `TableLayoutContextMenuItems` adds: the column list
/// (`ContextMenuCheckboxItem`s that leave the menu open), then "Reset
/// columns".
fn layout_menu<T: 'static>(
    mut menu: ContextMenu,
    state: &Entity<DataTableState<T>>,
    cx: &App,
) -> ContextMenu {
    let s = state.read(cx);
    let mut any = false;
    for (c, col) in s.columns.iter().enumerate().filter(|(_, col)| col.hideable) {
        any = true;
        let e = state.clone();
        let shown = !s.hidden[c];
        menu = menu.entry(
            MenuItem::new(col.label.clone())
                .checked(shown)
                .keep_open()
                .on_select(move |_, cx| {
                    e.update(cx, |s, cx| {
                        s.set_hidden(c, shown);
                        cx.notify();
                    })
                }),
        );
    }
    if any {
        menu = menu.separator();
    }
    // "Lock column order" (a checkbox; unlike the column list, choosing
    // it closes the menu, as the web's does), then
    // "Reset columns", inset beside it.
    if let Some(locked) = s.order_lock {
        let e = state.clone();
        let label = if locked {
            "Unlock column order"
        } else {
            "Lock column order"
        };
        menu = menu.entry(
            MenuItem::new(label)
                .checked(locked)
                .on_select(move |_, cx| {
                    e.update(cx, |s, cx| {
                        s.set_order_locked(!locked);
                        cx.notify();
                    })
                }),
        );
    }
    let e = state.clone();
    menu.width(224.).entry(
        MenuItem::new("Reset columns")
            .inset()
            .on_select(move |_, cx| {
                e.update(cx, |s, cx| {
                    s.reset_layout();
                    cx.notify();
                })
            }),
    )
}

/// A column's context menu (`TableColumnContextMenu`, `w-56`): sort
/// ascending / descending / clear, move left / right, hide, then the
/// layout items.
struct ColumnMenu<T: 'static> {
    id: ElementId,
    column: usize,
    state: Entity<DataTableState<T>>,
}

fn column_menu<T: 'static>(
    table: &ElementId,
    column: usize,
    state: &Entity<DataTableState<T>>,
    _: &App,
) -> ColumnMenu<T> {
    ColumnMenu {
        id: ElementId::NamedChild(Arc::new(table.clone()), format!("menu-{column}").into()),
        column,
        state: state.clone(),
    }
}

impl<T: 'static> ColumnMenu<T> {
    fn child_of(self, cell: impl IntoElement) -> ContextMenuHolder<T> {
        ContextMenuHolder {
            menu: self,
            cell: cell.into_any_element(),
        }
    }
}

#[derive(IntoElement)]
struct ContextMenuHolder<T: 'static> {
    menu: ColumnMenu<T>,
    cell: AnyElement,
}

impl<T: 'static> RenderOnce for ContextMenuHolder<T> {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ColumnMenu {
            id,
            column: c,
            state,
        } = self.menu;
        let s = state.read(cx);
        let col = &s.columns[c];
        let mut menu = ContextMenu::new(id, self.cell);
        let mut groups = 0;
        if col.sortable {
            let sorted = s.sort.filter(|(sc, _)| *sc == c).map(|(_, d)| d);
            let item = |label: &'static str, to: Option<Sort>, e: Entity<DataTableState<T>>| {
                MenuItem::new(label).on_select(move |_, cx| {
                    e.update(cx, |s, cx| {
                        s.set_sort(c, to);
                        cx.notify();
                    })
                })
            };
            menu = menu
                .entry(
                    item("Sort ascending", Some(Sort::Asc), state.clone())
                        .checked(sorted == Some(Sort::Asc)),
                )
                .entry(
                    item("Sort descending", Some(Sort::Desc), state.clone())
                        .checked(sorted == Some(Sort::Desc)),
                )
                .entry(
                    item("Clear sorting", None, state.clone())
                        .inset()
                        .disabled(sorted.is_none()),
                );
            groups += 1;
        }
        // `canMove`: Move left/right only while the order can change.
        let movable = col.movable && s.can_reorder();
        let (left, right) = if movable {
            (s.adjacent(c, -1), s.adjacent(c, 1))
        } else {
            (None, None)
        };
        if movable || col.hideable {
            if groups > 0 {
                menu = menu.separator();
            }
            if movable {
                for (label, to) in [("Move left", left), ("Move right", right)] {
                    let e = state.clone();
                    menu = menu.entry(MenuItem::new(label).disabled(to.is_none()).on_select(
                        move |_, cx| {
                            if let Some(to) = to {
                                e.update(cx, |s, cx| {
                                    s.move_column(c, to);
                                    cx.notify();
                                })
                            }
                        },
                    ));
                }
            }
            if col.hideable {
                let e = state.clone();
                menu = menu.entry(MenuItem::new("Hide column").on_select(move |_, cx| {
                    e.update(cx, |s, cx| {
                        s.set_hidden(c, true);
                        cx.notify();
                    })
                }));
            }
            groups += 1;
        }
        if groups > 0 {
            menu = menu.separator();
        }
        layout_menu(menu, &state, cx)
    }
}

/// `DataTableColumnDragHandle`: a `ghost icon-xs` grip (`GripVertical`,
/// `text-muted-foreground/60`, `hover:text-muted-foreground`), hidden until
/// the header cell is hovered or it has keyboard focus. Drag it (from 6px)
/// or, focused, press Space/Enter, ←/→, then Space/Enter (Escape cancels).
#[allow(clippy::too_many_arguments)]
fn grip<T: 'static>(
    table: &ElementId,
    column: usize,
    group: &SharedString,
    lifted: bool,
    state: &Entity<DataTableState<T>>,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let key = ElementId::NamedChild(Arc::new(table.clone()), format!("grip-{column}").into());
    let (fg, hover) = (p.alpha("muted-foreground", 60.), p.get("muted-foreground"));
    let focus_visible = {
        let focus = crate::components::focus_for(&key, window, cx);
        focus.is_focused(window) && window.last_input_was_keyboard()
    };
    let shown = lifted || focus_visible;
    let own_group: SharedString = format!("{key}").into();
    let (down, keys) = (state.clone(), state.clone());
    let el = div()
        .id(key.clone())
        .group(own_group.clone())
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(24.))
        .border_1()
        .border_color(gpui::transparent_black())
        .rounded(radius_lg() - px(3.))
        .cursor(CursorStyle::OpenHand)
        .opacity(if shown { 1. } else { 0. })
        .group_hover(group.clone(), |s| s.opacity(1.))
        .child(icon("grip-vertical", 12., fg).group_hover(own_group, move |s| s.text_color(hover)))
        .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, _, cx| {
            down.update(cx, |s, _| {
                s.dragging = Some(ColumnDrag {
                    column,
                    x0: e.position.x,
                    dx: 0.,
                    active: false,
                    keyboard: false,
                })
            });
            cx.stop_propagation();
        })
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_key_down(move |ev: &KeyDownEvent, _, cx| {
            let key = ev.keystroke.key.as_str();
            let picked = keys
                .read(cx)
                .dragging
                .filter(|d| d.keyboard && d.column == column);
            match (key, picked) {
                ("space" | "enter", None) => keys.update(cx, |s, cx| {
                    s.dragging = Some(ColumnDrag {
                        column,
                        x0: px(0.),
                        dx: 0.,
                        active: true,
                        keyboard: true,
                    });
                    cx.notify();
                }),
                ("space" | "enter", Some(_)) => keys.update(cx, |s, cx| {
                    s.drop_column();
                    cx.notify();
                }),
                ("escape", Some(_)) => keys.update(cx, |s, cx| {
                    s.dragging = None;
                    cx.notify();
                }),
                ("left" | "right", Some(_)) => keys.update(cx, |s, cx| {
                    let visible = s.visible();
                    let Some((_, target, _)) = s.drag_layout(&visible) else {
                        return;
                    };
                    let step: isize = if key == "left" { -1 } else { 1 };
                    let mut to = target as isize;
                    // The next movable slot that way.
                    loop {
                        to += step;
                        if to < 0 || to as usize >= visible.len() {
                            return;
                        }
                        let c = visible[to as usize];
                        if c == column || s.columns[c].movable {
                            break;
                        }
                    }
                    let dx = s.keyboard_dx(&visible, column, to as usize);
                    if let Some(d) = s.dragging.as_mut() {
                        d.dx = dx;
                    }
                    cx.notify();
                }),
                _ => return,
            }
            cx.stop_propagation();
        });
    tab_stop(
        el,
        &key,
        Ring::standard(p),
        radius_lg() - px(3.),
        None,
        window,
        cx,
    )
}

/// The 10px bar of `DataTableScrollArea` (a `bg-border` thumb).
pub(crate) fn scrollbar(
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
        // `shrink-0`: the label never truncates.
        .flex_none()
        .border_1()
        .border_color(gpui::transparent_black())
        .rounded(radius_md())
        .text_color(fg)
        .hover(move |s| s.text_color(hover))
        .cursor_pointer()
        .child(label)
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
/// cursor-col-resize`, a rounded 2px line (`inset-block 6px`) that fades
/// in to `--vrcx-0-resize-accent` 100ms after the pointer arrives (and out
/// when it leaves), `-active` while dragging; ←/→ resize by 16px (Shift:
/// 32px).
#[allow(clippy::too_many_arguments)]
fn resize_handle<T: 'static>(
    table: &ElementId,
    column: usize,
    active: bool,
    alpha: f32,
    state: &Entity<DataTableState<T>>,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let key = ElementId::NamedChild(Arc::new(table.clone()), format!("resize-{column}").into());
    let color: Hsla = if active {
        p.get("vrcx-0-resize-accent-active")
    } else {
        let mut c = p.get("vrcx-0-resize-accent");
        c.a *= alpha;
        c
    };
    let line = div()
        .absolute()
        .top(px(6.))
        .bottom(px(6.))
        .left(px(2.))
        .w(px(2.))
        .rounded_full()
        .bg(color);
    let (down, keys, hover) = (state.clone(), state.clone(), state.clone());
    let el = div()
        .id(key.clone())
        .absolute()
        .top_0()
        .right_0()
        .h_full()
        .w(px(6.))
        .cursor(CursorStyle::ResizeColumn)
        .child(line)
        .on_hover(move |hovered, _, cx| {
            hover.update(cx, |s, cx| {
                s.hover_line(column, *hovered);
                cx.notify();
            })
        })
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

    type Row = (u32, &'static str);

    fn table() -> DataTableState<Row> {
        DataTableState::new(
            vec![
                Column::new("n", "N", 80., |r: &Row| r.0.to_string().into())
                    .compare(|a, b| a.0.cmp(&b.0)),
                Column::new("name", "Name", 100., |r: &Row| r.1.into()).min(60.),
                Column::new("x", "X", 50., |_: &Row| "".into()),
            ],
            vec![(3, "c"), (1, "a"), (2, "b"), (10, "a")],
        )
        .page_size(3)
    }

    fn order(t: &DataTableState<Row>) -> Vec<u32> {
        t.order.iter().map(|&i| t.rows[i].0).collect()
    }

    #[test]
    fn sort_cycles_asc_desc_none_and_is_stable() {
        let mut t = table();
        t.cycle_sort(0);
        assert_eq!(order(&t), [1, 2, 3, 10]);
        t.cycle_sort(0);
        assert_eq!(order(&t), [10, 3, 2, 1]);
        t.cycle_sort(0);
        assert_eq!(order(&t), [3, 1, 2, 10]);
        // Ties keep the rows' order.
        t.cycle_sort(1);
        assert_eq!(order(&t), [1, 10, 2, 3]);
        t.set_sort(1, None);
        assert_eq!(order(&t), [3, 1, 2, 10]);
    }

    #[test]
    fn pages_widths_visibility_and_reset() {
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
        t.set_hidden(2, true);
        assert_eq!(t.visible(), [2]);
        t.move_column(2, 0);
        t.cycle_sort(0);
        t.reset_layout();
        assert_eq!((t.width(0), t.visible()), (80., vec![0, 1, 2]));
        // Reset leaves the sort alone, as `resetTableLayout` does.
        assert!(t.sort.is_some());
    }

    #[test]
    fn columns_move_like_move_column_to() {
        let mut t = table();
        t.move_column(0, 2);
        assert_eq!(t.visible(), [1, 2, 0]);
        t.move_column(0, 1);
        assert_eq!(t.visible(), [0, 1, 2]);
        assert_eq!(t.adjacent(1, -1), Some(0));
        assert_eq!(t.adjacent(2, 1), None);
    }

    #[test]
    fn a_dragged_column_lands_on_the_closest_centre() {
        let mut t = table();
        let visible = t.visible();
        // Widths 80, 100, 50: centres 40, 130, 205.
        t.dragging = Some(ColumnDrag {
            column: 0,
            x0: px(0.),
            dx: 100.,
            active: true,
            keyboard: false,
        });
        let (a, target, offsets) = t.drag_layout(&visible).unwrap();
        assert_eq!((a, target), (0, 1));
        assert_eq!(offsets, [100., -80., 0.]);
        assert_eq!(t.keyboard_dx(&visible, 0, 2), 165.);
        t.drop_column();
        assert_eq!(t.visible(), [1, 0, 2]);
        assert!(t.dragging.is_none());
    }

    #[test]
    fn locking_the_order_stops_reordering() {
        let mut t = table();
        assert!(t.can_reorder());
        t.set_order_locked(true);
        // No lock offered: nothing to lock.
        assert!(t.can_reorder() && !t.order_locked());
        let mut t = table().order_lock(true);
        assert!(!t.can_reorder());
        t.set_order_locked(false);
        assert!(t.can_reorder());
    }

    #[test]
    fn neighbours_slide_and_a_drop_settles() {
        let mut t = table();
        let visible = t.visible();
        t.dragging = Some(ColumnDrag {
            column: 0,
            x0: px(0.),
            dx: 100.,
            active: true,
            keyboard: false,
        });
        let (lifted, offsets, sliding) = t.offsets(&visible);
        // The dragged column follows the pointer; Name starts sliding left.
        assert_eq!((lifted, offsets[0], sliding), (Some(0), 100., true));
        assert!(offsets[1] > -80. && offsets[1] <= 0.);
        t.drop_column();
        assert_eq!(t.visible(), [1, 0, 2]);
        // Dropped at x 100, its new place is 100: N needs no slide; Name
        // eases from where it was drawn into its new place.
        let slides = t.slides.borrow();
        assert!(!slides.contains_key(&0));
        assert!(slides.contains_key(&1));
    }

    #[test]
    fn rows_expand_and_collapse() {
        let mut t = table();
        t.toggle_expanded(2);
        assert!(t.is_expanded(2));
        t.toggle_expanded(2);
        assert!(!t.is_expanded(2));
    }

    #[test]
    fn the_resize_line_waits_then_fades() {
        let fade = LineFade {
            column: 0,
            showing: true,
            since: Instant::now(),
            from: 0.,
        };
        assert_eq!(fade.alpha(), (0., true));
        assert!((ease_out_ui(1.) - 1.).abs() < 1e-3);
        assert!(ease_out_ui(0.5) > 0.9);
    }
}
