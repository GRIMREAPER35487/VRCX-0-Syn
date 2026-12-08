//! `FavoriteCard` and `FavoriteCardView`: the cover card, the row card and
//! the card's actions menu.

use std::collections::HashSet;
use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, Entity, FontWeight, SharedString, WeakEntity};
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, skeleton, Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, DropdownMenu, MenuEntry, MenuItem};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, text_features, theme};
use vrcx_0_native_kit::tile::TileShell;

use super::data::unavailable_subtitle;
use super::density::Config;
use super::model::{Item, Source};
use super::{FavoritesPage, Kind};
use crate::entity::actions::{self, AvatarTarget, WorldTarget};
use crate::entity::friend_actions;
use crate::entity::hover_card::UserHoverCard;
use crate::entity::location::Location;
use crate::entity::user::{status_dot, trust_color, UserStatusAvatar};
use crate::roster::Place;
use crate::session::Session;

/// What every card of a frame shares.
pub(crate) struct CardEnv {
    pub page: WeakEntity<FavoritesPage>,
    pub session: Entity<Session>,
    pub config: Config,
    /// The width of one card.
    pub col_w: f32,
    /// A selection or the order edit is on: a click selects.
    pub selection_active: bool,
    pub selected: Rc<HashSet<String>>,
    pub show_group_label: bool,
    pub removing: Option<String>,
    /// While the grid is edited, a card has no menu.
    pub editing_order: bool,
}

fn glyph(kind: Kind) -> &'static str {
    match kind {
        Kind::Friend => "user",
        Kind::World => "globe",
        Kind::Avatar => "person-standing",
    }
}

/// Opens the card's details (`openHandler`).
fn open_details(item: &Item, window: &mut gpui::Window, cx: &mut App) {
    let title = item.title.clone();
    match item.kind {
        Kind::Friend => actions::open_user((item.id.clone(), title), window, cx),
        // `openWorldDialog({ worldId, title, seedData })`.
        Kind::World => crate::dialogs::world::open_seeded(
            WorldTarget {
                target: item.id.clone(),
                title,
                ..WorldTarget::default()
            },
            (!item.seed.is_null()).then(|| item.seed.clone()),
            window,
            cx,
        ),
        Kind::Avatar => actions::open_avatar(
            AvatarTarget {
                avatar_id: item.id.clone(),
                title,
                seed: (!item.seed.is_null()).then(|| item.seed.clone()),
            },
            window,
            cx,
        ),
    }
}

fn private_label(item: &Item, cx: &App) -> SharedString {
    if item.kind == Kind::World {
        t("dialog.world.tags.private", cx)
    } else {
        t("dialog.avatar.tags.private", cx)
    }
}

/// `FavoriteInlineStatusIcons`.
fn inline_icons(item: &Item, show_private: bool, cx: &App) -> Vec<AnyElement> {
    let p = theme(cx).palette().clone();
    let mut icons = Vec::new();
    if item.is_unavailable || item.is_deleted {
        let (name, color) = if item.is_unavailable {
            ("triangle-alert", p.get("destructive"))
        } else {
            ("trash-2", p.get("muted-foreground"))
        };
        let label = unavailable_subtitle(item.kind, true, item.is_deleted, &|key| {
            t(key, cx).to_string()
        });
        icons.push(
            hint_tooltip(
                format!("fav-status-{}", item.key),
                div().flex_none().child(icon(name, 16., color)),
                label,
            )
            .into_any_element(),
        );
    }
    if show_private && item.is_private {
        icons.push(
            hint_tooltip(
                format!("fav-private-{}", item.key),
                div()
                    .flex_none()
                    .child(icon("lock", 16., p.get("muted-foreground"))),
                private_label(item, cx),
            )
            .into_any_element(),
        );
    }
    icons
}

/// The online dot and count of a world.
fn player_count(item: &Item, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .child(div().size(px(6.)).rounded_full().bg(p.get("status-online")))
        .child(item.player_count.to_string())
        .into_any_element()
}

