//! The Overview: `ActivityPageImpl`'s states and columns, and the exhibits
//! (`ActivityTimeExhibit`, `ActivityRhythmExhibit`, `ActivityWorldsExhibit`,
//! `ActivityPeopleExhibit`, `ActivityStrangersExhibit`,
//! `ActivityAccessExhibit`, `ActivityAvatarsExhibit`,
//! `ActivityFadingList`).

use std::rc::Rc;

use gpui::{
    canvas, div, prelude::*, relative, AnyElement, App, Context, Entity, FontWeight, SharedString,
    Window,
};
use vrcx_0_contracts::activity_page::{
    ActivityCompanionOrder, ActivityPageCompanionRow, ActivityPageView, ActivitySeriesBucket,
};
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::dates::{
    format_date_filter_or_fallback, format_date_time, DateFilter, DateOptions, DatePrefs,
    MonthStyle, Numeric,
};
use vrcx_0_native_kit::i18n::{t, t_count, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, HoverCard, Side};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{text, text_features, theme};

use super::chart::{series_chart, FormatDate, SelectPoint};
use super::model::{
    access_bucket_label_key, access_share, average_minutes_per_day, has_any_activity, hour_totals,
    late_night_share, local_day_start_ms, parse_local_date, peak_hour, period_direction,
    visible_access_slices, Direction,
};
use super::style::{
    exhibit, face, hours, option_segmented, option_toggle, rank_row, thumb, Act, ExhibitSpec,
    RankRow,
};
use super::{activity_empty, loading, no_history, ActivityPage};
use crate::entity::actions::{self, AvatarTarget, WorldTarget};
use crate::entity::compare::name_or_id;
use crate::entity::hover_card::UserHoverCard;
use crate::entity::text::date_prefs;
use crate::entity::user::image_url;

/// `GRID_THUMBS`.
const GRID_THUMBS: usize = 8;
/// `VISIBLE_ROWS`, `MIN_DROP_PERCENT` of the fading list.
const FADING_ROWS: usize = 5;
const MIN_DROP_PERCENT: i64 = 40;
const MUTUAL_AVATAR_LIMIT: usize = 3;
const MUTUAL_NAME_LIMIT: usize = 2;

