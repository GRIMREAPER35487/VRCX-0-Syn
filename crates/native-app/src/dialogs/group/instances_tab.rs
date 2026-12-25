//! The group dialog's `instances` tab: `GroupDialogInstancesTab` (the hide
//! full toggle, the count, refresh) over `GroupInstanceRows` (one row per
//! active group instance: the `InstanceLocationSummary` with its region,
//! unlock, creator and the visited badge, the `InstanceActionBar` and the
//! `InstanceUserTiles`). The data half is [`super::instances`]. Joining,
//! launching and self-inviting are the action bar's own buttons, behind
//! their clicks.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, ClickEvent, Entity, FontWeight, SharedString, Window,
};
use serde_json::{json, Value};
use vrcx_0_native_kit::components::{icon, title_tip};
use vrcx_0_native_kit::dates::{format_date_filter, DateFilter};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;
use vrcx_0_native_kit::i18n::{t, t_count, t_with};
use vrcx_0_native_kit::layout::Empty;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::page::{
    at_least, toolbar_actions, toolbar_refresh_button, toolbar_status, toolbar_toggle, SM,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::instances::{
    merge_group_instances, normalize_group_instance, raw_active_instances, row_capacity,
    row_location, row_owner_id, row_owner_name, row_player_count, row_title, row_users, tab_rows,
    PresentUser,
};
use super::{actions, cached, GroupDialog};
use crate::entity::actions::{open_user, open_world, WorldTarget};
use crate::entity::instance::{ActionVariant, InstanceActionBar, InstanceTarget, SummaryOrder};
use crate::entity::location::{access_label, region_code_badge, resolve_region};
use crate::entity::text::date_prefs;
use crate::entity::user::{
    image_url, person_icon, status_dot, trust_color, AvatarSize, UserListItem,
};
use crate::names::Lookup;
use crate::roster::{Place, Presence};
use crate::session::{instance_location_key, Session};

/// `VISITED_BADGE_TTL_MS`.
const VISITED_TTL_MS: f64 = 3. * 3_600_000.;

/// This tab's state, kept on the dialog (`GroupDialog::instances`).
#[derive(Default)]
pub(super) struct InstancesState {
    /// `hideFull`.
    hide_full: bool,
    /// The rows, by session change and `hide_full`.
    shown: Option<((u64, bool), Rc<Shown>)>,
    /// The open instances, by session change.
    count: Cell<Option<(u64, usize)>>,
}

/// The tab's rows: reading them walks the group instances and every friend.
struct Shown {
    total: usize,
    rows: Vec<Value>,
}

impl GroupDialog {
    /// `useGroupDialogActiveInstances`' `activeInstances`: the open
    /// instances of this group with the roster's users in them.
    pub(super) fn active_instances(&self, cx: &App) -> Vec<Value> {
        let s = self.session.read(cx);
        let raw = raw_active_instances(&s.group_instances, &self.group_id);
        let mut present: Vec<PresentUser> = s
            .roster
            .friends
            .values()
            .filter_map(|friend| {
                let tag = friend.presence.live_instance_tag(true);
                // The merge drops anyone in another group's instance.
                tag.contains(&self.group_id).then(|| PresentUser {
                    user: json!({
                        "id": friend.id,
                        "displayName": friend.display_name,
                        "status": friend.status,
                        "statusDescription": friend.status_description,
                        "iconUrl": friend.icon_url,
                    }),
                    tag,
                    is_friend: true,
                })
            })
            .collect();
        let me = &s.current_user;
        if let Some(view) = me.get("$presence").filter(|p| p.is_object()) {
            let tag = Presence::from_view(view).live_instance_tag(true);
            if !tag.is_empty() {
                present.push(PresentUser {
                    user: me.clone(),
                    tag,
                    is_friend: false,
                });
            }
        }
        merge_group_instances(&raw, &self.group_id, &present, &s.current_location)
    }

    /// `activeInstances.length`: the merge only ever adds users to the
    /// projected rows, so the distinct locations give the count.
    pub(super) fn active_instance_count(&self, cx: &App) -> usize {
        if let Some((epoch, count)) = self.instances.count.get() {
            if epoch == self.session_epoch {
                return count;
            }
        }
        let s = self.session.read(cx);
        let raw = raw_active_instances(&s.group_instances, &self.group_id);
        let count = merge_group_instances(&raw, &self.group_id, &[], "").len();
        self.instances.count.set(Some((self.session_epoch, count)));
        count
    }
}

/// `InstanceVisitedBadge`.
fn visited_badge(
    location: &str,
    id: SharedString,
    session: &Entity<Session>,
    cx: &App,
) -> Option<AnyElement> {
    let key = instance_location_key(location)?;
    let s = session.read(cx);
    if instance_location_key(&s.current_location).as_deref() == Some(key.as_str()) {
        return None;
    }
    let at = s.last_joined_at.get(&key).copied().filter(|a| *a > 0.)?;
    let elapsed = (crate::session::now_ms() - at).max(0.);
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

/// One user under an instance (`InstanceUserTiles`' `pushUser`).
struct Tile {
    id: String,
    name: String,
    icon: String,
    status: String,
    status_description: String,
}

fn first(values: &[Option<&Value>]) -> String {
    values
        .iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("")
        .to_string()
}

/// `createInstanceUserRow` for the fields a tile reads.
fn tile_of(user: &Value) -> Option<Tile> {
    let (id, name, icon, status, description) = match user {
        Value::String(id) => (
            id.trim().to_string(),
            id.trim().to_string(),
            String::new(),
            String::new(),
            String::new(),
        ),
        Value::Object(_) => {
            let id = first(&[
                user.get("id"),
                user.get("userId"),
                user.get("user_id"),
                user.get("targetUserId"),
                user.get("target_user_id"),
                user.pointer("/user/id"),
            ]);
            let name = first(&[
                user.get("displayName"),
                user.get("display_name"),
                user.get("username"),
                user.get("name"),
                user.pointer("/user/displayName"),
            ]);
            let icon = person_icon(user).to_string();
            (
                id.clone(),
                if name.is_empty() { id } else { name },
                icon,
                first(&[user.get("status")]),
                first(&[user.get("statusDescription")]),
            )
        }
        _ => return None,
    };
    (!id.is_empty() || !name.is_empty()).then_some(Tile {
        id,
        name,
        icon,
        status,
        status_description: description,
    })
}

/// `userStatusLabel`.
fn status_label(status: &str, cx: &App) -> String {
    let key = match status {
        "active" => "dialog.user.status.online",
        "join me" => "dialog.user.status.join_me",
        "ask me" => "dialog.user.status.ask_me",
        "busy" => "dialog.user.status.busy",
        "offline" => "dialog.user.status.offline",
        _ => return String::new(),
    };
    t(key, cx).to_string()
}

/// `InstanceUserTiles` for a normalized group instance.
fn user_tiles(instance: &Value, index: usize, d: &GroupDialog, cx: &App) -> Option<AnyElement> {
    let session = d.session.read(cx);
    let p = theme(cx).palette().clone();
    let endpoint = session.endpoint.clone();
    let me = session.user_id.to_string();
    let creator_id = first(&[instance.get("creatorUserId")]);
    let mut tiles: Vec<Tile> = Vec::new();
    if !creator_id.is_empty() && !creator_id.starts_with("grp_") {
        let creator = instance.get("creatorUser");
        let friend = session.roster.friends.get(&creator_id);
        let name = friend
            .map(|f| f.display_name.clone())
            .filter(|n| !n.is_empty())
            .or_else(|| {
                Some(first(&[creator.and_then(|c| c.get("displayName"))])).filter(|n| !n.is_empty())
            })
            .unwrap_or_else(|| creator_id.clone());
        tiles.push(Tile {
            id: creator_id.clone(),
            name,
            icon: friend.map(|f| f.icon_url.clone()).unwrap_or_default(),
            status: String::new(),
            status_description: String::new(),
        });
    }
    let users = instance
        .get("users")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    for user in users {
        let Some(tile) = tile_of(user) else {
            continue;
        };
        match tiles
            .iter_mut()
            .find(|t| !t.id.is_empty() && t.id == tile.id)
        {
            Some(existing) => {
                if existing.icon.is_empty() {
                    existing.icon = tile.icon;
                }
                existing.status = tile.status;
                existing.status_description = tile.status_description;
            }
            None => tiles.push(tile),
        }
    }
    if tiles.is_empty() {
        return None;
    }
    let items = tiles.into_iter().enumerate().map(|(i, tile)| {
        let friend = session.roster.friends.get(&tile.id);
        let creator = !creator_id.is_empty() && tile.id == creator_id;
        let icon = friend
            .map(|f| f.icon_url.clone())
            .filter(|u| !u.is_empty())
            .unwrap_or(tile.icon);
        let mut item = UserListItem::new(
            SharedString::from(format!("group-dialog-instance-user-{index}-{i}")),
            tile.name.clone(),
        )
        .size(AvatarSize::Sm)
        .user_id(tile.id.clone());
        if !icon.is_empty() {
            item = item.image(image_url(&icon, 64, &endpoint));
        }
        if let Some(f) = friend {
            item = item
                .dot(status_dot(&f.presence, &f.status, &p))
                .name_color(trust_color(f.trust, &session.preferences));
        } else if tile.id == me {
            if let Some(view) = session
                .current_user
                .get("$presence")
                .filter(|v| v.is_object())
            {
                let presence = Presence::from_view(view);
                let status = first(&[session.current_user.get("status")]);
                item = item.dot(status_dot(&presence, &status, &p));
            }
        }
        if creator {
            item = item
                .prefix(hint_tooltip(
                    SharedString::from(format!("group-dialog-instance-crown-{index}-{i}")),
                    icon_el("crown", 14., p.get("muted-foreground")),
                    t("dialog.world.instances.instance_creator", cx),
                ))
                .subline(
                    div()
                        .truncate()
                        .child(t("dialog.world.instances.instance_creator", cx)),
                );
        } else {
            let status = friend
                .map(|f| f.status.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| tile.status.clone());
            let description = friend
                .map(|f| f.status_description.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| tile.status_description.clone());
            let subline = if description.trim().is_empty() {
                status_label(crate::roster::status_of(&status), cx)
            } else {
                description
            };
            if !subline.is_empty() {
                item = item.subline(div().truncate().child(subline));
            }
        }
        let (id, name) = (tile.id.clone(), tile.name.clone());
        div()
            .w(px(176.))
            .min_w_0()
            .child(item.on_open(move |_, window, cx| {
                if !id.is_empty() {
                    open_user((id.clone(), name.clone()), window, cx)
                }
            }))
    });
    Some(
        div()
            .mt(px(8.))
            .flex()
            .flex_wrap()
            .items_start()
            .children(items)
            .into_any_element(),
    )
}

fn icon_el(name: &str, size: f32, color: gpui::Hsla) -> gpui::Div {
    div().flex().flex_none().child(icon(name, size, color))
}

/// `GroupInstanceRows`' row.
fn instance_row(
    row: &Value,
    index: usize,
    d: &GroupDialog,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let location = row_location(row);
    let place = Place::parse(&location);
    let users = row_users(row);
    let normalized = normalize_group_instance(row, &location, &users);
    let player_count = row_player_count(row);
    let capacity = row_capacity(row);
    let launch_token = {
        let own = first(&[normalized.get("launchToken")]);
        if own.is_empty() {
            place.short_name.clone()
        } else {
            own
        }
    };
    let mut world_name = first(&[normalized.get("worldName")]);
    if world_name.is_empty() {
        world_name = row_title(row);
    }
    let owner_id = row_owner_id(row);
    let owner_name = if owner_id.starts_with("usr_") {
        let name = row_owner_name(row);
        if name.is_empty() {
            owner_id
        } else {
            name
        }
    } else {
        String::new()
    };
    let me = d.current_user_id(cx);
    let unlocked = (!launch_token.is_empty() && launch_token == place.short_name)
        || (!me.is_empty() && me == place.user_id);

    // The world's name (`useLocationMetadata`).
    let (shown_world, pending) = if !world_name.is_empty() {
        (world_name, false)
    } else if place.world_id.is_empty() {
        (String::new(), false)
    } else {
        let names = d.session.read(cx).names.clone();
        match names.world_lookup(&place.world_id, &d.session, cx) {
            Lookup::Known(name) if !name.is_empty() => (name, false),
            Lookup::Pending => (place.world_id.clone(), true),
            _ => (place.world_id.clone(), false),
        }
    };
    let access = access_label(&place.access_type_name, cx);
    let access = if access.is_empty() {
        place.access_type_name.clone()
    } else {
        access
    };
    let mut label = [shown_world.clone(), access]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} ");
    if label.is_empty() {
        label = "\u{2014}".into();
    }
    if !place.instance_name.is_empty() {
        label = format!("{label} #{}", place.instance_name);
    }
    let open = {
        let (target, title) = (location.clone(), shown_world.clone());
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            open_world(
                WorldTarget {
                    target: target.clone(),
                    title: if pending {
                        String::new()
                    } else {
                        title.clone()
                    },
                    ..WorldTarget::default()
                },
                window,
                cx,
            )
        }
    };
    let key = SharedString::from(format!("group-dialog-instance-{index}"));
    let region = region_code_badge(
        SharedString::from(format!("{key}-region")),
        &resolve_region(&place),
        cx,
    );
    let title_el = div()
        .id(SharedString::from(format!("{key}-world")))
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .cursor_pointer()
        .hover(|s| s.text_color(p.get("foreground")))
        .on_click(open)
        .when(unlocked, |el| {
            el.child(icon_el("unlock", 16., p.get("foreground")))
        })
        .child(
            div()
                .min_w_0()
                .truncate()
                .when(pending, |el| el.opacity(0.6))
                .child(label),
        );
    let visited = visited_badge(
        &location,
        SharedString::from(format!("{key}-visited")),
        &d.session,
        cx,
    );
    let left = div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .overflow_hidden()
        .pr(px(4.))
        .child(
            div()
                .flex()
                .min_w_0()
                .items_center()
                .text_size(px(text::SM))
                .children(region)
                .child(title_el)
                .when(place.strict, |el| {
                    el.child(div().ml(px(6.)).child(icon("lock", 16., muted)))
                })
                .when(!owner_name.is_empty(), |el| {
                    // The tooltip's wrapper does not shrink: a box that may
                    // holds it.
                    el.child(
                        div().min_w_0().overflow_hidden().child(hint_tooltip(
                            SharedString::from(format!("{key}-owner-tip")),
                            div()
                                .ml(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .max_w(px(192.))
                                .min_w_0()
                                .text_size(px(text::XS))
                                .text_color(muted)
                                .child(icon("crown", 14., muted))
                                .child(div().min_w_0().truncate().child(owner_name.clone())),
                            t("dialog.world.instances.instance_creator", cx),
                        )),
                    )
                }),
        )
        .children(visited.map(|v| div().flex_none().child(v)));

    let friend_count = normalized
        .get("friendCount")
        .and_then(Value::as_f64)
        .filter(|n| *n > 0.)
        .unwrap_or(0.) as usize;
    let bar = InstanceActionBar::new(
        SharedString::from(format!("{key}-bar")),
        InstanceTarget {
            location,
            short_name: launch_token,
            world_name: shown_world,
            ..InstanceTarget::default()
        },
    )
    .instance(Some(normalized.clone()))
    .friend_count(friend_count)
    .counts(player_count, capacity)
    .info_at_start()
    .count_left()
    .order(SummaryOrder::MarkersFirst)
    .variant(ActionVariant::Compact);

    let wide = at_least(SM, window);
    let mut el = div()
        .flex()
        .flex_col()
        .px(px(12.))
        .py(px(8.))
        .text_size(px(text::SM))
        .border_b_1()
        .border_color(p.get("border"))
        .hover(|s| s.bg(p.alpha("muted", 25.)))
        .child(
            div()
                .flex()
                .min_w_0()
                .gap(px(8.))
                .when(wide, |el| el.flex_row().items_center().justify_between())
                .when(!wide, |el| el.flex_col())
                .child(left)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .min_w_0()
                        .flex_wrap()
                        .when(wide, |el| el.justify_end())
                        .child(bar),
                ),
        );
    if let Some(tiles) = user_tiles(&normalized, index, d, cx) {
        el = el.child(tiles);
    }
    el.into_any_element()
}

