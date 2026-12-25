//! The side panel's virtual lists (`FriendsSidebar`, `GroupsSidebar`,
//! `WorldRoomsSidebar`, `InstanceHistoryList`) on [`VirtualListState`], and
//! their shared row kinds. Gallery: `--page sidebar-list`, the web's
//! `?page=sidebar-list`.
//!
//! Grouping and collapsing are the caller's rows: a [`sidebar_section`]
//! header per group and its members after it while open, rebuilt and given
//! to [`VirtualListState::set_rows`] when a section is toggled (the rows
//! above the viewport keep their place).

use std::rc::Rc;

use crate::scale::px;
use gpui::{
    div, list, prelude::*, relative, AnyElement, App, ClickEvent, Div, ElementId, FocusHandle,
    FontWeight, KeyDownEvent, SharedString, Window,
};

use crate::components::{
    icon, skeleton_box, tab_stop, tab_stop_with, text_sm, text_xs, tracked, Activate, Ring,
};
use crate::data_table::scrollbar;
use crate::panels::{count_badge, CollapsibleSection};
use crate::theme::{radius_md, text, theme};
use crate::virtual_list::VirtualListState;

/// 12-13px text sits 1px higher in the web's line boxes (as in
/// `panels.rs`).
const XS_NUDGE: f32 = -1.;

/// `text` raised by [`XS_NUDGE`].
fn nudged(text: impl Into<SharedString>) -> Div {
    div().relative().top(px(XS_NUDGE)).child(text.into())
}

type RowFn = Rc<dyn Fn(usize, &mut Window, &mut App) -> AnyElement>;

/// A side panel list: rows inside `px-1.5 pt-1 pb-2.5` (instance history:
/// `p-1`), the kit scrollbar, ArrowUp/ArrowDown moving focus to the next
/// row that has something to focus (`handleSidebarRowArrowNavigation`;
/// rows give their control [`VirtualListState::row_focus`]), and an
/// optional pinned group label over the top.
#[derive(IntoElement)]
pub struct SidebarList {
    id: ElementId,
    state: VirtualListState,
    row: RowFn,
    padding: (f32, f32, f32),
    pinned: Option<SharedString>,
}

impl SidebarList {
    pub fn new(
        id: impl Into<ElementId>,
        state: &VirtualListState,
        row: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            row: Rc::new(row),
            padding: (4., 6., 10.),
            pinned: None,
        }
    }

    /// Padding around the rows, scrolled with them: top, sides, bottom.
    pub fn padding(mut self, top: f32, x: f32, bottom: f32) -> Self {
        self.padding = (top, x, bottom);
        self
    }

    /// The group label pinned over the top while scrolled into a group
    /// (instance history's grouped view): `bg-background/95 px-3 pt-2 pb-1
    /// text-[11px] font-semibold uppercase text-muted-foreground`. Take it
    /// from the row at [`VirtualListState::first_visible_index`].
    pub fn pinned_label(mut self, label: Option<SharedString>) -> Self {
        self.pinned = label.filter(|l| !l.is_empty());
        self
    }
}

impl RenderOnce for SidebarList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let state = self.state.clone();
        let count = state.len();
        let (top, x, bottom) = self.padding;
        let row = self.row.clone();
        let rows = list(state.list.clone(), move |ix, window, cx| {
            if ix >= count {
                // The list's footer item carries the bottom padding.
                return div().h(px(bottom)).into_any_element();
            }
            div()
                .w_full()
                .px(px(x))
                .when(ix == 0, |el| el.pt(px(top)))
                .child(row(ix, window, cx))
                .into_any_element()
        })
        .size_full();

        let pinned = self.pinned.map(|label| {
            uppercase_label(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .px(px(12.))
                    .pt(px(8.))
                    .pb(px(4.))
                    .bg(p.alpha("background", 95.))
                    .text_color(p.get("muted-foreground")),
                label,
            )
        });

        let nav_state = state.clone();
        div()
            .id(self.id.clone())
            .relative()
            .size_full()
            .min_h(px(0.))
            .overflow_hidden()
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let m = &event.keystroke.modifiers;
                let down = match event.keystroke.key.as_str() {
                    "down" => true,
                    "up" => false,
                    _ => return,
                };
                if m.alt || m.control || m.platform || m.shift || m.function {
                    return;
                }
                // The row holding focus, then the next row (in list order)
                // that has a focus handle.
                let keys = nav_state.keys.borrow();
                let focus = nav_state.focus.borrow();
                let Some(current) = keys
                    .iter()
                    .position(|k| focus.get(k).is_some_and(|h| h.contains_focused(window, cx)))
                else {
                    return;
                };
                let next = if down {
                    (current + 1..keys.len()).find(|&i| focus.contains_key(&keys[i]))
                } else {
                    (0..current).rev().find(|&i| focus.contains_key(&keys[i]))
                };
                if let Some(ix) = next {
                    nav_state.list.scroll_to_reveal_item(ix);
                    focus[&keys[ix]].focus(window, cx);
                    cx.stop_propagation();
                    window.refresh();
                }
            })
            .child(rows)
            .child(state.size_hints())
            .child(crate::smooth_scroll::smooth_wheel(
                (self.id.clone(), "smooth"),
                crate::smooth_scroll::ScrollTarget::List(state.list.clone()),
                window,
                cx,
            ))
            .child(div().absolute().inset_0().child(scrollbar(
                &state.list,
                (self.id.clone(), "bar").into(),
                &p,
            )))
            .children(pinned)
    }
}