/// The width of a box as last laid out, with the probe that measures it
/// (put the probe in a `relative` parent).
pub(super) fn measured(id: &'static str, window: &mut Window, cx: &mut App) -> (f32, AnyElement) {
    let width: Entity<f32> = window.use_keyed_state(id, cx, |_, _| 0f32);
    let value = *width.read(cx);
    let probe = canvas(
        move |bounds, _, cx| {
            let w = css(bounds.size.width);
            if (w - *width.read(cx)).abs() > 0.5 {
                width.update(cx, |v, cx| {
                    *v = w;
                    cx.notify();
                });
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full();
    (value, probe.into_any_element())
}

fn muted_text(cx: &App) -> gpui::Hsla {
    theme(cx).palette().get("muted-foreground")
}

/// `HEAT_STEPS` as the heatmap's piece colours.
fn piece_color(value: f64, act: &Act) -> gpui::Hsla {
    if value <= 0. {
        return act.heat_empty;
    }
    let step = [0.2, 0.4, 0.6, 0.8]
        .iter()
        .position(|&limit| value <= limit)
        .unwrap_or(4);
    act.heat[step]
}

/// `formatSeriesDate`: `MM-DD` in ISO mode, else the locale's.
fn series_date(date_key: &str, iso: bool, prefs: &DatePrefs) -> String {
    if iso {
        return date_key.get(5..).unwrap_or(date_key).to_string();
    }
    let options = DateOptions::new()
        .month(MonthStyle::TwoDigit)
        .day(Numeric::TwoDigit);
    format_date_time(
        local_day_start_ms(parse_local_date(date_key)) as f64,
        &options,
        prefs,
        None,
        "",
    )
}

impl ActivityPage {
    // -------------------------------------------------------- Body

    pub(super) fn overview_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.error.is_empty() {
            return activity_empty(
                t("view.activity.error.failed_to_load", cx),
                Some(&self.error.clone()),
                cx,
            );
        }
        if self.loading && self.view.is_none() {
            return loading("act-loading", cx);
        }
        if !has_any_activity(self.view.as_ref()) {
            let has_source = self
                .view
                .as_ref()
                .is_some_and(|v| !v.coverage.first_source_at.is_empty());
            return if has_source {
                activity_empty(t("view.activity.empty.window_title", cx), None, cx)
            } else {
                no_history(
                    "activity",
                    t("view.activity.empty.title", cx),
                    t("view.activity.empty.description", cx),
                    &self.session,
                    cx,
                )
            };
        }
        let Some(view) = self.view.clone() else {
            return div().into_any_element();
        };
        let act = Act::new(cx);
        let content = self.columns(&view, &act, window, cx);
        ScrollArea::new("act-overview")
            .flex_1()
            .min_h_0()
            .child(content)
            .into_any_element()
    }

    /// The exhibits in 1, 2 or 3 columns by the window's width
    /// (`columns` at `xl` and `min-[1600px]`), each placed in the
    /// shortest column.
    fn columns(
        &mut self,
        view: &ActivityPageView,
        act: &Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewport = css(window.viewport_size().width);
        let count = if viewport >= 1600. {
            3
        } else if viewport >= 1280. {
            2
        } else {
            1
        };
        let all_time = self.range == super::model::Range::All && self.window_override.is_none();
        let mut items: Vec<(AnyElement, f32)> = Vec::new();
        let time_open = self.open.contains("time");
        items.push((
            self.time_exhibit(view, act, window, cx),
            if time_open { 470. } else { 220. },
        ));
        if let Some(el) = self.rhythm_exhibit(act, window, cx) {
            let open = self.open.contains("rhythm");
            items.push((el, if open { 540. } else { 210. }));
        }
        if let Some(el) = self.worlds_exhibit(view, act, window, cx) {
            let open = self.open.contains("worlds");
            items.push((el, if open { 760. } else { 400. }));
        }
        let people = self.people_exhibit(view, act, window, cx);
        let strangers = if view.people.strangers.is_empty() {
            None
        } else {
            Some(self.strangers_exhibit(view, act, cx))
        };
        if people.is_some() || strangers.is_some() {
            let mut stack = div().flex().flex_col().gap(px(12.));
            let mut height = 0.;
            if let Some(el) = people {
                stack = stack.child(el);
                height += 380.;
            }
            if let Some(el) = strangers {
                stack = stack.child(el);
                height += 80. + 56. * view.people.strangers.len() as f32;
            }
            items.push((stack.into_any_element(), height));
        }
        if let Some(el) = self.access_exhibit(view, act, cx) {
            items.push((el, 220.));
        }
        if all_time {
            if let Some(el) = self.avatars_exhibit(act, cx) {
                let open = self.open.contains("avatars");
                items.push((el, if open { 600. } else { 200. }));
            }
        }

        let mut columns: Vec<(Vec<AnyElement>, f32)> =
            (0..count).map(|_| (Vec::new(), 0.)).collect();
        for (el, height) in items {
            let target = columns
                .iter_mut()
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .expect("a column");
            target.0.push(el);
            target.1 += height;
        }

        let muted = muted_text(cx);
        let stale = view.stale.then(|| {
            div()
                .mb(px(12.))
                .px(px(4.))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .text_color(muted.opacity(0.8))
                .child(t("view.activity.stale", cx))
        });
        let recorded = t_with(
            "view.activity.caveat.recorded_since",
            &[(
                "date",
                view.coverage
                    .first_source_at
                    .chars()
                    .take(10)
                    .collect::<String>(),
            )],
            cx,
        );
        div()
            .w_full()
            .max_w(px(1920.))
            .mx_auto()
            .pb(px(16.))
            .flex()
            .flex_col()
            .children(stale)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .children(columns.into_iter().map(|(els, _)| {
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(12.))
                            .children(els)
                    })),
            )
            .child(
                div()
                    .mt(px(12.))
                    .px(px(4.))
                    .pt(px(4.))
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(muted)
                    .child(recorded),
            )
            .into_any_element()
    }

    /// A fold's toggle handler.
    fn toggler(
        &self,
        key: &'static str,
        cx: &mut Context<Self>,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        let this = cx.entity();
        move |_, _, cx| this.update(cx, |page, cx| page.toggle_open(key, cx))
    }

    // -------------------------------------------------------- Time

    fn time_exhibit(
        &mut self,
        view: &ActivityPageView,
        act: &Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // `useCountUp`: the headline counts up to the total.
        let reduce = self
            .session
            .read(cx)
            .pref_bool("reducedMotionAndBlur", false);
        let this = cx.entity();
        let p = theme(cx).palette().clone();
        let (foreground, muted) = (p.get("foreground"), p.get("muted-foreground"));
        let hours_unit = t("view.activity.unit.hours", cx).to_string();
        let summary = &view.summary;
        let total_hours =
            self.count_up
                .value(summary.total_minutes as f64 / 60., 1, reduce, window);
        let (prefs, iso) = {
            let s = self.session.read(cx);
            (date_prefs(s), s.pref_bool("dtIsoFormat", false))
        };

        let mut facts: Vec<(String, SharedString)> = vec![
            (
                format!(
                    "{:.1}{hours_unit}",
                    average_minutes_per_day(summary) as f64 / 60.
                ),
                t("view.activity.hero.per_day", cx),
            ),
            (
                summary.session_count.to_string(),
                t("view.activity.hero.sessions", cx),
            ),
        ];
        if summary.longest_session_minutes > 0 {
            facts.push((
                format!(
                    "{:.1}{hours_unit}",
                    summary.longest_session_minutes as f64 / 60.
                ),
                t("view.activity.hero.longest", cx),
            ));
        }
        let aside = div()
            .flex()
            .flex_wrap()
            .gap_x(px(32.))
            .gap_y(px(12.))
            .children(facts.into_iter().map(|(value, label)| {
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(18.))
                            .line_height(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .font_features(text_features(&["tnum"]))
                            .text_color(foreground)
                            .child(value),
                    )
                    .child(
                        div()
                            .mt(px(4.))
                            .text_size(px(text::XS))
                            .line_height(px(text::XS_LINE))
                            .text_color(muted)
                            .child(label),
                    )
            }))
            .into_any_element();

        let caption = (view.range_days > 0).then(|| {
            let previous = &view.previous;
            if !previous.has_data {
                return div()
                    .child(t_with(
                        "view.activity.previous.none",
                        &[("days", view.range_days.to_string())],
                        cx,
                    ))
                    .into_any_element();
            }
            let direction = period_direction(summary.total_minutes, previous.total_minutes);
            let icon_name = match direction {
                Direction::More => "arrow-up-right",
                Direction::Less => "arrow-down-right",
                Direction::Same => "equal",
            };
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(icon(icon_name, 14., muted))
                .child(t_with(
                    "view.activity.previous.summary",
                    &[
                        ("days", view.range_days.to_string()),
                        (
                            "hours",
                            format!("{:.1}{hours_unit}", previous.total_minutes as f64 / 60.),
                        ),
                        ("activeDays", previous.active_days.to_string()),
                    ],
                    cx,
                ))
                .into_any_element()
        });

        let series_label = t(
            if view.series.bucket == ActivitySeriesBucket::Week {
                "view.activity.section.weekly_time"
            } else {
                "view.activity.section.daily_time"
            },
            cx,
        );
        let format_date: FormatDate = Rc::new(move |key| series_date(key, iso, &prefs));
        let select: SelectPoint = Rc::new(move |point, _, cx| {
            let (start, end) = (point.start_date.clone(), point.end_date.clone());
            this.update(cx, |page, cx| page.select_series_point(&start, &end, cx));
        });
        let detail = series_chart(
            "act-series",
            &view.series,
            &hours_unit,
            format_date,
            select,
            act,
            window,
            cx,
        );
        let spec = ExhibitSpec {
            label: t("view.activity.stat.total_time", cx),
            headline: Some(format!("{total_hours:.1}")),
            unit: Some(hours_unit),
            caption,
            aside: Some(aside),
            detail_label: series_label,
            detail: (!view.series.points.is_empty()).then_some(detail),
            ..ExhibitSpec::default()
        };
        let toggle = self.toggler("time", cx);
        exhibit("time", spec, self.open.contains("time"), toggle, act, cx)
    }

    // -------------------------------------------------------- Rhythm

    fn rhythm_exhibit(
        &mut self,
        act: &Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let peak = peak_hour(&self.heat_raw)?;
        let late = late_night_share(&self.heat_raw);
        let hours_unit = t("view.activity.unit.hours", cx).to_string();
        let totals = hour_totals(&self.heat_raw);
        let muted = muted_text(cx);

        // `HourStrip`.
        let top = totals.iter().copied().fold(0., f64::max);
        let total: f64 = totals.iter().sum();
        let mut columns = div().flex().h(px(48.)).gap(px(3.));
        for (hour, value) in totals.iter().enumerate() {
            let fill = if top > 0. {
                (value / top).max(0.03)
            } else {
                0.03
            };
            let share = if total > 0. {
                (value / total * 100.).round() as i64
            } else {
                0
            };
            let label = format!(
                "{:02}:00 \u{b7} {share}% \u{b7} {:.1}{hours_unit}",
                hour,
                value / 60.
            );
            // An explicit height: the tooltip's wrapper gives `h_full` none.
            let cell = div().h(px(48.)).flex().items_end().child(
                div()
                    .w_full()
                    .h(relative(fill as f32))
                    .rounded(px(2.))
                    .bg(act.heat_step(*value, top)),
            );
            // The column is flexed here: the tooltip's wrapper takes no styles.
            columns = columns.child(div().flex_1().min_w_0().child(hint_tooltip(
                SharedString::from(format!("act-hour-{hour}")),
                cell,
                label,
            )));
        }
        let axis = div()
            .mt(px(8.))
            .flex()
            .justify_between()
            .text_size(px(11.))
            .font_features(text_features(&["tnum"]))
            .text_color(muted)
            .children(["00", "06", "12", "18", "23"].map(|l| div().child(l)));
        let body = div().child(columns).child(axis).into_any_element();

        let detail = self.heatmap(act, window, cx);
        let spec = ExhibitSpec {
            label: t("view.activity.section.when_you_play", cx),
            headline: Some(format!("{peak:02}:00")),
            caption: (late > 0).then(|| {
                div()
                    .child(t_with(
                        "view.activity.rhythm.late_night_share",
                        &[("percent", late.to_string())],
                        cx,
                    ))
                    .into_any_element()
            }),
            detail_label: t("view.activity.rhythm.open_heatmap", cx),
            detail: Some(detail),
            body: Some(body),
            ..ExhibitSpec::default()
        };
        let toggle = self.toggler("rhythm", cx);
        Some(exhibit(
            "rhythm",
            spec,
            self.open.contains("rhythm"),
            toggle,
            act,
            cx,
        ))
    }

    /// `HeatmapChart` with `squareCells`: 24 hours by 7 days from the
    /// week's first day, a tooltip on each cell, the day names left and
    /// an hour label every third column.
    fn heatmap(&self, act: &Act, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        const LEFT: f32 = 42.;
        const RIGHT: f32 = 16.;
        const TOP: f32 = 6.;
        const BOTTOM: f32 = 32.;
        let muted = muted_text(cx);
        let (width, probe) = measured("act-heat-width", window, cx);
        let plot = (width - LEFT - RIGHT).max(0.);
        let cell = plot / 24.;
        let week_start = self.session.read(cx).week_start_index();
        let unit = t("view.activity.unit.minutes", cx).to_string();
        let day_names: Vec<String> = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"]
            .iter()
            .map(|d| t(&format!("dialog.user.activity.days.{d}"), cx).to_string())
            .collect();

        let mut grid = div().flex().flex_col().mt(px(TOP));
        for display in 0..7 {
            let original = (display + week_start) % 7;
            let day_name = day_names[original].clone();
            let mut cells = div().flex().w(px(plot)).h(px(cell));
            for hour in 0..24 {
                let slot = original * 24 + hour;
                let value = self.heat_normalized.get(slot).copied().unwrap_or(0.);
                let minutes = self.heat_raw.get(slot).copied().unwrap_or(0.).round() as i64;
                let inner = div().w(px(cell)).h(px(cell)).p(px(0.75)).child(
                    div()
                        .size_full()
                        .rounded(px(2.))
                        .bg(piece_color(value, act))
                        .hover(|s| s.opacity(0.92)),
                );
                cells = cells.child(hint_tooltip(
                    SharedString::from(format!("act-heat-{display}-{hour}")),
                    inner,
                    format!("{day_name} {hour:02}:00\n{minutes} {unit}"),
                ));
            }
            grid = grid.child(
                div()
                    .flex()
                    .items_center()
                    .h(px(cell))
                    .child(
                        div()
                            .flex_none()
                            .w(px(LEFT))
                            .pr(px(8.))
                            .flex()
                            .justify_end()
                            .text_size(px(11.))
                            .text_color(muted)
                            .child(day_name),
                    )
                    .child(cells),
            );
        }
        let mut axis = div()
            .flex()
            .ml(px(LEFT))
            .w(px(plot))
            .pt(px(8.))
            .h(px(BOTTOM));
        for hour in 0..24 {
            axis = axis.child(
                div()
                    .w(px(cell))
                    .flex()
                    .justify_center()
                    .text_size(px(10.))
                    .text_color(muted)
                    .when(hour % 3 == 0, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .whitespace_nowrap()
                                .child(format!("{hour:02}:00")),
                        )
                    }),
            );
        }
        div()
            .relative()
            .w_full()
            .min_w_0()
            .child(probe)
            .child(grid)
            .child(axis)
            .into_any_element()
    }

    // -------------------------------------------------------- Worlds

    fn worlds_exhibit(
        &mut self,
        view: &ActivityPageView,
        act: &Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let home = self.home_world_id(cx);
        let ranked: Vec<_> = view
            .worlds
            .top
            .iter()
            .filter(|r| home.is_empty() || self.show_home || r.world_id != home)
            .cloned()
            .collect();
        let (lead, rest) = ranked.split_first()?;
        let this = cx.entity();
        let hours_unit = t("view.activity.unit.hours", cx).to_string();
        let p = theme(cx).palette().clone();
        let (foreground, muted) = (p.get("foreground"), p.get("muted-foreground"));
        let (width, probe) = measured("act-worlds-width", window, cx);
        let viewport = css(window.viewport_size().width);

        let open_world = |id: String, name: String| {
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                actions::open_world(
                    WorldTarget {
                        target: id.clone(),
                        title: name.clone(),
                        ..WorldTarget::default()
                    },
                    window,
                    cx,
                );
            }
        };

        // The lead: a wide picture, the name and the time.
        let lead_name = self.world_name(&lead.world_id, &lead.world_name, cx);
        let lead_image = self.world_picture(&lead.world_id, true, cx);
        let image_height = if width > 0. { width * 7. / 16. } else { 0. };
        let lead_trigger = div()
            .id(SharedString::from(format!(
                "act-world-lead-{}",
                lead.world_id
            )))
            .flex()
            .flex_col()
            .w_full()
            .cursor_pointer()
            .hover(|s| s.opacity(0.85))
            .on_click(open_world(lead.world_id.clone(), lead_name.clone()))
            .child(div().w_full().h(px(image_height)).child(thumb(
                &lead_image,
                "image",
                width,
                image_height,
                act,
                cx,
            )))
            .child(
                div()
                    .mt(px(12.))
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .mt(px(vrcx_0_native_kit::theme::baseline_margins(
                                &[(20., 26.), (text::BASE, text::BASE_LINE)],
                                cx,
                            )[0]))
                            .min_w_0()
                            .truncate()
                            .text_size(px(20.))
                            .line_height(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(foreground)
                            .child(lead_name),
                    )
                    .child(
                        div()
                            .flex_none()
                            .mt(px(vrcx_0_native_kit::theme::baseline_margins(
                                &[(20., 26.), (text::BASE, text::BASE_LINE)],
                                cx,
                            )[1]))
                            .flex()
                            .items_start()
                            .font_features(text_features(&["tnum"]))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(text::BASE))
                            .line_height(px(text::BASE_LINE))
                            .text_color(foreground)
                            .child(hours(lead.minutes as f64))
                            .child(
                                div()
                                    .mt(px(vrcx_0_native_kit::theme::baseline_margins(
                                        &[(text::BASE, text::BASE_LINE), (text::XS, text::XS_LINE)],
                                        cx,
                                    )[1]))
                                    .text_size(px(text::XS))
                                    .line_height(px(text::XS_LINE))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(muted)
                                    .child(hours_unit.clone()),
                            ),
                    ),
            )
            .child(
                div()
                    .mt(px(4.))
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .font_features(text_features(&["tnum"]))
                    .text_color(muted)
                    .child(t_count(
                        "view.activity.worlds.visit_count",
                        lead.visit_count,
                        &[("count", lead.visit_count.to_string())],
                        cx,
                    )),
            );
        let lead_el = self.world_hover(
            "lead",
            &lead.world_id,
            &lead.world_name,
            Side::Bottom,
            lead_trigger,
        );

        // The next eight as a grid of squares.
        let per_row = if viewport >= 1280. { 8 } else { 4 };
        let gap = 8.;
        let side = if width > 0. {
            ((width - gap * (per_row as f32 - 1.)) / per_row as f32)
                .floor()
                .max(0.)
        } else {
            0.
        };
        let shown: Vec<_> = rest.iter().take(GRID_THUMBS).collect();
        let mut grid = div().mt(px(16.)).flex().flex_col().gap(px(gap));
        for chunk in shown.chunks(per_row) {
            let mut row = div().flex().gap(px(gap));
            for item in chunk {
                let name = self.world_name(&item.world_id, &item.world_name, cx);
                let url = self.world_picture(&item.world_id, false, cx);
                let trigger = div()
                    .id(SharedString::from(format!(
                        "act-world-grid-{}",
                        item.world_id
                    )))
                    .flex_none()
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.8))
                    .on_click(open_world(item.world_id.clone(), name))
                    .child(thumb(&url, "image", side, side, act, cx));
                row = row.child(div().flex_none().child(self.world_hover(
                    "grid",
                    &item.world_id,
                    &item.world_name,
                    Side::Right,
                    trigger,
                )));
            }
            grid = grid.child(row);
        }

        let body = div()
            .relative()
            .w_full()
            .child(probe)
            .child(lead_el)
            .children((!shown.is_empty()).then_some(grid))
            .into_any_element();

        // The ranking behind the fold.
        let mut list = div().flex().flex_col();
        for (index, row) in rest.iter().enumerate() {
            let name = self.world_name(&row.world_id, &row.world_name, cx);
            let url = self.world_picture(&row.world_id, false, cx);
            let ranked_row = rank_row(
                RankRow {
                    id: SharedString::from(format!("act-world-rank-{}", row.world_id)),
                    index: index + 1,
                    leading: thumb(&url, "image", 36., 36., act, cx),
                    title: name.clone().into(),
                    secondary: Some(t_count(
                        "view.activity.worlds.visit_count",
                        row.visit_count,
                        &[("count", row.visit_count.to_string())],
                        cx,
                    )),
                    primary: format!("{}{hours_unit}", hours(row.minutes as f64)).into(),
                },
                open_world(row.world_id.clone(), name),
                act,
                cx,
            );
            list = list.child(self.world_hover(
                "rank",
                &row.world_id,
                &row.world_name,
                Side::Right,
                ranked_row,
            ));
        }

        let aside = (!home.is_empty()).then(|| {
            option_toggle(
                "act-show-home",
                t("view.activity.worlds.show_home", cx),
                self.show_home,
                move |next, _, cx| this.update(cx, |page, cx| page.set_show_home(next, cx)),
            )
        });
        let spec = ExhibitSpec {
            label: t("view.activity.section.top_worlds", cx),
            caption: Some(
                div()
                    .child(t_count(
                        "view.activity.worlds.total",
                        view.worlds.distinct_count,
                        &[("count", view.worlds.distinct_count.to_string())],
                        cx,
                    ))
                    .into_any_element(),
            ),
            aside,
            detail_label: t("view.activity.worlds.open_ranking", cx),
            detail: Some(list.into_any_element()),
            body: Some(body),
            ..ExhibitSpec::default()
        };
        let toggle = self.toggler("worlds", cx);
        Some(exhibit(
            "worlds",
            spec,
            self.open.contains("worlds"),
            toggle,
            act,
            cx,
        ))
    }

    /// `WorldHoverCard`: wraps `trigger` in the world's hover card when its
    /// summary is known (`seedOf`: no summary, no card).
    fn world_hover(
        &self,
        kind: &'static str,
        world_id: &str,
        row_name: &str,
        side: Side,
        trigger: impl IntoElement,
    ) -> AnyElement {
        let info = self.worlds.get(world_id);
        // `useActivityWorldNames`' `resolveMissingEntities`: no local
        // summary, so the card resolves the world's remote profile
        // (`getWorldProfile`) when it first opens.
        if info.is_none() && world_id.is_empty() {
            return trigger.into_any_element();
        }
        let name = match info {
            Some(info) if !info.name.is_empty() => info.name.clone(),
            _ => row_name.to_string(),
        };
        WorldCard {
            id: SharedString::from(format!("act-world-card-{kind}-{world_id}")).into(),
            world_id: world_id.to_string(),
            name,
            image: info.map(|i| i.image.clone()).unwrap_or_default(),
            side,
            trigger: trigger.into_any_element(),
            remote: info.is_none(),
        }
        .into_any_element()
    }

    // -------------------------------------------------------- People

    /// A person as a clickable row's trigger inside a user hover card.
    fn open_user_handler(
        user_id: String,
        name: String,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        move |_, window, cx| actions::open_user((user_id.clone(), name.clone()), window, cx)
    }

    fn people_exhibit(
        &mut self,
        view: &ActivityPageView,
        act: &Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let people = &view.people;
        let (lead, rest) = people.companions.split_first()?;
        let this = cx.entity();
        let p = theme(cx).palette().clone();
        let (foreground, muted) = (p.get("foreground"), p.get("muted-foreground"));
        let order = self.order;
        let pending = people.order != order;
        let hours_unit = t("view.activity.unit.hours", cx).to_string();
        let wide = css(window.viewport_size().width) >= 640.;
        let value_of = |row: &ActivityPageCompanionRow| {
            if order == ActivityCompanionOrder::Days {
                row.co_days
            } else {
                row.minutes
            }
        };
        let lead_value = value_of(lead);

        let aside = option_segmented(
            "act-people-order",
            vec![
                t("view.activity.people.order_minutes", cx),
                t("view.activity.people.order_days", cx),
            ],
            usize::from(order == ActivityCompanionOrder::Days),
            move |index, _, cx| {
                let next = if index == 1 {
                    ActivityCompanionOrder::Days
                } else {
                    ActivityCompanionOrder::Minutes
                };
                this.update(cx, |page, cx| page.set_order(next, cx));
            },
        );

        let body = if pending {
            // `PeopleSkeleton`.
            let block = |w: f32, h: f32| div().h(px(h)).w(px(w)).rounded(px(4.)).bg(act.track);
            let mut skeleton = div().flex().flex_col().child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(div().size(px(64.)).rounded_full().bg(act.track))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(block(160., 20.))
                            .child(block(112., 12.)),
                    ),
            );
            let mut rows = div()
                .mt(px(16.))
                .pt(px(16.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .border_t_1()
                .border_color(act.edge);
            for _ in rest {
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(8.))
                        .child(div().size(px(28.)).rounded_full().bg(act.track))
                        .child(div().flex_1().h(px(12.)).rounded(px(4.)).bg(act.track))
                        .child(block(64., 12.))
                        .child(block(48., 12.)),
                );
            }
            skeleton = skeleton.child(rows);
            skeleton.into_any_element()
        } else {
            let lead_name = name_or_id(&lead.display_name, &lead.user_id);
            let lead_el = UserHoverCard::new(
                SharedString::from(format!("act-people-lead-hc-{}", lead.user_id)),
                lead.user_id.clone(),
                div()
                    .id(SharedString::from(format!(
                        "act-people-lead-{}",
                        lead.user_id
                    )))
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .w_full()
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.85))
                    .on_click(Self::open_user_handler(
                        lead.user_id.clone(),
                        lead.display_name.clone(),
                    ))
                    .child(face(&self.face_url(&lead.user_id, cx), 64., act, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(20.))
                                    .line_height(px(26.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(foreground)
                                    .child(lead_name),
                            )
                            .child(
                                div()
                                    .mt(px(6.))
                                    .text_size(px(text::XS))
                                    .line_height(px(text::XS_LINE))
                                    .font_features(text_features(&["tnum"]))
                                    .text_color(muted)
                                    .child(t_with(
                                        "view.activity.people.lead_caption",
                                        &[
                                            ("days", lead.co_days.to_string()),
                                            ("hours", hours(lead.minutes as f64)),
                                        ],
                                        cx,
                                    )),
                            ),
                    ),
            )
            .side(Side::Bottom);
            let mut body = div().flex().flex_col().child(lead_el);
            if !rest.is_empty() {
                let mut list = div()
                    .mt(px(16.))
                    .pt(px(8.))
                    .flex()
                    .flex_col()
                    .border_t_1()
                    .border_color(act.edge);
                for row in rest {
                    list = list.child(self.person_row(
                        row,
                        lead_value,
                        value_of(row),
                        order,
                        wide,
                        &hours_unit,
                        28.,
                        None,
                        act,
                        cx,
                    ));
                }
                body = body.child(list);
            }
            body.into_any_element()
        };

        let footer = (!pending)
            .then(|| self.fading_list(view, act, cx))
            .flatten();
        let spec = ExhibitSpec {
            label: t("view.activity.section.companions", cx),
            caption: Some(
                div()
                    .child(t_count(
                        "view.activity.people.encountered_total",
                        people.encountered_count,
                        &[("count", people.encountered_count.to_string())],
                        cx,
                    ))
                    .into_any_element(),
            ),
            aside: Some(aside),
            body: Some(body),
            footer,
            ..ExhibitSpec::default()
        };
        // The people exhibit has no detail fold; the fading list owns its own.
        let toggle = self.toggler("people", cx);
        Some(exhibit("people", spec, false, toggle, act, cx))
    }

    /// One companion row: the face, the name (with `subline`), the share
    /// bar, the days and the hours; the sorted-by column in the stronger
    /// colour.
    #[allow(clippy::too_many_arguments)]
    fn person_row(
        &self,
        row: &ActivityPageCompanionRow,
        lead_value: i64,
        value: i64,
        order: ActivityCompanionOrder,
        wide: bool,
        hours_unit: &str,
        face_size: f32,
        subline: Option<AnyElement>,
        act: &Act,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let (foreground, muted) = (p.get("foreground"), p.get("muted-foreground"));
        let share = if lead_value > 0 {
            ((value as f64 / lead_value as f64 * 100.).round()).max(2.) as f32
        } else {
            0.
        };
        let track = act.track;
        let name = name_or_id(&row.display_name, &row.user_id);
        let by_days = order == ActivityCompanionOrder::Days;
        let strangers = subline.is_some();
        UserHoverCard::new(
            SharedString::from(format!("act-person-hc-{}-{}", face_size, row.user_id)),
            row.user_id.clone(),
            div()
                .id(SharedString::from(format!(
                    "act-person-{}-{}",
                    face_size, row.user_id
                )))
                .flex()
                .items_center()
                .gap(px(12.))
                .w_full()
                .min_h(px(if strangers { 56. } else { 0. }))
                .px(px(8.))
                .py(px(6.))
                .cursor_pointer()
                .hover(move |s| s.bg(track))
                .on_click(Self::open_user_handler(
                    row.user_id.clone(),
                    row.display_name.clone(),
                ))
                .child(face(&self.face_url(&row.user_id, cx), face_size, act, cx))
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
                                .text_color(foreground)
                                .child(name),
                        )
                        .children(subline),
                )
                .children(wide.then(|| {
                    div()
                        .flex_none()
                        .w(px(64.))
                        .h(px(4.))
                        .bg(track)
                        .child(div().h_full().w(relative(share / 100.)).bg(act.heat[2]))
                }))
                .child(
                    div()
                        .flex_none()
                        .w(px(64.))
                        .flex()
                        .justify_end()
                        .text_size(px(text::XS))
                        .font_features(text_features(&["tnum"]))
                        .font_weight(if by_days || strangers {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if by_days || strangers {
                            foreground
                        } else {
                            muted
                        })
                        .child(t_count(
                            "view.activity.people.co_days",
                            row.co_days,
                            &[("count", row.co_days.to_string())],
                            cx,
                        )),
                )
                .child(
                    div()
                        .flex_none()
                        .w(px(64.))
                        .flex()
                        .justify_end()
                        .text_size(px(text::XS))
                        .font_features(text_features(&["tnum"]))
                        .font_weight(if !by_days && !strangers {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if !by_days && !strangers {
                            foreground
                        } else {
                            muted
                        })
                        .child(format!("{}{hours_unit}", hours(row.minutes as f64))),
                ),
        )
        .into_any_element()
    }

    /// `ActivityFadingList`: people with less overlap than before, behind
    /// a fold.
    fn fading_list(
        &mut self,
        view: &ActivityPageView,
        act: &Act,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let rows: Vec<_> = view
            .people
            .fading
            .iter()
            .filter(|r| r.drop_percent >= MIN_DROP_PERCENT)
            .take(FADING_ROWS)
            .collect();
        if rows.is_empty() {
            return None;
        }
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let foreground = p.get("foreground");
        let open = self.open.contains("fading");
        let prefs = date_prefs(self.session.read(cx));
        let track = act.track;
        let toggle = self.toggler("fading", cx);
        let mut el = div()
            .mt(px(16.))
            .pt(px(12.))
            .border_t_1()
            .border_color(act.edge)
            .flex()
            .flex_col()
            .child(
                div()
                    .id("act-fading-toggle")
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(muted)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(foreground))
                    .on_click(toggle)
                    .child(t("view.activity.people.fading_title", cx))
                    .child(icon(
                        if open { "chevron-up" } else { "chevron-down" },
                        16.,
                        act.accent,
                    )),
            );
        if open {
            let mut list = div().pt(px(12.)).flex().flex_col().child(
                div()
                    .pb(px(8.))
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(muted)
                    .child(t("view.activity.people.fading_caveat", cx)),
            );
            for row in rows {
                let name = name_or_id(&row.display_name, &row.user_id);
                let date = format_date_filter_or_fallback(
                    &row.last_seen_together,
                    DateFilter::Short,
                    &prefs,
                    "-",
                    "-",
                );
                list = list.child(UserHoverCard::new(
                    SharedString::from(format!("act-fading-hc-{}", row.user_id)),
                    row.user_id.clone(),
                    div()
                        .id(SharedString::from(format!("act-fading-{}", row.user_id)))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .w_full()
                        .px(px(8.))
                        .py(px(6.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(track))
                        .on_click(Self::open_user_handler(
                            row.user_id.clone(),
                            row.display_name.clone(),
                        ))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(text::SM))
                                .text_color(muted)
                                .child(name),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(text::XS))
                                .font_features(text_features(&["tnum"]))
                                .text_color(muted)
                                .child(t_with(
                                    "view.activity.people.fading_last_seen",
                                    &[("date", date)],
                                    cx,
                                )),
                        ),
                ));
            }
            el = el.child(list);
        }
        Some(el.into_any_element())
    }

    // -------------------------------------------------------- Strangers

    fn strangers_exhibit(
        &mut self,
        view: &ActivityPageView,
        act: &Act,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = &view.people.strangers;
        let lead_days = rows.first().map_or(0, |r| r.co_days);
        let hours_unit = t("view.activity.unit.hours", cx).to_string();
        let mut list = div().flex().flex_col();
        for row in rows {
            let mutuals = self.mutuals_line(&row.user_id, act, cx);
            list = list.child(self.person_row(
                row,
                lead_days,
                row.co_days,
                ActivityCompanionOrder::Days,
                true,
                &hours_unit,
                36.,
                mutuals,
                act,
                cx,
            ));
        }
        let spec = ExhibitSpec {
            label: t("view.activity.section.strangers", cx),
            caption: Some(
                div()
                    .child(t("view.activity.people.strangers_caption", cx))
                    .into_any_element(),
            ),
            body: Some(list.into_any_element()),
            ..ExhibitSpec::default()
        };
        let toggle = self.toggler("strangers", cx);
        exhibit("strangers", spec, false, toggle, act, cx)
    }

    /// `StrangerMutuals`: up to three faces and two names of the mutual
    /// friends, with the count behind a tooltip.
    fn mutuals_line(&self, user_id: &str, act: &Act, cx: &mut Context<Self>) -> Option<AnyElement> {
        let friends = self.mutuals.get(user_id)?.as_ref()?;
        if friends.is_empty() {
            return None;
        }
        let muted = muted_text(cx);
        let endpoint = self.session.read(cx).endpoint.clone();
        let names = friends
            .iter()
            .take(MUTUAL_NAME_LIMIT)
            .map(|f| f.1.as_str())
            .collect::<Vec<_>>()
            .join(&t("user_hover_card.name_separator", cx));
        let more = friends.len().saturating_sub(MUTUAL_NAME_LIMIT);
        let tip = t_count(
            "user_hover_card.mutual_friends",
            friends.len() as i64,
            &[("count", friends.len().to_string())],
            cx,
        );
        let faces = friends
            .iter()
            .take(MUTUAL_AVATAR_LIMIT)
            .enumerate()
            .map(|(i, f)| {
                div().when(i > 0, |el| el.ml(px(-4.))).child(face(
                    &image_url(&f.2, 64, &endpoint),
                    16.,
                    act,
                    cx,
                ))
            })
            .collect::<Vec<_>>();
        Some(
            hint_tooltip(
                SharedString::from(format!("act-mutual-{user_id}")),
                div()
                    .mt(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .child(div().flex().flex_none().children(faces))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(text::XS))
                            .text_color(muted)
                            .child(if more > 0 {
                                format!("{names} +{more}")
                            } else {
                                names
                            }),
                    ),
                tip,
            )
            .into_any_element(),
        )
    }

    // -------------------------------------------------------- Access

    fn access_exhibit(
        &mut self,
        view: &ActivityPageView,
        act: &Act,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let total: i64 = view.access_split.iter().map(|s| s.minutes).sum();
        let visible = visible_access_slices(&view.access_split);
        let lead = visible.first()?;
        if total <= 0 {
            return None;
        }
        let p = theme(cx).palette().clone();
        let (foreground, muted) = (p.get("foreground"), p.get("muted-foreground"));
        let hours_unit = t("view.activity.unit.hours", cx).to_string();
        let tints = [
            act.heat[4],
            act.heat[3],
            act.heat[2],
            act.heat[1],
            act.heat[0],
            act.heat_min,
        ];
        let mut body = div().flex().flex_col().gap(px(10.));
        for (index, slice) in visible.iter().enumerate() {
            let share = access_share(slice.minutes, total);
            let tint = tints[index.min(tints.len() - 1)];
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_none()
                            .w(px(80.))
                            .truncate()
                            .text_size(px(text::XS))
                            .font_weight(if index == 0 {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if index == 0 { foreground } else { muted })
                            .child(t(&access_bucket_label_key(&slice.access), cx)),
                    )
                    .child(
                        div().flex_1().min_w_0().h(px(6.)).bg(act.track).child(
                            div()
                                .h_full()
                                .w(relative(share.max(1) as f32 / 100.))
                                .bg(tint),
                        ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(32.))
                            .flex()
                            .justify_end()
                            .text_size(px(text::XS))
                            .font_features(text_features(&["tnum"]))
                            .text_color(foreground)
                            .child(format!("{share}%")),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(80.))
                            .flex()
                            .justify_end()
                            .text_size(px(text::XS))
                            .font_features(text_features(&["tnum"]))
                            .text_color(muted)
                            .child(format!("{}{hours_unit}", hours(slice.minutes as f64))),
                    ),
            );
        }
        let spec = ExhibitSpec {
            label: t("view.activity.section.instance_types", cx),
            headline: Some(t(&access_bucket_label_key(&lead.access), cx).to_string()),
            body: Some(body.into_any_element()),
            ..ExhibitSpec::default()
        };
        let toggle = self.toggler("access", cx);
        Some(exhibit("access", spec, false, toggle, act, cx))
    }

    // -------------------------------------------------------- Avatars

    fn avatars_exhibit(&mut self, act: &Act, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (lead, rest) = self.avatars.split_first()?;
        let p = theme(cx).palette().clone();
        let (foreground, muted) = (p.get("foreground"), p.get("muted-foreground"));
        let hours_unit = t("view.activity.unit.hours", cx).to_string();
        let ms_hours = |ms: i64| format!("{:.1}", ms as f64 / 3_600_000.);
        let name_of = |name: &str, cx: &App| -> String {
            if name.is_empty() {
                t("browse_history.unknown.avatar", cx).to_string()
            } else {
                name.to_string()
            }
        };
        let open = |id: String, title: String| {
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                actions::open_avatar(
                    AvatarTarget {
                        avatar_id: id.clone(),
                        title: title.clone(),
                        seed: None,
                    },
                    window,
                    cx,
                );
            }
        };
        let lead_url = if lead.thumbnail_image_url.is_empty() {
            &lead.image_url
        } else {
            &lead.thumbnail_image_url
        };
        let lead_name = name_of(&lead.name, cx);
        let body = div()
            .id(SharedString::from(format!(
                "act-avatar-lead-{}",
                lead.avatar_id
            )))
            .flex()
            .items_center()
            .gap(px(16.))
            .w_full()
            .cursor_pointer()
            .hover(|s| s.opacity(0.85))
            .on_click(open(lead.avatar_id.clone(), lead.name.clone()))
            .child(thumb(lead_url, "shirt", 64., 64., act, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(20.))
                            .line_height(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(foreground)
                            .child(lead_name),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .text_size(px(text::XS))
                            .line_height(px(text::XS_LINE))
                            .font_features(text_features(&["tnum"]))
                            .text_color(muted)
                            .child(format!("{}{hours_unit}", ms_hours(lead.time_spent))),
                    ),
            )
            .into_any_element();
        let mut list = div().flex().flex_col();
        for (index, row) in rest.iter().enumerate() {
            list = list.child(rank_row(
                RankRow {
                    id: SharedString::from(format!("act-avatar-rank-{}", row.avatar_id)),
                    index: index + 1,
                    leading: thumb(&row.thumbnail_image_url, "shirt", 36., 36., act, cx),
                    title: name_of(&row.name, cx).into(),
                    secondary: None,
                    primary: format!("{}{hours_unit}", ms_hours(row.time_spent)).into(),
                },
                open(row.avatar_id.clone(), row.name.clone()),
                act,
                cx,
            ));
        }
        let spec = ExhibitSpec {
            label: t("view.activity.section.avatars", cx),
            caption: Some(
                div()
                    .child(t("view.activity.avatars.all_time", cx))
                    .into_any_element(),
            ),
            detail_label: t("view.activity.worlds.open_ranking", cx),
            detail: Some(list.into_any_element()),
            body: Some(body),
            ..ExhibitSpec::default()
        };
        let toggle = self.toggler("avatars", cx);
        Some(exhibit(
            "avatars",
            spec,
            self.open.contains("avatars"),
            toggle,
            act,
            cx,
        ))
    }
}

