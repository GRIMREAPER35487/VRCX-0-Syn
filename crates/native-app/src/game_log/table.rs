//! The Game Log table's columns and cells (`useGameLogColumns`,
//! `GameLogTypeIndicator`, `GameLogLocationDetail`): the spacer, date,
//! type, user, detail and action columns.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, ElementId, Entity, FontWeight, Hsla, SharedString,
    WeakEntity, Window,
};
use vrcx_0_contracts::game_log_query::GameLogRowOutput;
use vrcx_0_native_kit::components::{icon, spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::data_table::{log_filter_menu_items, Column};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::overlay::{hint_tooltip, Side, Tooltip};
use vrcx_0_native_kit::theme::{text, text_features, theme};

use super::rows::{self, is_detailless, kind_of};
use super::{open_game_log_user, table_commands, GameLogPage};
use crate::entity::actions::{self, WorldTarget};
use crate::entity::location::Location;
use crate::entity::text::TimestampText;
use crate::entity::user::affinity_badge;
use crate::session::Session;

/// The columns in table order, by id (`GAME_LOG_COLUMN_IDS`).
pub const COLUMN_IDS: [&str; 6] = [
    "spacer",
    "created_at",
    "type",
    "displayName",
    "detail",
    "action",
];

/// `useGameLogColumns`.
pub fn columns(
    session: &Entity<Session>,
    page: WeakEntity<GameLogPage>,
    deleting: Rc<RefCell<String>>,
    cx: &App,
) -> Vec<Column<GameLogRowOutput>> {
    let user_session = session.clone();
    let detail_session = session.clone();
    let action_session = session.clone();
    let _ = action_session;
    vec![
        Column::new("spacer", "", 20., |_: &GameLogRowOutput| {
            SharedString::default()
        })
        .min(0.)
        .max(20.)
        .unsortable()
        .fixed()
        .always_shown()
        .cell(|_, _, _, _| div().into_any_element()),
        Column::new(
            "created_at",
            t("table.gameLog.date", cx),
            140.,
            |r: &GameLogRowOutput| SharedString::from(r.created_at.clone()),
        )
        .desc_first()
        .cell(|row, _, _, _| {
            div()
                .font_features(text_features(&["tnum"]))
                .child(
                    TimestampText::new(
                        format!("gl-t-{}", rows::table_row_id(row)),
                        row.created_at.clone(),
                    )
                    .tooltip_side(Side::Right),
                )
                .into_any_element()
        }),
        Column::new(
            "type",
            t("table.gameLog.type", cx),
            150.,
            |r: &GameLogRowOutput| SharedString::from(r.r#type.clone()),
        )
        .cell(|row, _, _, cx| type_cell(row, cx)),
        Column::new(
            "displayName",
            t("table.gameLog.user", cx),
            200.,
            |r: &GameLogRowOutput| {
                SharedString::from(
                    r.display_name
                        .clone()
                        .filter(|n| !n.is_empty())
                        .or_else(|| r.user_id.clone())
                        .unwrap_or_default(),
                )
            },
        )
        .unsortable()
        .primary()
        .cell(move |row, _, _, cx| user_cell(row, &user_session, cx)),
        Column::new(
            "detail",
            t("table.gameLog.detail", cx),
            300.,
            |r: &GameLogRowOutput| SharedString::from(rows::describe_detail(r)),
        )
        .min(150.)
        .unsortable()
        .cell(move |row, _, _, cx| detail_cell(row, &detail_session, cx)),
        Column::new(
            "action",
            t("table.gameLog.action", cx),
            90.,
            |_: &GameLogRowOutput| SharedString::default(),
        )
        .min(90.)
        .max(90.)
        .unsortable()
        .cell(move |row, _, window, cx| action_cell(row, &page, &deleting, window, cx)),
    ]
}

/// `GameLogTypeIndicator`'s `TYPE_META`: icon and colour.
fn type_meta(kind: &str, cx: &App) -> Option<(&'static str, Hsla)> {
    let p = theme(cx).palette();
    let muted = p.get("muted-foreground");
    Some(match kind {
        "Location" => ("map-pin", gpui::rgb(0x0ea5e9).into()),
        "OnPlayerJoined" => ("log-in", p.get("status-online")),
        "OnPlayerLeft" => ("log-out", gpui::rgb(0x94a3b8).into()),
        "PortalSpawn" => ("door-open", gpui::rgb(0xa78bfa).into()),
        "VideoPlay" => ("play", muted),
        "Event" => ("sparkles", muted),
        "External" => ("file-text", muted),
        "StringLoad" => ("type", muted),
        "ImageLoad" => ("image", muted),
        _ => return None,
    })
}

/// `GameLogTypeIndicator`: a 14px icon and the type's label.
pub fn type_indicator(kind: &str, label: SharedString, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .min_w(px(0.))
        .when_some(type_meta(kind, cx), |el, (name, color)| {
            el.child(icon(name, 14., color))
        })
        .child(
            div()
                .truncate()
                .text_size(px(text::SM))
                .text_color(p.alpha("foreground", 80.))
                .child(label),
        )
        .into_any_element()
}

/// The `type` column's cell: the indicator, a button opening the world
/// for rows (not `Location`) that have one.
fn type_cell(row: &GameLogRowOutput, cx: &App) -> AnyElement {
    let kind = kind_of(row);
    let target = rows::world_target(row);
    let label = if kind.is_empty() {
        SharedString::default()
    } else {
        t(&format!("view.game_log.filters.{kind}"), cx)
    };
    let indicator = type_indicator(&kind, label, cx);
    if kind != "Location" && !target.is_empty() {
        let title = row
            .world_name
            .clone()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| target.clone());
        return div()
            .id(SharedString::from(format!(
                "gl-type-{}",
                rows::table_row_id(row)
            )))
            .cursor_pointer()
            .min_w(px(0.))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                actions::open_world(
                    WorldTarget {
                        target: target.clone(),
                        title: title.clone(),
                        ..Default::default()
                    },
                    window,
                    cx,
                )
            })
            .child(indicator)
            .into_any_element();
    }
    indicator
}

