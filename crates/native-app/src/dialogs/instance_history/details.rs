//! `PreviousInstanceDetailsPanel`: one visit's header (back, the instance,
//! copy world name, launch / invite), its world thumbnail, date, stay,
//! creator and the avatars you wore, then its players as a table or a
//! timeline (`getPlayersFromInstance` / `getPlayerDetailFromInstance`).

use std::collections::HashMap;
use std::time::Duration;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use chrono::TimeZone;
use gpui::{div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Window};
use serde_json::Value;
use vrcx_0_contracts::game_log_query::{
    GameLogPlayerDetailOutput, GameLogQuery, GameLogQueryOutput,
};
use vrcx_0_contracts::AvatarWearSegment;
use vrcx_0_native_kit::components::{
    alert, avatar_group_count, icon, spinner_sized, AlertVariant, AvatarGroup, AvatarSize, Button,
    ButtonSize, ButtonVariant,
};
use vrcx_0_native_kit::data_table::{Column, ColumnLabel, DataTable, DataTableState};
use vrcx_0_native_kit::dates::{
    format_clock, format_compact_date_time, format_date_filter_or_fallback, DateFilter,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, HoverCard, Tooltip};
use vrcx_0_native_kit::page::{page_back_button, toolbar_segmented, SegmentOption};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, text_features, theme};

use super::rows::{
    chart_rows, duration_text, normalize_players, resolve_player_name, segment_name,
    span_visit_window, timeline_rows, ChartPeople, InstanceRow, PlayerRow,
};
use super::{creator_cell, text_xs, Action, UserNames, EMPTY_VALUE};
use crate::entity::actions::{self, copy_text};
use crate::entity::instance::{InstanceActionBar, InstanceTarget};
use crate::entity::location::Location;
use crate::entity::text::date_prefs;
use crate::entity::user::affinity_badge;
use crate::session::Session;

/// `DETAILS_LOADING_INDICATOR_DELAY_MS`.
const LOADING_INDICATOR_DELAY: Duration = Duration::from_millis(150);
/// `STACKED_AVATAR_LIMIT`.
const STACKED_AVATAR_LIMIT: usize = 3;
/// At most this many missing player profiles are fetched.
const PROFILE_FETCH_LIMIT: usize = 50;

#[derive(Clone, Debug, PartialEq)]
enum Status {
    Running,
    Ready,
    Error(String),
}

pub struct DetailsPanel {
    session: Entity<Session>,
    users: UserNames,
    row: InstanceRow,
    show_title: bool,
    on_back: Option<Action>,
    /// `detailsViewMode`: 0 players, 1 timeline.
    mode: usize,
    status: Status,
    show_loading: bool,
    players: Vec<PlayerRow>,
    details: Vec<GameLogPlayerDetailOutput>,
    segments: Vec<AvatarWearSegment>,
    table: Entity<DataTableState<PlayerRow>>,
    max_height: f32,
    _observe: gpui::Subscription,
}

impl DetailsPanel {
    pub fn new(
        session: Entity<Session>,
        users: UserNames,
        row: InstanceRow,
        show_title: bool,
        on_back: Option<Action>,
        cx: &mut Context<Self>,
    ) -> Self {
        let start = row.created_ms();
        let columns = player_columns(&session, start);
        let table = cx.new(|_| DataTableState::new(columns, Vec::new()));
        let observe = cx.observe(&session, |_, _, cx| cx.notify());
        let mut panel = Self {
            session,
            users,
            row,
            show_title,
            on_back,
            mode: 0,
            status: Status::Running,
            show_loading: false,
            players: Vec::new(),
            details: Vec::new(),
            segments: Vec::new(),
            table,
            max_height: 640.,
            _observe: observe,
        };
        panel.load(cx);
        panel.load_avatar_segments(cx);
        panel
    }

    /// The visit the panel shows.
    pub fn row(&self) -> &InstanceRow {
        &self.row
    }

