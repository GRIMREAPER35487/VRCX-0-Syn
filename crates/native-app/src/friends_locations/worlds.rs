//! `FriendsLocationsWorldSection`: the worlds view. A world's thumbnail
//! and name, then its instances (region, access, population, visited
//! badge, group) each with its friends as chips.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, ClickEvent, Entity, FontWeight, SharedString, Window,
};
use vrcx_0_native_kit::components::{icon, skeleton, title_tip};
use vrcx_0_native_kit::dates::{format_date_filter, DateFilter};
use vrcx_0_native_kit::i18n::{t, t_count, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::model::{DensityConfig, WorldGroup, WorldInstance};
use crate::entity::actions::{self, WorldTarget};
use crate::entity::decorations::{profile_avatar_frame, profile_nameplate};
use crate::entity::hover_card::{instance_counts, Population};
use crate::entity::location::{access_label, region_code_badge};
use crate::entity::text::date_prefs;
use crate::entity::user::{affinity_badge, image_url, status_dot, UserStatusAvatar};
use crate::entity::UserHoverCard;
use crate::names::Lookup;
use crate::roster::{Friend, Place};
use crate::session::{instance_location_key, Session};

/// The width of a friend chip (`minmax(0,200px)`) and the gap between.
const CHIP_WIDTH: f32 = 200.;
const CHIP_GAP: f32 = 6.;
/// `VISITED_BADGE_TTL_MS`.
const VISITED_TTL_MS: f64 = 3. * 3_600_000.;

/// An instance's population as the chips know it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pop {
    Loading,
    Known(Population),
    Missing,
}

/// `useInstancePopulation`'s results, by location: the friend count they
/// were fetched at (`refreshKey`) and the answer.
#[derive(Clone, Default)]
pub struct Populations(Rc<RefCell<HashMap<String, (usize, Pop)>>>);

impl Populations {
    /// The location's population; the first call (and each change of the
    /// friend count) fetches it through `instance_get`.
    pub fn get(
        &self,
        location: &str,
        friend_count: usize,
        session: &Entity<Session>,
        notify: Rc<dyn Fn(&mut App)>,
        cx: &mut App,
    ) -> Pop {
        let place = Place::parse(location);
        if !place.is_real_instance || place.world_id.is_empty() || place.instance_id.is_empty() {
            return Pop::Missing;
        }
        let previous = self.0.borrow().get(location).copied();
        if let Some((count, pop)) = previous {
            if count == friend_count {
                return pop;
            }
        }
        let Some(backend) = session.read(cx).backend.clone() else {
            return Pop::Missing;
        };
        // Keep the last answer on show while it refreshes.
        let shown = match previous {
            Some((_, pop @ Pop::Known(_))) => pop,
            _ => Pop::Loading,
        };
        self.0
            .borrow_mut()
            .insert(location.to_string(), (friend_count, shown));
        let (cache, key) = (self.0.clone(), location.to_string());
        let (world_id, instance_id) = (place.world_id, place.instance_id);
        cx.spawn(async move |cx| {
            let json = backend
                .call_async(move |h| async move {
                    h.vrchat_remote()
                        .instance_get(world_id, instance_id)
                        .await
                        .ok()
                        .and_then(|r| serde_json::from_str::<serde_json::Value>(&r.data).ok())
                })
                .await
                .flatten();
            let pop = json
                .as_ref()
                .and_then(instance_counts)
                .map_or(Pop::Missing, Pop::Known);
            cache.borrow_mut().insert(key, (friend_count, pop));
            cx.update(|cx| notify(cx));
        })
        .detach();
        shown
    }
}

/// What the worlds view shares.
#[derive(Clone)]
pub struct WorldCtx {
    pub session: Entity<Session>,
    pub density: DensityConfig,
    pub populations: Populations,
    /// Redraws the page.
    pub notify: Rc<dyn Fn(&mut App)>,
    /// `showFriendsLocationsWorldsAvatarFrame`.
    pub show_frame: bool,
    /// `showFriendsLocationsWorldsNameplate`.
    pub show_nameplate: bool,
}

