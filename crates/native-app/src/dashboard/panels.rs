//! `DashboardPanelPreview` (`DashboardPanelPreview.tsx`) and
//! `DashboardEmbeddedPagePanel`: what a panel shows, as live entities.
//!
//! A widget or an embedded page is an entity, kept by the slot it sits in
//! so its state (scroll, loaded rows) survives re-renders; slots a frame
//! did not draw are dropped.

use std::collections::{HashMap, HashSet};

use gpui::{div, prelude::*, AnyElement, AnyView, App, Entity, FontWeight, SharedString, Window};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::feed_widget::FeedWidget;
use super::game_log_widget::GameLogWidget;
use super::instance_widget::InstanceWidget;
use super::model::{can_embed_page, preview_props, route_of_path, Category, Panel, PanelDef};
use super::widget::Updater;
use crate::entity::actions;
use crate::roster::Kind as PresenceKind;
use crate::session::Session;

/// `DashboardPanelFrameMode`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    /// A bordered, rounded card (the editor's canvas).
    Card,
    /// Edge to edge inside its row (the read view).
    Docked,
}

/// `DashboardPageMetrics`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Metrics {
    pub friends: usize,
    pub online: usize,
    pub favorite_friends: usize,
    pub favorite_worlds: usize,
    pub favorite_avatars: usize,
    pub notifications: usize,
}

/// `useDashboardPagePreviewMetrics`, from the roster and the favourites
/// baseline.
pub fn metrics(session: &Entity<Session>, cx: &App) -> Metrics {
    let s = session.read(cx);
    let count = |key: &str| {
        s.phase_snapshot
            .pointer(&format!("/favoritesBaseline/snapshot/{key}"))
            .and_then(|v| v.as_array())
            .map_or(0, Vec::len)
    };
    Metrics {
        friends: s.roster.order().len(),
        online: s
            .roster
            .friends
            .values()
            .filter(|f| f.presence.kind != PresenceKind::Offline)
            .count(),
        favorite_friends: s.roster.favorites.len(),
        favorite_worlds: count("favoriteWorldIds"),
        favorite_avatars: count("favoriteAvatarIds"),
        // The unseen count lives in the notifications page, not the session.
        notifications: 0,
    }
}

enum Live {
    Feed(Entity<FeedWidget>),
    GameLog(Entity<GameLogWidget>),
    Instance(Entity<InstanceWidget>),
    Page(AnyView),
}

struct Slot {
    key: String,
    live: Live,
}

/// The entities of every panel on screen.
pub struct Panels {
    session: Entity<Session>,
    slots: HashMap<String, Slot>,
    seen: HashSet<String>,
}

impl Panels {
    pub fn new(session: Entity<Session>) -> Self {
        Self {
            session,
            slots: HashMap::new(),
            seen: HashSet::new(),
        }
    }

    /// Starts a frame.
    pub fn begin(&mut self) {
        self.seen.clear();
    }

    /// Ends a frame: drops the panels it did not draw.
    pub fn end(&mut self) {
        let seen = &self.seen;
        self.slots.retain(|slot, _| seen.contains(slot));
    }

    /// `DashboardPanelPreview` of `panel`, in `slot` (unique per place on
    /// screen). `updater` takes a widget's edited config (none while
    /// editing).
    pub fn render(
        &mut self,
        slot: &str,
        panel: Option<&Panel>,
        updater: Option<Updater>,
        frame: Frame,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let props = preview_props(panel);
        let p = theme(cx).palette().clone();
        let base = |card_border_dashed: bool| {
            let mut el = div()
                .relative()
                .size_full()
                .min_h(px(180.))
                .overflow_hidden()
                .bg(p.get("card"));
            if frame == Frame::Card {
                el = el
                    .rounded(radius_md())
                    .border_1()
                    .border_color(p.get("border"));
                if card_border_dashed {
                    el = el.border_dashed();
                }
            }
            el
        };
        let placeholder = |label: SharedString| {
            base(true)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(text::SM))
                .text_color(p.get("muted-foreground"))
                .child(div().py(px(40.)).child(label))
                .into_any_element()
        };

