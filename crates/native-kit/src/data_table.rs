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
//!
//! The header stays pinned while the rows scroll (it sits above the body's
//! scroll area; sideways, both move together). Row selection
//! ([`DataTable::row_select`]) adds a checkbox column with a select-all
//! header checkbox, [`DataTable::row_tint`] tints rows, and
//! [`TableLayout`] with [`DataTable::on_layout_change`] /
//! [`DataTableState::layout_version`] persists the column order, widths,
//! visibility, order lock and page size in the web's storage shape.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::scale::px;
use gpui::{
    canvas, div, list, prelude::*, AnyElement, App, CursorStyle, Div, ElementId, Entity,
    FocusHandle, FontWeight, Hsla, KeyDownEvent, ListAlignment, ListState, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollHandle, SharedString, Stateful,
    StyleRefinement, Subscription, TextRun, Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};

use crate::components::{icon, tab_stop, text_xs, Activate, Ring};
use crate::i18n::t;
use crate::layout::ScrollArea;
use crate::overlay::{ContextMenu, MenuEntry, MenuItem, Select};
use crate::theme::{radius_lg, radius_md, radius_sm, text, text_features, theme, Palette};

/// `--vrcx-0-table-header-height`; its `border-b` comes after it, as the
/// web table draws it.
const HEADER_H: f32 = 32.;
/// `--vrcx-0-table-row-height`, the row with its border.
const ROW_H: f32 = 40.;

/// The table's sizes (`tableDensity`): `standard`, or `compact`
/// (`.is-compact-table`: 28px header, 32px rows, `px-2 py-1` cells).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Density {
    header: f32,
    row: f32,
    pad_x: f32,
    pad_y: f32,
}

impl Density {
    fn of(compact: bool) -> Self {
        if compact {
            Self {
                header: 28.,
                row: 32.,
                pad_x: 8.,
                pad_y: 4.,
            }
        } else {
            // A theme's size hooks (`theme::metric`), else the defaults.
            Self {
                header: crate::theme::metric("vrcx-0-table-header-height", HEADER_H),
                row: crate::theme::metric("vrcx-0-table-row-height", ROW_H),
                pad_x: crate::theme::metric("vrcx-0-table-cell-padding-inline", 12.),
                pad_y: crate::theme::metric("vrcx-0-table-cell-padding-block", 8.),
            }
        }
    }
}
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
type CellRender<T> = Rc<dyn Fn(&T, bool, &mut Window, &mut App) -> AnyElement>;
type Compare<T> = Rc<dyn Fn(&T, &T) -> Ordering>;
type RowClick<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;
type RowTest<T> = Rc<dyn Fn(&T) -> bool>;
type RowDetail<T> = Rc<dyn Fn(&T, &mut Window, &mut App) -> AnyElement>;
type RowMenu<T> = Rc<dyn Fn(&T, &App) -> Vec<MenuEntry>>;
/// A row's background tint (a row class name such as the friend, favorite
/// or highlight rows'), given the palette.
type RowTint<T> = Rc<dyn Fn(&T, &Palette) -> Option<Hsla>>;
type RowToggle<T> = Rc<dyn Fn(&T, bool, &mut Window, &mut App)>;
type ToggleAll = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type LayoutChange = Rc<dyn Fn(&TableLayout, &mut Window, &mut App)>;

/// How a column's cells are set (`dataTableStyles.ts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CellKind {
    #[default]
    Plain,
    /// `DATA_TABLE_PRIMARY_CELL_CLASS_NAME`: `font-medium`.
    Primary,
}

/// A column's title: a text, or a translation key read when it is drawn, so
/// that it follows the app's language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColumnLabel {
    Text(SharedString),
    Key(&'static str),
    /// Two translations, as "first / second".
    Pair(&'static str, &'static str),
}

impl ColumnLabel {
    pub fn text(&self, cx: &App) -> SharedString {
        match self {
            ColumnLabel::Pair(a, b) => format!("{} / {}", t(a, cx), t(b, cx)).into(),
            ColumnLabel::Text(text) => text.clone(),
            ColumnLabel::Key(key) => t(key, cx),
        }
    }
}

impl From<SharedString> for ColumnLabel {
    fn from(text: SharedString) -> Self {
        ColumnLabel::Text(text)
    }
}

impl From<&'static str> for ColumnLabel {
    fn from(text: &'static str) -> Self {
        ColumnLabel::Text(text.into())
    }
}

/// One column: its header, size limits, how its cells read and sort.
pub struct Column<T> {
    id: SharedString,
    label: ColumnLabel,
    size: f32,
    min: f32,
    max: f32,
    sortable: bool,
    desc_first: bool,
    movable: bool,
    hideable: bool,
    /// `meta.stretch`: takes the surface's spare width.
    stretch: bool,
    kind: CellKind,
    text: CellText<T>,
    render: Option<CellRender<T>>,
    compare: Option<Compare<T>>,
}

