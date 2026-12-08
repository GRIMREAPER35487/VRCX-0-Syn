//! `VrchatLogTable`: the header, the "Load older" row and the log rows
//! (30px each, a context menu per row) in one scrolling list, `min-w-[980px]`
//! and scrolling sideways when narrower.

use std::collections::HashSet;
use std::rc::Rc;

use gpui::HighlightStyle;
use gpui::{
    div, list, prelude::*, AnyElement, App, ElementId, FontWeight, Hsla, ListState, SharedString,
    StyledText, WeakEntity, Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use vrcx_0_host_desktop::vrchat_log::VrchatLogEntryOutput;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::{ContextMenu, MenuEntry, MenuItem, Tooltip};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{radius_md, text, text_features, theme, Palette};

use super::helpers::{
    entry_message_text, entry_to_text, level_colors, split_highlight, Matcher, LOG_HEADER_HEIGHT,
    LOG_LOAD_OLDER_HEIGHT, LOG_ROW_HEIGHT,
};
use super::VrchatLogPage;

/// `min-w-[980px]`.
const MIN_WIDTH: f32 = 980.;
/// `LOG_TABLE_GRID_CLASS`: line, time, level and category are fixed (the
/// category track sits at its 190px maximum at the minimum width); the
/// message takes the rest.
const LINE_W: f32 = 64.;
const TIME_W: f32 = 172.;
const LEVEL_W: f32 = 78.;
const CATEGORY_W: f32 = 190.;
/// `DATA_TABLE_EMPTY_VALUE`.
const EMPTY_VALUE: &str = "\u{2014}";

/// What the table draws (`VrchatLogTable`'s props).
pub struct TableProps {
    pub list: ListState,
    pub entries: Rc<Vec<VrchatLogEntryOutput>>,
    pub selected: Rc<HashSet<u32>>,
    pub matcher: Option<Matcher>,
    /// `olderOffset !== null`: the "Load older" row is the list's first item.
    pub can_load_older: bool,
    pub is_loading_more: bool,
    pub page: WeakEntity<VrchatLogPage>,
}

fn rgb(value: u32) -> Hsla {
    gpui::rgb(value).into()
}

/// The 10px bar of `DataTableScrollArea`.
fn scrollbar(list: &ListState, id: ElementId, p: &Palette) -> impl IntoElement {
    let thumb = p.get("border");
    Scrollbar::new(list)
        .axis(ScrollbarAxis::Vertical)
        .id(id)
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
}

/// The grid header: `h-[30px]`, `bg-background/95`, `text-xs`, a divider.
fn header(p: &Palette, cx: &App) -> AnyElement {
    let cell = |label: SharedString| div().child(label);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .px(px(8.))
        .w_full()
        .h(px(LOG_HEADER_HEIGHT))
        .border_b_1()
        .border_color(p.get("vrcx-0-table-divider"))
        .bg(p.alpha("background", 95.))
        .text_size(px(text::XS))
        .line_height(px(text::XS_LINE))
        .text_color(p.get("vrcx-0-table-header-foreground"))
        .child(
            cell(t("view.tools.vrchat_log.column_line", cx))
                .w(px(LINE_W))
                .flex_none()
                .text_right(),
        )
        .child(
            cell(t("view.tools.vrchat_log.column_time", cx))
                .w(px(TIME_W))
                .flex_none(),
        )
        .child(
            cell(t("view.tools.vrchat_log.column_level", cx))
                .w(px(LEVEL_W))
                .flex_none(),
        )
        .child(
            cell(t("view.tools.vrchat_log.column_category", cx))
                .w(px(CATEGORY_W))
                .flex_none(),
        )
        .child(
            cell(t("view.tools.vrchat_log.column_message", cx))
                .flex_1()
                .min_w(px(0.)),
        )
        .into_any_element()
}

/// The "Load older" row: a centred `outline sm` button (`h-8`).
fn load_older_row(props: &TableProps, cx: &App) -> AnyElement {
    let page = props.page.clone();
    div()
        .flex()
        .items_center()
        .justify_center()
        .w_full()
        .h(px(LOG_LOAD_OLDER_HEIGHT))
        .px(px(8.))
        .child(
            Button::new(
                "vrchat-log-load-older",
                t("view.tools.vrchat_log.load_older", cx),
            )
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .geometry(32., 10., 6.)
            .icon("chevron-up")
            .loading(props.is_loading_more)
            .on_click(move |_, _, cx| {
                let _ = page.update(cx, |p, cx| p.load_older(cx));
            }),
        )
        .into_any_element()
}

/// One log row.
fn log_row(
    props: &TableProps,
    entry: &VrchatLogEntryOutput,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let _ = window;
    let theme_ref = theme(cx);
    let dark = theme_ref.is_dark();
    let p = theme_ref.palette().clone();
    let line = entry.line_number;
    let selected = props.selected.contains(&line);
    let muted = p.get("muted-foreground");
    let (hover, bg) = if selected {
        (
            p.get("vrcx-0-table-row-selected-hover-surface"),
            p.get("vrcx-0-table-row-selected-surface"),
        )
    } else {
        (
            p.get("vrcx-0-table-row-hover-surface"),
            gpui::transparent_black(),
        )
    };

    // Level badge: `h-5 px-2 text-[11px] font-semibold`.
    let (badge_bg, badge_fg) = level_colors(&entry.level, dark);
    let level = div()
        .flex()
        .items_center()
        .h(px(20.))
        .px(px(8.))
        .rounded_full()
        .bg(rgb(badge_bg))
        .text_color(rgb(badge_fg))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(entry.level.clone());

    // Category: truncated, the full text in a tooltip.
    let category_label: SharedString = entry
        .category
        .clone()
        .filter(|c| !c.is_empty())
        .map(SharedString::from)
        .unwrap_or_else(|| EMPTY_VALUE.into());
    let category_text = div().min_w(px(0.)).truncate().child(category_label.clone());
    let category: AnyElement = if entry.category.as_deref().is_some_and(|c| !c.is_empty()) {
        Tooltip::new(
            SharedString::from(format!("vrchat-log-cat-{line}")),
            category_text,
            category_label,
        )
        .max_width(Some(448.))
        .into_any_element()
    } else {
        category_text.into_any_element()
    };

    // Message: the matches marked, then the continuation count.
    let segments = split_highlight(&entry.message, props.matcher.as_ref());
    let message_text: AnyElement = if segments.iter().any(|s| s.matched) {
        let mut shown = String::new();
        let mut highlights = Vec::new();
        for segment in &segments {
            let start = shown.len();
            shown.push_str(&segment.text);
            if segment.matched {
                highlights.push((
                    start..shown.len(),
                    HighlightStyle {
                        color: Some(p.get("foreground")),
                        background_color: Some(p.alpha("primary", 25.)),
                        ..Default::default()
                    },
                ));
            }
        }
        div()
            .min_w(px(0.))
            .truncate()
            .child(StyledText::new(shown).with_highlights(highlights))
            .into_any_element()
    } else {
        div()
            .min_w(px(0.))
            .truncate()
            .child(entry.message.clone())
            .into_any_element()
    };
    let continuation = (!entry.continuation_lines.is_empty()).then(|| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(20.))
            .px(px(6.))
            .rounded_full()
            .bg(p.get("muted"))
            .text_color(muted)
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .child(t_with(
                "view.tools.vrchat_log.continuation_count",
                &[("count", entry.continuation_lines.len().to_string())],
                cx,
            ))
    });
    let message = div()
        .id(SharedString::from(format!("vrchat-log-msg-{line}")))
        .flex()
        .flex_1()
        .items_center()
        .gap(px(8.))
        .min_w(px(0.))
        .text_color(p.get("foreground"))
        .tooltip(vrcx_0_native_kit::components::title_tip(
            entry_message_text(entry),
        ))
        .child(message_text)
        .children(continuation);

    let page = props.page.clone();
    let row = div()
        .id(SharedString::from(format!("vrchat-log-row-{line}")))
        .relative()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(8.))
        .size_full()
        .border_b_1()
        .border_color(p.get("vrcx-0-table-divider"))
        .bg(bg)
        .hover(move |s| s.bg(hover))
        .text_size(px(13.))
        .line_height(px(20.))
        .cursor_default()
        .on_click({
            let page = page.clone();
            move |_, _, cx| {
                let _ = page.update(cx, |p, cx| p.toggle_selected(line, cx));
            }
        })
        .when(selected, |el| {
            el.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(px(2.))
                    .bg(p.get("primary")),
            )
        })
        .child(
            div()
                .w(px(LINE_W))
                .flex_none()
                .text_right()
                .font_features(text_features(&["tnum"]))
                .text_color(p.alpha("muted-foreground", 70.))
                .child(line.to_string()),
        )
        .child(
            div()
                .w(px(TIME_W))
                .flex_none()
                .font_features(text_features(&["tnum"]))
                .whitespace_nowrap()
                .text_color(muted)
                .child(entry.timestamp.clone()),
        )
        .child(div().w(px(LEVEL_W)).flex_none().child(level))
        .child(
            div()
                .w(px(CATEGORY_W))
                .flex_none()
                .min_w(px(0.))
                .text_color(muted)
                .child(category),
        )
        .child(message);

    let menu_entry = entry.clone();
    let menu_page = props.page.clone();
    div()
        .w_full()
        .h(px(LOG_ROW_HEIGHT))
        .child(
            ContextMenu::deferred(
                SharedString::from(format!("vrchat-log-menu-{line}")),
                row,
                move |_, cx| menu_entries(&menu_entry, &menu_page, cx),
            )
            .fill(),
        )
        .into_any_element()
}

