//! `DashboardGameLogWidget`: the latest 200 game log rows as a timeline,
//! with the widget's filters and the detail switch.

use std::time::Duration;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Subscription, Window};
use vrcx_0_contracts::game_log_query::{GameLogQuery, GameLogQueryOutput, GameLogRowOutput};
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::{user_facing_error, ScrollArea};
use vrcx_0_native_kit::overlay::{hint_tooltip, MenuEntry, MenuItem};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::model::{filter_active, next_filter_config, Config};
use super::widget::{self, filter_strings, Updater};
use crate::entity::actions;
use crate::entity::location::Location;
use crate::entity::user::affinity_badge;
use crate::revisions::{Seen, Topic};
use crate::session::Session;

/// `GAME_LOG_WIDGET_MAX_ROWS`.
const MAX_ROWS: i64 = 200;
/// `GAME_LOG_LIVE_REFRESH_THROTTLE_MS`.
const LIVE_REFRESH_MS: u64 = 1000;

/// `GAME_LOG_FILTER_TYPES`.
pub const FILTER_TYPES: [&str; 9] = [
    "Location",
    "OnPlayerJoined",
    "OnPlayerLeft",
    "PortalSpawn",
    "VideoPlay",
    "Event",
    "External",
    "StringLoad",
    "ImageLoad",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Idle,
    Running,
    Ready,
    Error,
}

#[derive(Clone, PartialEq)]
struct LoadKey {
    user: String,
    filters: Vec<String>,
    max_table: i64,
}

/// `tableLimits`' `maxTableSize`.
fn max_table(session: &Session) -> i64 {
    session
        .preferences
        .pointer("/tableLimits/maxTableSize")
        .and_then(|v| v.as_i64())
        .filter(|n| *n > 0)
        .unwrap_or(500)
}

pub struct GameLogWidget {
    session: Entity<Session>,
    id: SharedString,
    config: Config,
    updater: Option<Updater>,
    rows: Vec<GameLogRowOutput>,
    load: Load,
    detail: String,
    loaded_for: Option<LoadKey>,
    last_log_ms: f64,
    /// [`Session::game_log_rows`] as last seen.
    last_log_rows: u64,
    live_pending: bool,
    request: u64,
    /// Records deleted or imported.
    log_seen: Seen,
    _session: Subscription,
}

fn opt(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or("").trim()
}

fn show_detail(config: &Config) -> bool {
    config.get("showDetail").and_then(|v| v.as_bool()) == Some(true)
}

fn first<'a>(values: &[&'a Option<String>]) -> &'a str {
    values
        .iter()
        .map(|v| opt(v))
        .find(|v| !v.is_empty())
        .unwrap_or("")
}

/// `describeGameLogDetail(row).primary`.
pub fn describe_detail(row: &GameLogRowOutput) -> String {
    match row.r#type.trim() {
        "Location" => first(&[&row.world_name, &row.location]).to_string(),
        "PortalSpawn" => first(&[&row.world_name, &row.instance_id]).to_string(),
        "OnPlayerJoined" | "OnPlayerLeft" | "Notification" => String::new(),
        "VideoPlay" => {
            let label = first(&[&row.video_name, &row.video_url]);
            if opt(&row.video_id).is_empty() {
                label.to_string()
            } else {
                format!("{}: {label}", opt(&row.video_id))
            }
        }
        "Event" => opt(&row.data).to_string(),
        "External" => opt(&row.message).to_string(),
        "StringLoad" | "ImageLoad" => opt(&row.resource_url).to_string(),
        _ => first(&[&row.message, &row.data, &row.location]).to_string(),
    }
}

/// `getGameLogExternalTarget`: where a video or resource row links to.
pub fn external_target(row: &GameLogRowOutput) -> String {
    match row.r#type.trim() {
        "VideoPlay" => {
            let (id, name, url) = (
                opt(&row.video_id),
                opt(&row.video_name),
                opt(&row.video_url),
            );
            if id == "LSMedia" || (id == "PopcornPalace" && url == name) {
                String::new()
            } else {
                url.to_string()
            }
        }
        "StringLoad" | "ImageLoad" => opt(&row.resource_url).to_string(),
        _ => String::new(),
    }
}

impl GameLogWidget {
    pub fn new(
        session: Entity<Session>,
        id: impl Into<SharedString>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cx.observe(&session, |widget, _, cx| widget.on_session(cx));
        let last_log_ms = session.read(cx).status.last_game_log_ms;
        let last_log_rows = session.read(cx).game_log_rows;
        let mut widget = Self {
            session,
            id: id.into(),
            config: Config::new(),
            updater: None,
            rows: Vec::new(),
            load: Load::Idle,
            detail: String::new(),
            loaded_for: None,
            last_log_ms,
            last_log_rows,
            live_pending: false,
            request: 0,
            log_seen: Seen::new(Topic::GameLog),
            _session: sub,
        };
        widget.on_session(cx);
        widget
    }

