//! The pieces the dashboard widgets share: `DashboardWidgetHeader`,
//! `DashboardWidgetEmptyState`, `DashboardWidgetTimeline` and
//! `dashboardWidgetUtils`.

use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, Entity, FontWeight, SharedString, Window};
use vrcx_0_native_kit::components::{icon, spinner, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{
    format_date_filter, local_day_key, DateFilter, DatePrefs, DateValue,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuEntry, Tipped};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::model::Config;
use crate::entity::actions;
use crate::entity::text::{date_prefs, TimestampText};
use crate::session::Session;

/// What a widget calls with its edited config (`configUpdater`).
pub type Updater = Rc<dyn Fn(Config, &mut Window, &mut App)>;

// ------------------------------------------------------------ Utils

/// The registry's translator (`t` with its `{name}` values).
pub fn translator(cx: &App) -> impl Fn(&str, &[(&str, String)]) -> String + '_ {
    move |key, args| {
        if args.is_empty() {
            t(key, cx).to_string()
        } else {
            t_with(key, args, cx).to_string()
        }
    }
}

fn present(value: &str) -> bool {
    !value.is_empty()
}

/// `formatWidgetTime`: `--` without a timestamp.
#[allow(dead_code)]
pub fn format_time(value: &str, prefs: &DatePrefs) -> String {
    if !present(value) {
        return "--".into();
    }
    format_date_filter(DateValue::Text(value), DateFilter::Time, prefs)
}

/// `formatWidgetDate`.
pub fn format_date(value: &str, prefs: &DatePrefs) -> String {
    if !present(value) {
        return "--".into();
    }
    format_date_filter(DateValue::Text(value), DateFilter::Date, prefs)
}

/// `getWidgetDayKey`: the local calendar day, or the text's first ten
/// characters when it is not a date.
pub fn day_key(value: &str) -> String {
    let key = local_day_key(DateValue::Text(value));
    if key.is_empty() {
        value.chars().take(10).collect()
    } else {
        key
    }
}

/// `joinCompactParts`.
pub fn join_compact(values: &[&str]) -> String {
    values
        .iter()
        .copied()
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{2022} ")
}

/// A config's filter list as strings (`isFeedFilterType` and friends).
pub fn filter_strings(config: &Config) -> Vec<String> {
    super::model::filter_list(config)
        .iter()
        .filter_map(|f| f.as_str().map(str::to_string))
        .collect()
}

// ------------------------------------------------------------ Header

/// `DashboardWidgetHeader`: the title as a link to its page (with the
/// external-link icon on hover), a count, and `actions` shown while the
/// pointer is over the header.
#[allow(clippy::too_many_arguments)]
pub fn header(
    id: &str,
    title: impl Into<SharedString>,
    icon_name: &'static str,
    route: Option<&'static str>,
    meta: Option<usize>,
    actions_row: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette();
    let muted = p.get("muted-foreground");
    let foreground = p.get("foreground");
    let group = SharedString::from(format!("{id}-header"));
    let title_group = SharedString::from(format!("{id}-title"));
    let has_actions = !actions_row.is_empty();
    let link = div()
        .id(SharedString::from(format!("{id}-title-link")))
        .group(title_group.clone())
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .text_size(px(text::XS))
        .line_height(px(text::XS_LINE))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(muted)
        .when_some(route, |el, route| {
            el.cursor_pointer()
                .hover(move |s| s.text_color(foreground))
                .on_click(move |_, window, cx| actions::navigate(route.to_string(), window, cx))
        })
        .child(icon(icon_name, 14., muted))
        .child(div().truncate().child(title.into()))
        .when_some(meta, |el, count| {
            el.child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(muted.opacity(0.7))
                    .child(count.to_string()),
            )
        })
        .when(route.is_some(), |el| {
            el.child(
                div()
                    .opacity(0.)
                    .group_hover(title_group, |s| s.opacity(1.))
                    .child(icon("external-link", 14., muted)),
            )
        });
    div()
        .id(SharedString::from(format!("{id}-header-row")))
        .group(group.clone())
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .when(has_actions, |el| el.h(px(29.)))
        .px(px(10.))
        .border_b_1()
        .border_color(p.get("border"))
        .child(link)
        .child(
            div()
                .flex()
                .items_center()
                .opacity(0.)
                .group_hover(group, |s| s.opacity(1.))
                .children(actions_row),
        )
        .into_any_element()
}

