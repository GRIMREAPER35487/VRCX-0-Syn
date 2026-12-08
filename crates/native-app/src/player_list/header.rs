//! `PlayerListWorldHeader` / `CurrentWorldHeader`: the current world's
//! picture, name, author, release status, the instance's access and
//! group, the world's description, and the player count and time spent on
//! the right.

use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, Entity, Hsla, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::dates::{time_to_text, TimeUnitLabels};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::Tooltip;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

type ToggleFn = Rc<dyn Fn(&mut Window, &mut App)>;

use super::rows::{parse_ms, Profile, RosterContext};
use crate::entity::actions::{self, LaunchDialogTarget, WorldTarget};
use crate::entity::location::{access_label, location_meta, region_code_badge};
use crate::roster::Place;
use crate::session::Session;

/// What the header reads.
pub struct HeaderInput<'a> {
    pub session: &'a Entity<Session>,
    pub context: &'a RosterContext,
    /// The player list's location (`playerListLocation`).
    pub location: &'a str,
    pub game_running: bool,
    pub player_count: usize,
    /// `startedAt`, ms (0 when unknown).
    pub started_ms: f64,
    pub clock_now: f64,
    /// The world's profile (`getWorldProfile({ full: true })`).
    pub world: Option<&'a Value>,
    /// The instance's capacity (`getInstance`).
    pub capacity: Option<i64>,
    pub description_open: bool,
    pub on_toggle_description: ToggleFn,
}

fn s<'a>(v: Option<&'a Value>, k: &str) -> &'a str {
    v.and_then(|v| v.get(k))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
}

/// `getWorldImage`: the thumbnail (else the image) at 256.
pub fn world_image(world: Option<&Value>, endpoint: &str) -> String {
    let url = [s(world, "thumbnailImageUrl"), s(world, "imageUrl")]
        .into_iter()
        .find(|u| !u.is_empty())
        .unwrap_or("");
    if url.is_empty() {
        String::new()
    } else {
        crate::entity::user::image_url(url, 256, endpoint)
    }
}

fn dot_separator(cx: &App) -> AnyElement {
    div()
        .text_color(theme(cx).palette().alpha("muted-foreground", 60.))
        .child("\u{b7}")
        .into_any_element()
}

