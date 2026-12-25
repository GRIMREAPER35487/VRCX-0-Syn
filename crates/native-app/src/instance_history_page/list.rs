//! `InstanceHistoryList` and `InstanceHistoryRow`: the visit count with its
//! clear button, the visits grouped under day or month headings (a heading
//! pinned while scrolling), each row with its time, place and duration, and
//! the action pill (launch / invite, delete) while hovered.

use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    div, list, prelude::*, AnyElement, App, Entity, FontWeight, ListOffset, SharedString, Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{
    format_clock, format_date_filter, format_date_time, DateFilter, DateOptions, DatePrefs,
    MonthStyle, Numeric,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::Empty;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{radius_md, text, text_features, theme};

use super::data::{HistoryRow, Mode, SortKey, Source};
use super::InstanceHistoryPage;
use crate::dialogs::instance_history::rows::format_count;
use crate::entity::instance::{InstanceActionBar, InstanceTarget};
use crate::entity::location::Location;
use crate::entity::text::date_prefs;
use crate::favorites::kept_top;
use crate::session::Session;

/// `DAY_GROUPING_MIN_ROWS_PER_DAY`.
const DAY_GROUPING_MIN_ROWS_PER_DAY: f32 = 2.;
const EMPTY_VALUE: &str = "\u{2014}";

/// `InstanceHistoryGrouping`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Grouping {
    None,
    Day,
    Month,
}

/// `InstanceHistoryEntry`.
enum Entry {
    Header {
        label: String,
    },
    /// `row` indexes the rows the listing was built from.
    Row {
        row: usize,
        label: String,
    },
}

/// What a [`Listing`] is built from.
pub(super) struct ListingKey {
    /// The rows shown. A new list is a new `Rc`, and holding it here keeps
    /// its address from being reused.
    rows: Rc<Vec<HistoryRow>>,
    /// Whether headings apply (Search mode sorted by date).
    by_date: bool,
    prefs: DatePrefs,
}

impl PartialEq for ListingKey {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.rows, &other.rows)
            && self.by_date == other.by_date
            && self.prefs == other.prefs
    }
}

/// The list's entries: a heading whenever the group's label changes.
pub(super) struct Listing {
    grouping: Grouping,
    entries: Vec<Entry>,
    /// One stable key per entry.
    keys: Rc<Vec<String>>,
}

fn build_listing(key: &ListingKey) -> Listing {
    let prefs = &key.prefs;
    let grouping = resolve_grouping(&key.rows, key.by_date, prefs);
    let mut entries: Vec<Entry> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    let mut last_label = String::new();
    for (index, row) in key.rows.iter().enumerate() {
        let label = match grouping {
            Grouping::None => String::new(),
            Grouping::Month => month_label(row, prefs),
            Grouping::Day => day_label(row, prefs),
        };
        if grouping != Grouping::None && label != last_label {
            keys.push(format!("header:{label}:{}", row.uid));
            entries.push(Entry::Header {
                label: label.clone(),
            });
            last_label = label.clone();
        }
        keys.push(format!("row:{}", row.uid));
        entries.push(Entry::Row { row: index, label });
    }
    Listing {
        grouping,
        entries,
        keys: Rc::new(keys),
    }
}

/// `dayLabel`.
fn day_label(row: &HistoryRow, prefs: &DatePrefs) -> String {
    format_date_filter(row.base.created_at.as_str(), DateFilter::WeekdayDate, prefs)
}

/// `monthLabel`.
fn month_label(row: &HistoryRow, prefs: &DatePrefs) -> String {
    let options = DateOptions::new()
        .year(Numeric::Numeric)
        .month(MonthStyle::Long);
    format_date_time(row.base.created_at.as_str(), &options, prefs, None, "")
}

/// `shortDateLabel`.
fn short_date_label(row: &HistoryRow, prefs: &DatePrefs) -> String {
    let options = DateOptions::new()
        .month(MonthStyle::TwoDigit)
        .day(Numeric::TwoDigit);
    format_date_time(row.base.created_at.as_str(), &options, prefs, None, "")
}