/// The widgets' settings menu: a gear (`common.actions.configure`) that
/// opens a `w-48` menu at its end.
pub fn config_menu(id: &str, entries: Vec<MenuEntry>, cx: &App) -> AnyElement {
    DropdownMenu::new(
        SharedString::from(format!("{id}-config")),
        Tipped::new(
            SharedString::from(format!("{id}-config-tip")),
            Button::new(SharedString::from(format!("{id}-config-button")), "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("settings"),
            t("common.actions.configure", cx),
        )
        .intent(),
    )
    .align(Align::End)
    .width(192.)
    .entries(entries)
    .into_any_element()
}

// ------------------------------------------------------------ States

/// `DashboardWidgetEmptyState`: an `EmptyState` panel with a border,
/// `min-h-[180px] flex-1 rounded-md p-4`.
pub fn empty_state(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
) -> AnyElement {
    Empty::new(title)
        .description(description)
        .variant(EmptyVariant::Panel)
        .bordered()
        .min_h(px(180.))
        .flex_1()
        .into_any_element()
}

/// The loading line (`text-muted-foreground flex min-h-[180px] flex-1
/// items-center justify-center gap-2 text-sm`).
pub fn loading(id: &str, label: impl Into<SharedString>, cx: &App) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    div()
        .flex()
        .flex_1()
        .min_h(px(180.))
        .items_center()
        .justify_center()
        .gap(px(8.))
        .text_size(px(text::SM))
        .text_color(muted)
        .child(spinner(SharedString::from(format!("{id}-spinner")), cx))
        .child(label.into())
        .into_any_element()
}

// ------------------------------------------------------------ Timeline

/// `DashboardWidgetTimelineRow`: a day heading when the day changes, then a
/// row with the time in a 4.75rem column and `content`.
#[allow(clippy::too_many_arguments)]
pub fn timeline_row(
    id: &str,
    value: &str,
    previous: Option<&str>,
    first: bool,
    session: &Entity<Session>,
    content: impl IntoElement,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette();
    let muted = p.get("muted-foreground");
    let prefs = date_prefs(session.read(cx));
    let starts_day = first || previous.is_none_or(|prev| day_key(value) != day_key(prev));
    let divider = starts_day.then(|| {
        div()
            .flex()
            .flex_none()
            .h(px(28.))
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .bg(p.get("card"))
            .child(
                div()
                    .flex_none()
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .font_weight(FontWeight::MEDIUM)
                    .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                    .text_color(muted)
                    .child(format_date(value, &prefs)),
            )
            .child(div().flex_1().h(px(1.)).bg(p.get("border").opacity(0.6)))
    });
    let time = div()
        .flex_none()
        .w(px(76.))
        .text_size(px(text::XS))
        .line_height(px(text::XS_LINE))
        .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
        .text_color(muted)
        .child(
            TimestampText::new(SharedString::from(format!("{id}-time")), value)
                .format(DateFilter::Time)
                .empty_text("--"),
        );
    div()
        .flex()
        .flex_col()
        .flex_none()
        .children(divider)
        .child(
            div()
                .id(SharedString::from(format!("{id}-row")))
                .flex()
                .flex_none()
                .min_h(px(32.))
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .py(px(4.))
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .hover(|s| s.bg(p.get("state-hover-surface")))
                .child(time)
                .child(div().min_w_0().flex_1().child(content)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Local, TimeZone};

    #[test]
    fn groups_rows_by_local_calendar_day() {
        let value = Local
            .with_ymd_and_hms(2026, 8, 12, 11, 37, 0)
            .unwrap()
            .with_timezone(&chrono::Utc)
            .to_rfc3339();
        assert_eq!(day_key(&value), "2026-08-12");
        assert_eq!(day_key("not a date at all"), "not a date");
    }

    #[test]
    fn shows_a_placeholder_for_rows_without_a_timestamp() {
        let prefs = DatePrefs::new("en");
        assert_eq!(format_date("", &prefs), "--");
        assert_eq!(format_time("", &prefs), "--");
    }

    #[test]
    fn joins_the_non_empty_parts() {
        assert_eq!(join_compact(&["a", "", "b"]), "a \u{2022} b");
        assert_eq!(join_compact(&[]), "");
    }
}