/// `text-[11px] font-semibold tracking-wide uppercase` (`tracking-wide`:
/// 0.025em, 0.275px after each letter).
fn uppercase_label(el: Div, label: SharedString) -> Div {
    el.text_size(px(11.))
        .line_height(px(16.5))
        .font_weight(FontWeight::SEMIBOLD)
        .child(tracked(&label.to_uppercase(), 0.275))
}

/// `ListSectionHeader` as a row: the collapsible section header (title,
/// count badge, chevron), `pt-2` above all but the first row. Friends'
/// sections pass a count; the groups sidebar's group headers put it in the
/// title (`"{name} - {count}"`) and pass `None`.
pub fn sidebar_section(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    count: Option<usize>,
    open: bool,
    first: bool,
    focus: Option<FocusHandle>,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let mut section = CollapsibleSection::new(id, title, open).on_toggle(on_toggle);
    if let Some(focus) = focus {
        section = section.focus_handle(focus);
    }
    if let Some(count) = count {
        section = section.count(count);
    }
    div().when(!first, |el| el.pt(px(8.))).child(section)
}

/// The groups sidebar's header for a group with no rooms open: a full-width
/// `ghost sm` button, `"{name} - 0"` left-aligned, opening the group.
#[derive(IntoElement)]
pub struct SidebarLinkRow {
    id: ElementId,
    label: SharedString,
    on_click: Option<Activate>,
    focus: Option<FocusHandle>,
}

impl SidebarLinkRow {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            on_click: None,
            focus: None,
        }
    }

    /// Its focus handle, when a virtual list keeps it
    /// ([`VirtualListState::row_focus`]).
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    pub fn on_click(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for SidebarLinkRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let hover = p.get("state-hover-surface");
        let mut el = div()
            .id(self.id.clone())
            .flex()
            .items_center()
            .w_full()
            .h(px(28.))
            .px(px(10.))
            .rounded(radius_md())
            .border_1()
            .border_color(gpui::transparent_black())
            .text_size(px(12.8))
            .line_height(px(text::XS_LINE))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.get("foreground"))
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .text_ellipsis()
                    .relative()
                    .top(px(XS_NUDGE))
                    .child(self.label),
            );
        if let Some(click) = self.on_click.clone() {
            el = el.on_click(move |_: &ClickEvent, window, cx| click(window, cx));
        }
        match self.focus {
            Some(focus) => tab_stop_with(
                el,
                focus,
                Ring::standard(&p),
                radius_md(),
                self.on_click,
                window,
            ),
            None => tab_stop(
                el,
                &self.id,
                Ring::standard(&p),
                radius_md(),
                self.on_click,
                window,
                cx,
            ),
        }
    }
}

/// `SidebarMessageRow`: `rounded-md border border-dashed p-3 text-xs
/// text-muted-foreground` (loading failed, nothing found, empty).
pub fn sidebar_message(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let p = theme(cx).palette();
    text_xs(
        div()
            .w_full()
            .p(px(12.))
            .rounded(radius_md())
            .border_1()
            .border_dashed()
            .border_color(p.get("border"))
            .text_color(p.get("muted-foreground")),
    )
    .child(nudged(text))
}

/// The placeholder rows while a list loads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkeletonShape {
    /// Friends: a round avatar, `size-10` (compact `size-8`, `py-1`), a
    /// `w-3/5` title.
    Person { compact: bool },
    /// Groups and world rooms: a `size-10 rounded-[10px]` image, a `w-2/3`
    /// title.
    Entity,
}