/// Chips per row for a content `width` (`repeat(auto-fill, minmax(0, 200px))`).
pub fn chip_columns(width: f32) -> usize {
    (((width + CHIP_GAP) / (CHIP_WIDTH + CHIP_GAP)).floor() as usize).max(1)
}

/// `FriendChip`.
fn friend_chip(
    ctx: &WorldCtx,
    friend: &Friend,
    favorite: bool,
    two_line: bool,
    id: &str,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let (endpoint, recently) = {
        let s = ctx.session.read(cx);
        (s.endpoint.clone(), s.recently_online(&friend.id))
    };
    let id = SharedString::from(format!("{id}:{}", friend.id));
    let hovered = window.use_keyed_state(
        SharedString::from(format!("{id}-hover-state")),
        cx,
        |_, _| false,
    );
    if let Some(left) = recently {
        let session = ctx.session.downgrade();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(left).await;
            let _ = session.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }
    let traveling = !friend.presence.traveling_tag().is_empty();
    let active = *hovered.read(cx) || recently.is_some() || traveling;
    let size = if two_line { 32. } else { 24. };
    let pending = friend.presence.kind == crate::roster::Kind::PendingOffline;
    let status = if !two_line {
        String::new()
    } else if pending {
        t("side_panel.pending_offline", cx).to_string()
    } else {
        friend.status_description.trim().to_string()
    };
    let frame_id = if ctx.show_frame {
        friend.icon_frame.trim()
    } else {
        ""
    };
    let nameplate_id = if ctx.show_nameplate {
        friend.nameplate.trim()
    } else {
        ""
    };
    let frame = (!frame_id.is_empty())
        .then(|| {
            profile_avatar_frame(
                SharedString::from(format!("{id}-frame")),
                frame_id,
                active,
                size,
                &ctx.session,
                window,
                cx,
            )
        })
        .flatten();
    let nameplate = (!nameplate_id.is_empty())
        .then(|| {
            profile_nameplate(
                SharedString::from(format!("{id}-nameplate")),
                nameplate_id,
                active,
                p.get("object-surface"),
                6.,
                &ctx.session,
                window,
                cx,
            )
        })
        .flatten();
    let mut avatar = UserStatusAvatar::sized(image_url(&friend.icon_url, 64, &endpoint), size)
        .dot(status_dot(&friend.presence, &friend.status, &p));
    if let Some(frame) = frame {
        avatar = avatar.frame(frame);
    }
    let (user_id, name) = (friend.id.clone(), friend.display_name.clone());
    let hover_bg = p.get("state-hover-surface");
    let chip = div()
        .id(SharedString::from(format!("{id}-chip")))
        .relative()
        .flex()
        .items_center()
        .gap(px(8.))
        .w(px(CHIP_WIDTH))
        .max_w_full()
        .min_w(px(0.))
        .h(px(if two_line { 40. } else { 32. }))
        .pl(px(4.))
        .pr(px(12.))
        .rounded(px(6.))
        .bg(p.alpha("foreground", 4.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .when(pending, |el| el.opacity(0.6))
        .on_hover({
            let hovered = hovered.clone();
            move |over, _, cx| {
                hovered.update(cx, |h, cx| {
                    if *h != *over {
                        *h = *over;
                        cx.notify();
                    }
                })
            }
        })
        .on_click(move |_: &ClickEvent, window, cx| {
            actions::open_user((user_id.clone(), name.clone()), window, cx)
        })
        .children(nameplate)
        .child(div().flex_none().child(avatar))
        .child(
            div()
                .flex()
                .flex_col()
                .items_start()
                .min_w(px(0.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .max_w_full()
                        .min_w(px(0.))
                        .text_size(px(text::SM))
                        .line_height(px(16.))
                        .text_color(p.get("foreground"))
                        .children(traveling.then(|| {
                            vrcx_0_native_kit::components::spinner_sized(
                                SharedString::from(format!("{id}-spin")),
                                12.,
                                p.get("foreground"),
                            )
                        }))
                        .child(
                            div()
                                .min_w(px(0.))
                                .truncate()
                                .child(friend.display_name.clone()),
                        )
                        .children(
                            favorite
                                .then(|| affinity_badge(true, true, true, None, cx))
                                .flatten(),
                        ),
                )
                .children((!status.is_empty()).then(|| {
                    div()
                        .max_w_full()
                        .truncate()
                        .text_size(px(text::XS))
                        .line_height(px(16.))
                        .text_color(p.get("muted-foreground"))
                        .child(status)
                })),
        );
    let chip = if pending {
        crate::sidepanel::pending_offline_blink(
            SharedString::from(format!("{id}-pending-blink")),
            chip,
            &ctx.session,
            cx,
        )
    } else {
        chip.into_any_element()
    };
    UserHoverCard::new(
        SharedString::from(format!("{id}-chip-hover")),
        friend.id.clone(),
        chip,
    )
    .into_any_element()
}

/// `FriendsLocationsFriendChips`: the friends in rows of as many chips as
/// fit `width`.
pub fn friend_chips(
    ctx: &WorldCtx,
    friends: &[Friend],
    two_line: bool,
    id: &str,
    width: f32,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let columns = chip_columns(width);
    let favorites = ctx.session.read(cx).roster.favorites.clone();
    let mut rows = div().flex().flex_col().gap(px(CHIP_GAP)).min_w(px(0.));
    for chunk in friends.chunks(columns) {
        let mut row = div().flex().gap(px(CHIP_GAP)).min_w(px(0.));
        for friend in chunk {
            row = row.child(friend_chip(
                ctx,
                friend,
                favorites.contains(friend.id.trim()),
                two_line,
                id,
                window,
                cx,
            ));
        }
        rows = rows.child(row);
    }
    rows.into_any_element()
}

/// `InstanceVisitedBadge`.
fn visited_badge(
    location: &str,
    id: SharedString,
    cx: &App,
    session: &Entity<Session>,
) -> Option<AnyElement> {
    let key = instance_location_key(location)?;
    let s = session.read(cx);
    if instance_location_key(&s.current_location).as_deref() == Some(key.as_str()) {
        return None;
    }
    let at = s.last_joined_at.get(&key).copied().filter(|a| *a > 0.)?;
    let now = crate::session::now_ms();
    let elapsed = (now - at).max(0.);
    if elapsed > VISITED_TTL_MS {
        return None;
    }
    let label = if elapsed < 3_600_000. {
        let n = ((elapsed / 60_000.).floor() as i64).max(1);
        t_count(
            "side_panel.visited_minutes_ago",
            n,
            &[("count", n.to_string())],
            cx,
        )
    } else {
        let n = (elapsed / 3_600_000.).floor() as i64;
        t_count(
            "side_panel.visited_hours_ago",
            n,
            &[("count", n.to_string())],
            cx,
        )
    };
    let p = theme(cx).palette();
    let title = t_with(
        "side_panel.visited_at",
        &[(
            "time",
            format_date_filter(at, DateFilter::Long, &date_prefs(s)),
        )],
        cx,
    );
    Some(
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .h(px(16.))
            .px(px(4.))
            .rounded(px(4.))
            .border_1()
            .border_color(p.alpha("border", 70.))
            .text_color(p.get("muted-foreground"))
            .text_size(px(10.))
            .line_height(px(10.))
            .font_weight(FontWeight::MEDIUM)
            .tooltip(title_tip(title))
            .child(label)
            .into_any_element(),
    )
}

/// `InstanceRow`.
fn instance_row(
    ctx: &WorldCtx,
    instance: &WorldInstance,
    two_line: bool,
    id: &str,
    width: f32,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let place = Place::parse(&instance.location);
    let id = SharedString::from(format!("{id}:{}", instance.location));
    let label = [
        access_label(&place.access_type_name, cx),
        if place.instance_name.is_empty() {
            String::new()
        } else {
            format!("#{}", place.instance_name)
        },
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" \u{b7} ");

    // The population.
    let pop = ctx.populations.get(
        &instance.location,
        instance.friends.len(),
        &ctx.session,
        ctx.notify.clone(),
        cx,
    );
    let population: Option<AnyElement> = match pop {
        Pop::Known(pop) => {
            let users = format!("{}", pop.users);
            let (text_value, title) = if pop.capacity > 0. {
                let capacity = format!("{}", pop.capacity);
                (
                    format!("{users}/{capacity}"),
                    t_with(
                        "view.friends_locations.instance_population_capacity",
                        &[("users", users), ("capacity", capacity)],
                        cx,
                    ),
                )
            } else {
                (
                    users.clone(),
                    t_with(
                        "view.friends_locations.instance_population",
                        &[("users", users)],
                        cx,
                    ),
                )
            };
            let color = if pop.full {
                gpui::rgb(0xfbbf24).into()
            } else {
                muted
            };
            Some(
                div()
                    .id(SharedString::from(format!("{id}-pop")))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .text_color(color)
                    .tooltip(title_tip(title))
                    .child(icon("users", 12., color))
                    .child(text_value)
                    .into_any_element(),
            )
        }
        Pop::Loading => Some(
            skeleton(
                SharedString::from(format!("{id}-pop-skel")),
                44.,
                12.,
                false,
                cx,
            )
            .into_any_element(),
        ),
        Pop::Missing => None,
    };

    // The group's name.
    let group_name: Option<AnyElement> = if instance.group_id.is_empty() {
        None
    } else if !instance.group_name.is_empty() {
        Some(group_link(
            &id,
            &instance.group_id,
            instance.group_name.clone(),
            muted,
        ))
    } else {
        let names = ctx.session.read(cx).names.clone();
        match names.group_lookup(&instance.group_id, &ctx.session, cx) {
            Lookup::Known(name) if !name.is_empty() => {
                Some(group_link(&id, &instance.group_id, name, muted))
            }
            Lookup::Pending => Some(
                skeleton(
                    SharedString::from(format!("{id}-group-skel")),
                    64.,
                    12.,
                    false,
                    cx,
                )
                .into_any_element(),
            ),
            _ => None,
        }
    };

    let visited = visited_badge(
        &instance.location,
        SharedString::from(format!("{id}-visited")),
        cx,
        &ctx.session,
    );
    let region = region_code_badge(
        SharedString::from(format!("{id}-region")),
        &place.region,
        cx,
    );
    let chips = friend_chips(ctx, &instance.friends, two_line, &id, width, window, cx);

    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .min_w(px(0.))
        .child(
            div()
                .flex()
                .items_center()
                .min_w(px(0.))
                .text_size(px(text::XS))
                .line_height(px(16.))
                .text_color(muted)
                .children(region)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .min_w(px(0.))
                        .child(div().flex_none().child(label))
                        .children(population)
                        .children(visited)
                        .children(group_name),
                ),
        )
        .child(chips)
        .into_any_element()
}

/// The `(group name)` link.
fn group_link(id: &SharedString, group_id: &str, name: String, muted: gpui::Hsla) -> AnyElement {
    let (group_id, title) = (group_id.to_string(), name.clone());
    div()
        .id(SharedString::from(format!("{id}-group-link")))
        .min_w(px(0.))
        .truncate()
        .cursor_pointer()
        .text_color(muted)
        .hover(|s| s.text_color(gpui::white()))
        .on_click(move |_: &ClickEvent, window, cx| {
            actions::open_group((group_id.clone(), String::new()), window, cx)
        })
        .child(format!("({title})"))
        .into_any_element()
}

/// `FriendsLocationsWorldSection`: `width` is the width the section has.
pub fn world_section(
    ctx: &WorldCtx,
    group: &WorldGroup,
    width: f32,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let id = format!("world:{}", group.world_id);
    let names = ctx.session.read(cx).names.clone();
    let lookup = names.world_lookup(&group.world_id, &ctx.session, cx);
    let thumbnail = names.world_thumbnail(&group.world_id, &ctx.session, cx);
    let (name, pending) = match &lookup {
        Lookup::Known(name) if !name.is_empty() => (name.clone(), false),
        _ if !group.name_hint.is_empty() => (group.name_hint.clone(), false),
        Lookup::Pending => (group.world_id.clone(), true),
        _ => (group.world_id.clone(), false),
    };
    let thumb_width = ctx.density.world_thumbnail_width;
    let thumb_height = (thumb_width * 3. / 4.).round();
    let endpoint = ctx.session.read(cx).endpoint.clone();
    let open = {
        let (target, title) = (group.world_id.clone(), name.clone());
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            actions::open_world(
                WorldTarget {
                    target: target.clone(),
                    title: title.clone(),
                    ..WorldTarget::default()
                },
                window,
                cx,
            )
        }
    };
    let globe = || icon("globe", 20., p.get("muted-foreground"));
    let thumb_el: AnyElement = match thumbnail.filter(|u| !u.is_empty()) {
        Some(url) => RemoteImage::new(image_url(&url, 256, &endpoint))
            .size_hint(thumb_width)
            .rounded(8.)
            .fallback(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(globe()),
            )
            .into_any_element(),
        None => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(globe())
            .into_any_element(),
    };
    let two_line = ctx.density.world_chip_lines == 2;
    let content_width = (width - thumb_width - 16.).max(0.);
    let mut instances = div().flex().flex_col().gap(px(12.)).min_w(px(0.));
    for instance in &group.instances {
        instances = instances.child(instance_row(
            ctx,
            instance,
            two_line,
            &id,
            content_width,
            window,
            cx,
        ));
    }
    let name_el: AnyElement = if pending {
        skeleton(
            SharedString::from(format!("{id}-name-skel")),
            128.,
            14.,
            false,
            cx,
        )
        .into_any_element()
    } else {
        div().child(name.clone()).into_any_element()
    };
    div()
        .flex()
        .gap(px(16.))
        .min_w(px(0.))
        .child(
            div()
                .id(SharedString::from(format!("{id}-thumb")))
                .flex_none()
                .self_start()
                .overflow_hidden()
                .rounded(px(8.))
                .w(px(thumb_width))
                .h(px(thumb_height))
                .bg(p.get("muted"))
                .border_1()
                .border_color(p.alpha("foreground", 10.))
                .cursor_pointer()
                .on_click(open.clone())
                .child(thumb_el),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(10.))
                        .h(px(24.))
                        .min_w(px(0.))
                        .child(
                            div()
                                .id(SharedString::from(format!("{id}-name")))
                                .min_w(px(0.))
                                .truncate()
                                .cursor_pointer()
                                .text_size(px(text::SM))
                                .line_height(px(20.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.get("foreground"))
                                .on_click(open)
                                .child(name_el),
                        )
                        .children((group.instances.len() > 1).then(|| {
                            div()
                                .ml_auto()
                                .flex_none()
                                .pl(px(12.))
                                .text_size(px(text::XS))
                                .text_color(p.get("muted-foreground"))
                                .child(t_count(
                                    "view.friends_locations.world_instances",
                                    group.instances.len() as i64,
                                    &[("count", group.instances.len().to_string())],
                                    cx,
                                ))
                        })),
                )
                .child(instances),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chip_columns_fill_the_width() {
        assert_eq!(chip_columns(0.), 1);
        assert_eq!(chip_columns(200.), 1);
        // Two chips and a gap: 406.
        assert_eq!(chip_columns(406.), 2);
        assert_eq!(chip_columns(405.), 1);
    }
}
