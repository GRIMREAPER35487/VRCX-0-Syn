//! The table view: `MyAvatarsColumns.tsx` and `MyAvatarsTableView.tsx`.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, Context, Entity, FontWeight, SharedString};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::data_table::{Column, DataTable};
use vrcx_0_native_kit::dates::{time_to_text, DateFilter, TimeUnitLabels};
use vrcx_0_native_kit::i18n::{t, t_count};
use vrcx_0_native_kit::overlay::{Align, DropdownMenu};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme, Palette};

use super::model::{compare_by, performance_label, performance_rating, tags_text, Avatar};
use super::parts::{
    action_entries, disabled_for, name_cell, open_details, platform_badges, tag_list,
    visibility_indicator, Dispatch,
};
use super::{current_avatar_id, Busy, MyAvatarsPage};
use crate::entity::text::TimestampText;
use crate::session::Session;

/// `DATA_TABLE_EMPTY_VALUE`.
const EMPTY: &str = "-";

fn sortable(column: Column<Avatar>, id: &'static str) -> Column<Avatar> {
    column.compare(move |a, b| compare_by(id, a, b))
}

/// `useMyAvatarsColumns`, in `MY_AVATARS_COLUMN_IDS` order.
pub(super) fn columns(
    session: &Entity<Session>,
    busy: &Rc<RefCell<Busy>>,
    dispatch: &Dispatch,
    cx: &mut Context<MyAvatarsPage>,
) -> Vec<Column<Avatar>> {
    let perf = |id: &'static str, label: &str, size: f32, min: f32, platform: &'static str| {
        sortable(
            Column::new(id, label.to_string(), size, move |r: &Avatar| {
                SharedString::from(performance_rating(&r.packages, platform))
            })
            .min(min)
            .cell(move |row, _, _, _| {
                div()
                    .truncate()
                    .child(performance_label(&performance_rating(
                        &row.packages,
                        platform,
                    )))
                    .into_any_element()
            }),
            id,
        )
    };
    let date = |id: &'static str, label: &str, pick: fn(&Avatar) -> &str| {
        sortable(
            Column::new(id, label.to_string(), 170., move |r: &Avatar| {
                SharedString::from(pick(r).to_string())
            })
            .min(130.)
            .desc_first()
            .cell(move |row, _, _, _| {
                let value = pick(row);
                if value.is_empty() {
                    return div().child(EMPTY).into_any_element();
                }
                TimestampText::new(format!("my-av-{id}-{}", row.id), value.to_string())
                    .format(DateFilter::Long)
                    .into_any_element()
            }),
            id,
        )
    };
    let (menu_session, menu_busy, menu_dispatch) =
        (session.clone(), busy.clone(), dispatch.clone());
    vec![
        sortable(
            Column::new(
                "name",
                t("dialog.avatar.info.name", cx),
                240.,
                |r: &Avatar| SharedString::from(r.name.clone()),
            )
            .min(160.)
            .fixed()
            .primary()
            .cell(|row, _, window, cx| name_cell(row, window, cx)),
            "name",
        ),
        sortable(
            Column::new(
                "customTags",
                t("dialog.avatar.info.tags", cx),
                180.,
                |r: &Avatar| SharedString::from(tags_text(r)),
            )
            .min(120.)
            .cell(|row, _, _, cx| {
                tag_list(&format!("my-av-tags-{}", row.id), &row.tags, cx)
                    .unwrap_or_else(|| div().into_any_element())
            }),
            "customTags",
        ),
        Column::new(
            "platforms",
            t("dialog.avatar.info.platform", cx),
            90.,
            |r: &Avatar| SharedString::from(if r.packages.is_empty() { "0" } else { "1" }),
        )
        .min(78.)
        .unsortable()
        .cell(|row, _, _, cx| platform_badges(&format!("my-av-plat-{}", row.id), row, cx)),
        sortable(
            Column::new(
                "visibility",
                t("dialog.avatar.info.visibility", cx),
                96.,
                |r: &Avatar| SharedString::from(r.release_status.clone()),
            )
            .min(82.)
            .cell(|row, _, _, cx| visibility_indicator(row.is_public(), cx)),
            "visibility",
        ),
        sortable(
            Column::new(
                "timeSpent",
                t("dialog.avatar.info.time_spent", cx),
                116.,
                |r: &Avatar| SharedString::from(format!("{:020.0}", r.time_spent)),
            )
            .min(104.)
            .desc_first()
            .cell(|row, _, _, _| {
                let value = if row.time_spent > 0. {
                    time_to_text(row.time_spent, false, &TimeUnitLabels::default(), " ")
                } else {
                    EMPTY.to_string()
                };
                div()
                    .flex()
                    .justify_end()
                    .w_full()
                    .child(value)
                    .into_any_element()
            }),
            "timeSpent",
        ),
        sortable(
            Column::new(
                "version",
                t("dialog.avatar.info.version", cx),
                80.,
                |r: &Avatar| SharedString::from(format!("{:020}", r.version.unwrap_or(0))),
            )
            .min(64.)
            .desc_first()
            .cell(|row, _, _, _| {
                let value = row
                    .version
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| EMPTY.to_string());
                div()
                    .flex()
                    .justify_end()
                    .w_full()
                    .child(value)
                    .into_any_element()
            }),
            "version",
        ),
        perf(
            "pcPerf",
            &t("dialog.avatar.info.pc_performance", cx),
            140.,
            110.,
            "standalonewindows",
        ),
        perf(
            "androidPerf",
            &t("dialog.avatar.info.android_performance", cx),
            160.,
            130.,
            "android",
        ),
        perf(
            "iosPerf",
            &t("dialog.avatar.info.ios_performance", cx),
            140.,
            110.,
            "ios",
        ),
        date(
            "updated_at",
            &t("dialog.avatar.info.last_updated", cx),
            |r| &r.updated_at,
        )
        .stretch(),
        date("created_at", &t("dialog.avatar.info.created_at", cx), |r| {
            &r.created_at
        }),
        Column::new(
            "actions",
            t("table.import.action", cx),
            80.,
            |r: &Avatar| SharedString::from(r.id.clone()),
        )
        .min(80.)
        .max(80.)
        .unsortable()
        .fixed()
        .always_shown()
        .cell(move |row, _, _, cx| {
            let busy = menu_busy.borrow().is_busy(&row.id);
            let active = !row.id.is_empty() && current_avatar_id(&menu_session, cx) == row.id;
            let entries = action_entries(row, active, disabled_for(row, busy), &menu_dispatch, cx);
            let trigger = Button::new(format!("my-av-more-{}", row.id), "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconXsMd)
                .icon("ellipsis")
                .loading(busy)
                .disabled(busy);
            div()
                .flex()
                .justify_end()
                .child(
                    DropdownMenu::new(format!("my-av-menu-{}", row.id), trigger)
                        .align(Align::End)
                        .fit()
                        .min_width(super::grid::MENU_WIDTH)
                        .entries(entries),
                )
                .into_any_element()
        }),
    ]
}

