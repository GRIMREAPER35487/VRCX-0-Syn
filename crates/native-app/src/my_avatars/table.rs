//! The table view: `MyAvatarsColumns.tsx` and `MyAvatarsTableView.tsx`.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, Context, Entity, SharedString};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::data_table::{Column, ColumnLabel, DataTable};
use vrcx_0_native_kit::dates::{time_to_text, DateFilter, TimeUnitLabels};
use vrcx_0_native_kit::i18n::t_count;
use vrcx_0_native_kit::overlay::{Align, DropdownMenu};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::model::{compare_by, performance_label, performance_rating, tags_text, Avatar};
use super::parts::{
    action_entries, disabled_for, name_cell, open_details, platform_badges, tag_list,
    visibility_indicator, Dispatch,
};
use super::{current_avatar_id, Busy, MyAvatarsPage};
use crate::entity::table_prefs;
use crate::entity::text::TimestampText;
use crate::session::Session;

/// `DATA_TABLE_EMPTY_VALUE`.
const EMPTY: &str = "-";

/// A right-aligned numeric cell.
fn end_aligned(value: String) -> AnyElement {
    div()
        .flex()
        .justify_end()
        .w_full()
        .child(value)
        .into_any_element()
}

fn sortable(column: Column<Avatar>, id: &'static str) -> Column<Avatar> {
    column.compare(move |a, b| compare_by(id, a, b))
}

/// `useMyAvatarsColumns`, in `MY_AVATARS_COLUMN_IDS` order.
pub(super) fn columns(
    session: &Entity<Session>,
    busy: &Rc<RefCell<Busy>>,
    dispatch: &Dispatch,
) -> Vec<Column<Avatar>> {
    let perf =
        |id: &'static str, label: &'static str, size: f32, min: f32, platform: &'static str| {
            sortable(
                Column::new(id, ColumnLabel::Key(label), size, move |r: &Avatar| {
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
    let date = |id: &'static str, label: &'static str, pick: fn(&Avatar) -> &str| {
        sortable(
            Column::new(id, ColumnLabel::Key(label), 170., move |r: &Avatar| {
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
                ColumnLabel::Key("dialog.avatar.info.name"),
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
                ColumnLabel::Key("dialog.avatar.info.tags"),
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
            ColumnLabel::Key("dialog.avatar.info.platform"),
            90.,
            |r: &Avatar| SharedString::from(if r.packages.is_empty() { "0" } else { "1" }),
        )
        .min(78.)
        .unsortable()
        .cell(|row, _, _, cx| platform_badges(&format!("my-av-plat-{}", row.id), row, cx)),
        sortable(
            Column::new(
                "visibility",
                ColumnLabel::Key("dialog.avatar.info.visibility"),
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
                ColumnLabel::Key("dialog.avatar.info.time_spent"),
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
                end_aligned(value)
            }),
            "timeSpent",
        ),
        sortable(
            Column::new(
                "version",
                ColumnLabel::Key("dialog.avatar.info.version"),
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
                end_aligned(value)
            }),
            "version",
        ),
        perf(
            "pcPerf",
            "dialog.avatar.info.pc_performance",
            140.,
            110.,
            "standalonewindows",
        ),
        perf(
            "androidPerf",
            "dialog.avatar.info.android_performance",
            160.,
            130.,
            "android",
        ),
        perf(
            "iosPerf",
            "dialog.avatar.info.ios_performance",
            140.,
            110.,
            "ios",
        ),
        date("updated_at", "dialog.avatar.info.last_updated", |r| {
            &r.updated_at
        })
        .stretch(),
        date("created_at", "dialog.avatar.info.created_at", |r| {
            &r.created_at
        }),
        Column::new(
            "actions",
            ColumnLabel::Key("table.import.action"),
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
                    .children(table_prefs::bold_runs(&summary, &p)),
            )
            .page_keys_scope(&self.focus)
            .size_full()
            .into_any_element()
    }
}
