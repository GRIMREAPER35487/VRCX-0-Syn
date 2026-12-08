//! `DashboardInstanceWidget`: the players in the current instance, with the
//! widget's columns (`useCurrentInstanceRoster` for the roster).

use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription,
    Window,
};
use serde_json::Value;
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::dates::{time_to_text, TimeUnitLabels};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::{hint_tooltip, MenuEntry, MenuItem};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::model::{active_columns, column_label, Config, INSTANCE_COLUMNS};
use super::widget::{self, join_compact, Updater};
use crate::entity::location::{access_label, Location};
use crate::entity::text::language_name;
use crate::roster::{locale_compare, Place, Trust};
use crate::session::{now_ms, Session};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Idle,
    Running,
    Ready,
    Error,
}

/// `CurrentInstanceRosterPlayer`.
#[derive(Clone, Debug, Default, PartialEq)]
struct Player {
    id: String,
    user_id: String,
    display_name: String,
    joined_at_ms: f64,
}

/// `CurrentInstanceRosterContext`.
#[derive(Clone, Debug, Default, PartialEq)]
struct Context_ {
    created_at: String,
    group_name: String,
    location: String,
    player_count: i64,
    player_facts_known: Option<bool>,
    world_name: String,
}

/// What the roster was loaded for.
#[derive(Clone, Debug, PartialEq)]
struct LoadKey {
    running: bool,
    location: String,
    started: i64,
    tail: i64,
    user: String,
}

pub struct InstanceWidget {
    session: Entity<Session>,
    id: SharedString,
    config: Config,
    updater: Option<Updater>,
    players: Vec<Player>,
    context: Context_,
    load: Load,
    detail: String,
    loaded_for: Option<LoadKey>,
    request: u64,
    /// `clockNow`, refreshed every 30 seconds.
    clock_ms: f64,
    _session: Subscription,
}

/// `normalizeString(displayName || username)` of the signed-in user.
fn current_name(current_user: &Value) -> String {
    let text = |key: &str| {
        current_user
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let name = text("displayName");
    if name.is_empty() {
        text("username")
    } else {
        name
    }
}

/// `parseTimeMs`: a number of ms or a date text; 0 when neither.
fn parse_ms(value: &str) -> f64 {
    let value = value.trim();
    if value.is_empty() {
        return 0.;
    }
    if let Ok(number) = value.parse::<f64>() {
        if number.is_finite() && number > 0. {
            return number;
        }
    }
    vrcx_0_native_kit::dates::parse_date(value)
        .map(|ts| ts.as_millisecond() as f64)
        .unwrap_or(0.)
}

/// `comparePlayers`: the join time, then the name.
fn sort_players(players: &mut [Player]) {
    let name = |p: &Player| {
        if p.display_name.is_empty() {
            p.user_id.clone()
        } else {
            p.display_name.clone()
        }
    };
    players.sort_by(|a, b| {
        a.joined_at_ms
            .partial_cmp(&b.joined_at_ms)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| locale_compare(&name(a), &name(b)))
    });
}

/// `decorateCurrentUserInRoster`: the current user first, under their own
/// name and id.
fn decorate_current_user(
    players: Vec<Player>,
    current_name: &str,
    current_id: &str,
    joined_at: &str,
) -> Vec<Player> {
    if current_id.is_empty() || current_name.is_empty() {
        return players;
    }
    let lower = current_name.to_lowercase();
    let is_current = |p: &Player| {
        p.user_id == current_id || (p.user_id.is_empty() && p.display_name.to_lowercase() == lower)
    };
    let Some(existing) = players.iter().find(|p| is_current(p)).cloned() else {
        return players;
    };
    let mut out = vec![Player {
        id: current_id.to_string(),
        user_id: current_id.to_string(),
        display_name: current_name.to_string(),
        joined_at_ms: if existing.joined_at_ms > 0. {
            existing.joined_at_ms
        } else {
            parse_ms(joined_at)
        },
    }];
    out.extend(players.into_iter().filter(|p| !is_current(p)));
    out
}

/// `resolvePlatformMeta`: the label and the icon.
fn platform_meta(platform: &str) -> (String, Option<&'static str>) {
    let normalized = platform.trim().to_lowercase();
    match normalized.as_str() {
        "standalonewindows" | "pc" | "windows" => ("PC".into(), Some("monitor")),
        "android" | "quest" => ("Android".into(), Some("rectangle-goggles")),
        "ios" => ("iOS".into(), Some("apple")),
        _ => (normalized, None),
    }
}