/// `resolveGrouping`.
fn resolve_grouping(rows: &[HistoryRow], enabled: bool, prefs: &DatePrefs) -> Grouping {
    if !enabled || rows.is_empty() {
        return Grouping::None;
    }
    let days: HashSet<String> = rows.iter().map(|row| day_label(row, prefs)).collect();
    let per_day = rows.len() as f32 / days.len() as f32;
    if per_day >= DAY_GROUPING_MIN_ROWS_PER_DAY {
        Grouping::Day
    } else {
        Grouping::Month
    }
}

impl InstanceHistoryPage {
    /// `InstanceHistoryList`: `rows` are the ones to show (`visibleRows`),
    /// `total` the count they are drawn from.
    pub(super) fn history_list(
        &mut self,
        rows: Rc<Vec<HistoryRow>>,
        total: usize,
        selected: Option<&HistoryRow>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let is_day = self.mode == Mode::Day;
        let prefs = date_prefs(self.session.read(cx));
        let search_active = !is_day && !self.query.trim().is_empty();
        let range_active = !is_day && self.range.source == Source::User;
        let any_filter = search_active || range_active;

        // The count line and the clear button.
        let count = if rows.len() == total {
            t_with(
                "dialog.previous_instances.label.recorded_instance_visits_count",
                &[("count", format_count(total))],
                cx,
            )
            .to_string()
        } else {
            format!(
                "{}/{} {}",
                format_count(rows.len()),
                format_count(total),
                t(
                    "dialog.previous_instances.label.recorded_instance_visits",
                    cx
                )
            )
        };
        let clear_this = this.clone();
        let muted = p.get("muted-foreground");
        let header = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .px(px(4.))
            .text_size(px(text::XS))
            .child(div().text_color(muted).child(count))
            .when(any_filter, |el| {
                let foreground = p.get("foreground");
                el.child(
                    div()
                        .id("ih-list-clear")
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .text_color(muted)
                        .cursor_pointer()
                        .hover(move |s| s.text_color(foreground))
                        .on_click(move |_, window, cx| {
                            clear_this.update(cx, |s, cx| {
                                s.clear_search(window, cx);
                                s.clear_date_range(cx);
                            })
                        })
                        .child(icon("list-x", 14., muted))
                        .child(t("common.actions.clear", cx)),
                )
            });

        if rows.is_empty() {
            let empty = Empty::new(t("dialog.previous_instances.empty.no_instance_records", cx))
                .description(if any_filter {
                    t("empty_state.search_no_results", cx)
                } else {
                    SharedString::default()
                })
                .bordered()
                .min_h(px(208.));
            return div()
                .flex()
                .flex_col()
                .size_full()
                .min_h_0()
                .gap(px(8.))
                .child(header)
                .child(empty)
                .into_any_element();
        }

        let key = ListingKey {
            rows: rows.clone(),
            by_date: !is_day && self.sort_key == SortKey::Date,
            prefs: prefs.clone(),
        };
        let listing = self.derived.listing.get(key, build_listing);
        let entries = &listing.entries;
        let grouped = listing.grouping != Grouping::None;
        let show_date = !is_day && listing.grouping != Grouping::Day;
        // A change to any of these starts from the top.
        let context = format!(
            "{}|{is_day}|{}|{}|{:?}|{}",
            self.rows_subject,
            if is_day {
                self.selected_day.as_str()
            } else {
                ""
            },
            if is_day { "" } else { self.query.trim() },
            self.sort_key,
            self.sort_desc,
        );
        let same = context == self.list_context;
        let keys = &listing.keys;
        if !same || (!Rc::ptr_eq(keys, &self.list_keys) && *keys != self.list_keys) {
            let top = self.list.logical_scroll_top();
            self.list.reset(entries.len());
            // The entry at the top stays there. At the very top the view
            // stays put, so that new visits show.
            if same && (top.item_ix > 0 || top.offset_in_item > px(0.)) {
                if let Some((index, found)) = kept_top(&self.list_keys, keys, top.item_ix) {
                    self.list.scroll_to(ListOffset {
                        item_ix: index,
                        offset_in_item: if found { top.offset_in_item } else { px(0.) },
                    });
                }
            }
            self.list_context = context;
            self.list_keys = keys.clone();
        }
        // `scrollKeyToView` for the opened visit.
        if let Some(uid) = self.scroll_to {
            if let Some(index) = entries
                .iter()
                .position(|e| matches!(e, Entry::Row { row, .. } if rows[*row].uid == uid))
            {
                self.list.scroll_to_reveal_item(index);
                self.scroll_to = None;
            } else if !self.rows.iter().any(|r| r.uid == uid) {
                self.scroll_to = None;
            }
        }

        // The heading pinned over the first visible row.
        let first = self
            .list
            .logical_scroll_top()
            .item_ix
            .min(entries.len().saturating_sub(1));
        let pinned = match entries.get(first) {
            Some(Entry::Row { label, .. }) if grouped => Some(label.clone()),
            _ => None,
        };

        let session = self.session.clone();
        let selected_uid = selected.map(|r| r.uid);
        let hovered = self.hovered;
        let row_this = this.clone();
        let shown = listing.clone();
        let rows_list = list(self.list.clone(), move |ix, _, cx| {
            match &shown.entries[ix] {
                Entry::Header { label } => {
                    let p = theme(cx).palette().clone();
                    div()
                        .px(px(8.))
                        .pt(px(8.))
                        .pb(px(4.))
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.get("muted-foreground"))
                        .child(label.to_uppercase())
                        .into_any_element()
                }
                Entry::Row { row, .. } => {
                    let row = &rows[*row];
                    history_row(
                        row,
                        selected_uid == Some(row.uid),
                        show_date,
                        hovered == Some(row.uid),
                        &session,
                        &row_this,
                        &prefs,
                        cx,
                    )
                }
            }
        })
        .size_full();
        let bar = {
            let thumb = p.get("border");
            Scrollbar::new(&self.list)
                .axis(ScrollbarAxis::Vertical)
                .id("ih-list-bar")
                .mode(ScrollbarMode::Always)
                .viewport_from_layout()
                .styles(move |s| {
                    let t = move |t: gpui_component::scroll::ScrollbarThumbStyle| {
                        t.bg(thumb).width(px(7.)).inset(px(1.)).radius(px(3.5))
                    };
                    s.track(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                        .track_hover(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                        .track_active(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                        .thumb(t)
                        .thumb_hover(t)
                        .thumb_active(t)
                })
        };
        let leave_this = this;
        let body = div()
            .id("ih-list-body")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .on_hover(move |hovering, _, cx| {
                if !*hovering {
                    leave_this.update(cx, |s, cx| {
                        if s.hovered.take().is_some() {
                            cx.notify();
                        }
                    });
                }
            })
            .child(div().size_full().p(px(4.)).child(rows_list))
            .child(div().absolute().inset_0().child(bar))
            .child(smooth_wheel(
                "ih-list-smooth",
                ScrollTarget::List(self.list.clone()),
                window,
                cx,
            ))
            .children(pinned.map(|label| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .px(px(12.))
                    .pt(px(8.))
                    .pb(px(4.))
                    .bg(p.get("background"))
                    .opacity(0.95)
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(label.to_uppercase())
            }));
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .gap(px(8.))
            .child(header)
            .child(body)
            .into_any_element()
    }
}

/// `InstanceHistoryRow`.
#[allow(clippy::too_many_arguments)]
fn history_row(
    row: &HistoryRow,
    selected: bool,
    show_date: bool,
    show_actions: bool,
    session: &Entity<Session>,
    this: &Entity<InstanceHistoryPage>,
    prefs: &DatePrefs,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let location = row.location();
    let duration = row.base.duration();
    let uid = row.uid;
    let tnum = text_features(&["tnum"]);
    let id = |part: &str| SharedString::from(format!("ih-{part}-{uid}"));

    let clock = {
        let clock = format_clock(row.base.created_at.as_str(), prefs, false);
        if clock.is_empty() {
            EMPTY_VALUE.to_string()
        } else {
            clock
        }
    };
    let place: AnyElement = if location.is_empty() {
        div().child(EMPTY_VALUE).into_any_element()
    } else {
        Location::new(id("loc"), location.clone(), session)
            .hint(row.base.world_name.clone())
            .link(false)
            .disable_tooltip()
            .max_w_full()
            .into_any_element()
    };
    let select_row = row.clone();
    let select_this = this.clone();
    let hover_this = this.clone();
    let hover = p.get("state-hover-surface");
    let button = div()
        .id(id("open"))
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(8.))
        .px(px(8.))
        .py(px(6.))
        .rounded(radius_md())
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let row = select_row.clone();
            select_this.update(cx, |s, cx| s.set_detail(&row, false, cx));
        })
        .when(show_date, |el| {
            el.child(
                div()
                    .w(px(44.))
                    .flex_none()
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .font_features(tnum.clone())
                    .child(short_date_label(row, prefs)),
            )
        })
        .child(
            div()
                .w(px(44.))
                .flex_none()
                .text_size(px(text::XS))
                .text_color(muted)
                .font_features(tnum.clone())
                .child(clock),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(text::XS))
                .child(place),
        )
        .child(
            div()
                .text_size(px(text::XS))
                .text_color(muted)
                .font_features(tnum.clone())
                .child(duration.clone()),
        );

    let pill = show_actions.then(|| {
        let delete_this = this.clone();
        let target = InstanceTarget {
            world_name: row.base.world_name.clone(),
            ..InstanceTarget::new(location.clone())
        };
        let delete = hint_tooltip(
            id("delete-tip"),
            Button::new(id("delete"), "")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::IconSm)
                .icon("trash-2")
                .disabled(location.is_empty())
                .on_click(move |_, window, cx| {
                    InstanceHistoryPage::delete_row(&delete_this, uid, window, cx)
                }),
            t("common.actions.delete", cx),
        );
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(8.))
            .flex()
            .items_center()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(radius_md())
                    .border_1()
                    .border_color(p.get("border"))
                    .bg(p.get("popover"))
                    .child(
                        div()
                            .mr(px(2.))
                            .text_size(px(text::XS))
                            .text_color(muted)
                            .font_features(tnum.clone())
                            .child(duration),
                    )
                    .child(
                        InstanceActionBar::new(id("bar"), target)
                            .show_refresh(false)
                            .show_info(false),
                    )
                    .child(delete),
            )
    });

    div()
        .id(id("row"))
        .relative()
        .flex()
        .items_center()
        .min_h(px(36.))
        .rounded(radius_md())
        .when(selected, |el| el.bg(p.get("muted")))
        .when(!selected, |el| el.hover(move |s| s.bg(hover)))
        .on_hover(move |hovering, _, cx| {
            if *hovering {
                hover_this.update(cx, |s, cx| {
                    if s.hovered != Some(uid) {
                        s.hovered = Some(uid);
                        cx.notify();
                    }
                });
            }
        })
        .when(selected, |el| {
            el.child(
                div()
                    .absolute()
                    .top(px(6.))
                    .bottom(px(6.))
                    .left_0()
                    .w(px(2.))
                    .rounded_full()
                    .bg(p.get("foreground"))
                    .opacity(0.6),
            )
        })
        .child(button)
        .children(pill)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_listing_key_changes_with_the_rows_headings_and_date_prefs() {
        let rows: Rc<Vec<HistoryRow>> = Rc::default();
        let key = |rows: &Rc<Vec<HistoryRow>>, by_date: bool, iso: bool| ListingKey {
            rows: rows.clone(),
            by_date,
            prefs: DatePrefs {
                iso,
                ..DatePrefs::new("en")
            },
        };
        let base = key(&rows, true, false);
        assert!(base == key(&rows, true, false));
        assert!(base != key(&Rc::default(), true, false));
        assert!(base != key(&rows, false, false));
        assert!(base != key(&rows, true, true));
    }
}
