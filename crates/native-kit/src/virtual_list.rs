//! `VirtualHistoryList` (the feed, friend log and moderation lists) on GPUI's
//! [`ListState`]: keyed rows of measured heights, only the visible ones
//! drawn. Gallery: `--page virtual-list`, the web's `?page=virtual-list`.
//!
//! [`VirtualListState::set_rows`] takes the rows' keys after each change and
//! keeps the row at the top of the viewport where it is
//! (`useVirtualSidebarRows`' `preserveScrollAnchor`), unless the list is
//! within one row of the top, where new rows push in from above. A new
//! `reset_key` (another filter, another user) starts again at the top.

use std::cell::{Cell, Ref, RefCell};
use std::rc::Rc;

use crate::scale::px;
use gpui::{
    canvas, div, list, prelude::*, AnyElement, App, ElementId, Entity, FocusHandle, FontWeight,
    Hsla, ListAlignment, ListOffset, ListState, Pixels, SharedString, Window,
};

use crate::components::{icon, text_sm, text_xs};
use crate::data_table::{scrollbar, DataTableState};
use crate::layout::ScrollArea;
use crate::overlay::ring_shadow_md;
use crate::theme::{theme, Palette};

/// `IntersectionObserver`'s `rootMargin: '320px'` on the footer: older rows
/// load once the end is this close.
const LOAD_OLDER_MARGIN: f32 = 320.;

/// The list's rows and scroll position. Cheap to clone (shared).
#[derive(Clone)]
pub struct VirtualListState {
    pub(crate) list: ListState,
    pub(crate) keys: Rc<RefCell<Vec<SharedString>>>,
    reset_key: Rc<RefCell<SharedString>>,
    estimated: f32,
    /// The row count older rows were last asked for at, so each length asks
    /// once (the observer fires once per new sentinel position).
    requested_at: Rc<Cell<Option<usize>>>,
    /// The list width the undrawn rows last got their estimated height at
    /// ([`Self::size_hints`]).
    hinted_width: Rc<Cell<Pixels>>,
    /// Rows' focus handles by key ([`Self::row_focus`]).
    pub(crate) focus: Rc<RefCell<std::collections::HashMap<SharedString, FocusHandle>>>,
}

impl VirtualListState {
    /// `estimatedRowHeight`: 40 (32 in the compact density).
    pub fn new(estimated_row_height: f32) -> Self {
        Self {
            list: ListState::new(0, ListAlignment::Top, px(estimated_row_height * 8.)),
            keys: Default::default(),
            reset_key: Default::default(),
            estimated: estimated_row_height,
            requested_at: Default::default(),
            hinted_width: Default::default(),
            focus: Default::default(),
        }
    }

    /// Counts every undrawn row as the estimated height, so the scrollbar
    /// spans the whole list (GPUI counts them as 0).
    fn hint_heights(&self) {
        self.list
            .clone()
            .with_uniform_item_height(px(self.estimated));
    }