/// `normalizeProfileLanguageRows` and the `friend.language` fallback: the
/// `$languages` / `languages` fields, then the `language_*` tags, as key
/// and native name.
fn language_entries(record: &Value) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut add = |entry: &Value| {
        let field = |key: &str| {
            entry
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string()
        };
        let raw = match entry {
            Value::String(text) => text.trim().to_string(),
            Value::Object(_) => ["key", "id", "value", "label", "name"]
                .into_iter()
                .map(field)
                .find(|v| !v.is_empty())
                .unwrap_or_default(),
            _ => String::new(),
        };
        let key = raw.to_lowercase();
        let key = key.strip_prefix("language_").unwrap_or(&key).to_string();
        if key.is_empty() || rows.iter().any(|(k, _)| *k == key) {
            return;
        }
        let name = if entry.is_object() {
            ["value", "label", "name"]
                .into_iter()
                .map(field)
                .find(|v| !v.is_empty())
                .unwrap_or_default()
        } else {
            String::new()
        };
        rows.push((key, name));
    };
    for field in ["$languages", "languages", "language"] {
        match record.get(field) {
            Some(Value::Array(list)) => list.iter().for_each(&mut add),
            Some(single @ Value::String(_)) => add(single),
            _ => {}
        }
    }
    if let Some(tags) = record.get("tags").and_then(Value::as_array) {
        for tag in tags.iter().filter_map(Value::as_str) {
            if tag.trim().to_lowercase().starts_with("language_") {
                add(&Value::String(tag.trim().to_lowercase()));
            }
        }
    }
    rows
}

/// `TRUST_COLOR_ENTRIES[*].labelKey` of a roster trust.
fn trust_label_key(trust: Trust) -> &'static str {
    match trust {
        Trust::Untrusted => "view.settings.appearance.user_colors.trust_levels.visitor",
        Trust::Basic => "view.settings.appearance.user_colors.trust_levels.new_user",
        Trust::Known => "view.settings.appearance.user_colors.trust_levels.user",
        Trust::Trusted => "view.settings.appearance.user_colors.trust_levels.known_user",
        Trust::Veteran => "view.settings.appearance.user_colors.trust_levels.trusted_user",
        Trust::Vip => "view.settings.appearance.user_colors.trust_levels.vrchat_team",
        Trust::Troll => "view.settings.appearance.user_colors.trust_levels.nuisance",
    }
}

/// `DashboardInstancePlayerRow`.
struct Row {
    #[allow(dead_code)]
    id: String,
    user_id: String,
    display_name: String,
    is_friend: bool,
    is_favorite: bool,
    trust_level: String,
    platform_label: String,
    platform_icon: Option<&'static str>,
    languages: Vec<(String, String)>,
    status: String,
    joined_at_ms: f64,
    timer_ms: f64,
}