/// The `displayName` column: the affinity icon and the name as a button
/// opening the user (`openGameLogUser`).
fn user_cell(row: &GameLogRowOutput, session: &Entity<Session>, cx: &App) -> AnyElement {
    let name = row
        .display_name
        .clone()
        .unwrap_or_default()
        .trim()
        .to_string();
    let user_id = row.user_id.clone().unwrap_or_default().trim().to_string();
    let s = session.read(cx);
    let is_friend = !user_id.is_empty() && s.roster.friends.contains_key(&user_id);
    let is_favorite = !user_id.is_empty() && s.roster.favorites.contains(&user_id);
    let can_open = !name.is_empty() && (!user_id.is_empty() || !name.is_empty());
    let p = theme(cx).palette().clone();
    let link = div()
        .id(SharedString::from(format!(
            "gl-user-{}",
            rows::table_row_id(row)
        )))
        .min_w(px(0.))
        .truncate()
        .text_size(px(text::SM))
        .font_weight(FontWeight::MEDIUM)
        .child(name.clone());
    let link = if can_open {
        let (session, user_id, name) = (session.clone(), user_id, name);
        link.cursor_pointer()
            .hover(|st| st.text_color(p.get("content-primary")))
            .on_click(move |_, window, cx| {
                open_game_log_user(&user_id, &name, &session, window, cx)
            })
    } else {
        link
    };
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_w(px(0.))
        .child(
            affinity_badge(is_friend, is_favorite, true, None, cx)
                .unwrap_or_else(|| div().flex_none().size(px(16.)).into_any_element()),
        )
        .child(div().flex_1().min_w(px(0.)).child(link))
        .into_any_element()
}

/// A small ghost icon button (`size-6 p-0`).
fn icon_button(
    id: impl Into<ElementId>,
    name: &'static str,
    label: SharedString,
    color: Option<Hsla>,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let id = id.into();
    let mut button = Button::new(id.clone(), "")
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::IconXsMd)
        .icon(name)
        .icon_size(14.)
        .on_click(on_click);
    if let Some(color) = color {
        button = button.text_color(color);
    }
    let _ = cx;
    hint_tooltip((id, "tip"), button, label).into_any_element()
}

