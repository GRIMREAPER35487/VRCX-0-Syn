//! `WorldDialogInstancesPanel`: the filter toolbar and one row per listed
//! instance (`WorldInstanceRow`): the title, the language, the
//! `InstanceActionBar` and the users in it.

use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, Entity, FontWeight, SharedString, Window};
use serde_json::Value;
use vrcx_0_core::location::instance_parts;
use vrcx_0_native_kit::components::{icon, Badge, BadgeVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::{hint_tooltip, MenuEntry, MenuItem};
use vrcx_0_native_kit::page::{toolbar_filter_menu, toolbar_refresh_button, toolbar_toggle};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, theme};

use super::{actions, num, s, strings, WorldDialog};
use crate::dialogs::group::cached;
use crate::entity::actions::open_user;
use crate::entity::instance::{
    language_badges, language_name, language_rows, ActionVariant, InstanceActionBar,
    InstanceTarget, SummaryOrder,
};
use crate::entity::json::first_text;
use crate::entity::location::{access_label, region_code_badge, resolve_region};
use crate::entity::user::{
    image_url, person_icon, status_dot, trust_color, AvatarSize, UserListItem,
};
use crate::names::Lookup;
use crate::roster::{Kind, Place, Roster};
use crate::session::Session;

/// One user shown under an instance.
#[derive(Clone)]
pub(super) struct Tile {
    id: String,
    name: String,
    icon: String,
    friend: bool,
}

/// The friends in the world's instances, each with their location: kept until
/// the roster or the world changes, since finding them walks every friend.
pub(super) type FriendsHere = Option<((u64, String), Rc<Vec<(String, Tile)>>)>;

fn friends_here(roster: &Roster, world_id: &str) -> Vec<(String, Tile)> {
    // Insertion order (`Object.keys(friendsById)`), not the map's.
    roster
        .order()
        .iter()
        .filter_map(|id| roster.friends.get(id))
        .filter(|f| !matches!(f.presence.kind, Kind::Offline | Kind::PendingOffline))
        .filter_map(|friend| {
            let location = friend.presence.location_tag_ref(true, true);
            let (world, _) = instance_parts(location)?;
            (world == world_id).then(|| {
                let tile = Tile {
                    id: friend.id.clone(),
                    name: friend.display_name.clone(),
                    icon: friend.icon_url.clone(),
                    friend: true,
                };
                (location.to_string(), tile)
            })
        })
        .collect()
}

/// `WorldDialogInstanceRow`.
struct Row {
    location: String,
    /// `location`, parsed.
    place: Place,
    /// The listed occupant count (`n_users`).
    listed: f64,
    detail: Option<Rc<Value>>,
    tiles: Vec<Tile>,
    friends: usize,
    current: bool,
    closed: bool,
    players: Option<f64>,
    capacity: Option<f64>,
}

impl Row {
    fn category(&self) -> String {
        s(self.detail.as_deref(), "categoryId").to_string()
    }
    fn vibes(&self) -> Vec<String> {
        strings(self.detail.as_deref(), "vibeIds")
    }
    fn languages(&self) -> Vec<String> {
        strings(self.detail.as_deref(), "languagesIso639")
    }
}

/// `isSameInstanceLocation`: the same world and instance. Compares the text
/// only, since the friend walks call this per friend.
pub(crate) fn same_instance(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let parts = instance_parts(a);
    parts.is_some() && parts == instance_parts(b)
}