fn card_menu_entries(env: &CardEnv, item: &Item, cx: &App) -> Vec<MenuEntry> {
    let s = env.session.read(cx);
    let current_avatar = s
        .current_user
        .get("currentAvatar")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let game_running = s.game_running;
    let me = s.user_id.to_string();
    let (can_invite, can_boop) = (
        friend_actions::can_send_invite(s),
        s.current_user
            .get("isBoopingEnabled")
            .and_then(Value::as_bool)
            == Some(true),
    );
    let friend_location = item.location.clone();
    let place = Place::parse(&friend_location);
    let can_use_location = !friend_location.is_empty()
        && place.is_real_instance
        && !place.world_id.is_empty()
        && !place.instance_id.is_empty()
        && friend_actions::can_invite_self(
            &friend_location,
            &s.user_id,
            &friend_actions::friend_ids(s),
            &s.group_instances,
        );
    let is_me = item.id == me;
    let short = place.short_name.clone();

    let page = env.page.clone();
    let session = env.session.clone();
    let it = item.clone();
    let mut entries: Vec<MenuEntry> = Vec::new();
    {
        let it = it.clone();
        entries.push(
            MenuItem::new(t("common.actions.view_details", cx))
                .on_select(move |window, cx| open_details(&it, window, cx))
                .into(),
        );
    }
    let website = |it: &Item| {
        let path = match it.kind {
            Kind::Friend => "user",
            Kind::World => "world",
            Kind::Avatar => "avatar",
        };
        format!("https://vrchat.com/home/{path}/{}", it.id)
    };
    let web_item = |it: &Item| {
        let url = website(it);
        MenuItem::new(t("common.actions.view_on_website", cx))
            .icon("external-link")
            .disabled(it.id.is_empty())
            .on_select(move |_, cx| cx.open_url(&url))
    };
    entries.push(web_item(&it).into());

    let share = |page: WeakEntity<FavoritesPage>, it: Item, label: SharedString| {
        MenuItem::new(label)
            .icon("share-2")
            .on_select(move |_, cx| {
                let it = it.clone();
                let _ = page.update(cx, |page, cx| page.copy_share_link(&it, cx));
            })
    };
    match item.kind {
        Kind::World => {
            entries.push(
                share(
                    page.clone(),
                    it.clone(),
                    t("dialog.world.info.copy_vrcx_url", cx),
                )
                .disabled(it.id.is_empty())
                .into(),
            );
        }
        Kind::Avatar => {
            if !item.is_private && item.release_status() == "public" {
                entries.push(
                    share(
                        page.clone(),
                        it.clone(),
                        t("dialog.avatar.info.copy_vrcx_url", cx),
                    )
                    .into(),
                );
            }
        }
        Kind::Friend => {}
    }
    let can_copy_world_id =
        item.kind == Kind::World && (item.is_unavailable || item.is_deleted) && !item.id.is_empty();
    if can_copy_world_id {
        let id = item.id.clone();
        entries.push(
            MenuItem::new(t("dialog.world.info.copy_id", cx))
                .on_select(move |_, cx| {
                    actions::copy_text(&id, t("message.world.id_copied", cx), cx)
                })
                .into(),
        );
    }
    if item.kind == Kind::Avatar {
        entries.push(MenuEntry::Separator);
        let (page, id) = (page.clone(), item.id.clone());
        entries.push(
            MenuItem::new(t("dialog.avatar.actions.select", cx))
                .disabled(item.id.is_empty() || item.id == current_avatar)
                .on_select(move |_, cx| {
                    let id = id.clone();
                    let _ = page.update(cx, |page, cx| page.select_avatar(id, cx));
                })
                .into(),
        );
    }
    if item.kind == Kind::Friend && !item.is_non_friend {
        entries.push(MenuEntry::Separator);
        let (uid, name) = (item.id.clone(), item.title.clone());
        {
            let (uid, name, session) = (uid.clone(), name.clone(), session.clone());
            entries.push(
                MenuItem::new(t("dialog.user.actions.request_invite", cx))
                    .disabled(is_me)
                    .on_select(move |window, cx| {
                        friend_actions::request_invite(&uid, &name, &session, window, cx)
                    })
                    .into(),
            );
        }
        {
            let (uid, name, session) = (uid.clone(), name.clone(), session.clone());
            entries.push(
                MenuItem::new(t("dialog.user.actions.invite", cx))
                    .disabled(is_me || !can_invite)
                    .on_select(move |window, cx| {
                        friend_actions::send_invite(&uid, &name, &session, window, cx)
                    })
                    .into(),
            );
        }
        {
            let (uid, name) = (uid.clone(), name.clone());
            entries.push(
                MenuItem::new(t("dialog.user.actions.send_boop", cx))
                    .disabled(is_me || !can_boop)
                    .on_select(move |window, cx| friend_actions::boop(&uid, &name, window, cx))
                    .into(),
            );
        }
        entries.push(MenuEntry::Separator);
        {
            let (loc, short, session) = (friend_location.clone(), short.clone(), session.clone());
            entries.push(
                MenuItem::new(t("dialog.launch.open_ingame", cx))
                    .disabled(!can_use_location)
                    .on_select(move |_, cx| actions::open_in_game(&loc, &short, &session, cx))
                    .into(),
            );
        }
        {
            let (loc, short, session) = (friend_location.clone(), short.clone(), session.clone());
            entries.push(
                MenuItem::new(t("dialog.launch.self_invite", cx))
                    .disabled(!can_use_location)
                    .on_select(move |_, cx| actions::self_invite(&loc, &short, &session, cx))
                    .into(),
            );
        }
    }
    if item.kind == Kind::World && !item.is_unavailable && !item.is_deleted {
        entries.push(MenuEntry::Separator);
        for (self_invite, key) in [
            (false, "dialog.world.actions.new_instance"),
            (
                true,
                if game_running {
                    "dialog.world.actions.new_instance_and_open_ingame"
                } else {
                    "dialog.world.actions.new_instance_and_self_invite"
                },
            ),
        ] {
            let (id, title) = (item.id.clone(), item.title.clone());
            let seed = (!item.seed.is_null()).then(|| item.seed.clone());
            entries.push(
                MenuItem::new(t(key, cx))
                    .on_select(move |window, cx| {
                        crate::dialogs::world::open_seeded(
                            WorldTarget {
                                target: id.clone(),
                                title: title.clone(),
                                new_instance: Some(self_invite),
                                defaults: None,
                            },
                            seed.clone(),
                            window,
                            cx,
                        )
                    })
                    .into(),
            );
        }
    }
    if matches!(item.source, Source::Local | Source::Remote) {
        entries.push(MenuEntry::Separator);
        let (page, it) = (env.page.clone(), item.clone());
        let label = if item.source == Source::Local {
            t("common.actions.delete", cx)
        } else {
            t("view.favorite.action.remove_favorite", cx)
        };
        entries.push(
            MenuItem::new(label)
                .destructive()
                .on_select(move |window, cx| {
                    let it = it.clone();
                    let _ = page.update(cx, |page, cx| page.remove_item(it, window, cx));
                })
                .into(),
        );
    }
    entries
}