        let Some(key) = props.panel_key.clone() else {
            return placeholder(t("view.dashboard.label.panel_not_configured", cx));
        };
        let Some(def) = props.definition else {
            return placeholder(
                format!("{} {key}", t("view.dashboard.error.unsupported_panel", cx)).into(),
            );
        };

        let embeddable = def.category == Category::Page && can_embed_page(&key);
        if embeddable || def.category == Category::Widget {
            self.seen.insert(slot.to_string());
            let reuse = self.slots.get(slot).is_some_and(|s| s.key == key);
            if !reuse {
                let live = self.create(slot, &key, window, cx);
                match live {
                    Some(live) => {
                        self.slots.insert(
                            slot.to_string(),
                            Slot {
                                key: key.clone(),
                                live,
                            },
                        );
                    }
                    None => {
                        self.slots.remove(slot);
                        return placeholder(
                            format!("{} {key}", t("view.dashboard.error.unsupported_panel", cx))
                                .into(),
                        );
                    }
                }
            }
            let live = &self.slots[slot].live;
            let content: AnyElement = match live {
                Live::Feed(widget) => {
                    let config = props.config.clone();
                    widget.update(cx, |w, cx| w.set_config(&config, updater, cx));
                    widget.clone().into_any_element()
                }
                Live::GameLog(widget) => {
                    let config = props.config.clone();
                    widget.update(cx, |w, cx| w.set_config(&config, updater, cx));
                    widget.clone().into_any_element()
                }
                Live::Instance(widget) => {
                    let config = props.config.clone();
                    widget.update(cx, |w, cx| w.set_config(&config, updater, cx));
                    widget.clone().into_any_element()
                }
                // `DashboardEmbeddedPagePanel`: `h-full min-h-0 overflow-auto`.
                Live::Page(view) => view.clone().into_any_element(),
            };
            return base(false)
                .flex()
                .child(
                    div()
                        .size_full()
                        .min_h_0()
                        .min_w_0()
                        .overflow_hidden()
                        .child(content),
                )
                .into_any_element();
        }

        base(false)
            .flex()
            .p(px(12.))
            .child(page_preview(def, metrics(&self.session, cx), cx))
            .into_any_element()
    }

    fn create(&self, slot: &str, key: &str, window: &mut Window, cx: &mut App) -> Option<Live> {
        let session = self.session.clone();
        let id = SharedString::from(format!("dashboard-widget-{slot}"));
        Some(match key {
            "widget:feed" => Live::Feed(cx.new(|cx| FeedWidget::new(session, id, window, cx))),
            "widget:game-log" => {
                Live::GameLog(cx.new(|cx| GameLogWidget::new(session, id, window, cx)))
            }
            "widget:instance" => {
                Live::Instance(cx.new(|cx| InstanceWidget::new(session, id, window, cx)))
            }
            other => Live::Page(embedded_page(other, session, window, cx)?),
        })
    }
}

/// `getDashboardPagePanelComponent`: the page a key shows.
fn embedded_page(
    key: &str,
    session: Entity<Session>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyView> {
    use crate::favorites::{FavoritesPage, Kind};
    Some(match key.trim() {
        "feed" => cx
            .new(|cx| crate::feed::FeedPage::new(session, window, cx))
            .into(),
        "friends-locations" => cx
            .new(|cx| crate::friends_locations::FriendsLocationsPage::new(session, window, cx))
            .into(),
        "game-log" => cx
            .new(|cx| crate::game_log::GameLogPage::new(session, window, cx))
            .into(),
        "player-list" => cx
            .new(|cx| crate::player_list::PlayerListPage::new(session, window, cx))
            .into(),
        "search" => cx
            .new(|cx| crate::search::SearchPage::new(session, window, cx))
            .into(),
        "favorite-friends" => cx
            .new(|cx| FavoritesPage::new(session, Kind::Friend, window, cx))
            .into(),
        "favorite-worlds" => cx
            .new(|cx| FavoritesPage::new(session, Kind::World, window, cx))
            .into(),
        "favorite-avatars" => cx
            .new(|cx| FavoritesPage::new(session, Kind::Avatar, window, cx))
            .into(),
        "social/friend-log" | "friend-log" => cx
            .new(|cx| crate::friend_log::FriendLogPage::new(session, window, cx))
            .into(),
        "social/friend-list" | "friend-list" => cx
            .new(|cx| crate::friend_list::FriendListPage::new(session, window, cx))
            .into(),
        "social/moderation" | "moderation" => cx
            .new(|cx| crate::moderation::ModerationPage::new(session, window, cx))
            .into(),
        "notification" => cx
            .new(|cx| crate::notifications::NotificationsPage::new(session, window, cx))
            .into(),
        "my-avatars" => cx
            .new(|cx| crate::my_avatars::MyAvatarsPage::new(session, window, cx))
            .into(),
        "vrchat-log" => cx
            .new(|cx| crate::vrchat_log::VrchatLogPage::new(session, window, cx))
            .into(),
        "tools" => cx
            .new(|cx| crate::tools::ToolsPage::new(session, window, cx))
            .into(),
        _ => return None,
    })
}

/// `PreviewMetric`: `bg-muted/20 rounded-md border px-3 py-2`.
fn metric(id: &'static str, label: SharedString, value: usize, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    div()
        .id(id)
        .flex_1()
        .min_w_0()
        .px(px(12.))
        .py(px(8.))
        .rounded(radius_md())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 20.))
        .child(
            div()
                .text_size(px(text::XS))
                .text_color(p.get("muted-foreground"))
                .child(label.to_uppercase()),
        )
        .child(
            div()
                .text_size(px(text::SM))
                .font_weight(FontWeight::MEDIUM)
                .child(value.to_string()),
        )
        .into_any_element()
}