// ------------------------------------------------------------ World card

/// `WorldHoverCardSeed`'s author and description, read from the local
/// world summary when the card first opens.
#[derive(Default)]
struct WorldCardState {
    requested: bool,
    author: String,
    description: String,
    /// The remote profile's name and picture (`remote` cards only).
    name: String,
    image: String,
}

/// `WorldHoverCard` (`world-hover-card/WorldHoverCard.tsx`): opens 500ms
/// after the pointer rests on the trigger, closes 120ms after it leaves,
/// `w-64 p-0`, 8px from the trigger.
#[derive(IntoElement)]
struct WorldCard {
    id: gpui::ElementId,
    world_id: String,
    name: String,
    image: String,
    side: Side,
    trigger: AnyElement,
    /// No local summary: fetch the remote world profile on first open.
    remote: bool,
}

impl RenderOnce for WorldCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state((self.id.clone(), "world-card"), cx, |_, _| {
            WorldCardState::default()
        });
        let (world_id, name, image, remote) = (self.world_id, self.name, self.image, self.remote);
        HoverCard::new(self.id, self.trigger)
            .side(self.side)
            .align(Align::Center)
            .side_offset(8.)
            .delays(
                std::time::Duration::from_millis(500),
                std::time::Duration::from_millis(120),
            )
            .width(256.)
            .padding(0.)
            .content(move |_, cx| {
                let first = !state.read(cx).requested;
                if first {
                    state.update(cx, |s, _| s.requested = true);
                    if remote {
                        load_remote_world_card(&state, world_id.clone(), cx);
                    } else {
                        load_world_card(&state, world_id.clone(), cx);
                    }
                }
                let s = state.read(cx);
                let (author, description) = (s.author.clone(), s.description.clone());
                if remote && !s.name.trim().is_empty() {
                    // `summary.name || row.worldName`.
                    let (name, image) = (s.name.clone(), s.image.clone());
                    return world_card_content(&name, &image, &author, &description, cx);
                }
                let image = if remote {
                    s.image.clone()
                } else {
                    image.clone()
                };
                world_card_content(&name, &image, &author, &description, cx)
            })
    }
}