/// `resolveInstanceRows` entry locations: `slimInstances` first, else
/// `instances`; an entry is `[id, count, languages]` or a record.
fn listed(d: &WorldDialog) -> Vec<(String, f64)> {
    let world = d.world.as_ref();
    let world_id = d.world_id();
    let entries = ["slimInstances", "instances"]
        .into_iter()
        .filter_map(|k| world.and_then(|w| w.get(k)).and_then(Value::as_array))
        .find(|a| !a.is_empty());
    let place_of = |id: &str| {
        if id.contains(':') {
            id.to_string()
        } else {
            format!("{world_id}:{id}")
        }
    };
    entries
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| match entry {
                    Value::Array(a) => {
                        let id = a.first().and_then(Value::as_str).unwrap_or("").trim();
                        (!id.is_empty())
                            .then(|| (place_of(id), a.get(1).and_then(Value::as_f64).unwrap_or(0.)))
                    }
                    Value::Object(_) => {
                        let e = Some(entry);
                        let location = [s(e, "location"), s(e, "tag")]
                            .into_iter()
                            .find(|v| !v.is_empty())
                            .map(str::to_string)
                            .or_else(|| {
                                let id = [s(e, "id"), s(e, "instanceId")]
                                    .into_iter()
                                    .find(|v| !v.is_empty())?;
                                Some(place_of(id))
                            })?;
                        let count = ["n_users", "occupants", "userCount"]
                            .into_iter()
                            .map(|k| num(e, k))
                            .find(|n| *n > 0.)
                            .unwrap_or(0.);
                        Some((location, count))
                    }
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `friendOnlyWorldInstanceRows` and the listed rows, hydrated with the
/// fetched instance records, then sorted (`buildWorldDialogDisplayInstanceRows`).
fn build_rows(d: &WorldDialog, cx: &App) -> Vec<Row> {
    let session = d.session.read(cx);
    let world_id = d.world_id();
    let world_capacity = num(d.world.as_ref(), "capacity");
    let me = session.user_id.to_string();
    let current_game = if session.game_running {
        session.current_location.clone()
    } else {
        String::new()
    };
    let age_verified = session
        .current_user
        .get("ageVerified")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let mut locations = listed(d);
    // Friends in instances of this world that the world does not list.
    let friend_at = cached(
        &mut d.friends_here.borrow_mut(),
        (session.roster_revision, world_id),
        |(_, world_id)| friends_here(&session.roster, world_id),
    );
    for (location, _) in friend_at.iter() {
        if !locations.iter().any(|(l, _)| same_instance(l, location)) {
            locations.push((location.trim().to_string(), 0.));
        }
    }
    // The dialog's own instance location, when the world does not list it.
    if d.target.contains(':') && !locations.iter().any(|(l, _)| same_instance(l, &d.target)) {
        let place = Place::parse(&d.target);
        if place.is_real_instance {
            locations.insert(0, (d.target.clone(), 0.));
        }
    }

    let mut rows: Vec<(usize, bool, Row)> = locations
        .into_iter()
        .enumerate()
        .map(|(index, (location, count))| {
            let detail = d
                .details
                .get(&location)
                .or_else(|| {
                    d.details
                        .iter()
                        .find(|(k, _)| same_instance(k, &location))
                        .map(|(_, v)| v)
                })
                .cloned();
            let mut tiles: Vec<Tile> = Vec::new();
            let push = |tile: Tile, tiles: &mut Vec<Tile>| {
                if !tile.id.is_empty() && !tiles.iter().any(|t| t.id == tile.id) {
                    tiles.push(tile);
                }
            };
            if let Some(users) = detail
                .as_ref()
                .and_then(|v| v.get("users"))
                .and_then(Value::as_array)
            {
                for user in users {
                    let u = Some(user);
                    let id = first_text([s(u, "id"), s(u, "userId")]);
                    let friend = session.roster.friends.get(&id);
                    // A friend elsewhere is not here.
                    if let Some(f) = friend {
                        let at = f.presence.location_tag_ref(true, true);
                        if matches!(f.presence.kind, Kind::Offline | Kind::PendingOffline)
                            || (!at.is_empty() && !same_instance(at, &location))
                        {
                            continue;
                        }
                    }
                    let name = [s(u, "displayName"), s(u, "display_name")]
                        .into_iter()
                        .find(|v| !v.is_empty())
                        .unwrap_or(&id)
                        .to_string();
                    push(
                        Tile {
                            icon: friend
                                .map(|f| f.icon_url.clone())
                                .unwrap_or_else(|| person_icon(user).into()),
                            friend: friend.is_some() || id == me,
                            name: friend.map(|f| f.display_name.clone()).unwrap_or(name),
                            id,
                        },
                        &mut tiles,
                    );
                }
            }
            for (at, tile) in friend_at.iter() {
                if same_instance(at, &location) {
                    push(tile.clone(), &mut tiles);
                }
            }
            // `snapshotPlayers`: the game's own player list for the live
            // instance, less the friends who are offline or elsewhere.
            let live = d
                .live
                .as_ref()
                .filter(|l| same_instance(&l.location, &location));
            for (user_id, name) in live.iter().flat_map(|l| l.players.iter()) {
                // `resolveObservedPlayerUserId`: a friend by name when the
                // log has no id.
                let friend = session.roster.friends.get(user_id).or_else(|| {
                    (user_id.is_empty() && !name.is_empty())
                        .then(|| {
                            session
                                .roster
                                .friends
                                .values()
                                .find(|f| f.display_name == *name)
                        })
                        .flatten()
                });
                let id = friend
                    .map(|f| f.id.clone())
                    .unwrap_or_else(|| user_id.clone());
                if let Some(f) = friend {
                    if matches!(f.presence.kind, Kind::Offline | Kind::PendingOffline) {
                        continue;
                    }
                }
                push(
                    Tile {
                        icon: friend.map(|f| f.icon_url.clone()).unwrap_or_default(),
                        friend: friend.is_some() || id == me,
                        name: friend
                            .map(|f| f.display_name.clone())
                            .unwrap_or_else(|| name.clone()),
                        id,
                    },
                    &mut tiles,
                );
            }
            let friends = tiles
                .iter()
                .filter(|t| session.roster.friends.contains_key(&t.id))
                .count();
            let det = detail.as_deref();
            let known = |keys: &[&str]| {
                keys.iter()
                    .filter_map(|k| det.and_then(|v| v.get(*k)))
                    .find_map(|v| match v {
                        Value::Number(n) => n.as_f64(),
                        Value::String(t) => t.trim().parse().ok(),
                        _ => None,
                    })
            };
            let players = known(&["n_users", "userCount", "occupants"])
                .or_else(|| {
                    det.and_then(|v| v.get("users"))
                        .and_then(Value::as_array)
                        .map(|a| a.len() as f64)
                })
                .or(live.and_then(|l| l.player_count))
                .or((count > 0.).then_some(count))
                .or((!tiles.is_empty()).then_some(tiles.len() as f64));
            let capacity = known(&["capacity"])
                .or_else(|| {
                    det.and_then(|v| v.get("world"))
                        .and_then(|w| w.get("capacity"))
                        .and_then(Value::as_f64)
                })
                .or((world_capacity > 0.).then_some(world_capacity));
            let closed = !s(det, "closedAt").is_empty();
            let place = Place::parse(&location);
            let blocked = (!age_verified && place.age_gate)
                || (world_capacity > 0. && count >= world_capacity);
            (
                index,
                blocked,
                Row {
                    current: same_instance(&location, &current_game),
                    location,
                    place,
                    listed: count,
                    detail,
                    tiles,
                    friends,
                    closed,
                    players,
                    capacity,
                },
            )
        })
        .collect();

    rows.sort_by(|(ia, blocked_a, a), (ib, blocked_b, b)| {
        b.current
            .cmp(&a.current)
            .then(b.friends.cmp(&a.friends))
            .then(blocked_a.cmp(blocked_b))
            .then(b.listed.total_cmp(&a.listed))
            .then(ia.cmp(ib))
    });
    rows.into_iter().map(|(_, _, r)| r).collect()
}

/// `filterWorldInstanceRows`.
fn filtered<'a>(rows: &'a [Row], d: &WorldDialog, me: &str) -> Vec<&'a Row> {
    let f = &d.filter;
    let world_capacity = num(d.world.as_ref(), "capacity");
    rows.iter()
        .filter(|row| {
            if !f.category_id.is_empty() && row.category() != f.category_id {
                return false;
            }
            if !f.languages.is_empty() {
                let have = row.languages();
                if !f.languages.iter().any(|l| have.contains(l)) {
                    return false;
                }
            }
            let vibes = row.vibes();
            if !f.vibe_ids.iter().all(|v| vibes.contains(v)) {
                return false;
            }
            if f.with_friends && !row.tiles.iter().any(|t| t.friend && t.id != me) {
                return false;
            }
            if f.hide_unavailable {
                let full = match (row.players, row.capacity.or(Some(world_capacity))) {
                    (Some(p), Some(c)) => c > 0. && p >= c,
                    _ => false,
                };
                if row.closed || full {
                    return false;
                }
            }
            true
        })
        .collect()
}