/// `CurrentWorldHeader`; nothing while the game is not running or the
/// world is unknown.
pub fn world_header(input: HeaderInput, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let _ = window;
    let (current_user, endpoint) = {
        let s = input.session.read(cx);
        (s.current_user.clone(), s.endpoint.clone())
    };
    let location = if input.context.location.trim().is_empty() {
        input.location.trim()
    } else {
        input.context.location.trim()
    };
    let parsed = Place::parse(location);
    let world = input.world;
    let world_id = [
        s(world, "id"),
        input.context.world_id.trim(),
        parsed.world_id.as_str(),
    ]
    .into_iter()
    .find(|v| !v.is_empty())
    .unwrap_or("")
    .to_string();
    if !input.game_running || world_id.is_empty() {
        return None;
    }
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let world_name = [s(world, "name"), input.context.world_name.trim()]
        .into_iter()
        .find(|v| !v.is_empty())
        .unwrap_or("Current instance")
        .to_string();
    let author_name = s(world, "authorName").to_string();
    let author_id = s(world, "authorId").to_string();
    let description = s(world, "description").to_string();
    let home_world = Profile::from_value(&current_user).home_location;
    let is_home = !home_world.is_empty() && home_world == world_id;
    let image_url = world_image(world, &endpoint);
    let elapsed = if input.started_ms > 0. {
        input.started_ms
    } else {
        parse_ms(&input.context.created_at)
    };
    let elapsed_ms = if elapsed > 0. {
        (input.clock_now - elapsed).max(0.)
    } else {
        0.
    };
    let capacity = input
        .capacity
        .filter(|c| *c > 0)
        .or_else(|| {
            world
                .and_then(|w| w.get("capacity"))
                .and_then(Value::as_i64)
        })
        .unwrap_or(0);
    let is_full = capacity > 0 && input.player_count as i64 >= capacity;
    let scaling_disabled = world
        .and_then(|w| w.get("tags"))
        .and_then(Value::as_array)
        .is_some_and(|tags| {
            tags.iter()
                .any(|tag| tag.as_str() == Some("feature_avatar_scaling_disabled"))
        });
    let world_target = if parsed.is_real_instance && !parsed.tag.is_empty() {
        parsed.tag.clone()
    } else {
        world_id.clone()
    };
    let release: Option<(&str, String)> = if world
        .and_then(|w| w.get("isLabs"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        Some(("flask-conical", t("dialog.world.tags.labs", cx).to_string()))
    } else {
        match s(world, "releaseStatus") {
            "public" => Some(("globe", t("dialog.world.tags.public", cx).to_string())),
            "private" => Some(("lock", t("dialog.world.tags.private", cx).to_string())),
            _ => None,
        }
    };

    // The picture: a button previewing the full image.
    let preview_url = {
        let full = [s(world, "imageUrl"), image_url.as_str()]
            .into_iter()
            .find(|u| !u.is_empty())
            .unwrap_or("");
        if full.is_empty() {
            String::new()
        } else {
            crate::entity::user::image_url(full, 1024, &endpoint)
        }
    };
    let users_icon = || icon("users", 16., muted);
    let picture = div()
        .id("player-list-world-image")
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(80.))
        .h(px(60.))
        .overflow_hidden()
        .rounded(px(6.))
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("muted"))
        .when(!image_url.is_empty(), |el| {
            let title = world_name.clone();
            el.cursor_pointer().on_click(move |_, window, cx| {
                actions::image_preview((preview_url.clone(), title.clone()), window, cx)
            })
        })
        .child(if image_url.is_empty() {
            users_icon().into_any_element()
        } else {
            RemoteImage::new(image_url)
                .size_hint(80.)
                .rounded(6.)
                .fallback(users_icon())
                .into_any_element()
        });

    // First line: world, author, release status, avatar scaling.
    let name_button = {
        let (target, title) = (world_target.clone(), world_name.clone());
        div()
            .id("player-list-world-name")
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .text_size(px(text::SM))
            .font_weight(gpui::FontWeight::MEDIUM)
            .on_click(move |_, window, cx| {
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
            .when(is_home, |el| {
                el.child(icon("home", 16., p.get("foreground")).flex_none())
            })
            .child(div().truncate().child(world_name.clone()))
    };
    let mut first = div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(8.))
        .child(name_button);
    if !author_name.is_empty() {
        let (id, name) = (author_id.clone(), author_name.clone());
        first = first.child(dot_separator(cx)).child(
            div()
                .id("player-list-world-author")
                .min_w_0()
                .truncate()
                .cursor_pointer()
                .text_size(px(text::XS))
                .text_color(muted)
                .hover(|st| st.text_color(p.get("foreground")))
                .on_click(move |_, window, cx| {
                    if !id.is_empty() {
                        actions::open_user((id.clone(), name.clone()), window, cx)
                    }
                })
                .child(author_name.clone()),
        );
    }
    if let Some((name, label)) = release {
        first = first.child(dot_separator(cx)).child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.))
                .text_size(px(text::XS))
                .text_color(muted)
                .child(icon(name, 14., muted))
                .child(label),
        );
    }
    if scaling_disabled {
        first = first.child(dot_separator(cx)).child(
            div()
                .flex_none()
                .text_size(px(text::XS))
                .text_color(muted)
                .child(t("dialog.world.tags.avatar_scaling_disabled", cx)),
        );
    }

    let mut middle = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(4.))
        .child(first)
        .child(
            div()
                .flex()
                .min_w_0()
                .items_center()
                .text_size(px(text::XS))
                .text_color(muted)
                .child(instance_summary(
                    input.session,
                    location,
                    &input.context.group_name,
                    &world_name,
                    &current_user,
                    cx,
                )),
        );
    if !description.is_empty() && description != world_name {
        let toggle = input.on_toggle_description.clone();
        middle = middle.child(
            div()
                .id("player-list-world-description")
                .cursor_pointer()
                .text_size(px(text::XS))
                .text_color(p.alpha("muted-foreground", 80.))
                .hover(|st| st.text_color(muted))
                .when(!input.description_open, |el| el.truncate())
                .on_click(move |_, window, cx| toggle(window, cx))
                .child(description),
        );
    }

    // The count and the time.
    let labels = TimeUnitLabels::default();
    let amber: Hsla = gpui::rgb(0xfbbf24).into();
    let mut right = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(12.))
        .pt(px(2.))
        .text_size(px(text::SM))
        .text_color(muted);
    if input.player_count > 0 {
        let count = if capacity > 0 {
            format!("{}/{capacity}", input.player_count)
        } else {
            input.player_count.to_string()
        };
        right = right.child(Tooltip::new(
            "player-list-header-count",
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(icon("users", 14., muted))
                .child(
                    div()
                        .text_color(if is_full { amber } else { p.get("foreground") })
                        .child(count),
                ),
            t("dialog.world.info.capacity", cx),
        ));
    }
    if elapsed_ms > 0. {
        right = right.child(Tooltip::new(
            "player-list-header-timer",
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(icon("clock-3", 14., muted))
                .child(time_to_text(elapsed_ms, false, &labels, " ")),
            t("table.playerList.timer", cx),
        ));
    }

    Some(
        div()
            .flex()
            .flex_none()
            .items_start()
            .gap(px(12.))
            .pb(px(12.))
            .child(picture)
            .child(middle)
            .child(right)
            .into_any_element(),
    )
}

