//! Layout and display pieces: `scroll-area.tsx`, `empty.tsx`, `table.tsx`.

use std::rc::Rc;
use std::sync::Arc;

use crate::scale::px;
use gpui::{
    div, prelude::*, AnyElement, App, ElementId, FontWeight, ScrollHandle, SharedString,
    StyleRefinement, TextRun, Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};

use crate::components::icon;
use crate::theme::{radius_lg, radius_xl, text, text_features, theme};

// ------------------------------------------------------------ Scroll area

/// `scroll-area.tsx`: a scrolling viewport with Base UI's always-visible
/// `w-2.5` bar (`p-px border-l border-transparent`, `bg-border` thumb). Size
/// and border it like a div: `ScrollArea::new("id").h(px(160.)).border_1()`.
#[derive(IntoElement)]
pub struct ScrollArea {
    id: ElementId,
    axis: ScrollbarAxis,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl ScrollArea {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            axis: ScrollbarAxis::Vertical,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
    /// Scroll sideways instead (`<ScrollBar orientation="horizontal" />`):
    /// the content keeps its own width.
    pub fn horizontal(mut self) -> Self {
        self.axis = ScrollbarAxis::Horizontal;
        self
    }
    /// Scroll both ways.
    pub fn both(mut self) -> Self {
        self.axis = ScrollbarAxis::Both;
        self
    }
}

impl Styled for ScrollArea {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for ScrollArea {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ScrollArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = Arc::new(self.id.clone());
        let handle = window
            .use_keyed_state(
                ElementId::NamedChild(id.clone(), "scroll".into()),
                cx,
                |_, _| ScrollHandle::new(),
            )
            .read(cx)
            .clone();
        let thumb = theme(cx).palette().get("border");
        // With only a max height the viewport has no height to fill, so it
        // takes the cap itself (and shrinks inside the root's border).
        let max_height = self.style.max_size.height;
        let mut root = div()
            .id(self.id)
            .relative()
            .border_color(thumb)
            .when(max_height.is_some(), |el| el.flex().flex_col());
        root.style().refine(&self.style);
        root.child(
            div()
                .id(ElementId::NamedChild(id.clone(), "viewport".into()))
                .size_full()
                .when_some(max_height, |el, h| el.min_h_0().max_h(h))
                .map(|el| match self.axis {
                    ScrollbarAxis::Vertical => el.overflow_y_scroll(),
                    // A flex row lets the content take its own width.
                    ScrollbarAxis::Horizontal => el.flex().overflow_x_scroll(),
                    ScrollbarAxis::Both => el.flex().overflow_scroll(),
                })
                .track_scroll(&handle)
                .children(self.children),
        )
        .when(!matches!(self.axis, ScrollbarAxis::Horizontal), |el| {
            el.child(crate::smooth_scroll::smooth_wheel(
                ElementId::NamedChild(id.clone(), "smooth".into()),
                crate::smooth_scroll::ScrollTarget::Handle(handle.clone()),
                window,
                cx,
            ))
        })
        .child(
            div().absolute().inset_0().child(
                Scrollbar::new(&handle)
                    .axis(self.axis)
                    .id(ElementId::NamedChild(id, "bar".into()))
                    .mode(ScrollbarMode::Always)
                    .viewport_from_layout()
                    .styles(|s| {
                        // Thumb 1px in from the right and the ends; the bar
                        // is 10px wide and does not grow on hover.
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
        )
    }
}

// ------------------------------------------------------------ Empty

/// `EmptyState`'s `variant` (`PageScaffold.tsx`): the minimum height and
/// padding around the centred block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EmptyVariant {
    /// Plain `<Empty>`: `p-6`, no minimum height.
    #[default]
    Bare,
    /// `min-h-72`.
    Page,
    /// `min-h-48 px-4`.
    Panel,
    /// `min-h-24 px-3`.
    Table,
    /// `min-h-0 py-4`.
    Inline,
}

/// `empty.tsx`: a centred icon (`EmptyMedia variant="icon"`), title and
/// description in a `rounded-xl p-6` block, then `EmptyContent` (buttons,
/// a spinner) below. `bordered()` adds the dashed border (`<Empty
/// className="border">`). An empty title is left out, as are icon and
/// description when not given. Size it like a div.
#[derive(IntoElement)]
pub struct Empty {
    title: SharedString,
    icon: Option<SharedString>,
    description: Option<SharedString>,
    bordered: bool,
    variant: EmptyVariant,
    content: Vec<AnyElement>,
    style: StyleRefinement,
}

impl Empty {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            icon: None,
            description: None,
            bordered: false,
            variant: EmptyVariant::Bare,
            content: Vec::new(),
            style: StyleRefinement::default(),
        }
    }
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self {
        self.icon = Some(name.into());
        self
    }
    pub fn description(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        if !text.is_empty() {
            self.description = Some(text);
        }
        self
    }
    pub fn bordered(mut self) -> Self {
        self.bordered = true;
        self
    }
    pub fn variant(mut self, variant: EmptyVariant) -> Self {
        self.variant = variant;
        self
    }
}

impl ParentElement for Empty {
    /// `EmptyContent`: `flex w-full max-w-sm flex-col items-center gap-2.5
    /// text-sm`.
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.content.extend(elements);
    }
}