/// `byFrequency`.
fn by_frequency(values: Vec<String>) -> Vec<String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for v in values {
        match counts.iter_mut().find(|(k, _)| *k == v) {
            Some((_, n)) => *n += 1,
            None => counts.push((v, 1)),
        }
    }
    counts.sort_by_key(|c| std::cmp::Reverse(c.1));
    counts.into_iter().map(|(k, _)| k).collect()
}

fn toggle_value(list: &[String], value: &str, on: bool) -> Vec<String> {
    let mut out: Vec<String> = list.iter().filter(|v| *v != value).cloned().collect();
    if on {
        out.push(value.to_string());
    }
    out
}

/// `WorldInstanceRowTitle`'s location: the region, the access type and
/// instance name, then the group name.
fn row_title(row: &Row, d: &WorldDialog, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let place = &row.place;
    let me = d.current_user_id(cx);
    let access = access_label(&place.access_type_name, cx);
    let mut label = if access.is_empty() {
        place.access_type_name.clone()
    } else {
        access
    };
    if !place.instance_name.is_empty() {
        label = format!("{label} #{}", place.instance_name);
    }
    let group = if place.group_id.is_empty() {
        String::new()
    } else {
        let names = d.session.read(cx).names.clone();
        match names.group_lookup(&place.group_id, &d.session, cx) {
            Lookup::Known(name) => name,
            Lookup::Pending => String::new(),
            Lookup::Missing => place.group_id.clone(),
        }
    };
    let display_name = s(row.detail.as_deref(), "displayName").to_string();
    let vibe_name = |id: &str| {
        d.create_options
            .as_ref()
            .and_then(|o| o.vibes.iter().find(|(k, _)| k == id))
            .map(|(_, n)| n.clone())
            .unwrap_or_else(|| id.to_string())
    };
    let mut tags: Vec<String> = Vec::new();
    let category = row.category();
    if !category.is_empty() {
        tags.push(
            d.create_options
                .as_ref()
                .and_then(|o| o.categories.iter().find(|(k, _)| *k == category))
                .map(|(_, n)| n.clone())
                .unwrap_or(category),
        );
    }
    tags.extend(row.vibes().iter().map(|v| vibe_name(v)));
    let muted = p.get("muted-foreground");
    div()
        .flex()
        .min_w_0()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .children(region_code_badge(
            SharedString::from(format!("world-dialog-region-{}", row.location)),
            &resolve_region(place),
            cx,
        ))
        .when(!me.is_empty() && me == place.user_id, |el| {
            el.child(icon("unlock", 16., p.get("foreground")).flex_none())
        })
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(label),
        )
        .when(!group.is_empty(), |el| {
            el.child(div().min_w_0().truncate().child(format!("({group})")))
        })
        .when(place.strict, |el| {
            el.child(icon("lock", 16., muted).flex_none())
        })
        .when(!display_name.is_empty(), |el| {
            el.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(muted)
                    .child(display_name),
            )
        })
        .children(
            tags.into_iter()
                .map(|tag| Badge::new(tag).variant(BadgeVariant::Outline)),
        )
        .when(row.current, |el| {
            el.child(Badge::new(t("side_panel.you_are_here", cx)).variant(BadgeVariant::Secondary))
        })
        .into_any_element()
}