/// `InstanceLocationSummary` (`showWorldName={false}`): the region, the
/// access type and instance name (opening the launch dialog), the group,
/// the closed mark and the strict lock.
fn instance_summary(
    session: &Entity<Session>,
    location: &str,
    group_hint: &str,
    world_name: &str,
    current_user: &Value,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let place = Place::parse(location);
    if place.is_offline || place.is_private || (place.is_traveling && place.world_id.is_empty()) {
        let key = if place.is_offline {
            "location.offline"
        } else if place.is_private {
            "location.private"
        } else {
            "location.traveling"
        };
        return div().truncate().child(t(key, cx)).into_any_element();
    }
    if !place.is_real_instance && place.tag.is_empty() {
        return div().child("\u{2014}").into_any_element();
    }
    let (names, instances) = {
        let s = session.read(cx);
        (s.names.clone(), s.group_instances.clone())
    };
    let world = names.world_lookup(&place.world_id, session, cx);
    let group = names.group_lookup(&place.group_id, session, cx);
    let cached = crate::entity::location::find_cached_instance(&instances, location);
    let meta = location_meta(
        &place, location, world_name, group_hint, cached, &world, &group,
    );
    let unlocked = {
        let me = s(Some(current_user), "id");
        !me.is_empty() && me == place.user_id
    };
    let access = access_label(&place.access_type_name, cx);
    let label = if access.is_empty() {
        if place.access_type_name.is_empty() {
            "\u{2014}".to_string()
        } else {
            place.access_type_name.clone()
        }
    } else {
        access
    };
    let label = if meta.instance_name.is_empty() {
        label
    } else {
        format!("{label} #{}", meta.instance_name)
    };
    let launch = {
        let tag = actions::launch_location(location);
        let (short, name) = (place.short_name.clone(), meta.world_name.clone());
        let real = place.is_real_instance && !tag.is_empty();
        let (target, title) = (
            if place.is_real_instance && !place.tag.is_empty() {
                place.tag.clone()
            } else {
                place.world_id.clone()
            },
            meta.world_name.clone(),
        );
        move |window: &mut Window, cx: &mut App| {
            if real {
                actions::launch_dialog(
                    LaunchDialogTarget {
                        tag: tag.clone(),
                        short_name: short.clone(),
                        launch_token: short.clone(),
                        world_name: name.clone(),
                    },
                    window,
                    cx,
                );
            } else if !target.is_empty() {
                actions::open_world(
                    WorldTarget {
                        target: target.clone(),
                        title: title.clone(),
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            }
        }
    };
    let muted = p.get("muted-foreground");
    let group_id = place.group_id.clone();
    let group_title = meta.group_name.clone();
    div()
        .flex()
        .min_w_0()
        .items_center()
        .children(region_code_badge("player-list-region", &meta.region, cx))
        .child(
            div()
                .id("player-list-instance")
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .hover(|st| st.text_color(p.get("foreground")))
                .on_click(move |_, window, cx| launch(window, cx))
                .when(unlocked, |el| {
                    el.child(icon("unlock", 16., muted).flex_none())
                })
                .child(div().truncate().child(label)),
        )
        .when(!meta.group_name.is_empty(), |el| {
            el.child(
                div()
                    .id("player-list-group")
                    .ml(px(2.))
                    .min_w_0()
                    .truncate()
                    .cursor_pointer()
                    .hover(|st| st.text_color(p.get("foreground")))
                    .on_click(move |_, window, cx| {
                        if !group_id.is_empty() {
                            actions::open_group((group_id.clone(), group_title.clone()), window, cx)
                        }
                    })
                    .child(format!("({})", meta.group_name)),
            )
        })
        .when(meta.is_closed, |el| {
            el.child(
                div()
                    .ml(px(8.))
                    .flex_none()
                    .text_size(px(text::XS))
                    .child(t("dialog.world.instances.closed", cx)),
            )
        })
        .when(place.strict, |el| {
            el.child(icon("lock", 16., muted).flex_none().ml(px(6.)))
        })
        .into_any_element()
}

/// A capacity from an instance record (`Number(json.capacity) || null`).
pub fn instance_capacity(instance: &Value) -> Option<i64> {
    let capacity = match instance.get("capacity")? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }?;
    (capacity != 0).then_some(capacity)
}
