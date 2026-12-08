//! The Visit history tab: `DialogInstanceHistoryList` (`variant="world"`)
//! over `previousInstances` (`getPreviousInstancesByWorldId`).
//!
//! Reduced: the instance history dialog's own list (search, creator
//! column, launch / invite buttons, delete, details panel) is private to
//! `dialogs/instance_history`, so this lists the newest visits (date,
//! instance, time) and opens each one's details in that dialog
//! (`showExactPreviousInstanceInfo`). See the report for the embedding
//! change that would replace it.

use gpui::{div, prelude::*, px, AnyElement, App, Context, FontWeight};
use vrcx_0_native_kit::dates::{
    format_date_time, time_to_text, DateOptions, MonthStyle, Numeric, TimeUnitLabels,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::Empty;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::WorldDialog;
use crate::entity::actions::previous_instances;
use crate::entity::text::date_prefs;
use crate::roster::Place;
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;

/// `DIALOG_INSTANCE_HISTORY_LIMIT`.
const LIMIT: usize = 50;

/// `ROW_DATE_FORMAT`.
const ROW_DATE_FORMAT: DateOptions = DateOptions::new()
    .year(Numeric::Numeric)
    .month(MonthStyle::TwoDigit)
    .day(Numeric::TwoDigit)
    .hour(Numeric::TwoDigit)
    .minute(Numeric::TwoDigit);

/// `WorldDialogTabPanels`' `visit-history` tab.
pub(super) fn visit_history_tab(d: &WorldDialog, cx: &mut Context<WorldDialog>) -> AnyElement {
    let cx: &mut App = cx;
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let mut rows: Vec<_> = d.previous.iter().collect();
    rows.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    let total = rows.len();
    let body: AnyElement = if rows.is_empty() {
        Empty::new(t("dialog.previous_instances.empty.no_instance_records", cx))
            .bordered()
            .min_h(px(160.))
            .into_any_element()
    } else {
        let prefs = date_prefs(d.session.read(cx));
        let shown: Vec<AnyElement> = rows
            .iter()
            .take(LIMIT)
            .enumerate()
            .map(|(i, row)| {
                let place = Place::parse(&row.location);
                let date =
                    format_date_time(row.created_at.as_str(), &ROW_DATE_FORMAT, &prefs, None, "");
                let instance = if place.instance_id.is_empty() {
                    row.location.clone()
                } else {
                    format!("#{} {}", place.instance_name, place.access_type_name)
                        .trim()
                        .to_string()
                };
                let time = if row.time > 0 {
                    time_to_text(row.time as f64, false, &TimeUnitLabels::default(), " ")
                } else {
                    "\u{2014}".into()
                };
                let (location, world_name) = (row.location.clone(), row.world_name.clone());
                div()
                    .id(("world-visit-row", i))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .h(px(36.))
                    .px(px(12.))
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .border_b_1()
                    .border_color(p.alpha("border", 40.))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.alpha("muted", 50.)))
                    .on_click(move |_, window, cx| {
                        previous_instances((location.clone(), world_name.clone(), true), window, cx)
                    })
                    .child(div().w(px(144.)).flex_none().truncate().child(date))
                    .child(div().flex_1().min_w_0().truncate().child(instance))
                    .child(
                        div()
                            .w(px(64.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .text_color(muted)
                            .child(time),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .border_1()
            .border_color(p.get("border"))
            .rounded(radius_md())
            .child(div().children(shown))
            .into_any_element()
    };
    entity_dialog_tab_content("world-dialog-visit-history")
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .text_size(px(text::XS))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(muted)
                        .child(t_with(
                            "dialog.previous_instances.label.recorded_instance_visits_count",
                            &[("count", total.to_string())],
                            cx,
                        )),
                )
                .child(body)
                .when(total > LIMIT, |el| {
                    el.child(
                        div()
                            .text_size(px(text::XS))
                            .text_color(muted)
                            .child(t_with(
                                "dialog.previous_instances.label.showing_recent_count",
                                &[("count", LIMIT.to_string())],
                                cx,
                            )),
                    )
                }),
        )
        .into_any_element()
}