/// The row's context menu: copy the entry, its message, the selection.
fn menu_entries(
    entry: &VrchatLogEntryOutput,
    page: &WeakEntity<VrchatLogPage>,
    cx: &mut App,
) -> Vec<MenuEntry> {
    let selected = page
        .read_with(cx, |p, _| p.selected_count())
        .unwrap_or_default();
    let entry_text = entry_to_text(entry);
    let message_text = entry_message_text(entry);
    let (a, b, c) = (page.clone(), page.clone(), page.clone());
    vec![
        MenuEntry::Item(
            MenuItem::new(t("view.tools.vrchat_log.copy_entry", cx))
                .icon("clipboard-copy")
                .on_select(move |_, cx| {
                    let text = entry_text.clone();
                    let _ = a.update(cx, |p, cx| p.copy_text(&text, cx));
                }),
        ),
        MenuEntry::Item(
            MenuItem::new(t("view.tools.vrchat_log.copy_message", cx))
                .icon("clipboard-copy")
                .on_select(move |_, cx| {
                    let text = message_text.clone();
                    let _ = b.update(cx, |p, cx| p.copy_text(&text, cx));
                }),
        ),
        MenuEntry::Separator,
        MenuEntry::Item(
            MenuItem::new(t("view.tools.vrchat_log.copy_selected", cx))
                .icon("clipboard-copy")
                .disabled(selected == 0)
                .on_select(move |_, cx| {
                    let _ = c.update(cx, |p, cx| p.copy_selected(cx));
                }),
        ),
    ]
}