/// `DashboardPagePreview`: the page's counts, its path and an Open button.
fn page_preview(def: &'static PanelDef, counts: Metrics, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let labelled = |id: &'static str, key: &str, value: usize| metric(id, t(key, cx), value, cx);
    let metrics: Vec<AnyElement> = match def.key {
        "friend-list" => vec![
            labelled("friends", "view.dashboard.label.friends", counts.friends),
            labelled("online", "view.dashboard.label.online", counts.online),
        ],
        "favorite-friends" => vec![labelled(
            "favorites",
            "view.dashboard.label.favorites",
            counts.favorite_friends,
        )],
        "favorite-worlds" => vec![labelled(
            "favorites",
            "view.dashboard.label.favorites",
            counts.favorite_worlds,
        )],
        "favorite-avatars" => vec![labelled(
            "favorites",
            "view.dashboard.label.favorites",
            counts.favorite_avatars,
        )],
        "notification" => vec![labelled(
            "notifications",
            "view.dashboard.label.notifications",
            counts.notifications,
        )],
        _ => vec![div()
            .id("status")
            .flex_1()
            .min_w_0()
            .px(px(12.))
            .py(px(8.))
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.alpha("muted", 20.))
            .child(
                div()
                    .text_size(px(text::XS))
                    .text_color(p.get("muted-foreground"))
                    .child(t("view.dashboard.label.status", cx).to_uppercase()),
            )
            .child(
                div()
                    .text_size(px(text::SM))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("view.dashboard.label.route_available", cx)),
            )
            .into_any_element()],
    };
    let path = def.path;
    div()
        .flex()
        .flex_col()
        .size_full()
        .gap(px(16.))
        .child(div().flex().gap(px(12.)).children(metrics))
        .child(
            div()
                .mt_auto()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .px(px(12.))
                .py(px(8.))
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.alpha("muted", 10.))
                .text_size(px(text::SM))
                .text_color(p.get("muted-foreground"))
                .child(path.unwrap_or_default())
                .child(
                    Button::new(
                        SharedString::from(format!("dashboard-open-{}", def.key)),
                        t("common.actions.open", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon_end("arrow-right")
                    .on_click(move |_, window, cx| {
                        if let Some(path) = path {
                            actions::navigate(route_of_path(path).to_string(), window, cx);
                        }
                    }),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_keys_resolve_to_their_embedded_page() {
        for key in [
            "feed",
            "friends-locations",
            "game-log",
            "player-list",
            "search",
            "favorite-friends",
            "favorite-worlds",
            "favorite-avatars",
            "friend-log",
            "friend-list",
            "moderation",
            "notification",
            "my-avatars",
            "vrchat-log",
            "tools",
        ] {
            assert!(can_embed_page(key), "{key}");
        }
        assert!(!can_embed_page("favorite-groups"));
    }
}