/// The instance creator's seed record (`creatorUser`): the current
/// instance's owner, the instance record's user fields, then the fetched
/// profile.
fn creator_seed(id: &str, row: &Row, d: &WorldDialog) -> Option<Value> {
    let owner = d
        .owner
        .as_ref()
        .filter(|o| !o.is_group && o.id == id && same_instance(&o.location, &row.location))
        .map(|o| o.profile.clone());
    let from_detail = row.detail.as_ref().and_then(|detail| {
        ["ownerUser", "owner", "creatorUser", "user"]
            .iter()
            .filter_map(|k| detail.get(*k))
            .find(|v| v.is_object())
            .cloned()
    });
    owner
        .into_iter()
        .chain(from_detail)
        .chain(d.creator_profiles.get(id).cloned())
        .find(|v| !s(Some(v), "displayName").is_empty())
}

/// `firstDisplayName` / `userImage` for the creator tile.
fn creator_tile(id: &str, row: &Row, d: &WorldDialog, session: &Session) -> Tile {
    if let Some(f) = session.roster.friends.get(id) {
        return Tile {
            id: id.to_string(),
            name: f.display_name.clone(),
            icon: f.icon_url.clone(),
            friend: true,
        };
    }
    let seed = creator_seed(id, row, d);
    let name = s(seed.as_ref(), "displayName");
    Tile {
        id: id.to_string(),
        name: if name.is_empty() { id } else { name }.to_string(),
        icon: seed
            .as_ref()
            .map(person_icon)
            .unwrap_or_default()
            .to_string(),
        friend: false,
    }
}