/// The `detail` column (`GameLogLocationDetail` and the plain detail).
fn detail_cell(row: &GameLogRowOutput, session: &Entity<Session>, cx: &App) -> AnyElement {
    let kind = kind_of(row);
    let primary = rows::describe_detail(row);
    let id = format!("gl-d-{}", rows::table_row_id(row));
    if kind == "Location" || kind == "PortalSpawn" {
        let world_target = rows::world_target(row);
        let location = rows::location_target(row);
        let target = if location.is_empty() {
            world_target
        } else {
            location
        };
        if target.is_empty() {
            return Tooltip::new(
                id,
                div()
                    .truncate()
                    .text_size(px(text::SM))
                    .child(primary.clone()),
                primary,
            )
            .into_any_element();
        }
        let commands = table_commands(session, cx);
        let filter = rows::filter_target(row, String::new());
        let extra = log_filter_menu_items(
            &vrcx_0_native_kit::data_table::LogFilterTarget {
                world_id: rows::world_id(row),
                world_name: row.world_name.clone().unwrap_or_default(),
                ..Default::default()
            },
            &commands,
            cx,
        );
        let _ = filter;
        return div()
            .min_w(px(0.))
            .text_size(px(text::SM))
            .child(
                Location::new(id, target, session)
                    .hint(
                        row.world_name
                            .clone()
                            .filter(|n| !n.is_empty())
                            .unwrap_or(primary),
                    )
                    .group_hint(row.group_name.clone().unwrap_or_default())
                    .context_menu()
                    .launch_actions()
                    .extra_entries(extra),
            )
            .into_any_element();
    }
    if is_detailless(&kind) {
        return div().into_any_element();
    }
    let external = rows::external_target(row);
    let copy = rows::copy_target(row);
    if primary.is_empty() && external.is_empty() && copy.is_empty() {
        return div().into_any_element();
    }
    let muted = theme(cx).palette().get("muted-foreground");
    let mut tools = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .ml_auto();
    if !external.is_empty() {
        let url = external.clone();
        tools = tools.child(icon_button(
            format!("{id}-open"),
            "external-link",
            t("view.game_log.action.open_link", cx),
            Some(muted),
            move |_, _, cx| {
                cx.stop_propagation();
                cx.open_url(&url)
            },
            cx,
        ));
    }
    if !copy.is_empty() {
        let text_to_copy = copy.clone();
        tools = tools.child(icon_button(
            format!("{id}-copy"),
            "copy",
            t("view.game_log.action.copy_detail", cx),
            Some(muted),
            move |_, _, cx| {
                cx.stop_propagation();
                let message = t("view.game_log.success.copied_game_log_detail", cx);
                actions::copy_text(&text_to_copy, message, cx)
            },
            cx,
        ));
    }
    Tooltip::new(
        id.clone(),
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w(px(0.))
            .text_size(px(text::SM))
            .child(div().min_w(px(0.)).truncate().child(primary.clone()))
            .child(tools),
        primary,
    )
    .into_any_element()
}

/// The `action` column: delete (an `x` while Shift is held, skipping the
/// confirmation) and, for `Location` rows, the instance history.
fn action_cell(
    row: &GameLogRowOutput,
    page: &WeakEntity<GameLogPage>,
    deleting: &Rc<RefCell<String>>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let key = rows::row_key(row);
    let can_delete = rows::can_delete(row);
    let world_id = rows::world_id(row);
    let can_history = kind_of(row) == "Location" && !world_id.is_empty();
    if !can_delete && !can_history {
        return div().into_any_element();
    }
    let p = theme(cx).palette().clone();
    let muted = p.get("content-tertiary");
    let id = format!("gl-a-{}", rows::table_row_id(row));
    let mut line = div().flex().items_center().justify_end().gap(px(8.));
    if can_delete {
        let busy = *deleting.borrow() == key;
        let shift = window.modifiers().shift;
        if busy {
            line = line.child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(24.))
                    .child(spinner_sized(format!("{id}-busy"), 14., muted)),
            );
        } else {
            let (page, row) = (page.clone(), row.clone());
            let (name, color) = if shift {
                ("x", p.get("destructive"))
            } else {
                ("trash-2", muted)
            };
            line = line.child(icon_button(
                format!("{id}-delete"),
                name,
                t("common.actions.delete", cx),
                Some(color),
                move |event, window, cx| {
                    let skip = event.modifiers().shift || window.modifiers().shift;
                    let row = row.clone();
                    let _ = page.update(cx, |p, cx| p.delete_row(row, skip, window, cx));
                },
                cx,
            ));
        }
    }
    if can_history {
        let location = rows::location_target(row);
        let target = if location.is_empty() {
            world_id
        } else {
            location
        };
        let name = row.world_name.clone().unwrap_or_default();
        line = line.child(icon_button(
            format!("{id}-history"),
            "file-text",
            t("view.game_log.action.show_instance_history", cx),
            Some(muted),
            move |_, window, cx| {
                actions::previous_instances((target.clone(), name.clone(), false), window, cx)
            },
            cx,
        ));
    }
    line.into_any_element()
}