/// `GroupDialogInstancesTab`.
pub(super) fn instances_tab(
    d: &mut GroupDialog,
    this: &Entity<GroupDialog>,
    window: &mut Window,
    cx: &mut gpui::Context<GroupDialog>,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let hide_full = d.instances.hide_full;
    let mut slot = d.instances.shown.take();
    let shown = cached(&mut slot, (d.session_epoch, hide_full), |_| {
        let instances = d.active_instances(cx);
        Shown {
            total: instances.len(),
            rows: tab_rows(&instances, hide_full),
        }
    });
    d.instances.shown = slot;
    let rows = &shown.rows;

    let toggle_this = this.clone();
    let toggle = toolbar_toggle(
        "group-dialog-instances-hide-full",
        "eye-off",
        t("dialog.world.instances.filter_hide_unavailable", cx),
        hide_full,
        move |on, _, cx| {
            toggle_this.update(cx, |d, cx| {
                d.instances.hide_full = on;
                cx.notify();
            })
        },
    );
    let status = if hide_full {
        format!("{}/{}", rows.len(), shown.total)
    } else {
        String::new()
    };
    let refresh_this = this.clone();
    let toolbar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .child(toggle)
        .child(toolbar_status(status, cx).mr_auto())
        .child(toolbar_actions().child(toolbar_refresh_button(
            "group-dialog-instances-refresh",
            d.action_status == "refresh",
            false,
            move |_, cx| actions::refresh(&refresh_this, cx),
            cx,
        )));

    let body: AnyElement = if rows.is_empty() {
        Empty::new(t("dialog.group.overview.no_active_instances", cx))
            .icon("users-round")
            .description(t(
                "dialog.group.overview.no_active_instances_description",
                cx,
            ))
            .bordered()
            .min_h(px(128.))
            .into_any_element()
    } else {
        let children: Vec<AnyElement> = rows
            .iter()
            .enumerate()
            .map(|(i, row)| instance_row(row, i, d, window, cx))
            .collect();
        div()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.alpha("card", 40.))
            .children(children)
            .into_any_element()
    };
    entity_dialog_tab_content("group-dialog-instances", window, cx)
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(12.))
        .child(toolbar)
        .child(body)
        .into_any_element()
}