/// The row creators that still need `creatorProfileQuery` (no friend
/// record and no seed with a name).
fn creators_to_fetch(rows: &[Row], d: &WorldDialog, session: &Session) -> Vec<String> {
    rows.iter()
        .filter(|row| !row.tiles.is_empty())
        .filter_map(|row| {
            let id = row.place.user_id.clone();
            (!id.is_empty()
                && !row.tiles.iter().any(|t| t.id == id)
                && !session.roster.friends.contains_key(&id)
                && creator_seed(&id, row, d).is_none())
            .then_some(id)
        })
        .collect()
}

/// `InstanceUserTiles`.
fn user_tiles(row: &Row, index: usize, d: &WorldDialog, cx: &App) -> Option<AnyElement> {
    if row.tiles.is_empty() {
        return None;
    }
    let session = d.session.read(cx);
    let p = theme(cx).palette().clone();
    let endpoint = session.endpoint.clone();
    let creator = (!row.place.user_id.is_empty()).then(|| row.place.user_id.clone());
    let mut tiles = row.tiles.clone();
    // The creator first (`showCreator`): shown whenever anyone in the row
    // is, with the known record, the instance's seed or the fetched profile.
    if let Some(c) = creator.as_ref() {
        let tile = match tiles.iter().position(|t| &t.id == c) {
            Some(pos) => tiles.remove(pos),
            None => creator_tile(c, row, d, session),
        };
        tiles.insert(0, tile);
    }
    let items = tiles.into_iter().enumerate().map(|(i, tile)| {
        let friend = session.roster.friends.get(&tile.id);
        let mut item = UserListItem::new(
            SharedString::from(format!("world-dialog-user-{index}-{i}")),
            tile.name.clone(),
        )
        .size(AvatarSize::Sm)
        .user_id(tile.id.clone());
        if !tile.icon.is_empty() {
            item = item.image(image_url(&tile.icon, 64, &endpoint));
        }
        if let Some(f) = friend {
            item = item
                .dot(status_dot(&f.presence, &f.status, &p))
                .name_color(trust_color(f.trust, &session.preferences));
        }
        if creator.as_deref() == Some(tile.id.as_str()) {
            item = item.subline(
                div()
                    .truncate()
                    .text_size(px(13.))
                    .text_color(p.get("muted-foreground"))
                    .child(t("dialog.world.instances.instance_creator", cx)),
            );
        }
        let (id, name) = (tile.id.clone(), tile.name.clone());
        div().w(px(200.)).min_w_0().child(
            item.on_open(move |_, window, cx| open_user((id.clone(), name.clone()), window, cx)),
        )
    });
    Some(
        div()
            .flex()
            .flex_wrap()
            .gap_x(px(8.))
            .gap_y(px(2.))
            .pl(px(26.))
            .children(items)
            .into_any_element(),
    )
}