/// `<Trans>`'s `<b>` tags: the marked text in the foreground, medium.
fn bold_runs(text: &str, p: &Palette) -> Vec<AnyElement> {
    let mut out: Vec<AnyElement> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<b>") {
        if start > 0 {
            out.push(div().child(rest[..start].to_string()).into_any_element());
        }
        let after = &rest[start + 3..];
        let Some(end) = after.find("</b>") else {
            rest = after;
            break;
        };
        out.push(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("foreground"))
                .child(after[..end].to_string())
                .into_any_element(),
        );
        rest = &after[end + 4..];
    }
    if !rest.is_empty() {
        out.push(div().child(rest.to_string()).into_any_element());
    }
    out
}

impl MyAvatarsPage {
    /// `MyAvatarsTableView`.
    pub(super) fn table_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let (striped, compact) = {
            let s = self.session.read(cx);
            (
                s.pref_bool("dataTableStriped", false),
                s.pref_str("tableDensity") == "compact",
            )
        };
        self.table.update(cx, |t, _| t.set_compact(compact));
        let current = current_avatar_id(&self.session, cx);
        let (total, shown) = {
            let t = self.table.read(cx);
            let total = t.rows().len();
            let shown = if t.page_count() <= 1 {
                total
            } else {
                total
                    .saturating_sub(t.page() * self.page_size)
                    .min(self.page_size)
            };
            (total, shown)
        };
        let p = theme(cx).palette().clone();
        let summary = t_count(
            "view.my_avatars.label.showing_summary",
            total as i64,
            &[("shown", shown.to_string()), ("count", total.to_string())],
            cx,
        );
        let (busy, dispatch) = (self.busy.clone(), self.dispatch.clone());
        let selected_id = current.clone();
        DataTable::new("my-avatars-table", &self.table)
            .page_sizes(self.page_sizes.clone())
            .striped(striped)
            .selected(move |row| !row.id.is_empty() && row.id == selected_id)
            .on_row_click(open_details)
            .row_menu(move |row, cx| {
                let working = busy.borrow().is_busy(&row.id);
                action_entries(
                    row,
                    !row.id.is_empty() && row.id == current,
                    disabled_for(row, working),
                    &dispatch,
                    cx,
                )
            })
            .footer_start(
                div()
                    .flex()
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .children(bold_runs(&summary, &p)),
            )
            .page_keys_scope(&self.focus)
            .size_full()
            .into_any_element()
    }
}