impl InstanceWidget {
    pub fn new(
        session: Entity<Session>,
        id: impl Into<SharedString>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cx.observe(&session, |widget, _, cx| widget.on_session(cx));
        // `clockNow`: ticks every 30 seconds.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_secs(30))
                .await;
            if this
                .update(cx, |widget, cx| {
                    widget.clock_ms = now_ms();
                    cx.notify();
                })
                .is_err()
            {
                break;
            }
        })
        .detach();
        let mut widget = Self {
            session,
            id: id.into(),
            config: Config::new(),
            updater: None,
            players: Vec::new(),
            context: Context_::default(),
            load: Load::Idle,
            detail: String::new(),
            loaded_for: None,
            request: 0,
            clock_ms: now_ms(),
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
            cx.notify();
        }
    }

    /// The location the widget reads: the game's, else the user's own.
    fn location(&self, cx: &App) -> String {
        let s = self.session.read(cx);
        let current = s.current_location.trim();
        if current.is_empty() {
            s.current_user
                .get("location")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string()
        } else {
            current.to_string()
        }
    }

    fn on_session(&mut self, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        let key = LoadKey {
            running: s.game_running,
            location: self.location(cx),
            started: s.status.location_started_ms as i64,
            tail: s.status.last_game_log_ms as i64,
            user: s.user_id.to_string(),
        };
        if self.loaded_for.as_ref() != Some(&key) {
            self.loaded_for = Some(key.clone());
            self.reload(&key, cx);
        }
        cx.notify();
    }

    /// `useCurrentInstanceRoster`'s effect.
    fn reload(&mut self, key: &LoadKey, cx: &mut Context<Self>) {
        self.request += 1;
        let request = self.request;
        let idle = |widget: &mut Self, location: &str, detail: &str| {
            widget.load = Load::Idle;
            widget.detail = detail.to_string();
            widget.context = Context_ {
                location: location.to_string(),
                ..Context_::default()
            };
            widget.players.clear();
        };
        if !key.running {
            idle(self, &key.location, "");
            return;
        }
        if key.location.is_empty() {
            idle(self, "", "Waiting for the current runtime location.");
            return;
        }
        if key.location == "traveling" {
            idle(self, "traveling", "");
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        if !(self.load == Load::Ready && self.context.location == key.location) {
            self.load = Load::Running;
            self.detail.clear();
        }
        let (user_id, user_name) = {
            let s = self.session.read(cx);
            (s.user_id.to_string(), current_name(&s.current_user))
        };
        let started = key.started as f64;
        let requested = key.location.clone();
        let location = key.location.clone();
        cx.spawn(async move |this, cx| {
            let snapshot = backend
                .call(move |h| {
                    let out = h.current_player_list_snapshot(&requested);
                    let context = Context_ {
                        created_at: out.context.created_at,
                        group_name: out.context.group_name,
                        location: out.context.location,
                        player_count: out.context.player_count.unwrap_or(0),
                        player_facts_known: out.context.player_facts_known,
                        world_name: out.context.world_name,
                    };
                    let players: Vec<Player> = out
                        .players
                        .into_iter()
                        .map(|p| Player {
                            id: p.id,
                            user_id: p.user_id,
                            display_name: p.display_name,
                            joined_at_ms: p.joined_at_ms as f64,
                        })
                        .collect();
                    (context, players)
                })
                .await;
            let _ = this.update(cx, |widget, cx| {
                if widget.request != request {
                    return;
                }
                match snapshot {
                    None => {
                        widget.players.clear();
                        widget.load = Load::Error;
                        widget.detail =
                            "Failed to reconstruct current players for the current instance."
                                .into();
                    }
                    Some((mut context, mut players)) => {
                        sort_players(&mut players);
                        let roster_location = if context.location.is_empty() {
                            location.clone()
                        } else {
                            context.location.clone()
                        };
                        if context.player_facts_known == Some(true)
                            && Place::parse(&roster_location).is_real_instance
                        {
                            let joined = if context.created_at.is_empty() && started > 0. {
                                started.to_string()
                            } else {
                                context.created_at.clone()
                            };
                            players = decorate_current_user(players, &user_name, &user_id, &joined);
                        }
                        context.player_count = if players.is_empty() {
                            context.player_count
                        } else {
                            players.len() as i64
                        };
                        widget.context = context;
                        widget.players = players;
                        widget.load = Load::Ready;
                        widget.detail = if widget.context.player_facts_known == Some(true) {
                            "Current instance roster is ready.".into()
                        } else {
                            "Waiting for current game-log player events.".into()
                        };
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The rows with the roster's friend data (`enrichedRows`).
    fn rows(&self, cx: &App) -> Vec<Row> {
        let s = self.session.read(cx);
        let records = s
            .phase_snapshot
            .pointer("/friendBaseline/snapshot/friendsById");
        self.players
            .iter()
            .map(|player| {
                let user = player.user_id.trim();
                let friend = (!user.is_empty())
                    .then(|| s.roster.friends.get(user))
                    .flatten();
                let record = (!user.is_empty())
                    .then(|| records.and_then(|r| r.get(user)))
                    .flatten();
                let text_of = |key: &str| {
                    record
                        .and_then(|r| r.get(key))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string()
                };
                let (platform_label, platform_icon) = platform_meta(&text_of("$platform"));
                let trust_level = {
                    let own = text_of("$trustLevel");
                    match (own.is_empty(), friend) {
                        (true, Some(f)) => t(trust_label_key(f.trust), cx).to_string(),
                        _ => own,
                    }
                };
                Row {
                    id: player.id.clone(),
                    user_id: user.to_string(),
                    display_name: if player.display_name.is_empty() {
                        friend.map(|f| f.display_name.clone()).unwrap_or_default()
                    } else {
                        player.display_name.clone()
                    },
                    is_friend: friend.is_some(),
                    is_favorite: !user.is_empty() && s.roster.favorites.contains(user),
                    trust_level,
                    platform_label,
                    platform_icon,
                    languages: record.map(language_entries).unwrap_or_default(),
                    status: friend.map(|f| f.status.clone()).unwrap_or_default(),
                    joined_at_ms: player.joined_at_ms,
                    timer_ms: if player.joined_at_ms > 0. {
                        (self.clock_ms - player.joined_at_ms).max(0.)
                    } else {
                        0.
                    },
                }
            })
            .collect()
    }

    fn settings_menu(&self, active: &[String], cx: &App) -> Option<AnyElement> {
        let updater = self.updater.clone()?;
        let tr = |key: &str, _: &[(&str, String)]| t(key, cx).to_string();
        let entries: Vec<MenuEntry> = INSTANCE_COLUMNS
            .iter()
            .map(|column| {
                let (updater, config) = (updater.clone(), self.config.clone());
                // `getNextColumnConfig` over the widget's active columns.
                let current: Vec<String> = active.to_vec();
                let key = column.key;
                MenuItem::new(column_label(column, &tr))
                    .checked(active.iter().any(|c| c == key))
                    .disabled(column.required)
                    .keep_open()
                    .on_select(move |window, cx| {
                        if key == "displayName" {
                            return;
                        }
                        let mut columns: Vec<String> = if current.iter().any(|c| c == key) {
                            current.iter().filter(|c| *c != key).cloned().collect()
                        } else {
                            let mut next = current.clone();
                            next.push(key.to_string());
                            next
                        };
                        if !columns.iter().any(|c| c == "displayName") {
                            columns.insert(0, "displayName".into());
                        }
                        let mut next = config.clone();
                        next.insert(
                            "columns".into(),
                            Value::Array(columns.into_iter().map(Value::String).collect()),
                        );
                        updater(next, window, cx);
                    })
                    .into()
            })
            .collect();
        Some(widget::config_menu(&self.id, entries, cx))
    }
}

/// `DashboardInstanceSummary`.
fn summary(widget: &InstanceWidget, rows: &[Row], cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let context = &widget.context;
    let tag = if context.location.is_empty() {
        widget.location(cx)
    } else {
        context.location.clone()
    };
    let place = Place::parse(&tag);
    let count = if context.player_count > 0 {
        context.player_count as usize
    } else {
        rows.len()
    };
    let title: AnyElement = if tag.is_empty() {
        div()
            .child(if context.world_name.is_empty() {
                t(
                    "dialog.wrist_feed_notifications.categories.currentInstance.label",
                    cx,
                )
                .to_string()
            } else {
                context.world_name.clone()
            })
            .into_any_element()
    } else {
        Location::new(
            SharedString::from(format!("{}-summary-location", widget.id)),
            tag.clone(),
            &widget.session,
        )
        .hint(context.world_name.clone())
        .group_hint(context.group_name.clone())
        .context_menu()
        .disable_tooltip()
        .into_any_element()
    };
    let access = if place.access_type_name.is_empty() {
        String::new()
    } else {
        access_label(&place.access_type_name, cx)
    };
    let parts: Vec<String> = [
        Some(format!(
            "{} {}",
            count,
            t("dashboard.widget.instance_players", cx)
        )),
        (!place.instance_name.is_empty()).then(|| format!("#{}", place.instance_name)),
        (!access.is_empty()).then_some(access),
        (!context.group_name.is_empty()).then(|| context.group_name.clone()),
        {
            let source = join_compact(&[context.created_at.as_str()]);
            (!source.is_empty()).then_some(source)
        },
    ]
    .into_iter()
    .flatten()
    .collect();
    div()
        .flex_none()
        .mx(px(12.))
        .mt(px(12.))
        .px(px(12.))
        .py(px(8.))
        .rounded_md()
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("muted").opacity(0.1))
        .text_size(px(text::XS))
        .line_height(px(text::XS_LINE))
        .text_color(p.get("muted-foreground"))
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("foreground"))
                .child(title),
        )
        .child(
            div()
                .mt(px(4.))
                .flex()
                .flex_wrap()
                .gap_x(px(8.))
                .gap_y(px(4.))
                .children(parts.into_iter().map(|part| div().child(part))),
        )
        .into_any_element()
}

/// The `icon` column's badge: a favourite star, a friend heart, or a
/// plain user.
fn badge(row: &Row, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let (name, fill, fg, border) = if row.is_favorite {
        (
            "star-filled",
            Some(p.get("primary")),
            p.get("primary-foreground"),
            None,
        )
    } else if row.is_friend {
        (
            "heart",
            Some(p.get("secondary")),
            p.get("secondary-foreground"),
            None,
        )
    } else {
        ("user", None, p.get("foreground"), Some(p.get("border")))
    };
    div()
        .flex()
        .flex_none()
        .h(px(20.))
        .px(px(6.))
        .items_center()
        .justify_center()
        .rounded_full()
        .when_some(fill, |el, fill| el.bg(fill))
        .when_some(border, |el, border| el.border_1().border_color(border))
        .child(icon(name, 12., fg))
        .into_any_element()
}

fn language_badge(row_id: &str, key: &str, native: &str, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let code = key.to_uppercase();
    let name = language_name(key);
    let native = native.trim();
    let tip = if !native.is_empty() && native != name {
        format!("{name} \u{b7} {native} ({code})")
    } else {
        format!("{name} ({code})")
    };
    hint_tooltip(
        SharedString::from(format!("{row_id}-lang-{key}")),
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(20.))
            .min_w(px(32.))
            .px(px(4.))
            .rounded(px(4.))
            .border_1()
            .border_color(p.alpha("border", 70.))
            .bg(p.alpha("muted", 70.))
            .text_color(p.get("muted-foreground"))
            .font_family("Consolas")
            .text_size(px(10.))
            .line_height(px(10.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(code),
        tip,
    )
    .into_any_element()
}

/// `DashboardInstancePlayersTable`'s rows.
fn table(widget: &InstanceWidget, columns: &[String], rows: &[Row], cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let muted = p.get("muted-foreground");
    let has = |key: &str| columns.iter().any(|c| c == key);
    let list: Vec<AnyElement> = rows
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let id = format!("{}-row-{index}", widget.id);
            let sub_line = div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .text_color(muted)
                .when(has("rank"), |el| {
                    el.child(div().child(row.trust_level.clone()))
                })
                .when(has("status") && !row.status.is_empty(), |el| {
                    el.child(hint_tooltip(
                        SharedString::from(format!("{id}-status")),
                        div()
                            .size(px(10.))
                            .mt(px(4.))
                            .rounded_full()
                            .border_1()
                            .border_color(p.get("border"))
                            .bg(muted.opacity(0.7)),
                        row.status.clone(),
                    ))
                });
            let name = {
                let user_id = row.user_id.clone();
                let display = row.display_name.clone();
                let hover = p.get("content-primary");
                div()
                    .id(SharedString::from(format!("{id}-name")))
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .when(!user_id.is_empty(), |el| {
                        let display = display.clone();
                        el.cursor_pointer()
                            .hover(move |s| s.text_color(hover))
                            .on_click(move |_, window, cx| {
                                crate::entity::actions::open_user(
                                    (user_id.clone(), display.clone()),
                                    window,
                                    cx,
                                )
                            })
                    })
                    .child(display)
            };
            div()
                .id(SharedString::from(id.clone()))
                .flex()
                .flex_none()
                .min_h(px(40.))
                .gap(px(8.))
                .px(px(8.))
                .py(px(6.))
                .border_b_1()
                .border_color(p.get("border"))
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .hover(|s| s.bg(p.get("state-hover-surface")))
                .when(has("icon"), |el| {
                    el.child(div().flex_none().w(px(80.)).child(badge(row, cx)))
                })
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(name)
                        .child(sub_line),
                )
                .when(has("timer"), |el| {
                    el.child(
                        div()
                            .flex_none()
                            .w(px(96.))
                            .text_right()
                            .text_size(px(text::XS))
                            .text_color(muted)
                            .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                            .child(if row.joined_at_ms > 0. {
                                time_to_text(row.timer_ms, true, &TimeUnitLabels::default(), " ")
                            } else {
                                String::new()
                            }),
                    )
                })
                .when(has("platform"), |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_none()
                            .w(px(96.))
                            .items_start()
                            .gap(px(6.))
                            .text_size(px(text::XS))
                            .text_color(muted)
                            .children(row.platform_icon.map(|name| icon(name, 14., muted)))
                            .child(row.platform_label.clone()),
                    )
                })
                .when(has("language"), |el| {
                    el.child(
                        div().flex().flex_none().w(px(112.)).gap(px(4.)).children(
                            row.languages
                                .iter()
                                .take(2)
                                .map(|(key, native)| language_badge(&id, key, native, cx)),
                        ),
                    )
                })
                .into_any_element()
        })
        .collect();
    ScrollArea::new(SharedString::from(format!("{}-scroll", widget.id)))
        .flex_1()
        .min_h_0()
        .child(div().flex().flex_col().children(list))
        .into_any_element()
}