/// `WorldInstanceRow`.
fn instance_row(
    row: &Row,
    index: usize,
    d: &WorldDialog,
    this: &Entity<WorldDialog>,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let world_name = s(d.world.as_ref(), "name").to_string();
    let title = row_title(row, d, cx);
    // `WorldInstanceLanguage`: the first badge's language and "+N", with
    // every badge's tooltip.
    let language_rows = language_rows(row.detail.as_deref(), &|k| language_name(k, cx));
    let badges = language_badges(
        &language_rows,
        &|languages| {
            t_with(
                "dialog.world.instances.languages_declared",
                &[("languages", languages.to_string())],
                cx,
            )
            .to_string()
        },
        &|languages| {
            t_with(
                "dialog.world.instances.languages_current",
                &[("languages", languages.to_string())],
                cx,
            )
            .to_string()
        },
    );
    let languages = badges.first().map(|first| {
        let more = badges.len() - 1;
        let label = language_name(&first.code, cx);
        let label = if more > 0 {
            format!("{label} +{more}")
        } else {
            label
        };
        let tooltip = badges
            .iter()
            .map(|b| b.tooltip.clone())
            .collect::<Vec<_>>()
            .join(" \u{b7} ");
        (label, tooltip)
    });
    let target = InstanceTarget {
        location: row.location.clone(),
        short_name: row.place.short_name.clone(),
        world_name,
        ..InstanceTarget::default()
    };
    let mut bar = InstanceActionBar::new(
        // By location: a re-sort must not move a running action's spinner.
        SharedString::from(format!("world-dialog-instance-bar-{}", row.location)),
        target,
    )
    .instance(row.detail.as_deref().map(|r| {
        let wrapped = [("ref".to_string(), r.clone())];
        Value::Object(wrapped.into_iter().collect())
    }))
    .friend_count(row.friends)
    .counts(row.players, row.capacity)
    .info_at_start()
    .order(SummaryOrder::MarkersFirst)
    .variant(ActionVariant::Compact)
    .refresh_tooltip(t("common.actions.refresh", cx));
    if !d.previous.is_empty() {
        let this = this.clone();
        bar = bar
            .history(move |_, cx| this.update(cx, |d, cx| d.set_tab("visit-history", cx)))
            .history_tooltip("Visit history");
    }
    let mut el = div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .px(px(12.))
        .py(px(8.))
        .text_size(px(14.))
        .border_b_1()
        .border_color(p.alpha("border", 40.))
        .hover(|s| s.bg(p.alpha("muted", 25.)))
        .child(
            div()
                .flex()
                .flex_wrap()
                .min_w_0()
                .items_start()
                .justify_between()
                .gap(px(8.))
                .child(div().flex_1().min_w_0().child(title))
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(12.))
                        .when_some(languages, |el, (label, tooltip)| {
                            el.child(hint_tooltip(
                                SharedString::from(format!("world-dialog-language-{index}")),
                                div()
                                    .flex_none()
                                    .whitespace_nowrap()
                                    .text_size(px(12.))
                                    .text_color(p.get("muted-foreground"))
                                    .child(label),
                                tooltip,
                            ))
                        })
                        .child(bar),
                ),
        );
    if let Some(tiles) = user_tiles(row, index, d, cx) {
        el = el.child(tiles);
    }
    if row.closed {
        el = el.opacity(0.6);
    }
    el.into_any_element()
}