fn session_backend(cx: &App) -> Option<crate::backend::Backend> {
    cx.try_global::<crate::entity::AppSession>()
        .and_then(|session| session.0.read(cx).backend.clone())
}

/// The summary's author and description (`useActivityWorldNames`' seed).
fn load_world_card(state: &Entity<WorldCardState>, world_id: String, cx: &mut App) {
    let Some(backend) = session_backend(cx) else {
        return;
    };
    let state = state.clone();
    cx.spawn(async move |cx| {
        let id = world_id.clone();
        let row = backend
            .call(move |h| h.local_data().world_summaries_get(vec![id]).ok())
            .await
            .flatten()
            .and_then(|mut rows| rows.remove(&world_id));
        if let Some(row) = row {
            cx.update(|cx| {
                state.update(cx, |s, _| {
                    s.author = row.author_name.trim().to_string();
                    s.description = row.description.trim().to_string();
                });
                cx.refresh_windows();
            });
        }
    })
    .detach();
}

/// `worldProfileRepository.getWorldProfile({ worldId })` for a world with
/// no local summary: its name, picture, author and description.
fn load_remote_world_card(state: &Entity<WorldCardState>, world_id: String, cx: &mut App) {
    let Some(backend) = session_backend(cx) else {
        return;
    };
    let state = state.clone();
    cx.spawn(async move |cx| {
        let found = backend
            .call_async(move |h| async move {
                let input = vrcx_0_runtime_host_desktop::local_data::WorldGetInput {
                    world_id,
                    force: false,
                    full: false,
                };
                let response = h.local_data().world_get(input).await.ok()?;
                let json: serde_json::Value = serde_json::from_str(&response.data).ok()?;
                let text = |k: &str| {
                    json.get(k)
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string()
                };
                let image = Some(text("imageUrl"))
                    .filter(|u| !u.is_empty())
                    .unwrap_or_else(|| text("thumbnailImageUrl"));
                Some((text("name"), image, text("authorName"), text("description")))
            })
            .await
            .flatten();
        if let Some((name, image, author, description)) = found {
            cx.update(|cx| {
                state.update(cx, |s, _| {
                    s.name = name;
                    s.image = image;
                    s.author = author;
                    s.description = description;
                });
                cx.refresh_windows();
            });
        }
    })
    .detach();
}