/// `FavoriteCardActionMenu`.
fn actions_menu(env: &CardEnv, item: &Item, cx: &App) -> AnyElement {
    let removing = env.removing.as_deref() == Some(item.key.as_str());
    DropdownMenu::new(
        format!("fav-menu-{}", item.key),
        Button::new(format!("fav-menu-button-{}", item.key), "")
            .variant(ButtonVariant::Secondary)
            .size(ButtonSize::IconSm)
            .icon("ellipsis")
            .loading(removing)
            .disabled(removing)
            .title(t("common.actions.configure", cx)),
    )
    .align(Align::End)
    .width(224.)
    .entries(card_menu_entries(env, item, cx))
    .into_any_element()
}

/// The select box at a card's corner.
fn select_box(env: &CardEnv, item: &Item, selected: bool, group: &SharedString) -> AnyElement {
    let (page, key) = (env.page.clone(), item.key.clone());
    let show = env.selection_active || selected;
    div()
        .absolute()
        .top(px(8.))
        .left(px(8.))
        .when(!show, |el| {
            el.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
        })
        .child(
            Checkbox::new(format!("fav-check-{}", item.key), selected).on_change(
                move |checked, window, cx| {
                    let shift = window.modifiers().shift;
                    let key = key.clone();
                    let _ = page.update(cx, |page, cx| page.select_item(&key, checked, shift, cx));
                },
            ),
        )
        .into_any_element()
}