impl Styled for Empty {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// `userFacingErrorMessage` (`errorDisplay.ts`): internal database and
/// command errors become `fallback`; other text is kept, trimmed.
pub fn user_facing_error(text: &str, fallback: &str) -> String {
    let text = text.trim();
    let lower = text.to_lowercase();
    let internal = [
        "sqlite query failed",
        "sqlite non-query failed",
        "tauri command failed",
        "database error",
        "no such table",
    ]
    .iter()
    .any(|pattern| lower.contains(pattern));
    if text.is_empty() || internal {
        fallback.trim().to_string()
    } else {
        text.to_string()
    }
}

impl RenderOnce for Empty {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette();
        let has_header =
            self.icon.is_some() || !self.title.is_empty() || self.description.is_some();
        let header = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .max_w(px(384.))
            .when_some(self.icon, |el, name| {
                el.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(32.))
                        .mb(px(8.))
                        .rounded(radius_lg())
                        .bg(p.get("muted"))
                        .child(icon(&name, 16., p.get("foreground"))),
                )
            })
            .when(!self.title.is_empty(), |el| {
                el.child(
                    div()
                        .text_size(px(text::SM))
                        .line_height(px(text::SM_LINE))
                        .font_weight(FontWeight::MEDIUM)
                        .child(self.title),
                )
            })
            .when_some(self.description, |el, d| {
                el.child(
                    div()
                        .text_size(px(text::SM))
                        .line_height(px(22.75))
                        .text_color(p.get("muted-foreground"))
                        .child(d),
                )
            });
        let mut root = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .items_center()
            .justify_center()
            .gap(px(16.))
            .w_full()
            .p(px(24.))
            .rounded(radius_xl())
            .text_center();
        root = match self.variant {
            EmptyVariant::Bare => root,
            EmptyVariant::Page => root.min_h(px(288.)),
            EmptyVariant::Panel => root.min_h(px(192.)).px(px(16.)),
            EmptyVariant::Table => root.min_h(px(96.)).px(px(12.)),
            EmptyVariant::Inline => root.min_h(px(0.)).py(px(16.)),
        };
        root.style().refine(&self.style);
        let content = (!self.content.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.))
                .w_full()
                .max_w(px(384.))
                .min_w(px(0.))
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .children(self.content)
        });
        // The border takes its 1px on each side, as on the web.
        root.when(self.bordered, |el| {
            el.border_1().border_color(gpui::transparent_black()).child(
                crate::components::dashed_border(
                    1.,
                    p.get("border"),
                    crate::scale::css(radius_xl()),
                    1.,
                ),
            )
        })
        .when(has_header, |el| el.child(header))
        .children(content)
    }
}

// ------------------------------------------------------------ Table

type RowHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// `table.tsx`: a header row on `surface-raised` (`h-10 px-2 font-medium`)
/// and body rows (`p-2`, `border-b`, hover and selected surfaces).
///
/// Columns share the width like an HTML table's auto layout: in proportion
/// to their widest cell. Give `widths` to fix them instead.
#[derive(IntoElement)]
pub struct Table {
    id: ElementId,
    headers: Vec<SharedString>,
    rows: Vec<Vec<SharedString>>,
    selected: Option<usize>,
    strong: Vec<usize>,
    widths: Option<Vec<f32>>,
    on_select: Option<RowHandler>,
}