impl<T> Column<T> {
    /// `size` is TanStack's `size`; cells show `text(row)`.
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<ColumnLabel>,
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
            stretch: false,
            kind: CellKind::Plain,
            text: Rc::new(text),
            render: None,
            compare: None,
        }
    }
    pub fn min(mut self, min: f32) -> Self {
        self.min = min;
        self
    }
    /// `meta.stretch`: this column, not the default one, fills the spare
    /// width (see [`DataTableState::stretch_column`]).
    pub fn stretch(mut self) -> Self {
        self.stretch = true;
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
    /// Draws the cell (a `cell` renderer) instead of its text, which still
    /// sorts it. `f` gets the row and whether it is expanded.
    pub fn cell(
        mut self,
        f: impl Fn(&T, bool, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.render = Some(Rc::new(f));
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

type SameRow<T> = Box<dyn Fn(&T, &T) -> bool>;

/// Rows, columns and the table's view of them.
pub struct DataTableState<T> {
    columns: Rc<Vec<Column<T>>>,
    rows: Rc<Vec<T>>,
    /// Rows in display order (indices into `rows`).
    order: Rc<Vec<usize>>,
    sort: Option<(usize, Sort)>,
    widths: Vec<f32>,
    /// Each column's width when not resized (its `size`, or what
    /// [`Self::set_default_width_of`] gave it).
    default_widths: Vec<f32>,
    hidden: Vec<bool>,
    /// Columns in display order (indices into `columns`).
    column_order: Vec<usize>,
    /// Expanded rows (indices into `rows`).
    expanded: HashSet<usize>,
    /// Whether two rows are the same record (see [`Self::same_row`]).
    same_row: Option<SameRow<T>>,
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
    /// The scroll surface's width last frame, for the stretch column.
    surface_width: Rc<std::cell::Cell<f32>>,
    /// `tableDensity === 'compact'`.
    compact: bool,
    /// Bumped by every change to the column order, widths, visibility,
    /// order lock or page size (see [`Self::layout_version`]).
    layout_version: u64,
    /// The select column's width this frame (0 without row selection).
    gutter: std::cell::Cell<f32>,
}

impl<T: 'static> DataTableState<T> {
    pub fn new(columns: Vec<Column<T>>, rows: Vec<T>) -> Self {
        let widths: Vec<f32> = columns.iter().map(|c| c.size).collect();
        let default_widths = widths.clone();
        let hidden = vec![false; columns.len()];
        let column_order = (0..columns.len()).collect();
        let mut s = Self {
            columns: Rc::new(columns),
            rows: Rc::new(rows),
            order: Rc::new(Vec::new()),
            sort: None,
            widths,
            default_widths,
            hidden,
            column_order,
            expanded: HashSet::new(),
            same_row: None,
            page: 0,
            page_size: 10,
            resizing: None,
            dragging: None,
            slides: RefCell::new(HashMap::new()),
            order_lock: None,
            fade: None,
            list: ListState::new(0, ListAlignment::Top, px(ROW_H * 4.)),
            hinted_width: std::cell::Cell::new(None),
            surface_width: Rc::new(std::cell::Cell::new(0.)),
            compact: false,
            layout_version: 0,
            gutter: std::cell::Cell::new(0.),
        };
        s.reorder();
        s
    }

    /// The compact density (`tableDensity` `compact`).
    pub fn compact(mut self, compact: bool) -> Self {
        self.set_compact(compact);
        self
    }
    pub fn set_compact(&mut self, compact: bool) {
        if self.compact != compact {
            self.compact = compact;
            self.hinted_width.set(None);
            self.reorder();
        }
    }
    fn density(&self) -> Density {
        Density::of(self.compact)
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
            if self.order_lock != Some(locked) {
                self.layout_version += 1;
            }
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

    /// Tells rows apart across [`Self::set_rows`] (TanStack's `getRowId`):
    /// `f` is true for the old and new copy of one row. With it, expanded
    /// rows stay open and the virtual list stays on the row at its top;
    /// without it, rows close and the list keeps its position.
    pub fn same_row(mut self, f: impl Fn(&T, &T) -> bool + 'static) -> Self {
        self.same_row = Some(Box::new(f));
        self
    }

    pub fn set_rows(&mut self, rows: Vec<T>) {
        let top = self.list.logical_scroll_top();
        // The row at the top once scrolled; at the very top, new rows show.
        let anchor = (top.item_ix > 0 || top.offset_in_item > gpui::px(0.))
            .then(|| self.order.get(top.item_ix).copied());
        let old = std::mem::replace(&mut self.rows, Rc::new(rows));
        let rows = &self.rows;
        let mut anchored = None;
        if let Some(same) = &self.same_row {
            let find = |was: usize| rows.iter().position(|row| same(&old[was], row));
            self.expanded = self.expanded.iter().filter_map(|&i| find(i)).collect();
            anchored = anchor.flatten().and_then(find);
        } else {
            self.expanded.clear();
        }
        self.reorder();
        if anchor.is_some() {
            let item_ix = anchored
                .and_then(|row| self.order.iter().position(|&r| r == row))
                .unwrap_or(top.item_ix);
            self.list.scroll_to(gpui::ListOffset {
                item_ix,
                offset_in_item: top.offset_in_item,
            });
        }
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
        self.list
            .reset_with_uniform_height(order.len(), px(Density::of(self.compact).row));
        self.order = Rc::new(order);
    }

    pub fn page_count(&self) -> usize {
        self.rows.len().div_ceil(self.page_size).max(1)
    }
    pub fn page(&self) -> usize {
        self.page
    }
    /// Back to the first page (`setPagination({ pageIndex: 0 })`).
    pub fn first_page(&mut self) {
        self.page = 0;
    }
    pub fn set_page_size(&mut self, size: usize) {
        let size = size.max(1);
        if self.page_size != size {
            self.layout_version += 1;
        }
        self.page_size = size;
        self.page = 0;
    }
    /// Rows per page now.
    pub fn rows_per_page(&self) -> usize {
        self.page_size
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
        let width = self.columns[column].clamp(width);
        if self.widths[column] != width {
            self.layout_version += 1;
        }
        self.widths[column] = width;
    }
    pub fn set_hidden(&mut self, column: usize, hidden: bool) {
        // One column always stays.
        if hidden && self.visible().len() <= 1 {
            return;
        }
        if self.hidden[column] != hidden {
            self.layout_version += 1;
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
                self.layout_version += 1;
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
        self.widths = self.default_widths.clone();
        self.hidden.iter_mut().for_each(|h| *h = false);
        self.column_order = (0..self.columns.len()).collect();
        self.slides.borrow_mut().clear();
        self.layout_version += 1;
    }

    // ---- Layout persistence (`usePersistedDataTableLayout`)

    /// A counter that changes whenever the column order, widths,
    /// visibility, order lock or page size do. Pages that persist the
    /// layout keep the last value they saved and compare it (from a
    /// `cx.observe` on the state), or use [`DataTable::on_layout_change`].
    pub fn layout_version(&self) -> u64 {
        self.layout_version
    }

    /// Every column's id, in the order the columns were defined.
    pub fn column_ids(&self) -> Vec<SharedString> {
        self.columns.iter().map(|c| c.id.clone()).collect()
    }

    /// Every column's id (hidden ones too) in display order (`columnOrder`).
    pub fn column_order_ids(&self) -> Vec<SharedString> {
        self.column_order
            .iter()
            .map(|&c| self.columns[c].id.clone())
            .collect()
    }

    /// The shown columns' ids in display order (what a live list draws,
    /// `table.getVisibleLeafColumns()`).
    pub fn visible_column_ids(&self) -> Vec<SharedString> {
        self.visible()
            .into_iter()
            .map(|c| self.columns[c].id.clone())
            .collect()
    }

    /// `getStretchColumnId`: the shown column that takes the width left
    /// over (the one marked [`Column::stretch`], else the last one with no
    /// maximum width).
    pub fn stretch_column_id(&self) -> Option<SharedString> {
        let visible = self.visible();
        self.stretch_column(&visible)
            .map(|c| self.columns[c].id.clone())
    }

    /// A column's width when it has not been resized.
    pub fn default_width_of(&self, id: &str) -> Option<f32> {
        self.column_index(id).map(|c| self.default_widths[c])
    }

    /// Changes a column's unresized width (a column definition whose `size`
    /// depends on the page's mode, as the feed's date column does): a column
    /// still at its old default follows it, a resized one stays. This is not
    /// a layout change.
    pub fn set_default_width_of(&mut self, id: &str, width: f32) {
        if let Some(c) = self.column_index(id) {
            let width = self.columns[c].clamp(width);
            if self.widths[c] == self.default_widths[c] {
                self.widths[c] = width;
            }
            self.default_widths[c] = width;
        }
    }

    /// `setColumnOrder`: the listed columns, in that order, first; unknown
    /// and repeated ids are dropped, and columns not listed follow in their
    /// current order (TanStack appends them).
    pub fn set_column_order<S: AsRef<str>>(&mut self, ids: &[S]) {
        let mut order: Vec<usize> = Vec::with_capacity(self.columns.len());
        for id in ids {
            if let Some(c) = self.column_index(id.as_ref()) {
                if !order.contains(&c) {
                    order.push(c);
                }
            }
        }
        for &c in &self.column_order {
            if !order.contains(&c) {
                order.push(c);
            }
        }
        if order != self.column_order {
            self.column_order = order;
            self.layout_version += 1;
        }
    }

    /// Every column's id and width (`columnSizing`), in definition order.
    pub fn widths_by_id(&self) -> Vec<(SharedString, f32)> {
        self.columns
            .iter()
            .zip(&self.widths)
            .map(|(c, w)| (c.id.clone(), *w))
            .collect()
    }

    /// A column's width by id.
    pub fn width_of(&self, id: &str) -> Option<f32> {
        self.column_index(id).map(|c| self.widths[c])
    }

    /// Sets a column's width by id (clamped to its limits); unknown ids
    /// are ignored.
    pub fn set_width_of(&mut self, id: &str, width: f32) {
        if let Some(c) = self.column_index(id) {
            self.set_width(c, width);
        }
    }

    /// Shows or hides a column by id (`columnVisibility`); columns that
    /// cannot be hidden and unknown ids are ignored.
    pub fn set_visible_of(&mut self, id: &str, visible: bool) {
        if let Some(c) = self.column_index(id).filter(|&c| self.columns[c].hideable) {
            self.set_hidden(c, !visible);
        }
    }

    /// Whether a column is shown, by id.
    pub fn is_visible_of(&self, id: &str) -> Option<bool> {
        self.column_index(id).map(|c| !self.hidden[c])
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
    can_expand: Option<RowTest<T>>,
    menu: Option<RowMenu<T>>,
    striped: bool,
    tint: Option<RowTint<T>>,
    select: Option<RowSelect<T>>,
}

/// Row selection controls: a checkbox on each row and the header's
/// select-all one.
struct RowSelect<T> {
    on_row: RowToggle<T>,
    on_all: ToggleAll,
}

impl<T> Clone for RowSelect<T> {
    fn clone(&self) -> Self {
        Self {
            on_row: self.on_row.clone(),
            on_all: self.on_all.clone(),
        }
    }
}

impl<T> Clone for RowLook<T> {
    fn clone(&self) -> Self {
        Self {
            on_click: self.on_click.clone(),
            selected: self.selected.clone(),
            detail: self.detail.clone(),
            can_expand: self.can_expand.clone(),
            menu: self.menu.clone(),
            striped: self.striped,
            tint: self.tint.clone(),
            select: self.select.clone(),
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
    pages_unknown: bool,
    look: RowLook<T>,
    empty: SharedString,
    empty_content: Option<AnyElement>,
    footer_start: Option<AnyElement>,
    keys_scope: Option<FocusHandle>,
    on_layout: Option<LayoutChange>,
    back_to_top: Option<SharedString>,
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
            pages_unknown: false,
            look: RowLook {
                on_click: None,
                selected: None,
                detail: None,
                can_expand: None,
                menu: None,
                striped: false,
                tint: None,
                select: None,
            },
            empty: SharedString::default(),
            empty_content: None,
            footer_start: None,
            keys_scope: None,
            on_layout: None,
            back_to_top: None,
            style: StyleRefinement::default(),
        }
    }
    /// A background tint per row (a row class name: friend, favorite or
    /// highlight rows). Selected rows keep the selected surface; the tint
    /// replaces the stripe, and hover still takes over.
    pub fn row_tint(mut self, f: impl Fn(&T, &Palette) -> Option<Hsla> + 'static) -> Self {
        self.look.tint = Some(Rc::new(f));
        self
    }
    /// Row selection with checkboxes: a leading select column whose header
    /// checkbox selects all rows (checked when every row passes
    /// [`Self::selected`], indeterminate when only some do) and whose row
    /// checkboxes toggle one. `on_row` gets the row and whether it should
    /// be selected; `on_all` whether every row should be. Needs
    /// [`Self::selected`] to say which rows are.
    pub fn row_select(
        mut self,
        on_row: impl Fn(&T, bool, &mut Window, &mut App) + 'static,
        on_all: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.look.select = Some(RowSelect {
            on_row: Rc::new(on_row),
            on_all: Rc::new(on_all),
        });
        self
    }
    /// Runs after the column order, widths, visibility, order lock or page
    /// size changed (once per frame, deferred), with the layout to store:
    /// persist it (debounce the writes while a column is being resized) and
    /// read it back with [`TableLayout::apply`].
    pub fn on_layout_change(
        mut self,
        f: impl Fn(&TableLayout, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_layout = Some(Rc::new(f));
        self
    }
    /// The "back to top" pill of a [`Self::virtualized`] table (the
    /// virtual list's "Latest" pill: `ModerationVirtualList`'s
    /// `latestLabel`): once the list is scrolled more than a row down, a
    /// pill with `label` floats 8px under the header; a click scrolls back
    /// to the first row.
    pub fn back_to_top(mut self, label: impl Into<SharedString>) -> Self {
        self.back_to_top = Some(label.into());
        self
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
    /// More rows may still load (`totalPagesKnown={false}`): the pager
    /// shows "Page N" without a total.
    pub fn pages_unknown(mut self, unknown: bool) -> Self {
        self.pages_unknown = unknown;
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
    /// Only rows passing `f` expand (`getRowCanExpand`).
    pub fn expandable_if(mut self, f: impl Fn(&T) -> bool + 'static) -> Self {
        self.look.can_expand = Some(Rc::new(f));
        self
    }
    /// Alternate rows on `--vrcx-0-table-row-striped-surface` (the app's
    /// striped-tables preference, `is-striped-table`).
    pub fn striped(mut self, striped: bool) -> Self {
        self.look.striped = striped;
        self
    }
    /// A context menu on each row (`LogFilterContextMenu` and the row
    /// menus); rows with no entries get none.
    pub fn row_menu(mut self, f: impl Fn(&T, &App) -> Vec<MenuEntry> + 'static) -> Self {
        self.look.menu = Some(Rc::new(f));
        self
    }
    /// `DataTableEmptyRow`'s text when there are no rows.
    pub fn empty_text(mut self, text: impl Into<SharedString>) -> Self {
        self.empty = text.into();
        self
    }
    /// Content at the start of the footer row, the pagination at its end
    /// (`PageFooter` with a row count before `DataTablePagination`).
    pub fn footer_start(mut self, content: impl IntoElement) -> Self {
        self.footer_start = Some(content.into_any_element());
        self
    }
    /// `DataTableEmptyRow`'s content (a spinner, an empty state) instead of
    /// text; the row grows to fit it.
    pub fn empty(mut self, content: impl IntoElement) -> Self {
        self.empty_content = Some(content.into_any_element());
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

/// A body cell or header cell box: fixed width, `px-3` (`px-2` compact),
/// clipped.
fn cell_box(width: f32, pad_x: f32) -> gpui::Div {
    div()
        .flex_none()
        .w(px(width))
        .px(px(pad_x))
        .overflow_hidden()
        .whitespace_nowrap()
}

/// Width of `text` in the table's body font (Geist `text-sm`, kerned,
/// `tabular-nums`).
fn text_width(text: &str, weight: FontWeight, window: &Window) -> f32 {
    if text.is_empty() {
        return 0.;
    }
    let mut f = crate::theme::current_font();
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
                // CSS pixels: callers compare with unscaled widths.
                gpui::px(text::SM),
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
    density: Density,
    /// The select column's width (0 without row selection).
    gutter: f32,
}

impl<T: 'static> DataTableState<T> {
    /// `getStretchColumnId`: the visible column marked [`Column::stretch`],
    /// else the last visible one with no max size (spacers have one).
    fn stretch_column(&self, visible: &[usize]) -> Option<usize> {
        visible
            .iter()
            .copied()
            .find(|&c| self.columns[c].stretch)
            .or_else(|| {
                visible
                    .iter()
                    .rev()
                    .copied()
                    .find(|&c| self.columns[c].max == f32::MAX)
            })
    }

    /// The widths drawn: the stretch column takes whatever the surface has
    /// spare (`width: max(100%, sum)` with that column's `<col>` unsized).
    fn drawn_widths(&self, visible: &[usize]) -> Vec<f32> {
        let mut widths = self.widths.clone();
        let total: f32 = visible.iter().map(|&c| widths[c]).sum();
        let spare = self.surface_width.get() - total - self.gutter.get();
        if spare > 0.5 {
            if let Some(c) = self.stretch_column(visible) {
                widths[c] += spare;
            }
        }
        widths
    }

    fn view(&self) -> View<T> {
        let visible = self.visible();
        let (lifted, offsets, sliding) = self.offsets(&visible);
        View {
            columns: self.columns.clone(),
            rows: self.rows.clone(),
            order: self.order.clone(),
            widths: self.drawn_widths(&visible),
            drag: (lifted, offsets),
            sliding,
            visible,
            density: self.density(),
            gutter: self.gutter.get(),
        }
    }
}

impl<T> View<T> {
    fn total(&self) -> f32 {
        self.gutter + self.visible.iter().map(|&c| self.widths[c]).sum::<f32>()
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
    let h = v.density.row - 1.;
    let line = match item {
        BodyItem::Row(position) => {
            let index = v.order[position];
            let row = &v.rows[index];
            let selected = look.selected.as_ref().is_some_and(|f| f(row));
            let expanded_now = state.read(cx).is_expanded(index);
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
                    let pad = v.density.pad_x;
                    let content = match &col.render {
                        Some(f) => div()
                            .min_w(px(0.))
                            .w_full()
                            .overflow_hidden()
                            .child(f(row, expanded_now, window, cx))
                            .into_any_element(),
                        None => fit_text((col.text)(row), width - pad * 2., weight, window)
                            .into_any_element(),
                    };
                    let cell = cell_box(width, pad)
                        .font_weight(weight)
                        .child(content)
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
                    look.tint.as_ref().and_then(|f| f(row, p)).or_else(|| {
                        (look.striped && child % 2 == 1)
                            .then(|| p.get("vrcx-0-table-row-striped-surface"))
                    }),
                    p.get("vrcx-0-table-row-hover-surface"),
                )
            };
            let gutter = look.select.as_ref().map(|sel| {
                let (on_row, rows) = (sel.on_row.clone(), v.rows.clone());
                let act: Activate = Rc::new(move |w, cx| on_row(&rows[index], !selected, w, cx));
                gutter_cell(
                    v.gutter,
                    check_box(
                        ElementId::from(("row-check", index)),
                        Some(selected),
                        Some(act),
                        p,
                        window,
                        cx,
                    ),
                )
            });
            let cells = lay_out_cells(cells, &v.drag);
            let cells = with_gutter(gutter, total - v.gutter, cells);
            let on_click = look.on_click.clone();
            let expands = look.detail.is_some() && look.can_expand.as_ref().is_none_or(|f| f(row));
            let menu = look
                .menu
                .as_ref()
                .map(|f| f(row, cx))
                .filter(|m| !m.is_empty());
            let e = state.clone();
            let line = div()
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
                .children(cells);
            match menu {
                Some(entries) => ContextMenu::new(("row-menu", index), line)
                    .width(224.)
                    .entries(entries)
                    // Another row may be at `index` before one is chosen.
                    .keep_entries()
                    .into_any_element(),
                None => line.into_any_element(),
            }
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
                .px(px(v.density.pad_x))
                .py(px(v.density.pad_y))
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

/// The select column's cell (`w-10`-ish: the cell padding both sides and a
/// 16px checkbox), centring `child`.
fn gutter_cell(width: f32, child: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(width))
        .h_full()
        .child(child)
        .into_any_element()
}

/// The select column (when there is one) followed by the cells in a box of
/// their own, so a lifted column is placed from the cells' left edge.
fn with_gutter(
    gutter: Option<AnyElement>,
    cells_width: f32,
    cells: Vec<AnyElement>,
) -> Vec<AnyElement> {
    match gutter {
        None => cells,
        Some(g) => vec![
            g,
            div()
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .h_full()
                .w(px(cells_width))
                .children(cells)
                .into_any_element(),
        ],
    }
}

/// `checkbox.tsx` for the select column: `checked` is `Some(true)`,
/// `Some(false)` or `None` (indeterminate, a minus on the primary
/// surface). Without `activate` it is inert.
fn check_box(
    key: ElementId,
    checked: Option<bool>,
    activate: Option<Activate>,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let on = checked != Some(false);
    let dark = theme(cx).is_dark();
    let (bg, border) = if on {
        (p.get("primary"), p.get("primary"))
    } else if dark {
        (p.get("input/30"), p.get("input"))
    } else {
        (gpui::transparent_black(), p.get("input"))
    };
    let mut el = div()
        .id(key.clone())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(16.))
        .rounded(px(4.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .when(on, |el| {
            el.child(icon(
                if checked == Some(true) {
                    "check"
                } else {
                    "minus"
                },
                14.,
                p.get("primary-foreground"),
            ))
        });
    if let Some(act) = activate {
        let click = act.clone();
        el = el.cursor_pointer().on_click(move |_, w, cx| {
            click(w, cx);
            cx.stop_propagation();
        });
        return tab_stop(el, &key, Ring::standard(p), px(4.), Some(act), window, cx);
    }
    el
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

/// The pointer drives a resize or a column drag anywhere in the window.
fn pointer_tracker<T: 'static>(entity: &Entity<DataTableState<T>>) -> impl IntoElement {
    let drag = entity.clone();
    canvas(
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
                        s.set_width(c, w0 + crate::scale::css(ev.position.x - x0));
                        cx.notify();
                    });
                } else if let Some(d) = dragging.filter(|d| !d.keyboard) {
                    let dx = crate::scale::css(ev.position.x - d.x0);
                    e.update(cx, |s, cx| {
                        if let Some(d) = s.dragging.as_mut() {
                            d.dx = dx;
                            d.active |= dx.abs() >= DRAG_START;
                        }
                        cx.notify();
                    });
                }
            });
            let e = drag;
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
    .size_0()
}

/// Writes the surface's width into `cell` (a new width draws again), for the
/// stretch column.
fn surface_measure(cell: Rc<std::cell::Cell<f32>>) -> impl IntoElement + Styled {
    canvas(
        move |bounds, window, _| {
            let w = crate::scale::css(bounds.size.width);
            if (cell.get() - w).abs() > 0.5 {
                cell.set(w);
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
}

/// One header cell: `content`, then the grip, the resize handle and the
/// column menu around it. Returns the cell's width with it.
#[allow(clippy::too_many_arguments)]
fn header_cell<T: 'static>(
    id: &ElementId,
    v: &View<T>,
    c: usize,
    content: AnyElement,
    can_reorder: bool,
    // Off in a live list, which draws its own rows in their own order.
    can_sort: bool,
    (resizing, dragging): (Option<usize>, Option<ColumnDrag>),
    fade: f32,
    entity: &Entity<DataTableState<T>>,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> (f32, AnyElement) {
    let group: SharedString = format!("{id}-head-{c}").into();
    let grip = (v.columns[c].movable && can_reorder).then(|| {
        let lifted = dragging.is_some_and(|d| d.column == c && d.active);
        grip(id, c, &group, lifted, entity, p, window, cx).into_any_element()
    });
    let cell = cell_box(v.widths[c], v.density.pad_x)
        .id(ElementId::NamedChild(
            Arc::new(id.clone()),
            format!("head-{c}").into(),
        ))
        .group(group)
        .relative()
        .h(px(v.density.header))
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
            id,
            c,
            resizing == Some(c),
            fade,
            entity,
            p,
            window,
            cx,
        ));
    let menu = column_menu(id, c, can_sort, entity).child_of(cell);
    (v.widths[c], menu.into_any_element())
}

/// `VirtualListColumnHeader` (the header strip of the feed and friend log
/// live lists): each visible column's label with its grip (drag to
/// reorder), resize line and column menu, on the table's own state, so the
/// rows read the same widths, order and visibility. The cells are laid out
/// to the surface's width (the stretch column takes the spare), so give it
/// the list's full width; its height is the density's header height.
pub(crate) fn live_header<T: 'static>(
    id: &ElementId,
    entity: &Entity<DataTableState<T>>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let compact = table_compact(cx);
    if entity.read(cx).compact != compact {
        entity.update(cx, |s, _| s.set_compact(compact));
    }
    entity.read(cx).gutter.set(0.);
    let v = entity.read(cx).view();
    let (resizing, dragging) = {
        let s = entity.read(cx);
        (s.resizing.map(|(c, _, _)| c), s.dragging)
    };
    let fades: Vec<(f32, bool)> = (0..v.columns.len())
        .map(|c| entity.read(cx).line_alpha(c))
        .collect();
    if v.sliding || fades.iter().any(|f| f.1) {
        window.request_animation_frame();
    }
    let can_reorder = entity.read(cx).can_reorder();
    let mut header_cells = Vec::new();
    for &c in &v.visible {
        let content = v.columns[c].label.text(cx).into_any_element();
        header_cells.push(header_cell(
            id,
            &v,
            c,
            content,
            can_reorder,
            false,
            (resizing, dragging),
            fades[c].0,
            entity,
            &p,
            window,
            cx,
        ));
    }
    let header_cells = lay_out_cells(header_cells, &v.drag);
    let measure = surface_measure(entity.read(cx).surface_width.clone())
        .absolute()
        .size_full();
    layout_menu(
        ContextMenu::new(
            keyed(id, "header-menu"),
            div()
                .relative()
                .flex()
                .w_full()
                .h(px(v.density.header))
                .text_color(p.get("vrcx-0-table-header-foreground"))
                .font_weight(FontWeight::MEDIUM)
                .map(text_xs)
                .child(measure)
                .children(header_cells)
                .child(pointer_tracker(entity)),
        ),
        entity,
        cx,
    )
    .into_any_element()
}

impl<T: 'static> RenderOnce for DataTable<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let id = self.id.clone();
        let entity = self.state.clone();
        let compact = table_compact(cx);
        if entity.read(cx).compact != compact {
            entity.update(cx, |s, _| s.set_compact(compact));
        }
        let look = self.look.clone();
        entity.read(cx).gutter.set(if look.select.is_some() {
            Density::of(compact).pad_x * 2. + 16.
        } else {
            0.
        });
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
        if let Some(on_layout) = self.on_layout.clone() {
            // Fires (deferred, once) for each change since the last frame;
            // the first frame only records where the layout stands.
            let version = entity.read(cx).layout_version;
            let seen = window.use_keyed_state(keyed(&id, "layout-seen"), cx, move |_, _| version);
            if *seen.read(cx) != version {
                seen.update(cx, |s, _| *s = version);
                let layout = TableLayout::capture(entity.read(cx));
                window.defer(cx, move |window, cx| on_layout(&layout, window, cx));
            }
        }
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
                sort_button(&id, c, col.label.text(cx), sort, &entity, &p, window, cx)
                    .into_any_element()
            } else {
                div().child(col.label.text(cx)).into_any_element()
            };
            header_cells.push(header_cell(
                &id,
                &v,
                c,
                content,
                can_reorder,
                true,
                (resizing, dragging),
                fades[c].0,
                &entity,
                &p,
                window,
                cx,
            ));
        }
        let head_gutter = look.select.as_ref().map(|sel| {
            let selected_rows = look
                .selected
                .as_ref()
                .map_or(0, |f| v.rows.iter().filter(|r| f(r)).count());
            let n = v.rows.len();
            let state = if n > 0 && selected_rows == n {
                Some(true)
            } else if selected_rows == 0 {
                Some(false)
            } else {
                None
            };
            let on_all = sel.on_all.clone();
            let to = selected_rows != n;
            let act: Option<Activate> = (n > 0).then(|| {
                Rc::new(move |w: &mut Window, cx: &mut App| on_all(to, w, cx)) as Activate
            });
            gutter_cell(
                v.gutter,
                check_box(keyed(&id, "select-all"), state, act, &p, window, cx),
            )
        });
        let header_cells = with_gutter(
            head_gutter,
            total - v.gutter,
            lay_out_cells(header_cells, &v.drag),
        );
        let header = layout_menu(
            ContextMenu::new(
                keyed(&id, "header-menu"),
                div()
                    .relative()
                    .flex()
                    .w(px(total))
                    .h(px(v.density.header))
                    .text_color(p.get("vrcx-0-table-header-foreground"))
                    .font_weight(FontWeight::MEDIUM)
                    .map(text_xs)
                    .children(header_cells),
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
                    .min_h(px(EMPTY_H - 1.))
                    .px(px(v.density.pad_x))
                    .text_color(p.get("muted-foreground"))
                    .map(|el| match self.empty_content {
                        Some(content) => el.child(content),
                        None => el.child(if self.empty.is_empty() {
                            t("table.empty.no_rows_yet", cx)
                        } else {
                            self.empty.clone()
                        }),
                    })
                    .into_any_element(),
                div().into_any_element(),
            )
        } else if self.virtualized {
            // Undrawn rows count as 40px, so the bar spans the whole
            // list; given again after each layout at a new width.
            let width = list_state.viewport_bounds().size.width;
            let hinted = &entity.read(cx).hinted_width;
            if width <= px(0.) || hinted.get() != Some(width) {
                if width > px(0.) {
                    hinted.set(Some(width));
                    list_state
                        .clone()
                        .with_uniform_item_height(px(v.density.row));
                }
                window.request_animation_frame();
            }
            let e = entity.clone();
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
            let smooth = crate::smooth_scroll::smooth_wheel(
                keyed(&id, "smooth"),
                crate::smooth_scroll::ScrollTarget::List(list_state.clone()),
                window,
                cx,
            );
            (
                div()
                    .relative()
                    .size_full()
                    .child(rows)
                    .child(smooth)
                    .into_any_element(),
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
            let smooth = crate::smooth_scroll::smooth_wheel(
                keyed(&id, "smooth"),
                crate::smooth_scroll::ScrollTarget::Handle(handle.clone()),
                window,
                cx,
            );
            (
                div()
                    .relative()
                    .size_full()
                    .child(
                        div()
                            .id(keyed(&id, "viewport"))
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&handle)
                            .children(rows),
                    )
                    .child(smooth)
                    .into_any_element(),
                scrollbar(&handle, keyed(&id, "vbar"), &p).into_any_element(),
            )
        };

        // The back-to-top pill: scrolled more than a row down.
        let pill = self
            .back_to_top
            .clone()
            .filter(|_| self.virtualized && count > 0)
            .filter(|_| {
                -crate::scale::css(list_state.scroll_px_offset_for_scrollbar().y) > v.density.row
            })
            .map(|label| {
                let top = list_state.clone();
                div()
                    .absolute()
                    .top(px(v.density.header + 1. + 8.))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(crate::virtual_list::latest_pill(
                        keyed(&id, "back-to-top"),
                        label,
                        move |window, _| {
                            top.scroll_to(gpui::ListOffset::default());
                            window.refresh();
                        },
                        &p,
                    ))
            });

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
            .child(div().absolute().inset_0().child(bar))
            .children(pill)
            .child({
                // Measures the surface for the stretch column; a new width
                // draws again.
                let cell = entity.read(cx).surface_width.clone();
                div()
                    .absolute()
                    .inset_0()
                    .child(surface_measure(cell).size_full())
            });

        let tracker = pointer_tracker(&entity);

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
        let pager =
            paged.then(|| pagination(&id, &entity, &self.page_sizes, self.pages_unknown, cx));
        match self.footer_start {
            Some(start) => {
                root = root.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .text_color(p.get("content-tertiary"))
                        .child(start)
                        .children(pager),
                )
            }
            None => {
                if let Some(pager) = pager {
                    root = root.child(pager);
                }
            }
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
            MenuItem::new(col.label.text(cx))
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
            t("table.label.unlock_column_order", cx)
        } else {
            t("table.label.lock_column_order", cx)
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
        MenuItem::new(t("table.action.reset_columns", cx))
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
    can_sort: bool,
    id: ElementId,
    column: usize,
    state: Entity<DataTableState<T>>,
}

fn column_menu<T: 'static>(
    table: &ElementId,
    column: usize,
    can_sort: bool,
    state: &Entity<DataTableState<T>>,
) -> ColumnMenu<T> {
    ColumnMenu {
        can_sort,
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
            can_sort,
            state,
        } = self.menu;
        let s = state.read(cx);
        let col = &s.columns[c];
        let mut menu = ContextMenu::new(id, self.cell);
        let mut groups = 0;
        if can_sort && col.sortable {
            let sorted = s.sort.filter(|(sc, _)| *sc == c).map(|(_, d)| d);
            let item = |label: SharedString, to: Option<Sort>, e: Entity<DataTableState<T>>| {
                MenuItem::new(label).on_select(move |_, cx| {
                    e.update(cx, |s, cx| {
                        s.set_sort(c, to);
                        cx.notify();
                    })
                })
            };
            menu = menu
                .entry(
                    item(
                        t("table.action.sort_ascending", cx),
                        Some(Sort::Asc),
                        state.clone(),
                    )
                    .checked(sorted == Some(Sort::Asc)),
                )
                .entry(
                    item(
                        t("table.action.sort_descending", cx),
                        Some(Sort::Desc),
                        state.clone(),
                    )
                    .checked(sorted == Some(Sort::Desc)),
                )
                .entry(
                    item(t("table.action.clear_sort", cx), None, state.clone())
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
                for (label, to) in [
                    (t("table.action.move_column_left", cx), left),
                    (t("table.action.move_column_right", cx), right),
                ] {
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
                menu = menu.entry(MenuItem::new(t("table.action.hide_column", cx)).on_select(
                    move |_, cx| {
                        e.update(cx, |s, cx| {
                            s.set_hidden(c, true);
                            cx.notify();
                        })
                    },
                ));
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
        Some(sort) => icon(
            if sort == Sort::Asc {
                "arrow-up"
            } else {
                "arrow-down"
            },
            14.,
            fg,
        )
        .group_hover(group.clone(), move |s| s.text_color(hover)),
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
fn page_button(
    key: ElementId,
    label: SharedString,
    next: bool,
    activate: Option<Activate>,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (fg, hover_fg, hover_bg) = (
        p.get("control-quiet-foreground"),
        p.get("control-quiet-hover-foreground"),
        p.get("control-quiet-hover-surface"),
    );
    let enabled = activate.is_some();
    let group: SharedString = format!("page-{}", if next { "next" } else { "prev" }).into();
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
                el.child(nudged(label.clone()))
                    .child(shortcut)
                    .child(chevron)
            } else {
                el.child(chevron)
                    .child(nudged(label.clone()))
                    .child(shortcut)
            }
        });
    let Some(activate) = activate.filter(|_| enabled) else {
        return el.opacity(0.5).into_any_element();
    };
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

// ------------------------------------------------------------ Density and parts

/// `tableDensity`: the app sets it from its preference; every table and
/// table part reads it (`.is-compact-table` on the root).
#[derive(Clone, Copy, Debug, Default)]
pub struct TableDensity {
    pub compact: bool,
}
impl gpui::Global for TableDensity {}

fn table_compact(cx: &App) -> bool {
    cx.try_global::<TableDensity>().is_some_and(|d| d.compact)
}

/// `DataTableHeaderLabel`: `text-xs font-medium text-muted-foreground`.
pub fn header_label(label: impl Into<SharedString>, cx: &App) -> gpui::Div {
    div()
        .text_color(theme(cx).palette().get("muted-foreground"))
        .map(text_xs)
        .font_weight(FontWeight::MEDIUM)
        .child(label.into())
}

/// `DataTableSurface`: the table's `flex-1 min-h-0 min-w-0
/// overflow-hidden` frame.
pub fn table_surface() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.))
        .min_w(px(0.))
        .overflow_hidden()
}

/// `DataTableScrollArea`: `h-full min-h-0 overflow-auto` around a table.
pub fn table_scroll_area(id: impl Into<ElementId>) -> ScrollArea {
    ScrollArea::new(id).both()
}

/// `DataTableHeaderRow` (`border-b border-table-divider`, no hover).
pub fn table_header_row(cx: &App) -> gpui::Div {
    div()
        .flex()
        .w_full()
        .border_b_1()
        .border_color(theme(cx).palette().get("vrcx-0-table-divider"))
}

/// `DataTableHead`: `h-[header-height] px-[cell-padding] text-xs
/// text-table-header-foreground font-medium`, left aligned.
pub fn table_head(cx: &App) -> gpui::Div {
    let d = Density::of(table_compact(cx));
    div()
        .flex()
        .items_center()
        .h(px(d.header))
        .px(px(d.pad_x))
        .text_color(theme(cx).palette().get("vrcx-0-table-header-foreground"))
        .font_weight(FontWeight::MEDIUM)
        .map(text_xs)
        .whitespace_nowrap()
}

/// `DataTableRow`: `h-[row-height] border-b border-table-divider`,
/// `hover:bg-table-row-hover-surface`, `selected` on the selected surface.
pub fn table_row(id: impl Into<ElementId>, selected: bool, cx: &App) -> gpui::Stateful<gpui::Div> {
    let p = theme(cx).palette();
    let d = Density::of(table_compact(cx));
    let (bg, hover) = if selected {
        (
            p.get("vrcx-0-table-row-selected-surface"),
            p.get("vrcx-0-table-row-selected-hover-surface"),
        )
    } else {
        (
            gpui::transparent_black(),
            p.get("vrcx-0-table-row-hover-surface"),
        )
    };
    div()
        .id(id)
        .flex()
        .items_center()
        .w_full()
        .min_h(px(d.row))
        .border_b_1()
        .border_color(p.get("vrcx-0-table-divider"))
        .bg(bg)
        .hover(move |s| s.bg(hover))
}

/// `DataTableCell`: `px-[cell-padding] py-[cell-padding-block]
/// text-content-primary font-normal`, `text-sm`.
pub fn table_cell(cx: &App) -> gpui::Div {
    let d = Density::of(table_compact(cx));
    div()
        .flex()
        .items_center()
        .min_w(px(0.))
        .px(px(d.pad_x))
        .py(px(d.pad_y))
        .text_color(theme(cx).palette().get("content-primary"))
        .text_size(px(text::SM))
        .line_height(px(text::SM_LINE))
}

/// `DataTableEmptyRow`: one `h-24` centred `text-muted-foreground` cell.
pub fn table_empty_row(content: impl IntoElement, cx: &App) -> gpui::Div {
    let p = theme(cx).palette();
    div()
        .flex()
        .items_center()
        .justify_center()
        .w_full()
        .h(px(EMPTY_H))
        .border_b_1()
        .border_color(p.get("vrcx-0-table-divider"))
        .text_color(p.get("muted-foreground"))
        .text_size(px(text::SM))
        .child(content)
}

/// `TableColumnVisibilityMenu`: the toolbar's view menu with "Table
/// layout" (reset columns, lock column order) and "Columns" (a checkbox
/// per column that can be hidden). Nothing when the table has neither.
pub fn table_column_visibility_menu<T: 'static>(
    id: impl Into<ElementId>,
    state: &Entity<DataTableState<T>>,
    cx: &App,
) -> Option<crate::overlay::DropdownMenu> {
    let s = state.read(cx);
    let columns: Vec<(usize, SharedString)> = s
        .columns
        .iter()
        .enumerate()
        .filter(|(_, c)| c.hideable)
        .map(|(i, c)| (i, c.label.text(cx)))
        .collect();
    let lock = s.order_lock;
    if columns.is_empty() && lock.is_none() {
        return None;
    }
    let reset = state.clone();
    let mut menu = crate::page::toolbar_view_menu(id, cx)
        .label(t("table.label.table_layout", cx))
        .entry(
            MenuItem::new(t("table.action.reset_columns", cx))
                .keep_open()
                .on_select(move |_, cx| {
                    reset.update(cx, |s, cx| {
                        s.reset_layout();
                        cx.notify();
                    })
                }),
        );
    if let Some(locked) = lock {
        let e = state.clone();
        menu = menu.entry(
            MenuItem::new(if locked {
                t("table.label.unlock_column_order", cx)
            } else {
                t("table.label.lock_column_order", cx)
            })
            .keep_open()
            .on_select(move |_, cx| {
                e.update(cx, |s, cx| {
                    s.set_order_locked(!locked);
                    cx.notify();
                })
            }),
        );
    }
    if !columns.is_empty() {
        menu = menu.separator().label(t("table.label.columns", cx));
        for (c, label) in columns {
            let shown = !s.hidden[c];
            let e = state.clone();
            menu = menu.entry(MenuItem::new(label).checked(shown).keep_open().on_select(
                move |_, cx| {
                    e.update(cx, |s, cx| {
                        s.set_hidden(c, shown);
                        cx.notify();
                    })
                },
            ));
        }
    }
    Some(menu)
}

// ------------------------------------------------------------ Log filter menu

/// `LogFilterTarget`: what a log row is about.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LogFilterTarget {
    pub user_id: String,
    pub user_name: String,
    pub kind: String,
    pub kind_label: String,
    pub world_id: String,
    pub world_name: String,
}