    /// Reads the visit's players and avatars again, keeping the shown ones.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.load(cx);
        self.load_avatar_segments(cx);
    }

    pub fn set_max_height(&mut self, height: f32) {
        self.max_height = height;
    }

    /// The players and their join/leave rows for the visit's location.
    fn load(&mut self, cx: &mut Context<Self>) {
        let location = self.row.location();
        if location.is_empty() {
            self.status = Status::Ready;
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.status = Status::Error(load_failed_text(cx));
            return;
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(LOADING_INDICATOR_DELAY)
                .await;
            let _ = this.update(cx, |s, cx| {
                s.show_loading = true;
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    let data = h.local_data();
                    let players = data
                        .game_log_query(GameLogQuery::PlayersFromInstance {
                            location: location.clone(),
                        })
                        .map_err(|e| e.to_string())?;
                    let details = data
                        .game_log_query(GameLogQuery::PlayerDetailFromInstance { location })
                        .map_err(|e| e.to_string())?;
                    Ok::<_, String>((players, details))
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |s, cx| {
                match result {
                    Ok((players, details)) => {
                        s.players = match players {
                            GameLogQueryOutput::PlayersFromInstance(rows) => {
                                normalize_players(rows.into_iter().map(Into::into).collect())
                            }
                            _ => Vec::new(),
                        };
                        s.details = match details {
                            GameLogQueryOutput::PlayerDetailFromInstance(rows) => rows,
                            _ => Vec::new(),
                        };
                        s.status = Status::Ready;
                    }
                    // A reload that failed leaves the players as they were.
                    Err(_) if s.status == Status::Ready => {}
                    Err(error) => {
                        s.players.clear();
                        s.details.clear();
                        s.status = Status::Error(if error.trim().is_empty() {
                            load_failed_text(cx)
                        } else {
                            error
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `useInstanceAvatarWearSegments`: the avatars you wore during the
    /// visit; while you are still there, the one you wear now runs to now.
    fn load_avatar_segments(&mut self, cx: &mut Context<Self>) {
        let Some((start, end)) = self.row.visit_window() else {
            return;
        };
        let location = self.row.location();
        let s = self.session.read(cx);
        let user_id = s.user_id.to_string();
        let Some(backend) = s.backend.clone() else {
            return;
        };
        if user_id.is_empty() || start == 0. {
            return;
        }
        let ongoing = s.game_running
            && !location.is_empty()
            && s.current_location == location
            && end <= start;
        let snapshot = s.current_user.clone();
        let now = vrcx_0_native_kit::dates::now_ms() as f64;
        let to = if ongoing { now } else { end };
        cx.spawn(async move |this, cx| {
            let rows = backend
                .call(move |h| {
                    h.local_data()
                        .avatar_wear_segments(user_id, start as i64, to as i64)
                        .ok()
                })
                .await
                .flatten();
            let Some(mut rows) = rows else {
                return;
            };
            let text = |k: &str| {
                snapshot
                    .get(k)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string()
            };
            let live = text("currentAvatar");
            let swap = snapshot
                .get("$previousAvatarSwapTime")
                .and_then(Value::as_f64)
                .unwrap_or(0.);
            if ongoing
                && !live.is_empty()
                && swap != 0.
                && rows.last().map(|r| r.avatar_id.as_str()) != Some(live.as_str())
            {
                rows.push(AvatarWearSegment {
                    avatar_id: live,
                    name: text("currentAvatarName"),
                    thumbnail_image_url: text("currentAvatarThumbnailImageUrl"),
                    image_url: text("currentAvatarImageUrl"),
                    started_at_ms: swap.max(start) as i64,
                    ended_at_ms: now as i64,
                });
            }
            let segments = span_visit_window(rows, start as i64, to as i64);
            let _ = this.update(cx, |s, cx| {
                s.segments = segments;
                cx.notify();
            });
        })
        .detach();
    }

    /// The players with the names and affinity they are shown with; names
    /// still missing are looked up (`getUserProfile`, at most 50).
    fn shown_players(&self, cx: &mut App) -> Vec<PlayerRow> {
        let mut fetched = 0;
        let mut out = Vec::with_capacity(self.players.len());
        for player in &self.players {
            let known = if player.user_id.is_empty() {
                None
            } else if player.needs_profile() && fetched < PROFILE_FETCH_LIMIT {
                fetched += 1;
                self.users.name(&player.user_id, &self.session, cx)
            } else {
                let s = self.session.read(cx);
                s.roster
                    .friends
                    .get(&player.user_id)
                    .map(|f| f.display_name.clone())
            };
            let s = self.session.read(cx);
            out.push(PlayerRow {
                shown_name: resolve_player_name(
                    &player.display_name,
                    &player.user_id,
                    known.as_deref(),
                ),
                is_friend: s.roster.friends.contains_key(&player.user_id),
                is_favorite: s.roster.favorites.contains(&player.user_id),
                ..player.clone()
            });
        }
        out
    }

    /// `InstanceSummaryHeading` and the toolbar row.
    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let location = self.row.location();
        let world_name = self.row.world_name.clone();
        let back = self.on_back.clone().map(|back| {
            page_back_button(
                "ih-details-back",
                t("common.actions.back", cx),
                move |_, window, cx| back(window, cx),
                cx,
            )
        });
        let heading = self.show_title.then(|| {
            let summary: AnyElement = if location.is_empty() {
                let text = super::instance_details_summary(&self.row, self.session.read(cx), cx);
                div().child(text).into_any_element()
            } else {
                Location::new("ih-details-location", location.clone(), &self.session)
                    .hint(world_name.clone())
                    .show_instance_id(true)
                    .min_w_0()
                    .into_any_element()
            };
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(text::BASE))
                        .line_height(px(text::BASE_LINE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t("dialog.previous_instances.info", cx)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .gap(px(4.))
                        .text_size(px(text::SM))
                        .text_color(p.get("muted-foreground"))
                        .child(div().min_w_0().child(summary))
                        .children(copy_world_name_button(&world_name, cx)),
                )
        });
        let target = InstanceTarget {
            world_name: world_name.clone(),
            ..InstanceTarget::new(location)
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .children(back)
            .children(heading)
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .when(!self.show_title, |el| {
                        el.children(copy_world_name_button(&world_name, cx))
                    })
                    .child(
                        InstanceActionBar::new("ih-details-bar", target)
                            .show_refresh(false)
                            .show_info(false),
                    ),
            )
            .into_any_element()
    }

    /// The thumbnail and the `dl` of date, stay, creator and avatars.
    fn info(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let world_id = self.row.place().world_id;
        let prefs = date_prefs(self.session.read(cx));
        let date = format_date_filter_or_fallback(
            self.row.created_at.as_str(),
            DateFilter::Long,
            &prefs,
            EMPTY_VALUE,
            EMPTY_VALUE,
        );
        let fact = |label: SharedString, value: AnyElement| {
            div()
                .min_w_0()
                .child(
                    text_xs(div())
                        .text_color(p.get("muted-foreground"))
                        .child(label),
                )
                .child(
                    div()
                        .mt(px(4.))
                        .min_w_0()
                        .font_weight(FontWeight::MEDIUM)
                        .child(value),
                )
        };
        let tnum = text_features(&["tnum"]);
        let creator: AnyElement =
            if self.row.owner_user_id().is_empty() && self.row.owner_group_id().is_empty() {
                div()
                    .text_color(p.get("muted-foreground"))
                    .child(EMPTY_VALUE)
                    .into_any_element()
            } else {
                creator_cell(
                    "ih-details-creator".into(),
                    &self.row,
                    &self.session,
                    &self.users,
                    cx,
                )
            };
        let thumb = (!world_id.is_empty()).then(|| {
            let names = self.session.read(cx).names.clone();
            let url = names
                .world_thumbnail(&world_id, &self.session, cx)
                .unwrap_or_default();
            div()
                .flex_none()
                .w(px(128.))
                .h(px(96.))
                .overflow_hidden()
                .rounded(radius_lg())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.get("muted"))
                .child(RemoteImage::new(url).size_hint(128.).rounded(8.))
        });
        div()
            .flex()
            .flex_none()
            .items_start()
            .gap(px(16.))
            .children(thumb)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_1()
                    .min_w_0()
                    .gap_x(px(40.))
                    .gap_y(px(12.))
                    .text_size(px(text::SM))
                    .child(fact(
                        t("table.previous_instances.date", cx),
                        div()
                            .truncate()
                            .font_features(tnum.clone())
                            .child(date)
                            .into_any_element(),
                    ))
                    .child(fact(
                        t("table.previous_instances.time", cx),
                        div()
                            .font_features(tnum)
                            .child(self.row.duration())
                            .into_any_element(),
                    ))
                    .child(fact(
                        t("table.previous_instances.instance_creator", cx),
                        creator,
                    ))
                    .children(avatar_summary(&self.segments, cx)),
            )
            .into_any_element()
    }
}

fn load_failed_text(cx: &App) -> String {
    t(
        "dialog.previous_instances.error.failed_to_load_instance_details",
        cx,
    )
    .to_string()
}

/// `-` for a zero count, else the count.
fn visits_text(player: &PlayerRow) -> String {
    if player.count > 0 {
        player.count.to_string()
    } else {
        "-".into()
    }
}

/// `-` without time, else the duration.
fn stay_text(player: &PlayerRow) -> String {
    if player.time > 0 {
        duration_text(player.time as f64, false)
    } else {
        "-".into()
    }
}

/// `CopyInstanceWorldNameButton`.
fn copy_world_name_button(world_name: &str, cx: &App) -> Option<AnyElement> {
    let name = world_name.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let label = t("dialog.previous_instances.action.copy_world_name", cx);
    let button = Button::new("ih-copy-world-name", "")
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::IconXsMd)
        .icon("copy")
        .on_click(move |_, _, cx| {
            let value = t("dialog.world.info.name", cx).to_string();
            copy_text(
                &name,
                t_with("dialog.world.dynamic.value_copied", &[("value", value)], cx),
                cx,
            );
        });
    Some(
        div()
            .flex_none()
            .child(hint_tooltip("ih-copy-world-name-tip", button, label))
            .into_any_element(),
    )
}

/// `openAvatarDialog({ avatarId: segment.avatarId })`.
pub fn open_wear_avatar(segment: &AvatarWearSegment, window: &mut Window, cx: &mut App) {
    actions::open_avatar(
        crate::entity::actions::AvatarTarget {
            avatar_id: segment.avatar_id.clone(),
            ..Default::default()
        },
        window,
        cx,
    );
}

/// A worn avatar's image in a `size` circle, a user icon without one.
pub fn wear_avatar_image(segment: &AvatarWearSegment, size: f32, cx: &App) -> gpui::Div {
    let p = theme(cx).palette();
    let url = if segment.thumbnail_image_url.is_empty() {
        segment.image_url.clone()
    } else {
        segment.thumbnail_image_url.clone()
    };
    let fallback = div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(icon(
            "user",
            (size / 2.).max(10.),
            p.get("muted-foreground"),
        ));
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .overflow_hidden()
        .bg(p.get("muted"))
        .child(
            RemoteImage::new(url)
                .size_hint(size)
                .rounded(size / 2.)
                .fallback(fallback),
        )
}

/// `InstanceAvatarWearSummary`: up to three worn avatars, then `+N` with
/// the full list on hover.
fn avatar_summary(segments: &[AvatarWearSegment], cx: &App) -> Option<AnyElement> {
    if segments.is_empty() {
        return None;
    }
    let p = theme(cx).palette().clone();
    let label = t("table.previous_instances.avatars", cx);
    let extra = segments.len().saturating_sub(STACKED_AVATAR_LIMIT);
    let mut group = AvatarGroup::new();
    for (i, segment) in segments.iter().take(STACKED_AVATAR_LIMIT).enumerate() {
        let open = segment.clone();
        group = group.child(Tooltip::new(
            SharedString::from(format!("ih-wear-{i}")),
            wear_avatar_image(segment, 24., cx)
                .id(("ih-wear-open", i))
                .cursor_pointer()
                .on_click(move |_, window, cx| open_wear_avatar(&open, window, cx)),
            segment_name(segment),
        ));
    }
    if extra > 0 {
        let list = segments.to_vec();
        let list_label = label.clone();
        let count = text_xs(avatar_group_count(format!("+{extra}"), AvatarSize::Sm, cx))
            .font_features(text_features(&["tnum"]));
        group = group.child(
            HoverCard::new("ih-wear-more", count)
                .side(vrcx_0_native_kit::overlay::Side::Bottom)
                .align(Align::Start)
                .side_offset(6.)
                .delays(Duration::from_millis(250), Duration::from_millis(120))
                .width(288.)
                .padding(6.)
                .content(move |window, cx| wear_segment_list(&list_label, &list, window, cx)),
        );
    }
    Some(
        div()
            .min_w_0()
            .child(
                text_xs(div())
                    .text_color(p.get("muted-foreground"))
                    .child(label),
            )
            .child(div().mt(px(4.)).flex().items_center().child(group))
            .into_any_element(),
    )
}

/// `WearSegmentList` under its label.
fn wear_segment_list(
    label: &SharedString,
    segments: &[AvatarWearSegment],
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let prefs = cx
        .try_global::<crate::entity::AppSession>()
        .map(|s| date_prefs(s.0.read(cx)))
        .unwrap_or_default();
    div()
        .flex()
        .flex_col()
        .child(
            text_xs(div())
                .px(px(8.))
                .pt(px(4.))
                .pb(px(2.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("muted-foreground"))
                .child(label.clone()),
        )
        .child(
            div()
                .id("ih-wear-list")
                .max_h(px(288.))
                .smooth_scroll_y(window, cx)
                .py(px(4.))
                .children(segments.iter().enumerate().map(|(i, segment)| {
                    let open = segment.clone();
                    div()
                        .id(("ih-wear-row", i))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .min_w_0()
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(radius_md())
                        .cursor_pointer()
                        .hover(|el| el.bg(p.get("muted")))
                        .on_click(move |_, window, cx| open_wear_avatar(&open, window, cx))
                        .child(wear_avatar_image(segment, 24., cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(text::SM))
                                .child(segment_name(segment)),
                        )
                        .child(
                            text_xs(div())
                                .flex_none()
                                .text_color(p.get("muted-foreground"))
                                .font_features(text_features(&["tnum"]))
                                .child(format_clock(segment.started_at_ms as f64, &prefs, false)),
                        )
                })),
        )
        .into_any_element()
}

/// `isSameLocalDay`.
fn same_local_day(a: f64, b: f64) -> bool {
    let day = |ms: f64| {
        chrono::Local
            .timestamp_millis_opt(ms as i64)
            .single()
            .map(|d| d.date_naive())
    };
    day(a).is_some() && day(a) == day(b)
}

/// `playerTimestampText`: the clock on the visit's day, else the compact
/// date and time.
fn player_timestamp(ms: f64, instance_start: f64, session: &Session) -> String {
    if ms == 0. {
        return "\u{2014}".into();
    }
    let prefs = date_prefs(session);
    let text = if instance_start != 0. && same_local_day(ms, instance_start) {
        format_clock(ms, &prefs, false)
    } else {
        format_compact_date_time(ms, &prefs)
    };
    if text.is_empty() {
        "\u{2014}".into()
    } else {
        text
    }
}

/// `usePreviousInstancePlayerColumns`.
fn player_columns(session: &Entity<Session>, instance_start: f64) -> Vec<Column<PlayerRow>> {
    let numeric = |text: String| {
        div()
            .w_full()
            .flex()
            .justify_end()
            .font_features(text_features(&["tnum"]))
            .child(text)
            .into_any_element()
    };
    let (joined, left) = (session.clone(), session.clone());
    vec![
        Column::new(
            "displayName",
            ColumnLabel::Key("table.previous_instances.display_name"),
            220.,
            |r: &PlayerRow| SharedString::from(r.shown_name.clone()),
        )
        .min(120.)
        .primary()
        .unsortable()
        .fixed()
        .cell(|r, _, _, cx| player_name_cell(r, cx)),
        Column::new(
            "visits",
            ColumnLabel::Key("dialog.world.info.visits"),
            80.,
            |r: &PlayerRow| SharedString::from(visits_text(r)),
        )
        .min(60.)
        .unsortable()
        .fixed()
        .cell(move |r, _, _, _| numeric(visits_text(r))),
        Column::new(
            "joined",
            ColumnLabel::Key("table.previous_instances.joined"),
            128.,
            |r: &PlayerRow| SharedString::from(r.join_ms().to_string()),
        )
        .min(80.)
        .unsortable()
        .fixed()
        .cell(move |r, _, _, cx| {
            div()
                .font_features(text_features(&["tnum"]))
                .child(player_timestamp(
                    r.join_ms(),
                    instance_start,
                    joined.read(cx),
                ))
                .into_any_element()
        }),
        Column::new(
            "left",
            ColumnLabel::Key("table.previous_instances.left"),
            128.,
            |r: &PlayerRow| SharedString::from(r.leave_ms().to_string()),
        )
        .min(80.)
        .unsortable()
        .fixed()
        .cell(move |r, _, _, cx| {
            div()
                .font_features(text_features(&["tnum"]))
                .child(player_timestamp(
                    r.leave_ms(),
                    instance_start,
                    left.read(cx),
                ))
                .into_any_element()
        }),
        Column::new(
            "time",
            ColumnLabel::Key("table.previous_instances.time"),
            112.,
            |r: &PlayerRow| SharedString::from(stay_text(r)),
        )
        .min(70.)
        .unsortable()
        .fixed()
        .cell(move |r, _, _, _| numeric(stay_text(r))),
    ]
}

/// `PreviousInstancePlayerNameButton`: the affinity icon and the name,
/// opening the user.
fn player_name_cell(player: &PlayerRow, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    if player.user_id.is_empty() && player.shown_name.is_empty() {
        return div()
            .text_color(p.get("content-tertiary"))
            .child(EMPTY_VALUE)
            .into_any_element();
    }
    let name = if player.shown_name.is_empty() {
        player.user_id.clone()
    } else {
        player.shown_name.clone()
    };
    let target = (player.user_id.clone(), name.clone());
    let can_open = !player.user_id.is_empty();
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .max_w_full()
        .min_w_0()
        .children(affinity_badge(
            player.is_friend,
            player.is_favorite,
            true,
            None,
            cx,
        ))
        .child(
            div()
                .id(SharedString::from(format!(
                    "ih-player-{}-{name}",
                    player.user_id
                )))
                .min_w_0()
                .truncate()
                .when(can_open, |el| {
                    el.cursor_pointer().on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        actions::open_user(target.clone(), window, cx)
                    })
                })
                .child(name),
        )
        .into_any_element()
}

impl Render for DetailsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let shown = self.shown_players(cx);
        if self.table.read(cx).rows() != shown.as_slice() {
            self.table.update(cx, |table, cx| {
                table.set_rows(shown);
                cx.notify();
            });
        }
        let count = self.players.len();
        let this = cx.entity().downgrade();
        let segmented = toolbar_segmented(
            "ih-details-mode",
            &[
                SegmentOption::new(t("dialog.previous_instances.table_view", cx)),
                SegmentOption::new(t("dialog.previous_instances.chart_view", cx)),
            ],
            Some(self.mode),
            false,
            move |index, _, cx| {
                let _ = this.update(cx, |s, cx| {
                    s.mode = index;
                    cx.notify();
                });
            },
        );
        let running = self.status == Status::Running;
        let has_thumb = !self.row.place().world_id.is_empty();
        // Toolbar, gap, facts, gap, segmented row and `pt-2`.
        let above = 32. + 16. + if has_thumb { 96. } else { 48. } + 16. + 32. + 8.;
        let room = (self.max_height - above).max(120.);

        let content: AnyElement = match &self.status {
            Status::Error(error) => div()
                .pt(px(8.))
                .child(alert("", error.clone(), AlertVariant::Destructive, cx))
                .into_any_element(),
            _ if self.mode == 0 => {
                let rows = count.max(1) as f32;
                let empty = count == 0;
                let height = (32. + if empty { 96. } else { rows * 40. } + 2.).min(room);
                let empty_text = if running {
                    SharedString::default()
                } else {
                    t(
                        "dialog.previous_instances.empty.no_player_detail_rows_for_this_instance",
                        cx,
                    )
                };
                div()
                    .pt(px(8.))
                    .h(px(height + 8.))
                    .child(
                        DataTable::new("ih-players", &self.table)
                            .unpaginated()
                            .empty_text(empty_text)
                            .size_full(),
                    )
                    .into_any_element()
            }
            _ => {
                let s = self.session.read(cx);
                let friends = |id: &str| s.roster.friends.contains_key(id);
                let favorites = |id: &str| s.roster.favorites.contains(id);
                let known: HashMap<String, String> = s
                    .roster
                    .friends
                    .iter()
                    .map(|(id, f)| (id.clone(), f.display_name.clone()))
                    .collect();
                let user_id = s.user_id.to_string();
                let people = ChartPeople {
                    current_user_id: &user_id,
                    friends: &friends,
                    favorites: &favorites,
                    known_names: &known,
                };
                let rows =
                    timeline_rows(&chart_rows(&self.details, &people), self.row.visit_window());
                let max = (css(window.viewport_size().height) * 0.52).min(room);
                super::chart::timeline(&rows, &self.segments, max, cx)
            }
        };
        let loading = (running && self.show_loading).then(|| {
            let muted = p.get("muted-foreground");
            text_xs(div())
                .absolute()
                .top(px(4.))
                .right(px(4.))
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .py(px(4.))
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.get("popover"))
                .text_color(muted)
                .child(spinner_sized("ih-details-spinner", 14., muted))
                .child(t(
                    "dialog.previous_instances.loading.loading_instance_details",
                    cx,
                ))
        });

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .min_h_0()
            .w_full()
            .child(self.toolbar(cx))
            .child(self.info(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(segmented)
                            .child(text_xs(div()).text_color(p.get("muted-foreground")).child(
                                t_with(
                                    "dialog.previous_instances.label.players_count",
                                    &[("count", count.to_string())],
                                    cx,
                                ),
                            )),
                    )
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .min_h_0()
                            .child(div().when(running, |el| el.opacity(0.6)).child(content))
                            .children(loading),
                    ),
            )
    }
}
