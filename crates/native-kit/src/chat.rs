//! `message.tsx` and `bubble.tsx` as the assistant transcript uses them
//! (`AssistantMessage`): the user's words in a right-aligned bubble on the
//! pressed surface, replies as ghost bubbles (bare text), errors in a
//! destructive bubble. Gallery: `--page chat`, the web's `?page=chat`.

use crate::scale::px;
use gpui::{div, prelude::*, relative, AnyElement, App, SharedString, Window};

use crate::theme::{text, theme};

/// The bubble looks the app uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BubbleVariant {
    /// The user's message: `muted` with
    /// `bg-(--state-pressed-surface)` on the content.
    #[default]
    User,
    /// `muted`: `bg-muted`.
    Muted,
    /// `ghost`: no fill, padding or rounding, the full width.
    Ghost,
    /// `destructive`: `bg-destructive/10` (dark `/20`), destructive text.
    Destructive,
}

/// `leading-relaxed` at 14px.
const LINE: f32 = text::SM * 1.625;

/// `Bubble` + `BubbleContent`: `w-fit max-w-[80%]` (ghost: full width),
/// `rounded-xl border border-transparent px-3 py-2 text-sm
/// leading-relaxed`. Paragraphs are spaced like `AssistantMarkdown`'s
/// (`my-1`, none at the ends).
#[derive(IntoElement)]
pub struct Bubble {
    variant: BubbleVariant,
    end: bool,
    paragraphs: Vec<AnyElement>,
}

impl Bubble {
    pub fn new(variant: BubbleVariant) -> Self {
        Self {
            variant,
            end: false,
            paragraphs: Vec::new(),
        }
    }
    /// `align="end"`: against the right edge.
    pub fn end(mut self) -> Self {
        self.end = true;
        self
    }
    pub fn paragraph(mut self, text: impl Into<SharedString>) -> Self {
        self.paragraphs
            .push(div().w_full().child(text.into()).into_any_element());
        self
    }
    /// Any other content (a code block, a list) as its own paragraph.
    pub fn child(mut self, el: impl IntoElement) -> Self {
        self.paragraphs.push(el.into_any_element());
        self
    }
}

impl RenderOnce for Bubble {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let p = t.palette();
        let dark = t.is_dark();
        let ghost = self.variant == BubbleVariant::Ghost;
        let (bg, fg) = match self.variant {
            BubbleVariant::User => (Some(p.get("state-pressed-surface")), p.get("foreground")),
            BubbleVariant::Muted => (Some(p.get("muted")), p.get("foreground")),
            BubbleVariant::Ghost => (None, p.get("foreground")),
            BubbleVariant::Destructive => (
                Some(p.get(if dark {
                    "destructive/20"
                } else {
                    "destructive/10"
                })),
                p.get("destructive"),
            ),
        };
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .when(self.end, |el| el.self_end())
            .when(!self.end && !ghost, |el| el.self_start())
            .when(ghost, |el| el.w_full())
            .when(!ghost, |el| el.max_w(relative(0.8)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .min_w_0()
                    .overflow_hidden()
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .text_size(px(text::SM))
                    .line_height(px(LINE))
                    .text_color(fg)
                    .when(self.end, |el| el.self_end())
                    .when(!ghost, |el| el.rounded(px(14.)).px(px(12.)).py(px(8.)))
                    .when_some(bg, |el, bg| el.bg(bg))
                    .when(ghost, |el| el.w_full())
                    .children(self.paragraphs),
            )
    }
}

/// `Message` + `MessageContent`: a row of content items `gap-2.5`, against
/// the right edge for `align="end"`.
pub fn message(end: bool, items: impl IntoIterator<Item = AnyElement>) -> gpui::Div {
    div()
        .flex()
        .w_full()
        .min_w_0()
        .when(end, |el| el.flex_row_reverse())
        .child(
            div()
                .flex()
                .flex_col()
                .w_full()
                .min_w_0()
                .gap(px(10.))
                .when(end, |el| el.items_end())
                .children(items),
        )
}