/// `WorldDialogInstancesPanel`.
pub(super) fn instances_tab(
    d: &WorldDialog,
    this: &Entity<WorldDialog>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let me = d.current_user_id(cx);
    let all = build_rows(d, cx);

    // `useWorldDialogInstanceData`: the instance records of the rows.
    let wanted: Vec<String> = all
        .iter()
        .filter(|r| {
            let place = &r.place;
            place.is_real_instance && !place.world_id.is_empty() && !place.instance_id.is_empty()
        })
        .filter(|r| !d.requested.contains(&r.location))
        .map(|r| r.location.clone())
        .collect();
    if !wanted.is_empty() {
        let this = this.clone();
        cx.defer(move |cx| this.update(cx, |d, cx| d.ensure_details(wanted, cx)));
    }
    let creators = creators_to_fetch(&all, d, d.session.read(cx));
    if !creators.is_empty() {
        let this = this.clone();
        cx.defer(move |cx| this.update(cx, |d, cx| d.ensure_creators(creators, cx)));
    }

    // The filter options.
    let categories = by_frequency(
        all.iter()
            .map(Row::category)
            .filter(|c| !c.is_empty())
            .collect(),
    );
    let vibes = by_frequency(all.iter().flat_map(Row::vibes).collect());
    let languages = by_frequency(all.iter().flat_map(Row::languages).collect());
    let f = d.filter.clone();
    let active = [
        !f.category_id.is_empty(),
        !f.languages.is_empty(),
        !f.vibe_ids.is_empty(),
    ]
    .into_iter()
    .filter(|a| *a)
    .count();
    let has_menu =
        active > 0 || !categories.is_empty() || !vibes.is_empty() || !languages.is_empty();
    let visible = filtered(&all, d, &me);

    let patch = |this: &Entity<WorldDialog>, f: Box<dyn Fn(&mut super::Filter)>| {
        let this = this.clone();
        move |_: &mut Window, cx: &mut App| {
            this.update(cx, |d, cx| {
                f(&mut d.filter);
                cx.notify();
            })
        }
    };

    let mut menu_entries: Vec<MenuEntry> = Vec::new();
    let option_name = |list: &[(String, String)], id: &str| {
        list.iter()
            .find(|(k, _)| k == id)
            .map(|(_, n)| n.clone())
            .unwrap_or_else(|| id.to_string())
    };
    let created = d.create_options.clone().unwrap_or_default();
    if !categories.is_empty() {
        menu_entries.push(MenuEntry::Label(t("dialog.new_instance.category", cx)));
        let none = patch(this, Box::new(|f| f.category_id.clear()));
        menu_entries.push(
            MenuItem::new(t("dialog.world.instances.filter_category_all", cx))
                .checked(f.category_id.is_empty())
                .keep_open()
                .on_select(none)
                .into(),
        );
        for id in &categories {
            let id = id.clone();
            let name = option_name(&created.categories, &id);
            let set = id.clone();
            let on = patch(this, Box::new(move |f| f.category_id = set.clone()));
            menu_entries.push(
                MenuItem::new(name)
                    .checked(f.category_id == id)
                    .keep_open()
                    .on_select(on)
                    .into(),
            );
        }
    }
    if !vibes.is_empty() {
        if !menu_entries.is_empty() {
            menu_entries.push(MenuEntry::Separator);
        }
        menu_entries.push(MenuEntry::Label(t("dialog.new_instance.vibes", cx)));
        for id in &vibes {
            let checked = f.vibe_ids.contains(id);
            let id = id.clone();
            let name = option_name(&created.vibes, &id);
            let on = patch(
                this,
                Box::new(move |f| f.vibe_ids = toggle_value(&f.vibe_ids, &id, !checked)),
            );
            menu_entries.push(
                MenuItem::new(name)
                    .checked(checked)
                    .keep_open()
                    .on_select(on)
                    .into(),
            );
        }
    }
    if !languages.is_empty() {
        if !menu_entries.is_empty() {
            menu_entries.push(MenuEntry::Separator);
        }
        menu_entries.push(MenuEntry::Label(t("dialog.user.label.languages", cx)));
        for key in &languages {
            let checked = f.languages.contains(key);
            let name = language_name(key, cx);
            let key = key.clone();
            let on = patch(
                this,
                Box::new(move |f| f.languages = toggle_value(&f.languages, &key, !checked)),
            );
            menu_entries.push(
                MenuItem::new(name)
                    .checked(checked)
                    .keep_open()
                    .on_select(on)
                    .into(),
            );
        }
    }
    if active > 0 {
        menu_entries.push(MenuEntry::Separator);
        let clear = patch(
            this,
            Box::new(|f| {
                f.category_id.clear();
                f.languages.clear();
                f.vibe_ids.clear();
            }),
        );
        menu_entries.push(
            MenuItem::new(t("dialog.world.instances.filter_clear", cx))
                .on_select(clear)
                .into(),
        );
    }

    let with_friends = {
        let this = this.clone();
        toolbar_toggle(
            "world-dialog-filter-friends",
            "users",
            t("dialog.world.instances.filter_with_friends", cx),
            f.with_friends,
            move |on, _, cx| {
                this.update(cx, |d, cx| {
                    d.filter.with_friends = on;
                    cx.notify();
                })
            },
        )
    };
    let hide_unavailable = {
        let this = this.clone();
        toolbar_toggle(
            "world-dialog-filter-unavailable",
            "eye-off",
            t("dialog.world.instances.filter_hide_unavailable", cx),
            f.hide_unavailable,
            move |on, _, cx| {
                this.update(cx, |d, cx| {
                    d.filter.hide_unavailable = on;
                    cx.notify();
                })
            },
        )
    };
    let refresh = {
        let this = this.clone();
        toolbar_refresh_button(
            "world-dialog-instances-refresh",
            d.action_status == "refresh",
            false,
            move |_, cx| actions::refresh(&this, cx),
            cx,
        )
    };
    let toolbar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .mr_auto()
                .child(with_friends)
                .child(hide_unavailable),
        )
        .when(has_menu, |el| {
            el.child(toolbar_filter_menu("world-dialog-filter", active, cx).entries(menu_entries))
        })
        .child(refresh)
        .child(super::sidebar_pin::button(d, this, cx));

    let is_instance_location = d.target.contains(':');
    let body = if !visible.is_empty() {
        let rows: Vec<AnyElement> = visible
            .iter()
            .enumerate()
            .map(|(i, row)| instance_row(row, i, d, this, cx))
            .collect();
        div()
            .flex()
            .flex_none()
            .flex_col()
            .overflow_hidden()
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.alpha("card", 40.))
            .children(rows)
            .into_any_element()
    } else if !all.is_empty() {
        div()
            .py(px(24.))
            .flex()
            .justify_center()
            .text_size(px(14.))
            .text_color(p.get("muted-foreground"))
            .child(t("dialog.world.instances.filter_no_match", cx))
            .into_any_element()
    } else if !is_instance_location {
        // `WorldInstancesEmptyState`.
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .min_h(px(128.))
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("dialog.world.empty.no_active_instances", cx)),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(p.get("muted-foreground"))
                    .child(t(
                        "dialog.world.empty.no_public_or_group_instances_are_currently_listed",
                        cx,
                    )),
            )
            .into_any_element()
    } else {
        div().into_any_element()
    };
    vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content(
        "world-dialog-instances",
        window,
        cx,
    )
    .gap(px(12.))
    .child(toolbar)
    .child(body)
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instances_match_by_world_and_instance() {
        // `instanceId` is the whole tag after the world, so a different
        // access suffix is a different instance (`isSameInstanceLocation`).
        assert!(!same_instance("wrld_a:1~hidden(usr_x)", "wrld_a:1"));
        assert!(same_instance(
            " wrld_a:1~hidden(usr_x)",
            "wrld_a:1~hidden(usr_x)"
        ));
        assert!(!same_instance("wrld_a:1", "wrld_a:2"));
        assert!(!same_instance("", "wrld_a:1"));
        assert!(same_instance("wrld_a:1", "wrld_a:1"));
        assert!(same_instance("wrld_a:1&shortName=abc", "wrld_a:1"));
        assert!(!same_instance("wrld_a", "wrld_a&shortName=abc"));
        assert!(!same_instance("local:1", "local:1&shortName=abc"));
    }
}