type FilterAction<A> = Option<Rc<dyn Fn(A, &mut Window, &mut App)>>;
type FilterTest = Option<Rc<dyn Fn(&str) -> bool>>;

/// `LogFilterCommands`: what the page's filters can do. Missing commands
/// leave their items out.
#[derive(Clone, Default)]
pub struct LogFilterCommands {
    /// User id and name.
    pub only_user: FilterAction<(String, String)>,
    pub add_user_to_scope: FilterAction<String>,
    pub can_filter_type: FilterTest,
    pub only_type: FilterAction<String>,
    pub can_exclude_type: FilterTest,
    pub exclude_type: FilterAction<String>,
    pub only_world: FilterAction<String>,
}

/// `buildLogFilterItems` under `LogFilterMenuGroup`'s label
/// (`table.filter_action.label`); empty when nothing applies.
pub fn log_filter_entries(
    target: &LogFilterTarget,
    commands: &LogFilterCommands,
    cx: &App,
) -> Vec<MenuEntry> {
    let mut items: Vec<MenuEntry> = Vec::new();
    let with = |key: &str, value: &str, cx: &App| -> SharedString {
        crate::i18n::t_with(key, &[("value", value.to_string())], cx)
    };
    if !target.user_id.is_empty() {
        let name = if target.user_name.is_empty() {
            target.user_id.clone()
        } else {
            target.user_name.clone()
        };
        if let Some(f) = commands.only_user.clone() {
            let (id, n) = (target.user_id.clone(), name.clone());
            items.push(
                MenuItem::new(with("table.filter_action.only_user", &name, cx))
                    .on_select(move |w, cx| f((id.clone(), n.clone()), w, cx))
                    .into(),
            );
        }
        if let Some(f) = commands.add_user_to_scope.clone() {
            let id = target.user_id.clone();
            items.push(
                MenuItem::new(with("table.filter_action.add_user_to_scope", &name, cx))
                    .on_select(move |w, cx| f(id.clone(), w, cx))
                    .into(),
            );
        }
    }
    let kind = target.kind.as_str();
    if !kind.is_empty() && commands.can_filter_type.as_ref().is_none_or(|f| f(kind)) {
        let label = if target.kind_label.is_empty() {
            kind
        } else {
            target.kind_label.as_str()
        };
        if let Some(f) = commands.only_type.clone() {
            let k = kind.to_string();
            items.push(
                MenuItem::new(with("table.filter_action.only_type", label, cx))
                    .on_select(move |w, cx| f(k.clone(), w, cx))
                    .into(),
            );
        }
        if let Some(f) = commands
            .exclude_type
            .clone()
            .filter(|_| commands.can_exclude_type.as_ref().is_none_or(|f| f(kind)))
        {
            let k = kind.to_string();
            items.push(
                MenuItem::new(with("table.filter_action.exclude_type", label, cx))
                    .on_select(move |w, cx| f(k.clone(), w, cx))
                    .into(),
            );
        }
    }
    if !target.world_id.is_empty() {
        if let Some(f) = commands.only_world.clone() {
            let name = if target.world_name.is_empty() {
                target.world_id.as_str()
            } else {
                target.world_name.as_str()
            };
            let id = target.world_id.clone();
            items.push(
                MenuItem::new(with("table.filter_action.only_world", name, cx))
                    .on_select(move |w, cx| f(id.clone(), w, cx))
                    .into(),
            );
        }
    }
    if items.is_empty() {
        return items;
    }
    let mut entries = vec![MenuEntry::Label(t("table.filter_action.label", cx))];
    entries.extend(items);
    entries
}

