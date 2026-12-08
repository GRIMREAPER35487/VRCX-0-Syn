//! `DashboardFeedWidget` and `DashboardFeedEntryContent`: the latest 100
//! feed rows as a timeline, with the widget's filters, the grouped-friends
//! switch and the type column.

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, Hsla, SharedString, Subscription, Window,
};
use vrcx_0_contracts::feed::{FeedFilter, FeedLatestQueryInput, FeedRowOutput};
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::{user_facing_error, ScrollArea};
use vrcx_0_native_kit::overlay::{hint_tooltip, MenuEntry, MenuItem};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::theme;

use super::model::{filter_active, next_filter_config, Config};
use super::widget::{self, filter_strings, Updater};
use crate::entity::location::Location;
use crate::entity::user::affinity_badge;
use crate::entity::{actions, friend_actions};
use crate::feed::cells::{display_name, user_id_of};
use crate::session::Session;

/// `FEED_WIDGET_MAX_ROWS`.
const MAX_ROWS: i64 = 100;

/// `FEED_FILTER_TYPES`.
pub const FILTER_TYPES: [&str; 6] = ["GPS", "Online", "Offline", "Status", "Avatar", "Bio"];

/// `isFeedFilterType` into the query's filter.
fn filter_of(name: &str) -> Option<FeedFilter> {
    Some(match name {
        "GPS" => FeedFilter::Gps,
        "Online" => FeedFilter::Online,
        "Offline" => FeedFilter::Offline,
        "Status" => FeedFilter::Status,
        "Avatar" => FeedFilter::Avatar,
        "Bio" => FeedFilter::Bio,
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Idle,
    Running,
    Ready,
    Error,
}

/// What the rows were loaded for: a change of any of these loads again.
#[derive(Clone, PartialEq)]
struct LoadKey {
    user: String,
    filters: Vec<String>,
    favorites_only: bool,
    favorites: Vec<String>,
    hidden: Vec<String>,
    hide_all: bool,
    revision: u64,
    persistence_off: bool,
}

pub struct FeedWidget {
    session: Entity<Session>,
    id: SharedString,
    config: Config,
    updater: Option<Updater>,
    rows: Vec<FeedRowOutput>,
    load: Load,
    detail: String,
    loaded_for: Option<LoadKey>,
    request: u64,
    _session: Subscription,
}

impl FeedWidget {
    pub fn new(
        session: Entity<Session>,
        id: impl Into<SharedString>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cx.observe(&session, |widget, _, cx| widget.on_session(cx));
        let mut widget = Self {
            session,
            id: id.into(),
            config: Config::new(),
            updater: None,
            rows: Vec::new(),
            load: Load::Idle,
            detail: String::new(),
            loaded_for: None,
            request: 0,
            _session: sub,
        };
        widget.on_session(cx);
        widget
    }

    /// The panel's config and where edits go (none while editing).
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

    fn favorites_only(&self) -> bool {
        self.config.get("favoritesOnly").and_then(|v| v.as_bool()) == Some(true)
    }

    fn key(&self, cx: &App) -> LoadKey {
        let s = self.session.read(cx);
        let favorites_only = self.favorites_only();
        let favorites = if favorites_only {
            let selected: Vec<String> = s
                .preferences
                .get("localFavoriteFriendsGroups")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            s.roster.grouped_favorite_ids(&selected)
        } else {
            Vec::new()
        };
        LoadKey {
            user: s.user_id.to_string(),
            filters: filter_strings(&self.config)
                .into_iter()
                .filter(|f| filter_of(f).is_some())
                .collect(),
            favorites_only,
            favorites,
            hidden: friend_actions::feed_hidden_users(s),
            hide_all: s.pref_bool("feedHiddenUsersHideAll", false),
            revision: s.feed_revision,
            persistence_off: s.pref_bool("feedPersistenceDisabled", false),
        }
    }

    fn on_session(&mut self, cx: &mut Context<Self>) {
        let key = self.key(cx);
        let awaiting_favorites = key.favorites_only && !self.session.read(cx).roster.loaded;
        if self.loaded_for.as_ref() != Some(&key) {
            let reset = self
                .loaded_for
                .as_ref()
                .is_none_or(|old| old.persistence_off != key.persistence_off);
            self.loaded_for = Some(key.clone());
            if reset {
                self.rows.clear();
            }
            self.reload(key, awaiting_favorites, cx);
        }
        cx.notify();
    }

    /// The query effect of the widget.
    fn reload(&mut self, key: LoadKey, awaiting_favorites: bool, cx: &mut Context<Self>) {
        self.request += 1;
        let request = self.request;
        if key.user.is_empty() || awaiting_favorites {
            self.rows.clear();
            self.load = if awaiting_favorites {
                Load::Running
            } else {
                Load::Idle
            };
            self.detail.clear();
            if awaiting_favorites {
                // The favourites arriving change the key's `favorites`.
                self.loaded_for = None;
            }
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        if self.rows.is_empty() {
            self.load = Load::Running;
        }
        self.detail.clear();
        let input = FeedLatestQueryInput {
            user_id: key.user.clone(),
            filters: key.filters.iter().filter_map(|f| filter_of(f)).collect(),
            favorite_user_ids: key.favorites.clone(),
            scoped_user_ids: Vec::new(),
            excluded_user_ids: if key.hide_all {
                key.hidden.clone()
            } else {
                Vec::new()
            },
            location_hidden_user_ids: if key.hide_all {
                Vec::new()
            } else {
                key.hidden.clone()
            },
            favorites_only: key.favorites_only,
            max_rows: MAX_ROWS,
        };
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| h.local_data().query_feed_latest(input))
                .await;
            let _ = this.update(cx, |widget, cx| {
                if widget.request != request {
                    return;
                }
                match result {
                    Some(Ok(out)) => {
                        widget.rows = out.rows;
                        widget.load = Load::Ready;
                        widget.detail.clear();
                    }
                    Some(Err(error)) => {
                        widget.rows.clear();
                        widget.load = Load::Error;
                        widget.detail = error.to_string();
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
        let mut entries: Vec<MenuEntry> = vec![item(
            t("view.feed.toolbar.grouped_friends_only", cx).to_string(),
            self.favorites_only(),
            Box::new(|config| {
                let mut next = config.clone();
                let on = config.get("favoritesOnly").and_then(|v| v.as_bool()) == Some(true);
                next.insert("favoritesOnly".into(), (!on).into());
                next
            }),
        )
        .into()];
        entries.push(MenuEntry::Separator);
        for filter in FILTER_TYPES {
            entries.push(
                item(
                    t(&format!("view.feed.filters.{filter}"), cx).to_string(),
                    filter_active(&config, filter),
                    Box::new(move |config| next_filter_config(config, filter, &FILTER_TYPES)),
                )
                .into(),
            );
        }
        entries.push(MenuEntry::Separator);
        let show_type = config.get("showType").and_then(|v| v.as_bool()) == Some(true);
        entries.push(
            item(
                t("dashboard.widget.config.show_type", cx).to_string(),
                show_type,
                Box::new(|config| {
                    let mut next = config.clone();
                    let on = config.get("showType").and_then(|v| v.as_bool()) == Some(true);
                    next.insert("showType".into(), (!on).into());
                    next
                }),
            )
            .into(),
        );
        Some(widget::config_menu(&self.id, entries, cx))
    }
}

/// `FeedStatusDot`'s colour: `online` reads as active; offline and unknown
/// statuses have no dot.
fn status_colour(status: &str, cx: &App) -> Option<Hsla> {
    let p = theme(cx).palette();
    let status = status.trim().to_lowercase();
    let status = match status.as_str() {
        "online" | "active" => "active",
        "joinme" | "join me" => "join me",
        "askme" | "ask me" => "ask me",
        "busy" => "busy",
        _ => return None,
    };
    Some(p.get(match status {
        "join me" => "status-joinme",
        "ask me" => "status-askme",
        "busy" => "status-busy",
        _ => "status-online",
    }))
}

fn text_of(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or("")
}

/// `FeedUserName`: the name, opening the user dialog.
fn user_name(id: &str, row: &FeedRowOutput, session: &Entity<Session>, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let user_id = user_id_of(row);
    let name = display_name(row, session.read(cx));
    let hover = p.get("content-primary");
    div()
        .id(SharedString::from(format!("{id}-user")))
        .flex_none()
        .max_w_full()
        .truncate()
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

/// `FeedLocation`.
fn location(id: &str, row: &FeedRowOutput, session: &Entity<Session>, cx: &App) -> AnyElement {
    let tag = text_of(&row.location);
    if tag.is_empty() {
        return div().into_any_element();
    }
    let foreground = theme(cx).palette().get("foreground");
    div()
        .min_w_0()
        .flex_1()
        .truncate()
        .text_color(foreground)
        .child(
            Location::new(SharedString::from(format!("{id}-location")), tag, session)
                .hint(text_of(&row.world_name))
                .group_hint(text_of(&row.group_name))
                .context_menu()
                .disable_tooltip(),
        )
        .into_any_element()
}

fn arrow(cx: &App) -> AnyElement {
    div()
        .flex_none()
        .mx(px(4.))
        .text_color(theme(cx).palette().get("muted-foreground"))
        .child("\u{2192}")
        .into_any_element()
}

fn status_dot(status: &str, cx: &App) -> Option<AnyElement> {
    status_colour(status, cx).map(|colour| {
        div()
            .flex_none()
            .self_center()
            .mr(px(4.))
            .ml(px(2.))
            .size(px(10.))
            .rounded_full()
            .bg(colour)
            .into_any_element()
    })
}

/// `FeedEntryContent`.
fn entry_content(id: &str, row: &FeedRowOutput, session: &Entity<Session>, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let muted = p.get("muted-foreground");
    let line = || div().flex().min_w_0().items_center();
    let note = |text: String| {
        div()
            .ml(px(4.))
            .min_w_0()
            .truncate()
            .text_color(muted)
            .child(text)
    };
    let kind = row.r#type.as_deref().unwrap_or("");
    let has_location = !text_of(&row.location).is_empty();
    match kind {
        "GPS" => line()
            .child(div().mr(px(4.)).flex_none().child(icon(
                "map-pin",
                14.,
                gpui::rgb(0x0ea5e9).into(),
            )))
            .child(user_name(id, row, session, cx))
            .child(arrow(cx))
            .child(location(id, row, session, cx))
            .into_any_element(),
        "Online" => line()
            .children(status_dot("online", cx))
            .child(user_name(id, row, session, cx))
            .when(has_location, |el| {
                el.child(arrow(cx)).child(location(id, row, session, cx))
            })
            .into_any_element(),
        "Offline" => line()
            .child(user_name(id, row, session, cx))
            .into_any_element(),
        "Status" => line()
            .children(status_dot(text_of(&row.status), cx))
            .child(user_name(id, row, session, cx))
            .child(note(text_of(&row.status_description).to_string()))
            .into_any_element(),
        "Avatar" => line()
            .child(
                div()
                    .mr(px(4.))
                    .flex_none()
                    .child(icon("person-standing", 14., muted)),
            )
            .child(user_name(id, row, session, cx))
            .child(note(if text_of(&row.avatar_name).is_empty() {
                String::new()
            } else {
                format!("\u{2192} {}", text_of(&row.avatar_name))
            }))
            .into_any_element(),
        "Bio" => line()
            .child(
                div()
                    .mr(px(4.))
                    .flex_none()
                    .child(icon("pencil", 14., muted)),
            )
            .child(user_name(id, row, session, cx))
            .child(
                div()
                    .ml(px(4.))
                    .text_color(muted)
                    .child(t("dashboard.widget.feed_bio", cx)),
            )
            .into_any_element(),
        other => line()
            .child(user_name(id, row, session, cx))
            .child(note(other.to_string()))
            .into_any_element(),
    }
}

impl Render for FeedWidget {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.id.to_string();
        let s = self.session.read(cx);
        let persistence_off = s.pref_bool("feedPersistenceDisabled", false);
        let favorites: std::collections::HashSet<String> = s.roster.favorites.clone();
        let user_ready = !s.user_id.is_empty();
        let show_type = self.config.get("showType").and_then(|v| v.as_bool()) == Some(true);

        let mut actions_row: Vec<AnyElement> = Vec::new();
        if persistence_off {
            let label = t("view.feed.feed_persistence_disabled_tooltip", cx);
            let muted = theme(cx).palette().get("muted-foreground");
            actions_row.push(
                hint_tooltip(
                    SharedString::from(format!("{id}-persistence")),
                    div()
                        .flex()
                        .size(px(32.))
                        .items_center()
                        .justify_center()
                        .child(icon("save-off", 16., muted)),
                    label,
                )
                .into_any_element(),
            );
        }
        actions_row.extend(self.settings_menu(cx));
        let header = widget::header(
            &id,
            t("dashboard.registry.feed", cx),
            "rss",
            Some("feed"),
            (!self.rows.is_empty()).then_some(self.rows.len()),
            actions_row,
            cx,
        );

        let body: AnyElement = if !user_ready {
            widget::empty_state(
                t("view.dashboard.error.feed_unavailable", cx),
                t(
                    "view.dashboard.label.sign_in_before_the_dashboard_can_query_feed_rows",
                    cx,
                ),
            )
        } else if self.load == Load::Error {
            widget::empty_state(
                t("view.dashboard.error.feed_widget_failed", cx),
                user_facing_error(&self.detail, "The local feed query did not complete."),
            )
        } else if self.load == Load::Running && self.rows.is_empty() {
            widget::loading(&id, t("view.dashboard.loading.loading_feed_widget", cx), cx)
        } else if self.rows.is_empty() {
            widget::empty_state(
                t("view.dashboard.empty.no_feed_rows", cx),
                t(
                    "view.dashboard.label.the_current_filter_set_did_not_return_any_recent_feed_activity",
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
                    let created = text_of(&row.created_at);
                    let previous = index
                        .checked_sub(1)
                        .map(|i| text_of(&self.rows[i].created_at));
                    let user = user_id_of(row);
                    let is_favorite = !user.is_empty() && favorites.contains(&user);
                    let kind = row.r#type.as_deref().unwrap_or("").trim().to_string();
                    let type_label = if show_type {
                        let key = format!("view.feed.filters.{kind}");
                        let text = t(&key, cx).to_string();
                        Some(if text == key { kind } else { text })
                    } else {
                        None
                    };
                    let content = div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(8.))
                        .child(div().min_w_0().flex_1().truncate().child(entry_content(
                            &row_id,
                            row,
                            &self.session,
                            cx,
                        )))
                        .children(type_label.map(|label| {
                            div()
                                .flex_none()
                                .max_w(px(96.))
                                .truncate()
                                .text_size(px(vrcx_0_native_kit::theme::text::XS))
                                .text_color(muted)
                                .child(label)
                        }))
                        .children(if is_favorite {
                            affinity_badge(true, true, true, None, cx)
                        } else {
                            None
                        });
                    widget::timeline_row(
                        &row_id,
                        created,
                        previous,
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

    #[test]
    fn maps_the_filter_names() {
        for name in FILTER_TYPES {
            assert!(filter_of(name).is_some());
        }
        assert!(filter_of("gps").is_none());
        assert!(filter_of("").is_none());
    }
}