impl Render for InstanceWidget {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.id.to_string();
        let columns = active_columns(&self.config);
        let header = widget::header(
            &id,
            t("dashboard.widget.instance", cx),
            "users",
            Some("player-list"),
            None,
            self.settings_menu(&columns, cx).into_iter().collect(),
            cx,
        );
        let running = self.session.read(cx).game_running;
        let rows = self.rows(cx);

        let body: AnyElement = if !running {
            widget::empty_state(
                t("view.dashboard.label.instance_widget_idle", cx),
                t(
                    "view.dashboard.action.start_vrchat_before_the_dashboard_can_rebuild_the_current_instance_roster",
                    cx,
                ),
            )
        } else if self.load == Load::Error {
            widget::empty_state(
                t("view.dashboard.error.instance_widget_failed", cx),
                self.detail.clone(),
            )
        } else if self.load == Load::Running && rows.is_empty() {
            widget::loading(
                &id,
                t("view.dashboard.loading.loading_instance_widget", cx),
                cx,
            )
        } else if rows.is_empty() {
            widget::empty_state(
                t("view.dashboard.label.instance_widget_idle", cx),
                t(
                    "view.dashboard.error.current_players_are_not_available_yet",
                    cx,
                ),
            )
        } else {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(summary(self, &rows, cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .mt(px(12.))
                        .child(table(self, &columns, &rows, cx)),
                )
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
    use serde_json::json;

    fn player(user: &str, name: &str, joined: f64) -> Player {
        Player {
            id: user.into(),
            user_id: user.into(),
            display_name: name.into(),
            joined_at_ms: joined,
        }
    }

    #[test]
    fn platform_labels_follow_the_widget() {
        assert_eq!(platform_meta("standalonewindows").0, "PC");
        assert_eq!(platform_meta("Quest").1, Some("rectangle-goggles"));
        assert_eq!(platform_meta("ios").0, "iOS");
        assert_eq!(platform_meta(" Web "), ("web".into(), None));
    }

    #[test]
    fn languages_come_from_fields_then_tags() {
        let record = json!({
            "$languages": [{ "key": "eng", "value": "English" }],
            "languages": ["language_jpn"],
            "tags": ["language_eng", "language_kor", "system_x"]
        });
        let keys: Vec<String> = language_entries(&record)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(keys, ["eng", "jpn", "kor"]);
        assert!(language_entries(&json!({})).is_empty());
    }

    #[test]
    fn the_current_user_goes_first_under_their_own_name() {
        let players = vec![
            player("usr_b", "Bee", 20.),
            player("", "ME", 0.),
            player("usr_c", "Cee", 30.),
        ];
        let out = decorate_current_user(players, "Me", "usr_me", "100");
        assert_eq!(out[0].user_id, "usr_me");
        assert_eq!(out[0].display_name, "Me");
        assert_eq!(out[0].joined_at_ms, 100.);
        assert_eq!(out.len(), 3);
        let untouched = decorate_current_user(vec![player("usr_b", "Bee", 1.)], "Me", "usr_me", "");
        assert_eq!(untouched.len(), 1);
    }

    #[test]
    fn players_sort_by_join_time_then_name() {
        let mut players = vec![
            player("usr_b", "bee", 5.),
            player("usr_a", "Ant", 5.),
            player("usr_c", "Cee", 1.),
        ];
        sort_players(&mut players);
        let names: Vec<&str> = players.iter().map(|p| p.display_name.as_str()).collect();
        assert_eq!(names, ["Cee", "Ant", "bee"]);
    }
}