impl Table {
    pub fn new<S: Into<SharedString>>(
        id: impl Into<ElementId>,
        headers: impl IntoIterator<Item = S>,
    ) -> Self {
        Self {
            id: id.into(),
            headers: headers.into_iter().map(Into::into).collect(),
            rows: Vec::new(),
            selected: None,
            strong: Vec::new(),
            widths: None,
            on_select: None,
        }
    }
    pub fn row<S: Into<SharedString>>(mut self, cells: impl IntoIterator<Item = S>) -> Self {
        self.rows.push(cells.into_iter().map(Into::into).collect());
        self
    }
    /// `data-state="selected"` on this row.
    pub fn selected(mut self, row: Option<usize>) -> Self {
        self.selected = row;
        self
    }
    /// Cells of this column in `font-medium`.
    pub fn strong_column(mut self, column: usize) -> Self {
        self.strong.push(column);
        self
    }
    /// Fixed column widths in pixels.
    pub fn widths(mut self, widths: impl Into<Vec<f32>>) -> Self {
        self.widths = Some(widths.into());
        self
    }
    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

/// Width of `text` in Geist at `text-sm`.
fn measure(text: &SharedString, weight: FontWeight, window: &Window) -> f32 {
    if text.is_empty() {
        return 0.;
    }
    let mut f = crate::theme::current_font();
    f.weight = weight;
    f.features = text_features(&[]);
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
            .shape_line(text.clone(), gpui::px(text::SM), &[run], None)
            .width,
    )
}

impl RenderOnce for Table {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let columns = self.headers.len();
        // Max-content width of each column, padding included.
        let grow: Vec<f32> = (0..columns)
            .map(|c| {
                let head = measure(&self.headers[c], FontWeight::MEDIUM, window);
                let weight = if self.strong.contains(&c) {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                };
                let body = self
                    .rows
                    .iter()
                    .filter_map(|r| r.get(c))
                    .map(|t| measure(t, weight, window))
                    .fold(0., f32::max);
                head.max(body) + 16.
            })
            .collect();
        let widths = self.widths.clone();
        let cell = move |c: usize| {
            let el = div()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .px(px(8.));
            match &widths {
                Some(w) => el.flex_none().w(px(w.get(c).copied().unwrap_or(0.))),
                // Basis and grow both at the max-content width: the width
                // left over (or missing) is shared in the same proportion.
                None => el
                    .flex_basis(px(grow[c]))
                    .flex_grow(grow[c])
                    .flex_shrink(1.)
                    .min_w(px(0.)),
            }
        };

        // A row's `border-b` sits between rows, over the table, not over the
        // row's own background (as with `border-collapse`).
        let divider = || div().h(px(1.)).bg(p.get("border"));
        let header = div()
            .flex()
            .h(px(39.))
            // Text centred in the 40px cell the border collapses into.
            .pt(px(1.))
            .items_center()
            .bg(p.get("vrcx-0-table-header-surface"))
            .font_weight(FontWeight::MEDIUM)
            .children(
                self.headers
                    .iter()
                    .enumerate()
                    .map(|(c, h)| cell(c).child(h.clone())),
            );

        let last = self.rows.len().saturating_sub(1);
        let rows = self.rows.iter().enumerate().map(|(r, cells)| {
            let selected = self.selected == Some(r);
            let mut row = div()
                .id(r)
                .flex()
                .py(px(8.))
                .when(selected, |el| el.bg(p.get("state-selected-surface")))
                .hover({
                    let bg = p.get(if selected {
                        "state-selected-hover-surface"
                    } else {
                        "state-hover-surface"
                    });
                    move |s| s.bg(bg)
                })
                .children(cells.iter().enumerate().map(|(c, t)| {
                    cell(c)
                        .when(self.strong.contains(&c), |el| {
                            el.font_weight(FontWeight::MEDIUM)
                        })
                        .child(t.clone())
                }));
            if let Some(f) = self.on_select.clone() {
                row = row.cursor_pointer().on_click(move |_, w, cx| f(r, w, cx));
            }
            div().child(row).when(r != last, |el| el.child(divider()))
        });

        div()
            .id(self.id)
            .flex()
            .flex_col()
            .w_full()
            .text_size(px(text::SM))
            .line_height(px(text::SM_LINE))
            .child(header)
            .child(divider())
            .children(rows)
    }
}