/// `SidebarSkeletonRow`: `flex items-center gap-2 rounded-md px-1.5
/// py-1.5`, the avatar, then `h-3.5` and `mt-2 h-3 w-4/5` bars.
pub fn sidebar_skeleton(
    id: impl Into<ElementId>,
    shape: SkeletonShape,
    cx: &App,
) -> impl IntoElement {
    let id: ElementId = id.into();
    let (avatar, py, title) = match shape {
        SkeletonShape::Person { compact } => {
            let size = if compact { 32. } else { 40. };
            (
                div().size(px(size)).rounded_full(),
                if compact { 4. } else { 6. },
                0.6,
            )
        }
        SkeletonShape::Entity => (div().size(px(40.)).rounded(px(10.)), 6., 2. / 3.),
    };
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(6.))
        .py(px(py))
        .rounded(radius_md())
        .child(skeleton_box((id.clone(), "avatar"), avatar.flex_none(), cx))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .child(skeleton_box(
                    (id.clone(), "title"),
                    div().h(px(14.)).w(relative(title)).rounded(radius_md()),
                    cx,
                ))
                .child(skeleton_box(
                    (id, "line"),
                    div()
                        .mt(px(8.))
                        .h(px(12.))
                        .w(relative(0.8))
                        .rounded(radius_md()),
                    cx,
                )),
        )
}

/// The `footer` row at the end of every side panel list: `h-4`.
pub fn sidebar_spacer() -> impl IntoElement {
    div().h(px(16.))
}

/// `FavoriteGroupHeaderRow`: `"{label} - {count}"`, `px-1.5 py-1 text-xs
/// text-muted-foreground`.
pub fn favorite_group_label(label: &str, count: usize, cx: &App) -> impl IntoElement {
    let p = theme(cx).palette();
    text_xs(
        div()
            .w_full()
            .px(px(6.))
            .py(px(4.))
            .text_color(p.get("muted-foreground")),
    )
    .child(nudged(format!("{label} - {count}")))
}

/// The groups sidebar's section title (Saved, Joined): a 34px row, the text
/// at its foot, `px-2 pb-1 text-xs font-semibold uppercase
/// text-muted-foreground`.
pub fn sidebar_section_label(title: &str, cx: &App) -> impl IntoElement {
    let p = theme(cx).palette();
    text_xs(
        div()
            .flex()
            .items_end()
            .h(px(34.))
            .px(px(8.))
            .pb(px(4.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.get("muted-foreground")),
    )
    .child(nudged(title.to_uppercase()))
}

/// The groups sidebar's saved collection: a 30px row, `px-2 text-sm
/// font-medium`, the name truncated and the count `text-xs muted` at the
/// end.
pub fn sidebar_collection_row(
    name: impl Into<SharedString>,
    count: usize,
    cx: &App,
) -> impl IntoElement {
    let p = theme(cx).palette();
    text_sm(
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(30.))
            .px(px(8.))
            .font_weight(FontWeight::MEDIUM),
    )
    .child(div().min_w(px(0.)).truncate().child(name.into()))
    .child(
        text_xs(div())
            .flex_none()
            .font_weight(FontWeight::NORMAL)
            .text_color(p.get("muted-foreground"))
            .child(nudged(count.to_string())),
    )
}

/// Instance history's date group header: `px-2 pt-2 pb-1 text-[11px]
/// font-semibold uppercase text-muted-foreground`.
pub fn history_group_label(label: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let p = theme(cx).palette();
    uppercase_label(
        div()
            .px(px(8.))
            .pt(px(8.))
            .pb(px(4.))
            .text_color(p.get("muted-foreground")),
        label.into(),
    )
}

/// `InstanceHeaderRow`: `mb-1 flex items-center px-1.5 text-xs
/// text-muted-foreground`, the location (the caller's location link), a
/// 12px `MapPin` when it is the user's own instance, and the count badge.
pub fn instance_header(
    location: impl IntoElement,
    count: usize,
    current: bool,
    cx: &App,
) -> impl IntoElement {
    let p = theme(cx).palette();
    let muted = p.get("muted-foreground");
    text_xs(
        div()
            .flex()
            .items_center()
            .min_w(px(0.))
            .mb(px(4.))
            .px(px(6.))
            .text_color(muted),
    )
    .child(
        div()
            .flex_1()
            .min_w(px(0.))
            .truncate()
            .relative()
            .top(px(XS_NUDGE))
            .child(location),
    )
    .when(current, |el| {
        el.child(
            div()
                .flex_none()
                .ml(px(4.))
                .child(icon("map-pin", 12., muted)),
        )
    })
    .child(count_badge(count, p).ml(px(6.)))
}