    /// An invisible element, to be laid after the list: GPUI forgets every
    /// height when the list's width changes, so they are estimated again.
    pub(crate) fn size_hints(&self) -> impl IntoElement {
        let state = self.clone();
        canvas(
            move |_, window, _| {
                let width = state.list.viewport_bounds().size.width;
                if width > gpui::px(0.) && state.hinted_width.replace(width) != width {
                    state.hint_heights();
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0()
    }

    pub fn keys(&self) -> Ref<'_, Vec<SharedString>> {
        self.keys.borrow()
    }

    pub fn len(&self) -> usize {
        self.keys.borrow().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// CSS pixels scrolled from the top (unscaled by the page zoom).
    pub fn scroll_top(&self) -> f32 {
        -crate::scale::css(self.list.scroll_px_offset_for_scrollbar().y)
    }

    /// Replaces the rows. Rows are matched by key: the unchanged runs at
    /// both ends stay measured, and the top visible row keeps its place.
    pub fn set_rows(&self, keys: Vec<SharedString>, reset_key: impl Into<SharedString>) {
        let reset_key = reset_key.into();
        let reset = *self.reset_key.borrow() != reset_key;
        let old = std::mem::replace(&mut *self.keys.borrow_mut(), keys);
        let keys = self.keys.borrow();
        {
            let live: std::collections::HashSet<&SharedString> = keys.iter().collect();
            self.focus.borrow_mut().retain(|k, _| live.contains(k));
        }
        // The footer is one more item, after the rows.
        let (old_items, new_items) = (old.len() + 1, keys.len() + 1);
        if reset {
            *self.reset_key.borrow_mut() = reset_key;
            self.requested_at.set(None);
            self.list.reset(new_items);
            self.hint_heights();
            self.list.scroll_to(ListOffset::default());
            return;
        }
        if old.len() != keys.len() {
            self.requested_at.set(None);
        }
        let top = self.list.logical_scroll_top();
        let scrolled = self.scroll_top();
        let anchor = old.get(top.item_ix).cloned();

        let prefix = old
            .iter()
            .zip(keys.iter())
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = old[prefix..]
            .iter()
            .rev()
            .zip(keys[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        // Rows `prefix..len - suffix` changed; the footer is never spliced.
        let added = new_items - 1 - suffix - prefix;
        self.list.splice(prefix..old_items - 1 - suffix, added);
        if added > 0 {
            self.hint_heights();
        }

        if scrolled <= self.estimated {
            // `anchorThreshold`: near the top, stay at the same offset.
            self.list.scroll_to(ListOffset {
                item_ix: 0,
                offset_in_item: px(scrolled.max(0.)),
            });
        } else if let Some(ix) = anchor.and_then(|key| keys.iter().position(|k| *k == key)) {
            self.list.scroll_to(ListOffset {
                item_ix: ix,
                offset_in_item: top.offset_in_item,
            });
        }
    }

    /// The focus handle for the row `key`'s focusable control (give it to
    /// the row's header or button), kept while the row is in the list. The
    /// side panel's arrow keys step between rows that have one.
    pub fn row_focus(&self, key: &str, cx: &mut App) -> FocusHandle {
        self.focus
            .borrow_mut()
            .entry(SharedString::from(key.to_string()))
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    /// `scrollToStart`.
    pub fn scroll_to_start(&self) {
        self.list.scroll_to(ListOffset::default());
    }

    /// `scrollKeyToView(key, topInset)`: scrolls the least that shows the
    /// row, keeping it `top_inset` below the top (under a pinned label).
    /// Before the list is first laid out, the row goes to the top.
    pub fn scroll_key_to_view(&self, key: &str, top_inset: f32) {
        let Some(ix) = self.keys.borrow().iter().position(|k| k == key) else {
            return;
        };
        let laid_out = self.list.viewport_bounds().size.height > px(0.);
        let above = self.list.item_is_above_viewport(ix).unwrap_or(true);
        let shown_under_inset = self
            .list
            .bounds_for_item(ix)
            .is_some_and(|b| b.top() >= self.list.viewport_bounds().top() + px(top_inset));
        if laid_out && !above && shown_under_inset {
            // Below the inset: reveal it at the bottom if it is cut off.
            self.list.scroll_to_reveal_item(ix);
            return;
        }
        self.list.scroll_to(ListOffset {
            item_ix: ix,
            offset_in_item: px(0.),
        });
        self.list.scroll_by(px(-top_inset));
    }

    /// The index of the first row at least partly in view
    /// (`firstVisibleIndex`, for a pinned group label).
    pub fn first_visible_index(&self) -> usize {
        let top = self.list.logical_scroll_top().item_ix;
        top.min(self.len().saturating_sub(1))
    }
}

type RowFn = Rc<dyn Fn(usize, &mut Window, &mut App) -> AnyElement>;
type Handler = Rc<dyn Fn(&mut Window, &mut App)>;
/// A row's tint (a row class name's background), by row index.
type RowTint = Rc<dyn Fn(usize, &Palette) -> Option<Hsla>>;

struct Latest {
    label: SharedString,
    new_count: usize,
    unloaded: bool,
    on_reload: Option<Handler>,
}

/// `VirtualHistoryList`: a header strip, the rows (striped, hovered, a
/// divider under each), a footer after them that loads older rows as it
/// nears the viewport, an empty state, and the floating "Latest" pill.
#[derive(IntoElement)]
pub struct VirtualList {
    id: ElementId,
    state: VirtualListState,
    row: RowFn,
    header: Option<(f32, AnyElement)>,
    footer: Option<AnyElement>,
    empty: Option<AnyElement>,
    striped: bool,
    tint: Option<RowTint>,
    surface: &'static str,
    min_width: Option<f32>,
    has_more: bool,
    loading_older: bool,
    on_load_older: Option<Handler>,
    latest: Option<Latest>,
}

impl VirtualList {
    /// `row(index)` draws the row at `index` of the state's keys, one pixel
    /// shorter than the row height (the divider takes the last): build it
    /// on [`row_content`].
    pub fn new(
        id: impl Into<ElementId>,
        state: &VirtualListState,
        row: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            row: Rc::new(row),
            header: None,
            footer: None,
            empty: None,
            striped: false,
            tint: None,
            surface: "vrcx-0-main-content-surface",
            min_width: None,
            has_more: false,
            loading_older: false,
            on_load_older: None,
            latest: None,
        }
    }

    /// The column header, `height` tall (`--vrcx-0-table-header-height`,
    /// 32px or 28px compact); the pill floats 8px below it.
    pub fn header(mut self, height: f32, header: impl IntoElement) -> Self {
        self.header = Some((height, header.into_any_element()));
        self
    }

    /// After the rows: the row count, "Load more", a spinner.
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    /// Instead of the rows when there are none (and no more to load).
    pub fn empty(mut self, empty: impl IntoElement) -> Self {
        self.empty = Some(empty.into_any_element());
        self
    }

    /// The striped-tables preference (`is-striped-table`).
    pub fn striped(mut self, striped: bool) -> Self {
        self.striped = striped;
        self
    }

    /// `rowClassName`: a background tint per row (the feed's new rows, the
    /// friend and favorite highlights). It shows over the stripes; hover
    /// still takes over.
    pub fn row_tint(mut self, f: impl Fn(usize, &Palette) -> Option<Hsla> + 'static) -> Self {
        self.tint = Some(Rc::new(f));
        self
    }

    /// The list's and header's surface (`.vrcx-0-data-table`): the main
    /// content's by default; `popover` in dialogs, `entity-dialog-ground`
    /// in entity dialogs.
    pub fn surface(mut self, palette_name: &'static str) -> Self {
        self.surface = palette_name;
        self
    }

    /// `minWidth`: the columns' total width. When the list is narrower, the
    /// header and rows scroll sideways together; the vertical bar stays on
    /// the right edge.
    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = Some(width);
        self
    }

    /// Calls `load` once per row count while the footer is within 320px of
    /// the viewport, `has_more` and not `loading`.
    pub fn load_older(
        mut self,
        has_more: bool,
        loading: bool,
        load: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.has_more = has_more;
        self.loading_older = loading;
        self.on_load_older = Some(Rc::new(load));
        self
    }

    /// The pill: "`{count}` new" when `new_count` > 0, else `label`; shown
    /// when newer rows wait unloaded (`unloaded`; the click calls
    /// [`Self::on_reload_latest`]) or when scrolled more than a row down
    /// (the click scrolls to the top).
    pub fn latest(
        mut self,
        label: impl Into<SharedString>,
        new_count: usize,
        unloaded: bool,
    ) -> Self {
        self.latest = Some(Latest {
            label: label.into(),
            new_count,
            unloaded,
            on_reload: None,
        });
        self
    }

    /// `onReloadLatest`: loads the newer rows the pill announces.
    pub fn on_reload_latest(mut self, reload: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        if let Some(latest) = &mut self.latest {
            latest.on_reload = Some(Rc::new(reload));
        }
        self
    }
}

impl RenderOnce for VirtualList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let state = self.state.clone();
        let count = state.len();
        let header_h = self.header.as_ref().map_or(0., |(h, _)| *h);

        // Older rows: the footer nearing the viewport.
        if self.has_more && !self.loading_older {
            let bounds = state.list.viewport_bounds();
            let near_end = count == 0
                || (bounds.size.height > px(0.)
                    && crate::scale::css(state.list.max_offset_for_scrollbar().y)
                        - state.scroll_top()
                        <= LOAD_OLDER_MARGIN);
            if near_end && state.requested_at.get() != Some(count) {
                state.requested_at.set(Some(count));
                if let Some(load) = self.on_load_older.clone() {
                    window.defer(cx, move |window, cx| load(window, cx));
                }
            }
        }

        let has_rows = count > 0 || self.has_more;
        let body = if has_rows {
            let row = self.row.clone();
            let footer = Rc::new(Cell::new(self.footer));
            let striped = self.striped;
            let tint = self.tint.clone();
            let pal = p.clone();
            let rows = list(state.list.clone(), move |ix, window, cx| {
                if ix >= count {
                    return list_footer(footer.take(), &pal);
                }
                let content = row(ix, window, cx);
                list_row(
                    ix,
                    striped,
                    tint.as_ref().and_then(|f| f(ix, &pal)),
                    content,
                    &pal,
                )
            })
            .size_full();
            rows.into_any_element()
        } else {
            // `flex h-full min-h-24 items-center justify-center px-4
            // text-center text-sm text-muted-foreground`.
            text_sm(
                div()
                    .flex()
                    .size_full()
                    .min_h(px(96.))
                    .items_center()
                    .justify_center()
                    .px(px(16.))
                    .text_center()
                    .text_color(p.get("muted-foreground")),
            )
            .children(self.empty)
            .into_any_element()
        };

        let pill = self.latest.and_then(|latest| {
            let scrolled = state.scroll_top() > state.estimated;
            (latest.unloaded || scrolled).then(|| {
                let label = if latest.new_count > 0 {
                    crate::i18n::t_count(
                        "table.label.new_items_count",
                        latest.new_count as i64,
                        &[],
                        cx,
                    )
                } else {
                    latest.label.clone()
                };
                let reload = latest.on_reload.filter(|_| latest.unloaded);
                let state = state.clone();
                let on_click = move |window: &mut Window, cx: &mut App| match &reload {
                    Some(reload) => reload(window, cx),
                    None => {
                        state.scroll_to_start();
                        window.refresh();
                    }
                };
                div()
                    .absolute()
                    .top(px(header_h + 8.))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(latest_pill(
                        (self.id.clone(), "latest"),
                        label,
                        on_click,
                        &p,
                    ))
            })
        });

        let header = self.header.map(|(h, header)| {
            // `shrink-0 overflow-hidden border-b
            // bg-[var(--vrcx-0-table-header-surface)]`, the surface in
            // `.vrcx-0-data-table`.
            div()
                .flex_none()
                .overflow_hidden()
                .h(px(h + 1.))
                .border_b_1()
                .border_color(p.get("border"))
                .bg(p.get(self.surface))
                .child(header)
        });
        let content = div()
            .flex()
            .flex_col()
            .size_full()
            .children(header)
            .child(div().flex_1().min_h(px(0.)).child(body));
        let content = match self.min_width {
            Some(width) => ScrollArea::new((self.id.clone(), "x"))
                .horizontal()
                .size_full()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .w(px(width))
                        .min_w_full()
                        .h_full()
                        .child(content),
                )
                .into_any_element(),
            None => content.into_any_element(),
        };
        let bar = has_rows.then(|| {
            div()
                .absolute()
                .top(px(if header_h > 0. { header_h + 1. } else { 0. }))
                .left_0()
                .right_0()
                .bottom_0()
                .child(scrollbar(&state.list, (self.id.clone(), "bar").into(), &p))
        });

        let smooth = has_rows.then(|| {
            crate::smooth_scroll::smooth_wheel(
                (self.id.clone(), "smooth"),
                crate::smooth_scroll::ScrollTarget::List(state.list.clone()),
                window,
                cx,
            )
        });
        div()
            .id(self.id.clone())
            .relative()
            .size_full()
            .min_h(px(0.))
            .overflow_hidden()
            .bg(p.get(self.surface))
            .child(content)
            .child(state.size_hints())
            .children(smooth)
            .children(bar)
            .children(pill)
    }
}

/// The box for a row's cells: `grid h-[var(--vrcx-0-table-row-height)]
/// items-center text-sm` above the divider (`row_height` 40, or 32 in the
/// compact density). The web centres a 20px line in the 39px (31px) left
/// by the divider, half a pixel that Chrome rounds down the page, so the
/// cells sit one pixel lower than an even split.
pub fn row_content(row_height: f32) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .w_full()
        .h(px(row_height - 1.))
        .pt(px(1.))
        .text_size(px(crate::theme::text::SM))
        .line_height(px(crate::theme::text::SM_LINE))
}