/// `LogFilterMenuItems`: the filter group after a separator, to append to
/// another menu.
pub fn log_filter_menu_items(
    target: &LogFilterTarget,
    commands: &LogFilterCommands,
    cx: &App,
) -> Vec<MenuEntry> {
    let entries = log_filter_entries(target, commands, cx);
    if entries.is_empty() {
        return entries;
    }
    let mut all = vec![MenuEntry::Separator];
    all.extend(entries);
    all
}

/// `DataTablePagination` for a [`DataTableState`].
fn pagination<T: 'static>(
    table: &ElementId,
    state: &Entity<DataTableState<T>>,
    sizes: &[usize],
    pages_unknown: bool,
    cx: &App,
) -> impl IntoElement {
    let s = state.read(cx);
    let (page, pages, size) = (s.page, s.page_count(), s.page_size);
    let step = |next: bool| {
        let e = state.clone();
        move |_: &mut Window, cx: &mut App| {
            e.update(cx, |s, cx| {
                if next {
                    s.next_page()
                } else {
                    s.previous_page()
                };
                cx.notify();
            })
        }
    };
    let e = state.clone();
    Pagination::new(table.clone(), page, pages)
        .page_size(size, sizes.to_vec(), move |n, _, cx| {
            e.update(cx, |s, cx| {
                s.set_page_size(n);
                cx.notify();
            })
        })
        .on_previous(step(false))
        .on_next(step(true))
        .pages_unknown(pages_unknown)
}