    pub fn set_config(
        &mut self,
        config: &Config,
        updater: Option<Updater>,
        cx: &mut Context<Self>,
    ) {
        self.updater = updater;
        if self.config != *config {
            self.config = config.clone();
            self.on_session(cx);
        }
    }

    fn key(&self, cx: &App) -> LoadKey {
        LoadKey {
            user: self.session.read(cx).user_id.to_string(),
            filters: filter_strings(&self.config),
            max_table: max_table(self.session.read(cx)),
        }
    }

    fn on_session(&mut self, cx: &mut Context<Self>) {
        let key = self.key(cx);
        let log_ms = self.session.read(cx).status.last_game_log_ms;
        let log_rows = self.session.read(cx).game_log_rows;
        if self.loaded_for.as_ref() != Some(&key) {
            self.loaded_for = Some(key);
            self.last_log_ms = log_ms;
            self.last_log_rows = log_rows;
            self.reload(cx);
        } else if log_ms != self.last_log_ms || log_rows != self.last_log_rows {
            self.last_log_ms = log_ms;
            self.last_log_rows = log_rows;
            self.schedule_live(cx);
        }
        cx.notify();
    }

    /// `useThrottledValue` of the game log events: at most one a second.
    fn schedule_live(&mut self, cx: &mut Context<Self>) {
        if self.live_pending {
            return;
        }
        self.live_pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(LIVE_REFRESH_MS))
                .await;
            let _ = this.update(cx, |widget, cx| {
                widget.live_pending = false;
                widget.reload(cx);
            });
        })
        .detach();
    }

    /// `gameLogRepository.queryGameLog` with the widget's filters.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.request += 1;
        let request = self.request;
        let s = self.session.read(cx);
        if s.user_id.is_empty() {
            self.rows.clear();
            self.load = Load::Idle;
            self.detail.clear();
            return;
        }
        let Some(backend) = s.backend.clone() else {
            return;
        };
        let max_table = max_table(s);
        let mut filters: Vec<String> = Vec::new();
        for filter in filter_strings(&self.config) {
            if !filters.contains(&filter) {
                filters.push(filter);
            }
        }
        if self.rows.is_empty() {
            self.load = Load::Running;
        }
        self.detail.clear();
        let max_rows = max_table.min(MAX_ROWS);
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.local_data()
                        .game_log_query(GameLogQuery::LookupRows {
                            filters,
                            vip_list: Vec::new(),
                            max_entries: Some(max_table),
                            max_rows: Some(max_rows),
                        })
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |widget, cx| {
                if widget.request != request {
                    return;
                }
                match result {
                    Some(Ok(
                        GameLogQueryOutput::LookupRows(rows)
                        | GameLogQueryOutput::SearchRows(rows)
                        | GameLogQueryOutput::RowsByLocation(rows),
                    )) => {
                        widget.rows = rows.into_iter().take(MAX_ROWS as usize).collect();
                        widget.load = Load::Ready;
                    }
                    Some(Ok(_)) => {
                        widget.rows.clear();
                        widget.load = Load::Ready;
                    }
                    Some(Err(error)) => {
                        widget.rows.clear();
                        widget.load = Load::Error;
                        widget.detail = error;
                    }
                    None => {
                        widget.rows.clear();
                        widget.load = Load::Error;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn settings_menu(&self, cx: &App) -> Option<AnyElement> {
        let updater = self.updater.clone()?;
        let config = self.config.clone();
        let item = |label: String, checked: bool, apply: Box<dyn Fn(&Config) -> Config>| {
            let (updater, config) = (updater.clone(), config.clone());
            MenuItem::new(label)
                .checked(checked)
                .keep_open()
                .on_select(move |window, cx| updater(apply(&config), window, cx))
        };
        let mut entries: Vec<MenuEntry> = Vec::new();
        for filter in FILTER_TYPES {
            entries.push(
                item(
                    t(&format!("view.game_log.filters.{filter}"), cx).to_string(),
                    filter_active(&config, filter),
                    Box::new(move |config| next_filter_config(config, filter, &FILTER_TYPES)),
                )
                .into(),
            );
        }
        entries.push(MenuEntry::Separator);
        entries.push(
            item(
                t("dashboard.widget.config.detail", cx).to_string(),
                show_detail(&config),
                Box::new(|config| {
                    let mut next = config.clone();
                    next.insert("showDetail".into(), (!show_detail(config)).into());
                    next
                }),
            )
            .into(),
        );
        Some(widget::config_menu(&self.id, entries, cx))
    }
}

/// `GameLogWidgetUserName`.
fn user_name(id: &str, row: &GameLogRowOutput, muted: bool, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let user_id = opt(&row.user_id).to_string();
    let name = opt(&row.display_name).to_string();
    let hover = p.get("content-primary");
    div()
        .id(SharedString::from(format!("{id}-user")))
        .min_w_0()
        .truncate()
        .when(muted, |el| {
            el.text_color(p.get("muted-foreground").opacity(0.7))
        })
        .when(!user_id.is_empty(), |el| {
            let name = name.clone();
            el.cursor_pointer()
                .hover(move |s| s.text_color(hover))
                .on_click(move |_, window, cx| {
                    actions::open_user((user_id.clone(), name.clone()), window, cx)
                })
        })
        .child(name)
        .into_any_element()
}

/// `GameLogWidgetAffinity`: a `w-4` slot with the badge.
fn affinity(row: &GameLogRowOutput, session: &Entity<Session>, cx: &App) -> AnyElement {
    let s = session.read(cx);
    let user = opt(&row.user_id);
    let is_favorite = !user.is_empty() && s.roster.favorites.contains(user);
    let is_friend = !user.is_empty() && s.roster.friends.contains_key(user);
    div()
        .flex()
        .flex_none()
        .w(px(16.))
        .mr(px(4.))
        .justify_center()
        .children(affinity_badge(is_friend, is_favorite, true, None, cx))
        .into_any_element()
}

/// `GameLogWidgetLocation`.
fn location(id: &str, row: &GameLogRowOutput, session: &Entity<Session>, cx: &App) -> AnyElement {
    let tag = opt(&row.location);
    let p = theme(cx).palette();
    if tag.is_empty() {
        return div()
            .min_w_0()
            .truncate()
            .text_color(p.get("muted-foreground"))
            .child(opt(&row.world_name).to_string())
            .into_any_element();
    }
    div()
        .min_w_0()
        .flex_1()
        .truncate()
        .text_color(p.get("foreground"))
        .child(
            Location::new(SharedString::from(format!("{id}-location")), tag, session)
                .hint(opt(&row.world_name))
                .group_hint(opt(&row.group_name))
                .context_menu()
                .disable_tooltip(),
        )
        .into_any_element()
}

/// `GameLogEntryContent`.
fn entry_content(
    id: &str,
    row: &GameLogRowOutput,
    show_detail: bool,
    session: &Entity<Session>,
    cx: &App,
) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    let line = || div().flex().min_w_0().items_center();
    let lead = |name: &'static str| div().flex_none().mr(px(4.)).child(icon(name, 14., muted));
    match row.r#type.trim() {
        "Location" => line()
            .child(lead("map-pin"))
            .child(location(id, row, session, cx))
            .into_any_element(),
        "OnPlayerJoined" => line()
            .child(lead("log-in"))
            .child(affinity(row, session, cx))
            .child(user_name(id, row, false, cx))
            .into_any_element(),
        "OnPlayerLeft" => line()
            .child(lead("log-out"))
            .child(affinity(row, session, cx))
            .child(user_name(id, row, true, cx))
            .into_any_element(),
        "PortalSpawn" => line()
            .child(lead("waypoints"))
            .child(affinity(row, session, cx))
            .child(user_name(id, row, false, cx))
            .child(
                div()
                    .flex_none()
                    .mx(px(4.))
                    .text_color(muted)
                    .child("\u{2192}"),
            )
            .child(location(id, row, session, cx))
            .into_any_element(),
        "VideoPlay" => {
            let label = first(&[&row.video_name, &row.video_url]).to_string();
            let video_id = opt(&row.video_id).to_string();
            let target = external_target(row);
            let tip = if video_id.is_empty() {
                label.clone()
            } else {
                format!("{video_id}: {label}")
            };
            let body = line()
                .child(lead("play"))
                .when(!video_id.is_empty(), |el| {
                    el.child(
                        div()
                            .flex_none()
                            .mr(px(4.))
                            .text_color(muted)
                            .child(format!("{video_id}:")),
                    )
                })
                .child(
                    div()
                        .id(SharedString::from(format!("{id}-video")))
                        .min_w_0()
                        .truncate()
                        .text_color(muted)
                        .when(!target.is_empty(), |el| {
                            el.cursor_pointer()
                                .underline()
                                .on_click(move |_, _, cx| cx.open_url(&target))
                        })
                        .child(label),
                );
            hint_tooltip(SharedString::from(format!("{id}-video-tip")), body, tip)
                .into_any_element()
        }
        _ => {
            let detail = describe_detail(row);
            let name = opt(&row.display_name).to_string();
            let label = if name.is_empty() {
                detail.clone()
            } else {
                name.clone()
            };
            let expanded = show_detail && !name.is_empty() && detail != name;
            line()
                .child(div().truncate().child(label))
                .when(expanded, |el| {
                    el.child(
                        div()
                            .ml(px(4.))
                            .min_w_0()
                            .truncate()
                            .text_color(muted)
                            .child(format!("\u{2014} {detail}")),
                    )
                })
                .into_any_element()
        }
    }
}

