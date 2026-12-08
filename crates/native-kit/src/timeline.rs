//! `components/reui/timeline.tsx`, vertical (the only orientation VRCX-0
//! uses: the user dialog's friendship history and the activity journey).
//! Items up to the active step are completed: their indicator ring is
//! `primary`, and the line leading to a completed item is too.

use crate::scale::px;
use gpui::{div, prelude::*, AnyElement, App, Div, FontWeight, Hsla, SharedString, Window};

use crate::components::text_xs;
use crate::theme::{text, theme};

/// Where an item's indicator and connecting line sit. The defaults are
/// reui's: items indented `ms-8` and `pb-6` apart, a `size-4` ring centred
/// on an axis 24px left of the item, the line starting 18px down and
/// stopping 20px short of the item's bottom.
#[derive(Clone, Copy, Debug)]
pub struct TimelineGeometry {
    /// `ms-*`: the item's left margin.
    pub indent: f32,
    /// `not-last:pb-*`: space below each item but the last.
    pub gap: f32,
    /// Indicator diameter.
    pub indicator_size: f32,
    /// Indicator top.
    pub indicator_top: f32,
    /// The axis, from the item's left edge (negative: in its margin).
    pub axis: f32,
    /// Where the line starts, from the item's top.
    pub line_top: f32,
    /// How much shorter than the item (padding included) the line is.
    pub line_trim: f32,
    /// Indicator ring width (`border-2`).
    pub ring_width: f32,
}

impl Default for TimelineGeometry {
    fn default() -> Self {
        Self {
            indent: 32.,
            gap: 24.,
            indicator_size: 16.,
            indicator_top: 0.,
            axis: -24.,
            line_top: 18.,
            line_trim: 20.,
            ring_width: 2.,
        }
    }
}

/// Colours an item may override (`className` on its indicator and line).
#[derive(Clone, Copy, Debug, Default)]
pub struct TimelineColors {
    /// The ring (`border-primary/20`, `primary` when completed).
    pub ring: Option<Hsla>,
    /// The disc inside the ring (none by default).
    pub fill: Option<Hsla>,
    /// The line (`bg-primary/10`, `primary` before a completed item).
    pub line: Option<Hsla>,
}

/// `Timeline` with its `TimelineItem`s: give each item's content in order;
/// `active` is the active step (`value`), steps counting from 1.
#[derive(IntoElement)]
pub struct Timeline {
    active: usize,
    geometry: TimelineGeometry,
    colors: TimelineColors,
    items: Vec<AnyElement>,
}

impl Timeline {
    pub fn new(active: usize) -> Self {
        Self {
            active,
            geometry: TimelineGeometry::default(),
            colors: TimelineColors::default(),
            items: Vec::new(),
        }
    }
    pub fn geometry(mut self, geometry: TimelineGeometry) -> Self {
        self.geometry = geometry;
        self
    }
    pub fn colors(mut self, colors: TimelineColors) -> Self {
        self.colors = colors;
        self
    }
    /// The next item's content (`TimelineItem`'s children besides its
    /// indicator and line).
    pub fn item(mut self, content: impl IntoElement) -> Self {
        self.items.push(content.into_any_element());
        self
    }
}

impl RenderOnce for Timeline {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette();
        let g = self.geometry;
        let primary = p.get("primary");
        let n = self.items.len();
        let completed = |step: usize| step <= self.active;
        div()
            .flex()
            .flex_col()
            .children(self.items.into_iter().enumerate().map(|(i, content)| {
                let step = i + 1;
                let last = step == n;
                let done = completed(step);
                let ring = self.colors.ring.unwrap_or(if done {
                    primary
                } else {
                    p.alpha("primary", 20.)
                });
                // `has-[+[data-completed]]`: the line into a completed item.
                let line = self.colors.line.unwrap_or(if !last && completed(step + 1) {
                    primary
                } else {
                    p.alpha("primary", 10.)
                });
                let size = g.indicator_size;
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .gap(px(2.))
                    .ml(px(g.indent))
                    .when(!last, |el| el.pb(px(g.gap)))
                    .child(content)
                    .child(
                        div()
                            .absolute()
                            .top(px(g.indicator_top))
                            .left(px(g.axis - size / 2.))
                            .size(px(size))
                            .rounded_full()
                            .border(px(g.ring_width))
                            .border_color(ring)
                            .when_some(self.colors.fill, |el, fill| el.bg(fill)),
                    )
                    .when(!last, |el| {
                        el.child(
                            div()
                                .absolute()
                                .left(px(g.axis - 1.))
                                .w(px(2.))
                                .top(px(g.line_top))
                                .bottom(px(g.line_trim - g.line_top))
                                .bg(line),
                        )
                    })
            }))
    }
}

/// `TimelineDate`: `text-xs font-medium text-muted-foreground mb-1`.
pub fn timeline_date(text: impl Into<SharedString>, cx: &App) -> Div {
    text_xs(div())
        .mb(px(4.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme(cx).palette().get("muted-foreground"))
        .child(text.into())
}

/// `TimelineTitle`: `text-sm font-medium`.
pub fn timeline_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(text::SM))
        .line_height(px(text::SM_LINE))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}