/// A row: `border-b border-[var(--vrcx-0-table-divider)]
/// hover:bg-[var(--vrcx-0-table-row-hover-surface)]`, odd indexes on the
/// striped surface. Like the web's `h-10 border-b` (39px and a line), the
/// row's content is one pixel shorter than the row: draw it 39px tall for
/// the 40px rows (31px for compact).
fn list_row(
    ix: usize,
    striped: bool,
    tint: Option<Hsla>,
    content: AnyElement,
    p: &Palette,
) -> AnyElement {
    let divider = p.get(if striped {
        "vrcx-0-table-striped-divider"
    } else {
        "vrcx-0-table-divider"
    });
    let hover = p.get("vrcx-0-table-row-hover-surface");
    div()
        .id(ix)
        .w_full()
        .border_b_1()
        .border_color(divider)
        .when(striped && ix % 2 == 1, |el| {
            el.bg(p.get("vrcx-0-table-row-striped-surface"))
        })
        .when_some(tint, |el, tint| el.bg(tint))
        .hover(move |s| s.bg(hover))
        .child(content)
        .into_any_element()
}

/// `flex min-h-10 items-center justify-center px-3 py-2 text-sm
/// text-muted-foreground`.
fn list_footer(footer: Option<AnyElement>, p: &Palette) -> AnyElement {
    text_sm(
        div()
            .flex()
            .w_full()
            .min_h(px(40.))
            .items_center()
            .justify_center()
            .px(px(12.))
            .py(px(8.))
            .text_color(p.get("muted-foreground")),
    )
    .children(footer)
    .into_any_element()
}

