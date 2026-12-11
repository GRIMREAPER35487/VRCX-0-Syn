//! The activity page's look: the `activity-skin` palette (`--act-*`), the
//! `Exhibit` card (`ActivityExhibit.tsx`) and the small pieces the exhibits
//! share (`ActivityViewOption`, `ActivityRankRow`, the faces and thumbs).

use gpui::{
    div, hsla, prelude::*, AnyElement, App, ClickEvent, ElementId, FontWeight, Hsla, SharedString,
    Window,
};
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::components::{ToggleGroup, ToggleGroupVariant};
use vrcx_0_native_kit::extras::{Toggle, ToggleSize};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, text_features, theme};

/// The `--act-*` colours of `.activity-skin` (light and dark).
#[derive(Clone, Copy)]
pub(super) struct Act {
    pub surface: Hsla,
    pub edge: Hsla,
    pub track: Hsla,
    pub axis: Hsla,
    pub accent: Hsla,
    pub mark: Hsla,
    pub heat_empty: Hsla,
    pub heat_min: Hsla,
    /// `--act-heat-0` to `--act-heat-4`.
    pub heat: [Hsla; 5],
}

impl Act {
    pub fn new(cx: &App) -> Self {
        let t = theme(cx);
        let p = t.palette();
        let dark = t.is_dark();
        let (surface, edge, track, axis, empty) = if dark {
            (
                hsla(0., 0., 0.12, 0.66),
                hsla(0., 0., 1., 0.09),
                hsla(0., 0., 1., 0.07),
                hsla(0., 0., 0.53, 1.),
                hsla(0., 0., 1., 0.04),
            )
        } else {
            (
                hsla(0., 0., 1., 0.66),
                hsla(0., 0., 0.09, 0.1),
                hsla(0., 0., 0.09, 0.06),
                hsla(0., 0., 0.45, 1.),
                hsla(0., 0., 0.09, 0.05),
            )
        };
        let pct =
            |light: f32, dark_pct: f32| p.alpha("primary", if dark { dark_pct } else { light });
        Self {
            surface,
            edge,
            track,
            axis,
            accent: p.get("primary"),
            mark: p.alpha("primary", 86.),
            heat_empty: empty,
            heat_min: pct(8., 7.),
            heat: [
                pct(16., 14.),
                pct(34., 30.),
                pct(54., 50.),
                pct(76., 74.),
                p.get("primary"),
            ],
        }
    }

    /// `heatStep`: the step a value reaches against the peak.
    pub fn heat_step(&self, value: f64, peak: f64) -> Hsla {
        if value <= 0. || peak <= 0. {
            return self.track;
        }
        let index = ((value / peak) * self.heat.len() as f64).floor() as usize;
        self.heat[index.min(self.heat.len() - 1)]
    }
}

/// `hours`: minutes as `1.5`.
pub(super) fn hours(minutes: f64) -> String {
    format!("{:.1}", minutes / 60.)
}

/// What an exhibit holds (`Exhibit`'s props).
#[derive(Default)]
pub(super) struct ExhibitSpec {
    pub label: SharedString,
    pub headline: Option<String>,
    pub unit: Option<String>,
    pub caption: Option<AnyElement>,
    pub aside: Option<AnyElement>,
    pub detail_label: SharedString,
    pub detail: Option<AnyElement>,
    pub body: Option<AnyElement>,
    pub footer: Option<AnyElement>,
}

/// `Exhibit`: an `activity-card` with a label, a headline, its caption and
/// an aside, a body, and a fold of detail under a toggle row.
pub(super) fn exhibit(
    id: &'static str,
    spec: ExhibitSpec,
    open: bool,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    act: &Act,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let foreground = p.get("foreground");
    let muted = p.get("muted-foreground");
    let tnum = text_features(&["tnum"]);

    let mut head = div().min_w_0().flex().flex_col().child(
        div()
            .text_size(px(text::SM))
            .line_height(px(text::SM_LINE))
            .font_weight(FontWeight::MEDIUM)
            .text_color(foreground.opacity(0.85))
            .child(spec.label),
    );
    if let Some(headline) = spec.headline {
        head = head.child(
            div()
                .mt(px(6.))
                .flex()
                .items_start()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(44.))
                        .line_height(px(46.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .font_features(tnum.clone())
                        .text_color(foreground)
                        .child(headline),
                )
                .children(spec.unit.map(|unit| {
                    div()
                        .mt(px(vrcx_0_native_kit::theme::baseline_margins(
                            &[(44., 46.), (text::BASE, text::BASE_LINE)],
                            cx,
                        )[1]))
                        .text_size(px(text::BASE))
                        .line_height(px(text::BASE_LINE))
                        .text_color(muted)
                        .child(unit)
                })),
        );
    }
    if let Some(caption) = spec.caption {
        head = head.child(
            div()
                .mt(px(6.))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .font_features(tnum)
                .text_color(muted)
                .child(caption),
        );
    }

    let mut card = div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .p(px(24.))
        .rounded(px(16.))
        .bg(act.surface)
        .border_1()
        .border_color(act.edge)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_end()
                .justify_between()
                .gap_x(px(32.))
                .gap_y(px(12.))
                .child(head)
                .children(spec.aside),
        )
        .children(spec.body.map(|body| div().mt(px(20.)).child(body)));

    if let Some(detail) = spec.detail {
        let hover = foreground;
        card = card
            .child(
                div()
                    .id(ElementId::from(SharedString::from(format!(
                        "act-fold-{id}"
                    ))))
                    .mt(px(20.))
                    .pt(px(12.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .border_t_1()
                    .border_color(act.edge)
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(muted)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(hover))
                    .on_click(on_toggle)
                    .child(spec.detail_label)
                    .child(icon(
                        if open { "chevron-up" } else { "chevron-down" },
                        16.,
                        act.accent,
                    )),
            )
            .when(open, |el| el.child(div().pt(px(16.)).child(detail)));
    }
    card.children(spec.footer).into_any_element()
}