type PageSizeChange = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// `DataTablePagination`: "Rows per page" and its select (when sizes and a
/// handler are given), then Previous, "page / pages" and Next, in `text-xs
/// text-content-tertiary`. On its own for tables paged elsewhere (the
/// server's pages); [`DataTable`] draws one for its state.
#[derive(IntoElement)]
pub struct Pagination {
    id: ElementId,
    page: usize,
    pages: usize,
    pages_unknown: bool,
    size: Option<(usize, Vec<usize>, PageSizeChange)>,
    previous: Option<Activate>,
    next: Option<Activate>,
    labels: Option<(SharedString, SharedString, SharedString)>,
}

impl Pagination {
    /// The total page count is not known yet.
    pub fn pages_unknown(mut self, unknown: bool) -> Self {
        self.pages_unknown = unknown;
        self
    }
    /// `page` counts from 0; `pages` is at least 1.
    pub fn new(id: impl Into<ElementId>, page: usize, pages: usize) -> Self {
        Self {
            id: id.into(),
            page,
            pages: pages.max(1),
            pages_unknown: false,
            size: None,
            previous: None,
            next: None,
            labels: None,
        }
    }
    /// The page size and its choices (`pageSizes`, `onPageSizeChange`).
    pub fn page_size(
        mut self,
        size: usize,
        sizes: Vec<usize>,
        on_change: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        let sizes: Vec<usize> = sizes.into_iter().filter(|n| *n > 0).collect();
        if !sizes.is_empty() {
            self.size = Some((size, sizes, Rc::new(on_change)));
        }
        self
    }
    /// Previous page; the button is disabled on the first page.
    pub fn on_previous(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.previous = Some(Rc::new(f));
        self
    }
    /// Next page; disabled on the last.
    pub fn on_next(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.next = Some(Rc::new(f));
        self
    }
    /// `pageSizeLabel`, `previousLabel`, `nextLabel`.
    pub fn labels(
        mut self,
        rows: impl Into<SharedString>,
        previous: impl Into<SharedString>,
        next: impl Into<SharedString>,
    ) -> Self {
        self.labels = Some((rows.into(), previous.into(), next.into()));
        self
    }
}