/// `WorldHoverCardContent`.
fn world_card_content(
    name: &str,
    image: &str,
    author: &str,
    description: &str,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let name = name.trim();
    let placeholder = || {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(icon("image", 24., muted))
    };
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .w_full()
                .h(px(144.))
                .overflow_hidden()
                .bg(p.get("muted"))
                .child(if image.is_empty() {
                    placeholder().into_any_element()
                } else {
                    RemoteImage::new(image.to_string())
                        .size_hint(256.)
                        .fallback(placeholder())
                        .into_any_element()
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .p(px(12.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.get("foreground"))
                        .child(if name.is_empty() {
                            t("dashboard.widget.unknown_world", cx).to_string()
                        } else {
                            name.to_string()
                        }),
                )
                .when(!author.is_empty(), |el| {
                    el.child(
                        div()
                            .truncate()
                            .text_size(px(text::XS))
                            .text_color(muted)
                            .child(author.to_string()),
                    )
                })
                .when(!description.is_empty(), |el| {
                    el.child(
                        div()
                            .mt(px(4.))
                            .line_clamp(3)
                            .text_size(px(text::XS))
                            .line_height(px(text::XS * 1.625))
                            .text_color(muted)
                            .child(description.to_string()),
                    )
                }),
        )
        .into_any_element()
}