/// `Face`: a round avatar, a user icon on the track when there is no
/// image.
pub(super) fn face(url: &str, size: f32, act: &Act, cx: &App) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    let fallback = div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(act.track)
        .child(icon("user", size / 2., muted));
    div()
        .flex_none()
        .size(px(size))
        .overflow_hidden()
        .rounded_full()
        .child(if url.is_empty() {
            fallback.into_any_element()
        } else {
            RemoteImage::new(url.to_string())
                .size_hint(size)
                .fallback(fallback)
                .rounded(size / 2.)
                .into_any_element()
        })
        .into_any_element()
}

/// `Thumb`: a rounded picture on the track, with an icon when it has none.
pub(super) fn thumb(
    url: &str,
    fallback_icon: &str,
    width: f32,
    height: f32,
    act: &Act,
    cx: &App,
) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    let fallback = div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .bg(act.track)
        .child(icon(fallback_icon, 16., muted));
    div()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .overflow_hidden()
        .rounded(px(6.))
        .bg(act.track)
        .child(if url.is_empty() {
            fallback.into_any_element()
        } else {
            RemoteImage::new(url.to_string())
                .size_hint(width.max(height))
                .fallback(fallback)
                .rounded(6.)
                .into_any_element()
        })
        .into_any_element()
}

/// `ActivityRankRow`: the rank, a leading picture, a title with a
/// secondary line, and the primary figure.
pub(super) struct RankRow {
    pub id: SharedString,
    pub index: usize,
    pub leading: AnyElement,
    pub title: SharedString,
    pub secondary: Option<SharedString>,
    pub primary: SharedString,
}

pub(super) fn rank_row(
    row: RankRow,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    act: &Act,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let (foreground, muted) = (p.get("foreground"), p.get("muted-foreground"));
    let track = act.track;
    div()
        .id(ElementId::from(row.id))
        .flex()
        .items_center()
        .gap(px(12.))
        .w_full()
        .px(px(8.))
        .py(px(8.))
        .cursor_pointer()
        .hover(move |s| s.bg(track))
        .on_click(on_click)
        .child(
            div()
                .flex_none()
                .w(px(16.))
                .flex()
                .justify_center()
                .text_size(px(text::SM))
                .font_features(text_features(&["tnum"]))
                .font_weight(if row.index == 0 {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if row.index == 0 { foreground } else { muted })
                .child((row.index + 1).to_string()),
        )
        .child(row.leading)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .text_size(px(text::SM))
                        .line_height(px(text::SM_LINE))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(foreground)
                        .child(row.title),
                )
                .children(row.secondary.map(|secondary| {
                    div()
                        .truncate()
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .text_color(muted)
                        .child(secondary)
                })),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(text::SM))
                .font_features(text_features(&["tnum"]))
                .text_color(foreground)
                .child(row.primary),
        )
        .into_any_element()
}

/// `OptionToggle`: a small muted toggle chip.
pub(super) fn option_toggle(
    id: &'static str,
    label: SharedString,
    active: bool,
    on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    Toggle::new(id, label)
        .muted()
        .size(ToggleSize::Sm)
        .pressed(active)
        .on_change(on_change)
        .into_any_element()
}

/// `OptionSegmented`: a small outline toggle group, one item pressed.
pub(super) fn option_segmented(
    id: &'static str,
    labels: Vec<SharedString>,
    selected: usize,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    ToggleGroup::new(id, labels)
        .variant(ToggleGroupVariant::Outline)
        .separators()
        .selected(Some(selected))
        .on_select(on_select)
        .into_any_element()
}