/// One card, as the grid lays it out.
pub(crate) fn favorite_card(env: &CardEnv, item: &Item, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let selected = env.selected.contains(&item.key);
    let group: SharedString = format!("fav-card-{}", item.key).into();
    let is_friend = item.kind == Kind::Friend;
    let prefs = env.session.read(cx).preferences.clone();
    let title_color = item.trust.map(|trust| trust_color(trust, &prefs));
    let endpoint = env.session.read(cx).endpoint.clone();
    let _ = endpoint;
    let current_avatar = env
        .session
        .read(cx)
        .current_user
        .get("currentAvatar")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let worn = item.kind == Kind::Avatar && !item.id.is_empty() && item.id == current_avatar;
    let show_players = item.kind == Kind::World && item.player_count > 0;
    let friend_shows_location =
        is_friend && !item.location.is_empty() && item.location != "offline";

    // The tile's click: select while a selection is on, else open.
    let (activate_page, activate_item, selection_active, selected_now) = (
        env.page.clone(),
        item.clone(),
        env.selection_active,
        selected,
    );
    let on_activate = move |window: &mut gpui::Window, cx: &mut App| {
        if selection_active {
            let shift = window.modifiers().shift;
            let key = activate_item.key.clone();
            let _ = activate_page.update(cx, |page, cx| {
                page.select_item(&key, !selected_now, shift, cx)
            });
        } else {
            open_details(&activate_item, window, cx);
        }
    };

    let group_label = env.show_group_label.then(|| {
        div()
            .truncate()
            .text_size(px(text::XS))
            .text_color(muted)
            .child(format!(
                "{} / {}",
                if item.source == Source::Remote {
                    "VRChat"
                } else {
                    "Local"
                },
                item.group_label
            ))
    });

    let title_el = |el: gpui::Div| -> AnyElement {
        if is_friend && !item.is_non_friend {
            UserHoverCard::new(format!("fav-hover-{}", item.key), item.id.clone(), el)
                .into_any_element()
        } else {
            el.into_any_element()
        }
    };

    let tile_id = format!("fav-tile-{}", item.key);
    let body: AnyElement = match env.config {
        Config::Cover {
            image_aspect_ratio, ..
        } => {
            let image_h = (env.col_w / image_aspect_ratio).round();
            let compact = env.config.value() == super::density::Density::Compact;
            let url = if compact && !item.image_small_url.is_empty() {
                item.image_small_url.clone()
            } else {
                item.image_url.clone()
            };
            let fallback = || {
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(glyph(item.kind), 32., muted))
            };
            let media: AnyElement = if item.is_loading_detail {
                skeleton(
                    format!("fav-sk-img-{}", item.key),
                    env.col_w,
                    image_h,
                    false,
                    cx,
                )
                .into_any_element()
            } else if !url.is_empty() && !item.is_unavailable {
                RemoteImage::new(url)
                    .size_hint(env.col_w.max(image_h))
                    .fallback(fallback())
                    .into_any_element()
            } else {
                fallback().into_any_element()
            };
            let media_box = div()
                .relative()
                .flex_none()
                .w_full()
                .h(px(image_h))
                .overflow_hidden()
                .bg(p.get("muted"))
                .when(item.is_unavailable, |el| el.opacity(0.6))
                .child(media);
            let mut overlays = div().absolute().inset_0();
            if show_players {
                overlays = overlays.child(
                    div()
                        .absolute()
                        .top(px(6.))
                        .left(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .rounded_full()
                        .px(px(6.))
                        .py(px(2.))
                        .bg(p.alpha("background", 55.))
                        .text_size(px(text::XS))
                        .text_color(p.alpha("foreground", 75.))
                        .font_features(text_features(&["tnum"]))
                        .when(selected, |el| el.opacity(0.))
                        .group_hover(group.clone(), |s| s.opacity(0.))
                        .child(player_count(item, cx)),
                );
            }
            if worn {
                overlays = overlays.child(
                    div()
                        .absolute()
                        .bottom(px(6.))
                        .left(px(6.))
                        .rounded_full()
                        .px(px(6.))
                        .py(px(2.))
                        .bg(p.alpha("background", 80.))
                        .text_size(px(text::XS))
                        .font_weight(FontWeight::MEDIUM)
                        .child(t("dialog.avatar.actions.current_avatar", cx)),
                );
            }
            if item.is_deleted || item.is_private {
                let (name, label) = if item.is_deleted {
                    (
                        "trash-2",
                        unavailable_subtitle(item.kind, true, true, &|key| t(key, cx).to_string()),
                    )
                } else {
                    ("lock", private_label(item, cx).to_string())
                };
                overlays = overlays.child(
                    div()
                        .absolute()
                        .bottom(px(6.))
                        .right(px(6.))
                        .child(hint_tooltip(
                            format!("fav-badge-{}", item.key),
                            div()
                                .flex()
                                .size(px(20.))
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .bg(p.alpha("background", 80.))
                                .child(icon(name, 14., muted)),
                            label,
                        )),
                );
            }

            let show_copy_id =
                item.is_unavailable && item.kind == Kind::World && !item.id.is_empty();
            let text_area = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .justify_center()
                .gap(px(2.))
                .px(px(10.))
                .py(px(8.))
                .text_size(px(text::SM))
                .child(if item.is_loading_detail {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(skeleton(
                            format!("fav-sk-t-{}", item.key),
                            110.,
                            14.,
                            false,
                            cx,
                        ))
                        .child(skeleton(
                            format!("fav-sk-s-{}", item.key),
                            70.,
                            12.,
                            false,
                            cx,
                        ))
                        .into_any_element()
                } else {
                    let copy_id = show_copy_id.then(|| {
                        let id = item.id.clone();
                        Button::new(
                            format!("fav-copy-id-{}", item.key),
                            t("dialog.world.info.copy_id", cx),
                        )
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .on_click(move |_, _, cx| {
                            actions::copy_text(&id, t("message.world.id_copied", cx), cx)
                        })
                    });
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .gap(px(2.))
                        .child(
                            div()
                                .flex()
                                .min_w_0()
                                .items_center()
                                .gap(px(6.))
                                .child(title_el(title_el_base(item, title_color)))
                                .children(inline_icons(item, false, cx)),
                        )
                        .map(|el| match copy_id {
                            Some(button) => el.child(div().child(button)),
                            None => el.child(
                                div()
                                    .truncate()
                                    .text_size(px(text::XS))
                                    .text_color(muted)
                                    .child(item.subtitle.clone()),
                            ),
                        })
                        .into_any_element()
                })
                .children(group_label);
            div()
                .flex()
                .flex_col()
                .size_full()
                .child(media_box.child(overlays))
                .child(text_area)
                .into_any_element()
        }
        Config::Row {
            media_width,
            media_height,
            ..
        } => {
            let url = if item.image_small_url.is_empty() {
                item.image_url.clone()
            } else {
                item.image_small_url.clone()
            };
            let media: AnyElement = if is_friend {
                let dot = item
                    .presence
                    .as_ref()
                    .filter(|_| !item.is_non_friend)
                    .and_then(|presence| status_dot(presence, &item.friend_status, &p));
                UserStatusAvatar::sized(url, media_width.min(media_height))
                    .dot(dot)
                    .into_any_element()
            } else if item.is_loading_detail {
                skeleton(
                    format!("fav-sk-media-{}", item.key),
                    media_width,
                    media_height,
                    false,
                    cx,
                )
                .into_any_element()
            } else {
                div()
                    .flex_none()
                    .w(px(media_width))
                    .h(px(media_height))
                    .overflow_hidden()
                    .rounded(px(4.))
                    .bg(p.get("muted"))
                    .child(
                        RemoteImage::new(url)
                            .size_hint(media_width.max(media_height))
                            .rounded(4.)
                            .fallback(
                                div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon(glyph(item.kind), 16., muted)),
                            ),
                    )
                    .into_any_element()
            };
            let second: AnyElement = if item.is_loading_detail {
                skeleton(format!("fav-sk-s-{}", item.key), 70., 12., false, cx).into_any_element()
            } else if friend_shows_location {
                Location::new(
                    format!("fav-loc-{}", item.key),
                    item.location.clone(),
                    &env.session,
                )
                .traveling(item.traveling_to.clone())
                .link(false)
                .disable_tooltip()
                .into_any_element()
            } else {
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(4.))
                    .when(show_players, |el| el.child(player_count(item, cx)))
                    .when(show_players && !item.subtitle.is_empty(), |el| {
                        el.child("\u{b7}")
                    })
                    .child(div().truncate().child(item.subtitle.clone()))
                    .into_any_element()
            };
            div()
                .flex()
                .size_full()
                .items_center()
                .gap(px(8.))
                .pl(px(34.))
                .pr(px(6.))
                .py(px(8.))
                .text_size(px(text::SM))
                .child(media)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(if item.is_loading_detail {
                            skeleton(format!("fav-sk-t-{}", item.key), 110., 14., false, cx)
                                .into_any_element()
                        } else {
                            div()
                                .flex()
                                .min_w_0()
                                .items_center()
                                .gap(px(6.))
                                .child(title_el(title_el_base(item, title_color)))
                                .children(inline_icons(item, true, cx))
                                .into_any_element()
                        })
                        .child(
                            div()
                                .truncate()
                                .text_size(px(text::XS))
                                .text_color(muted)
                                .child(second),
                        )
                        .children(group_label),
                )
                .into_any_element()
        }
    };

    let tile = TileShell::new(tile_id, selected, cx)
        .size_full()
        .on_activate(on_activate)
        .child(body);

    let menu = (!env.selection_active && !env.editing_order).then(|| {
        let at_cover = matches!(env.config, Config::Cover { .. });
        div()
            .absolute()
            .top(px(if at_cover { 6. } else { 4. }))
            .right(px(if at_cover { 6. } else { 4. }))
            .opacity(0.)
            .group_hover(group.clone(), |s| s.opacity(1.))
            .child(actions_menu(env, item, cx))
    });
    div()
        .group(group.clone())
        .relative()
        .size_full()
        .min_w_0()
        .child(tile)
        .child(select_box(env, item, selected, &group))
        .children(menu)
        .into_any_element()
}

/// The title text of a card, coloured for a friend's trust rank.
fn title_el_base(item: &Item, color: Option<gpui::Hsla>) -> gpui::Div {
    let mut el = div()
        .truncate()
        .font_weight(FontWeight::MEDIUM)
        .child(item.title.clone());
    if let Some(color) = color {
        el = el.text_color(color);
    }
    el
}