impl RenderOnce for Pagination {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let (rows_label, prev_label, next_label) = self.labels.clone().unwrap_or_else(|| {
            (
                t("table.pagination.rows_per_page", cx),
                t("table.pagination.previous", cx),
                t("table.pagination.next", cx),
            )
        });
        let table = &self.id;
        let size_select = self.size.as_ref().map(|(size, sizes, on_change)| {
            let selected = sizes.iter().position(|n| n == size).unwrap_or(0);
            let (sizes_owned, on_change) = (sizes.clone(), on_change.clone());
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(nudged(rows_label.clone()))
                .child(
                    Select::new(
                        keyed(table, "page-size"),
                        sizes.iter().map(|n| SharedString::from(n.to_string())),
                        selected,
                        80.,
                    )
                    .small()
                    .text_color(p.get("content-secondary"))
                    .on_change(move |i, w, cx| on_change(sizes_owned[i], w, cx)),
                )
        });
        let prev = page_button(
            keyed(table, "prev"),
            prev_label,
            false,
            self.previous.clone().filter(|_| self.page > 0),
            &p,
            window,
            cx,
        );
        let next = page_button(
            keyed(table, "next"),
            next_label,
            true,
            self.next.clone().filter(|_| self.page + 1 < self.pages),
            &p,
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
            .children(size_select)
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
                            .child(if self.pages_unknown {
                                crate::i18n::t_with(
                                    "table.pagination.page_number",
                                    &[("page", (self.page + 1).to_string())],
                                    cx,
                                )
                                .to_string()
                            } else {
                                format!("{} / {}", self.page + 1, self.pages)
                            }),
                    )
                    .child(next),
            )
    }
}