impl Render for GameLogWidget {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.log_seen.changed() {
            self.reload(cx);
        }
        let id = self.id.to_string();
        let user_ready = !self.session.read(cx).user_id.is_empty();
        let show_detail = show_detail(&self.config);
        let header = widget::header(
            &id,
            t("dashboard.registry.game_log", cx),
            "history",
            Some("game-log"),
            (!self.rows.is_empty()).then_some(self.rows.len()),
            self.settings_menu(cx).into_iter().collect(),
            cx,
        );

        let body: AnyElement = if !user_ready {
            widget::empty_state(
                t("view.dashboard.error.game_log_unavailable", cx),
                t(
                    "view.dashboard.label.sign_in_before_the_dashboard_can_query_game_log_rows",
                    cx,
                ),
            )
        } else if self.load == Load::Error {
            widget::empty_state(
                t("view.dashboard.error.game_log_widget_failed", cx),
                user_facing_error(&self.detail, "The local game-log query did not complete."),
            )
        } else if self.load == Load::Running && self.rows.is_empty() {
            widget::loading(
                &id,
                t("view.dashboard.loading.loading_game_log_widget", cx),
                cx,
            )
        } else if self.rows.is_empty() {
            widget::empty_state(
                t("view.dashboard.empty.no_game_log_rows", cx),
                t(
                    "view.dashboard.label.the_current_filter_set_did_not_return_any_recent_game_log_activity",
                    cx,
                ),
            )
        } else {
            let muted = theme(cx).palette().get("muted-foreground");
            let rows: Vec<AnyElement> = self
                .rows
                .iter()
                .enumerate()
                .map(|(index, row)| {
                    let row_id = format!("{id}-{index}");
                    let kind = row.r#type.trim();
                    let key = format!("view.game_log.filters.{kind}");
                    let translated = t(&key, cx).to_string();
                    let type_label = if translated == key {
                        kind.to_string()
                    } else {
                        translated
                    };
                    let content = div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(8.))
                        .child(div().min_w_0().flex_1().truncate().child(entry_content(
                            &row_id,
                            row,
                            show_detail,
                            &self.session,
                            cx,
                        )))
                        .child(
                            div()
                                .flex_none()
                                .w(px(80.))
                                .truncate()
                                .text_right()
                                .text_size(px(text::XS))
                                .text_color(muted)
                                .child(type_label),
                        );
                    widget::timeline_row(
                        &row_id,
                        &row.created_at,
                        index
                            .checked_sub(1)
                            .map(|i| self.rows[i].created_at.as_str()),
                        index == 0,
                        &self.session,
                        content,
                        cx,
                    )
                })
                .collect();
            ScrollArea::new(SharedString::from(format!("{id}-scroll")))
                .flex_1()
                .min_h_0()
                .child(div().flex().flex_col().children(rows))
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(header)
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: &str) -> GameLogRowOutput {
        GameLogRowOutput {
            row_id: 1,
            created_at: "2026-01-01T00:00:00Z".into(),
            r#type: kind.into(),
            display_name: None,
            user_id: None,
            location: None,
            instance_id: None,
            world_id: None,
            world_name: None,
            group_name: None,
            time: None,
            video_url: None,
            video_name: None,
            video_id: None,
            resource_url: None,
            data: None,
            message: None,
        }
    }

    #[test]
    fn describes_a_row_by_its_type() {
        let mut video = row("VideoPlay");
        video.video_id = Some("YouTube".into());
        video.video_name = Some("Song".into());
        video.video_url = Some("https://x".into());
        assert_eq!(describe_detail(&video), "YouTube: Song");
        let mut location = row("Location");
        location.location = Some("wrld_1:2".into());
        assert_eq!(describe_detail(&location), "wrld_1:2");
        location.world_name = Some("World".into());
        assert_eq!(describe_detail(&location), "World");
        assert_eq!(describe_detail(&row("OnPlayerJoined")), "");
    }

    #[test]
    fn external_targets_skip_in_world_players() {
        let mut video = row("VideoPlay");
        video.video_id = Some("LSMedia".into());
        video.video_url = Some("https://x".into());
        assert_eq!(external_target(&video), "");
        video.video_id = Some("YouTube".into());
        assert_eq!(external_target(&video), "https://x");
        let mut image = row("ImageLoad");
        image.resource_url = Some("https://img".into());
        assert_eq!(external_target(&image), "https://img");
    }
}