/// `VirtualListColumnHeader`: the header strip of a live list whose
/// columns are a [`DataTableState`]'s (the feed and friend log): each
/// visible column's label with its grip (drag to reorder), resize line
/// (drag, or ←/→) and column menu (sort, move, hide, lock, reset). The rows
/// read the same state's widths, order and visibility, and persist it with
/// [`crate::data_table::TableLayout`] (`DataTableState::layout_version`).
/// Pass it to [`VirtualList::header`] with the density's header height
/// (32px, 28px compact); the stretch column takes the width left over.
#[derive(IntoElement)]
pub struct ColumnHeader<T: 'static> {
    id: ElementId,
    state: Entity<DataTableState<T>>,
}

impl<T: 'static> ColumnHeader<T> {
    pub fn new(id: impl Into<ElementId>, state: &Entity<DataTableState<T>>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
        }
    }
}

impl<T: 'static> RenderOnce for ColumnHeader<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        crate::data_table::live_header(&self.id, &self.state, window, cx)
    }
}

/// The pill: a `secondary sm` button with `bg-popover/95 h-7 rounded-full
/// border px-3 text-xs shadow-md` and an `ArrowUpToLine` (14px, 6px in).
pub(crate) fn latest_pill(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    p: &Palette,
) -> impl IntoElement {
    let fg = p.get("secondary-foreground");
    let hover = p.get("secondary-hover");
    text_xs(
        div()
            .id(id.into())
            .flex()
            .items_center()
            .gap(px(4.))
            .h(px(28.))
            .pl(px(6.))
            .pr(px(12.))
            .rounded_full()
            .border_1()
            .border_color(p.get("border"))
            .bg(p.alpha("popover", 95.))
            .shadow(ring_shadow_md(p, true).into_iter().take(2).collect())
            .text_color(fg)
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(move |_, window, cx| on_click(window, cx)),
    )
    .child(icon("arrow-up-to-line", 14., fg))
    .child(label.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(range: std::ops::Range<usize>) -> Vec<SharedString> {
        range.map(|i| SharedString::from(format!("k{i}"))).collect()
    }

    fn top(state: &VirtualListState) -> (usize, f32) {
        let top = state.list.logical_scroll_top();
        (top.item_ix, f32::from(top.offset_in_item))
    }

    #[test]
    fn newer_rows_keep_the_scrolled_row_in_place() {
        let state = VirtualListState::new(40.);
        state.set_rows(keys(10..60), "all");
        assert_eq!(state.list.item_count(), 51, "rows and the footer");
        state.list.scroll_to(ListOffset {
            item_ix: 20,
            offset_in_item: px(100.),
        });
        // Five newer rows arrive at the top: k30 is still the top row.
        state.set_rows(keys(5..60), "all");
        assert_eq!(state.list.item_count(), 56);
        assert_eq!(top(&state), (25, 100.));
        // Older rows appended at the end change nothing above.
        state.set_rows(keys(5..80), "all");
        assert_eq!(top(&state), (25, 100.));
    }

    #[test]
    fn near_the_top_newer_rows_push_in_and_reset_starts_over() {
        let state = VirtualListState::new(40.);
        state.set_rows(keys(10..60), "all");
        state.list.scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: px(12.),
        });
        state.set_rows(keys(0..60), "all");
        assert_eq!(top(&state), (0, 12.));

        state.list.scroll_to(ListOffset {
            item_ix: 30,
            offset_in_item: px(100.),
        });
        state.set_rows(keys(0..60), "friends-only");
        assert_eq!(top(&state), (0, 0.));
    }

    #[test]
    fn removed_anchor_falls_back_to_the_splice() {
        let state = VirtualListState::new(40.);
        state.set_rows(keys(0..50), "all");
        state.list.scroll_to(ListOffset {
            item_ix: 10,
            offset_in_item: px(100.),
        });
        let mut next = keys(0..50);
        next.remove(10);
        state.set_rows(next, "all");
        assert_eq!(state.list.item_count(), 50);
        assert_eq!(top(&state).0, 10);
    }

    #[test]
    fn first_visible_index_follows_the_scroll() {
        let state = VirtualListState::new(40.);
        assert_eq!(state.first_visible_index(), 0);
        state.set_rows(keys(0..30), "all");
        state.list.scroll_to(ListOffset {
            item_ix: 12,
            offset_in_item: px(5.),
        });
        assert_eq!(state.first_visible_index(), 12);
        // Never the footer item.
        state.list.scroll_to(ListOffset {
            item_ix: 30,
            offset_in_item: px(0.),
        });
        assert_eq!(state.first_visible_index(), 29);
    }
}