// ------------------------------------------------------------ Layout persistence

/// `dataTablePrefix` (`STORAGE_KEYS`): the web stores each table's layout
/// under this plus the table's id.
pub const TABLE_STORAGE_PREFIX: &str = "vrcx-0:table:";
/// `COLUMN_SIZING_SAVE_DELAY_MS`: how long a resize waits before it is
/// written.
pub const COLUMN_SIZING_SAVE_DELAY: Duration = Duration::from_millis(300);

/// `getDataTableStorageKey`.
pub fn table_storage_key(table_id: &str) -> String {
    format!("{TABLE_STORAGE_PREFIX}{table_id}")
}

/// A table's persisted layout, in the shape `usePersistedDataTableLayout`
/// stores (`columnOrder`, `columnSizing`, `columnVisibility`,
/// `columnOrderLocked`, plus a `pageSize` for the tables that keep one).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableLayout {
    /// Column ids in display order.
    pub column_order: Vec<String>,
    /// Column widths in whole pixels.
    pub column_sizing: BTreeMap<String, u32>,
    /// `true` for shown columns.
    pub column_visibility: BTreeMap<String, bool>,
    pub column_order_locked: bool,
    pub page_size: Option<usize>,
}

/// `Number.parseInt(String(value), 10)` for a stored size.
fn parse_int(value: &serde_json::Value) -> Option<i64> {
    match value {
        serde_json::Value::Number(n) => n
            .as_f64()
            .filter(|f| f.is_finite())
            .map(|f| f.trunc() as i64),
        serde_json::Value::String(s) => {
            let t = s.trim_start();
            let (sign, digits) = match t.strip_prefix('-') {
                Some(rest) => (-1, rest),
                None => (1, t.strip_prefix('+').unwrap_or(t)),
            };
            let end = digits
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(digits.len());
            digits[..end].parse::<i64>().ok().map(|n| n * sign)
        }
        _ => None,
    }
}

/// `sanitizeTableColumnSizing`: positive whole widths of the known columns.
pub fn sanitize_column_sizing(
    value: &serde_json::Value,
    column_ids: &[&str],
) -> BTreeMap<String, u32> {
    let mut sizing = BTreeMap::new();
    let Some(map) = value.as_object() else {
        return sizing;
    };
    for id in column_ids {
        if let Some(width) = map.get(*id).and_then(parse_int).filter(|w| *w > 0) {
            sizing.insert((*id).to_string(), width.min(u32::MAX as i64) as u32);
        }
    }
    sizing
}

/// `sanitizeTableColumnVisibility`: the known columns with a boolean.
pub fn sanitize_column_visibility(
    value: &serde_json::Value,
    column_ids: &[&str],
) -> BTreeMap<String, bool> {
    let mut visibility = BTreeMap::new();
    let Some(map) = value.as_object() else {
        return visibility;
    };
    for id in column_ids {
        if let Some(shown) = map.get(*id).and_then(serde_json::Value::as_bool) {
            visibility.insert((*id).to_string(), shown);
        }
    }
    visibility
}

/// `sanitizeTableColumnOrder`: the known column ids in the stored order
/// (repeats dropped); `fallback` when the value is not a list.
pub fn sanitize_column_order(
    value: &serde_json::Value,
    column_ids: &[&str],
    fallback: Vec<String>,
) -> Vec<String> {
    let Some(list) = value.as_array() else {
        return fallback;
    };
    let mut order: Vec<String> = Vec::new();
    for id in list.iter().filter_map(serde_json::Value::as_str) {
        if column_ids.contains(&id) && !order.iter().any(|o| o == id) {
            order.push(id.to_string());
        }
    }
    order
}