/// `VrchatLogTable`.
pub fn render(props: TableProps, window: &mut Window, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let props = Rc::new(props);
    let state = props.list.clone();
    let offset = usize::from(props.can_load_older);
    let count = props.entries.len() + offset;

    let rows = {
        let props = props.clone();
        list(state.clone(), move |ix, window, cx| {
            if props.can_load_older && ix == 0 {
                return load_older_row(&props, cx);
            }
            match props.entries.get(ix - usize::from(props.can_load_older)) {
                Some(entry) => log_row(&props, entry, window, cx),
                None => div().into_any_element(),
            }
        })
        .size_full()
    };
    let _ = count;

    let smooth = smooth_wheel(
        "vrchat-log-smooth",
        ScrollTarget::List(state.clone()),
        window,
        cx,
    );
    let body = div()
        .relative()
        .flex_1()
        .min_h(px(0.))
        .child(rows)
        .child(smooth);
    let content = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(MIN_WIDTH))
        .min_w_full()
        .h_full()
        .child(header(&p, cx))
        .child(body);
    div()
        .relative()
        .size_full()
        .min_h(px(0.))
        .overflow_hidden()
        .rounded(radius_md())
        .child(
            ScrollArea::new("vrchat-log-x")
                .horizontal()
                .size_full()
                .child(content),
        )
        .child(
            div()
                .absolute()
                .top(px(LOG_HEADER_HEIGHT))
                .left_0()
                .right_0()
                .bottom_0()
                .child(scrollbar(&state, "vrchat-log-bar".into(), &p)),
        )
        .into_any_element()
}