impl TableLayout {
    /// The table's layout now.
    pub fn capture<T: 'static>(state: &DataTableState<T>) -> Self {
        Self {
            column_order: state
                .column_order_ids()
                .iter()
                .map(ToString::to_string)
                .collect(),
            column_sizing: state
                .widths_by_id()
                .into_iter()
                .map(|(id, w)| (id.to_string(), w.round().max(1.) as u32))
                .collect(),
            column_visibility: state
                .columns
                .iter()
                .enumerate()
                .map(|(c, col)| (col.id.to_string(), !state.hidden[c]))
                .collect(),
            column_order_locked: state.order_locked(),
            page_size: Some(state.page_size),
        }
    }

    /// Reads a stored layout (`readPersistedTableState`); anything that is
    /// not JSON gives the empty layout. Ids are checked against the table's
    /// columns when it is applied.
    pub fn parse(raw: &str) -> Self {
        serde_json::from_str::<serde_json::Value>(raw)
            .map(|v| Self::from_value(&v))
            .unwrap_or_default()
    }

    /// As [`Self::parse`], from a value.
    pub fn from_value(value: &serde_json::Value) -> Self {
        let ids = |v: Option<&serde_json::Value>| -> Vec<String> {
            v.and_then(serde_json::Value::as_object)
                .map(|m| m.keys().cloned().collect())
                .unwrap_or_default()
        };
        let order: Vec<String> = value
            .get("columnOrder")
            .and_then(serde_json::Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let sizing_ids = ids(value.get("columnSizing"));
        let visibility_ids = ids(value.get("columnVisibility"));
        let (sizing_ids, visibility_ids): (Vec<&str>, Vec<&str>) = (
            sizing_ids.iter().map(String::as_str).collect(),
            visibility_ids.iter().map(String::as_str).collect(),
        );
        let null = serde_json::Value::Null;
        Self {
            column_order: order,
            column_sizing: sanitize_column_sizing(
                value.get("columnSizing").unwrap_or(&null),
                &sizing_ids,
            ),
            column_visibility: sanitize_column_visibility(
                value.get("columnVisibility").unwrap_or(&null),
                &visibility_ids,
            ),
            column_order_locked: value.get("columnOrderLocked")
                == Some(&serde_json::Value::Bool(true)),
            page_size: value
                .get("pageSize")
                .and_then(parse_int)
                .filter(|n| *n > 0)
                .map(|n| n as usize),
        }
    }

    /// The layout's keys as the web stores them.
    pub fn to_value(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert("columnOrder".into(), serde_json::json!(self.column_order));
        map.insert("columnSizing".into(), serde_json::json!(self.column_sizing));
        map.insert(
            "columnVisibility".into(),
            serde_json::json!(self.column_visibility),
        );
        map.insert(
            "columnOrderLocked".into(),
            serde_json::json!(self.column_order_locked),
        );
        if let Some(size) = self.page_size {
            map.insert("pageSize".into(), serde_json::json!(size));
        }
        serde_json::Value::Object(map)
    }

    pub fn to_json(&self) -> String {
        self.to_value().to_string()
    }

    /// `writePersistedTableState`: this layout's keys over what is stored
    /// (`existing`, other keys kept) with `updatedAt` set to `now_ms`.
    pub fn merged_into(&self, existing: Option<&str>, now_ms: i64) -> String {
        let mut base = existing
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
            .and_then(|v| match v {
                serde_json::Value::Object(m) => Some(m),
                _ => None,
            })
            .unwrap_or_default();
        if let serde_json::Value::Object(patch) = self.to_value() {
            base.extend(patch);
        }
        base.insert("updatedAt".into(), serde_json::json!(now_ms));
        serde_json::Value::Object(base).to_string()
    }

    /// Applies the stored layout to a table: the column order (listed
    /// columns first), widths, visibility (columns that must stay shown
    /// are left), the order lock (when the table offers one) and the page
    /// size. Ids the table does not have are ignored; what is not stored
    /// is left as it is.
    pub fn apply<T: 'static>(&self, state: &mut DataTableState<T>) {
        let ids = state.column_ids();
        let known: Vec<&str> = ids.iter().map(|s| &**s).collect();
        let order =
            sanitize_column_order(&serde_json::json!(self.column_order), &known, Vec::new());
        if !order.is_empty() {
            state.set_column_order(&order);
        }
        for (id, width) in &self.column_sizing {
            state.set_width_of(id, *width as f32);
        }
        // Show before hiding, so the last visible column is never the
        // one asked to go.
        for (id, shown) in self.column_visibility.iter().filter(|(_, s)| **s) {
            state.set_visible_of(id, *shown);
        }
        for (id, shown) in self.column_visibility.iter().filter(|(_, s)| !**s) {
            state.set_visible_of(id, *shown);
        }
        if state.order_lock.is_some() {
            state.set_order_locked(self.column_order_locked);
        }
        if let Some(size) = self.page_size {
            state.set_page_size(size);
        }
    }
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

    #[gpui::test]
    fn a_keyed_title_follows_the_language(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let label = ColumnLabel::Key("common.actions.search");
            crate::i18n::set_locale("en", cx);
            let english = label.text(cx);
            crate::i18n::set_locale("de", cx);
            assert_eq!(crate::i18n::active_locale(), "de");
            assert_ne!(label.text(cx), english);
            assert_eq!(ColumnLabel::from("N").text(cx), "N");
            crate::i18n::set_locale("en", cx);
        });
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
    fn visible_ids_follow_order_and_visibility_and_the_stretch_column_is_last() {
        let mut t = table();
        let ids = |t: &DataTableState<Row>| -> Vec<String> {
            t.visible_column_ids()
                .iter()
                .map(|s| s.to_string())
                .collect()
        };
        assert_eq!(ids(&t), ["n", "name", "x"]);
        // No column is marked, so the last shown one without a max stretches.
        assert_eq!(t.stretch_column_id().as_deref(), Some("x"));
        t.set_column_order(&["x", "n"]);
        t.set_visible_of("name", false);
        assert_eq!(ids(&t), ["x", "n"]);
        assert_eq!(t.stretch_column_id().as_deref(), Some("n"));
    }

    #[test]
    fn a_default_width_moves_unresized_columns_only() {
        let mut t = table();
        let version = t.layout_version();
        t.set_default_width_of("n", 120.);
        assert_eq!(
            (t.width_of("n"), t.default_width_of("n")),
            (Some(120.), Some(120.))
        );
        // Changing a default is not a layout change.
        assert_eq!(t.layout_version(), version);
        t.set_width_of("name", 140.);
        t.set_default_width_of("name", 200.);
        assert_eq!(t.width_of("name"), Some(140.));
        assert_eq!(t.default_width_of("name"), Some(200.));
        // Reset returns to the defaults.
        t.reset_layout();
        assert_eq!(
            (t.width_of("n"), t.width_of("name")),
            (Some(120.), Some(200.))
        );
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
    fn new_rows_keep_the_open_row_and_the_scroll_position() {
        let mut t = table().same_row(|a, b| a == b);
        t.toggle_expanded(2);
        t.list.scroll_to(gpui::ListOffset {
            item_ix: 2,
            offset_in_item: gpui::px(5.),
        });
        t.set_rows(vec![(4, "d"), (3, "c"), (1, "a"), (2, "b"), (10, "a")]);
        assert!(t.is_expanded(3) && !t.is_expanded(2));
        assert_eq!(t.list.logical_scroll_top().item_ix, 3);
        // Sorting goes back to the top.
        t.cycle_sort(0);
        assert_eq!(t.list.logical_scroll_top().item_ix, 0);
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

    #[test]
    fn layout_changes_bump_the_version() {
        let mut t = table();
        let v = t.layout_version();
        t.set_width(0, 90.);
        t.set_hidden(1, true);
        t.move_column(0, 2);
        t.set_page_size(25);
        assert_eq!(t.layout_version(), v + 4);
        // Setting what is already there changes nothing.
        t.set_width(0, 90.);
        t.set_page_size(25);
        assert_eq!(t.layout_version(), v + 4);
        t.reset_layout();
        assert_eq!(t.layout_version(), v + 5);
    }

    #[test]
    fn the_column_order_can_be_read_and_set_by_id() {
        let mut t = table();
        assert_eq!(t.column_order_ids(), ["n", "name", "x"]);
        t.set_column_order(&["x", "nope", "x", "n"]);
        // Listed first, the rest after in their current order.
        assert_eq!(t.column_order_ids(), ["x", "n", "name"]);
        assert_eq!(t.visible(), [2, 0, 1]);
        t.set_width_of("name", 10.);
        assert_eq!(t.width_of("name"), Some(60.));
        assert_eq!(t.rows_per_page(), 3);
    }

    #[test]
    fn a_stored_layout_round_trips_through_a_table() {
        let mut t = table().order_lock(false);
        t.set_column_order(&["name", "x", "n"]);
        t.set_width(0, 120.);
        t.set_hidden(2, true);
        t.set_order_locked(true);
        t.set_page_size(25);
        let layout = TableLayout::capture(&t);
        assert_eq!(layout.column_order, ["name", "x", "n"]);
        assert_eq!(layout.column_sizing["n"], 120);
        assert!(!layout.column_visibility["x"]);
        let back = TableLayout::parse(&layout.to_json());
        assert_eq!(back, layout);

        let mut fresh = table().order_lock(false);
        back.apply(&mut fresh);
        assert_eq!(fresh.column_order_ids(), ["name", "x", "n"]);
        assert_eq!(fresh.width(0), 120.);
        assert!(fresh.is_hidden(2));
        assert!(fresh.order_locked());
        assert_eq!(fresh.rows_per_page(), 25);
    }

    #[test]
    fn stored_layouts_are_sanitised_like_the_web_does() {
        let raw = r#"{"columnOrder":["x","ghost",5,"x","n"],
            "columnSizing":{"n":"120.7px","name":-4,"x":0,"ghost":9,"y":"abc"},
            "columnVisibility":{"n":false,"name":"no","x":true},
            "columnOrderLocked":"yes","pageSize":"50","other":1}"#;
        let layout = TableLayout::parse(raw);
        let mut t = table();
        layout.apply(&mut t);
        assert_eq!(t.column_order_ids(), ["x", "n", "name"]);
        assert_eq!(t.width(0), 120.);
        assert_eq!(t.width(1), 100., "a non-positive width is ignored");
        assert!(t.is_hidden(0) && !t.is_hidden(1) && !t.is_hidden(2));
        assert!(!layout.column_order_locked);
        assert_eq!(t.rows_per_page(), 50);
        assert_eq!(TableLayout::parse("not json"), TableLayout::default());
        let ids = ["a", "b"];
        assert_eq!(
            sanitize_column_order(&serde_json::json!("x"), &ids, vec!["a".into()]),
            ["a"]
        );
    }

    #[test]
    fn writing_a_layout_keeps_the_other_stored_keys() {
        let layout = TableLayout {
            column_order: vec!["a".into()],
            ..Default::default()
        };
        let out = layout.merged_into(Some(r#"{"sorting":[1],"columnOrder":["z"]}"#), 42);
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["sorting"], serde_json::json!([1]));
        assert_eq!(v["columnOrder"], serde_json::json!(["a"]));
        assert_eq!(v["updatedAt"], 42);
        assert_eq!(table_storage_key("feed"), "vrcx-0:table:feed");
    }

    #[test]
    fn the_select_column_widens_the_table() {
        let t = table();
        t.gutter.set(40.);
        let v = t.view();
        assert_eq!(v.total(), 40. + 230.);
        t.gutter.set(0.);
        assert_eq!(t.view().total(), 230.);
    }
}
