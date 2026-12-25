//! `LaunchAvatarSwitch.tsx`: the collapsible "Switch avatar before joining"
//! row of the launch dialog. Its picker is a Base UI `Combobox` of the
//! current avatar, the user's own avatars and the favourite avatars, in
//! three groups, filtered by name.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    anchored, canvas, deferred, div, prelude::*, AnyElement, App, Bounds, ElementId, Entity,
    KeyDownEvent, Pixels, ScrollHandle, SharedString, Window,
};
use gpui_component::input::InputState;
use serde_json::{json, Value};
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::overlay::ring_shadow_md;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use super::super::instance_invite::tracked_list;
use super::profile::{info_hint, toggle_button};
use super::LaunchDialog;
use crate::entity::json::s;
use crate::entity::user::image_url;
use crate::session::Session;

/// `staleTime: 60_000` of the two queries.
const STALE: Duration = Duration::from_secs(60);
/// The popup's width before the trigger has been measured.
const DEFAULT_WIDTH: f32 = 390.;
/// `max-h-72`.
const LIST_HEIGHT: f32 = 288.;

/// `AvatarOption`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct AvatarOption {
    pub id: String,
    pub name: String,
    pub thumbnail_url: String,
}

/// `AvatarOptionGroup['value']`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GroupKind {
    Current,
    Own,
    Favorite,
}

impl GroupKind {
    fn label_key(self) -> &'static str {
        match self {
            GroupKind::Current => "dialog.launch.avatar_switch.group.current",
            GroupKind::Own => "dialog.launch.avatar_switch.group.own",
            GroupKind::Favorite => "dialog.launch.avatar_switch.group.favorite",
        }
    }
}

/// `AvatarOptionGroup`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Group {
    pub kind: GroupKind,
    pub items: Vec<String>,
}

/// The current avatar as the user's profile shows it.
#[derive(Clone, Debug, Default)]
pub(super) struct CurrentAvatar {
    pub id: String,
    pub name: String,
    pub thumbnail_url: String,
}

impl CurrentAvatar {
    /// From the session's current user (`currentAvatar`,
    /// `currentAvatarName`, `currentAvatarThumbnailImageUrl`).
    pub fn of(session: &Session) -> Self {
        let text = |key: &str| {
            session
                .current_user
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        Self {
            id: text("currentAvatar").trim().to_string(),
            name: text("currentAvatarName"),
            thumbnail_url: image_url(
                &text("currentAvatarThumbnailImageUrl"),
                128,
                &session.endpoint,
            ),
        }
    }
}

/// `avatarOptionOf`: an id (trimmed), the name or the id, the thumbnail.
pub(super) fn avatar_option_of(value: &Value, endpoint: &str) -> Option<AvatarOption> {
    let id = s(Some(value), "id").to_string();
    if id.is_empty() {
        return None;
    }
    let name = s(Some(value), "name");
    let thumbnail = value
        .get("thumbnailImageUrl")
        .and_then(Value::as_str)
        .unwrap_or("");
    Some(AvatarOption {
        name: if name.is_empty() {
            id.clone()
        } else {
            name.to_string()
        },
        thumbnail_url: image_url(thumbnail, 128, endpoint),
        id,
    })
}

/// The groups and the options by id (`useMemo` of `LaunchAvatarPicker`).
pub(super) fn build_groups(
    current: &CurrentAvatar,
    own: &[AvatarOption],
    favorites: &[AvatarOption],
) -> (Vec<Group>, HashMap<String, AvatarOption>) {
    // The ids of the options not seen yet, which are added to `by_id`.
    fn add_new(options: &[AvatarOption], by_id: &mut HashMap<String, AvatarOption>) -> Vec<String> {
        let mut ids = Vec::new();
        for option in options {
            if !by_id.contains_key(&option.id) {
                by_id.insert(option.id.clone(), option.clone());
                ids.push(option.id.clone());
            }
        }
        ids
    }
    let mut by_id: HashMap<String, AvatarOption> = HashMap::new();
    let own_ids = add_new(own, &mut by_id);
    let favorite_ids = add_new(favorites, &mut by_id);
    if !current.id.is_empty() {
        let known = by_id.get(&current.id).cloned().unwrap_or_default();
        let name = if current.name.is_empty() {
            known.name
        } else {
            current.name.clone()
        };
        let thumbnail_url = if current.thumbnail_url.is_empty() {
            known.thumbnail_url
        } else {
            current.thumbnail_url.clone()
        };
        by_id.insert(
            current.id.clone(),
            AvatarOption {
                id: current.id.clone(),
                name,
                thumbnail_url,
            },
        );
    }
    let groups = [
        Group {
            kind: GroupKind::Current,
            items: if current.id.is_empty() {
                Vec::new()
            } else {
                vec![current.id.clone()]
            },
        },
        Group {
            kind: GroupKind::Own,
            items: own_ids.into_iter().filter(|id| *id != current.id).collect(),
        },
        Group {
            kind: GroupKind::Favorite,
            items: favorite_ids
                .into_iter()
                .filter(|id| *id != current.id)
                .collect(),
        },
    ]
    .into_iter()
    .filter(|group| !group.items.is_empty())
    .collect();
    (groups, by_id)
}

/// The search: groups with only the avatars whose name contains `query`
/// (the combobox's default filter on `itemToStringLabel`).
pub(super) fn filter_groups(
    groups: &[Group],
    options: &HashMap<String, AvatarOption>,
    query: &str,
) -> Vec<Group> {
    let query = query.trim().to_lowercase();
    groups
        .iter()
        .map(|group| Group {
            kind: group.kind,
            items: group
                .items
                .iter()
                .filter(|id| {
                    query.is_empty()
                        || options
                            .get(*id)
                            .is_some_and(|o| o.name.to_lowercase().contains(&query))
                })
                .cloned()
                .collect(),
        })
        .filter(|group| !group.items.is_empty())
        .collect()
}

/// The state the row keeps on the dialog.
pub(super) struct AvatarSwitch {
    /// `avatarSwitchOpen`.
    pub open: bool,
    /// `avatarSwitchTarget`.
    pub target: String,
    /// The combobox's popup.
    pub picker_open: bool,
    pub query: Entity<InputState>,
    pub highlighted: Option<usize>,
    /// The popup's list, and whether it is to show the highlight (an arrow
    /// key moved it).
    pub scroll: ScrollHandle,
    pub follow: Cell<bool>,
    pub own: Vec<AvatarOption>,
    pub favorites: Vec<AvatarOption>,
    pub fetching: bool,
    pub loaded_at: Option<Instant>,
    /// The trigger's width, measured while painting.
    pub width: Rc<Cell<f32>>,
    /// The trigger's bounds, measured with `width`.
    pub trigger: Rc<Cell<Bounds<Pixels>>>,
}

impl AvatarSwitch {
    pub fn new(query: Entity<InputState>) -> Self {
        Self {
            open: false,
            target: String::new(),
            picker_open: false,
            query,
            highlighted: None,
            scroll: ScrollHandle::new(),
            follow: Cell::new(false),
            own: Vec::new(),
            favorites: Vec::new(),
            fetching: false,
            loaded_at: None,
            width: Rc::new(Cell::new(DEFAULT_WIDTH)),
            trigger: Default::default(),
        }
    }

    /// Whether the queries are due (never loaded, or stale).
    pub fn stale(&self) -> bool {
        !self.fetching && self.loaded_at.is_none_or(|at| at.elapsed() > STALE)
    }

    /// The flat list of avatar ids the popup shows, for the keys.
    fn visible_ids(groups: &[Group]) -> Vec<String> {
        groups
            .iter()
            .flat_map(|g| g.items.iter().cloned())
            .collect()
    }
}

/// `useQuery` of the own avatars (`getMyAvatars`) and of the favourite ones
/// (`appFavoriteDetailsHydrate`), then them on the dialog.
pub(super) fn load(dialog: &Entity<LaunchDialog>, cx: &mut App) {
    let (session, endpoint) = {
        let d = dialog.read(cx);
        (d.session.clone(), d.session.read(cx).endpoint.clone())
    };
    let (backend, signed_in, favorites_snapshot) = {
        let s = session.read(cx);
        (
            s.backend.clone(),
            !s.user_id.is_empty(),
            s.favorites_snapshot(),
        )
    };
    let Some(backend) = backend.filter(|_| signed_in) else {
        return;
    };
    dialog.update(cx, |d, cx| {
        d.avatars.fetching = true;
        cx.notify();
    });
    let dialog = dialog.clone();
    cx.spawn(async move |cx| {
        let own = backend
            .call_async(|h| async move {
                let input = serde_json::from_value(json!({
                    "currentAvatarId": "",
                    "previousAvatarSwapTime": 0.0,
                }))
                .map_err(|e| e.to_string())?;
                h.avatars()
                    .my_avatars(input)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await;
        let favorites = backend
            .call_async(|h| async move {
                let snapshot = favorites_snapshot
                    .or_else(|| {
                        serde_json::to_value(h.backend_runtime_combined_snapshot())
                            .ok()?
                            .pointer("/authenticatedRuntimePhase/favoritesBaseline/snapshot")
                            .cloned()
                    })
                    .unwrap_or(Value::Null);
                let ids: Vec<String> = snapshot
                    .get("favoriteAvatarIds")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect();
                if ids.is_empty() {
                    return Ok::<Vec<(String, Value)>, String>(Vec::new());
                }
                let tags: Vec<String> = snapshot
                    .get("favoriteAvatarGroups")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|g| g.get("name").and_then(Value::as_str))
                    .map(|n| n.trim().to_string())
                    .filter(|n| !n.is_empty())
                    .collect();
                let input = serde_json::from_value(json!({
                    "kind": "avatar",
                    "favoriteIds": ids,
                    "requestedIds": ids,
                    "avatarTags": tags,
                    "groupTags": Vec::<String>::new(),
                }))
                .map_err(|e| e.to_string())?;
                let output = h
                    .hydrate_favorite_details(input)
                    .await
                    .map_err(|e| e.to_string())?;
                let output = serde_json::to_value(output).map_err(|e| e.to_string())?;
                let details = output.get("detailsById").cloned().unwrap_or(Value::Null);
                Ok(ids
                    .into_iter()
                    .filter_map(|id| details.get(&id).cloned().map(|d| (id, d)))
                    .collect())
            })
            .await;
        cx.update(|cx| {
            dialog.update(cx, |d, cx| {
                d.avatars.fetching = false;
                d.avatars.loaded_at = Some(Instant::now());
                if let Some(Ok(rows)) = own {
                    d.avatars.own = rows
                        .iter()
                        .filter_map(|r| avatar_option_of(r, &endpoint))
                        .collect();
                }
                if let Some(Ok(rows)) = favorites {
                    d.avatars.favorites = rows
                        .iter()
                        .filter_map(|(_, r)| avatar_option_of(r, &endpoint))
                        .collect();
                }
                cx.notify();
            })
        });
    })
    .detach();
}

/// `AvatarThumbnail`: `shrink-0 rounded-md`, an image icon as the fallback.
fn thumbnail(url: &str, size: f32, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(radius_md())
        .overflow_hidden()
        .bg(p.get("muted"))
        .child(
            RemoteImage::new(SharedString::from(url.to_string()))
                .size_hint(size)
                .rounded(6.)
                .fallback(icon("image", 14., p.get("muted-foreground"))),
        )
        .into_any_element()
}

/// `avatarName`: the name, or the muted "Current Avatar" label for an
/// avatar with none.
fn avatar_name(option: Option<&AvatarOption>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    match option {
        Some(o) if !o.name.is_empty() => div().truncate().child(o.name.clone()).into_any_element(),
        _ => div()
            .truncate()
            .text_color(p.get("muted-foreground"))
            .child(t("dialog.launch.avatar_switch.group.current", cx))
            .into_any_element(),
    }
}

/// `LaunchAvatarSwitch`.
pub(super) fn render(
    dialog: &Entity<LaunchDialog>,
    switch: &AvatarSwitch,
    session: &Session,
    value: &str,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let open = switch.open;

    let toggle_dialog = dialog.clone();
    let trigger = toggle_button(
        "launch-avatar-switch-toggle",
        t("dialog.launch.avatar_switch.toggle", cx),
        open,
        move |_, cx| {
            toggle_dialog.update(cx, |d, cx| d.set_avatar_switch_open(!d.avatars.open, cx));
        },
        cx,
    );

    let current = CurrentAvatar::of(session);
    let (groups, options) = build_groups(&current, &switch.own, &switch.favorites);
    let query = switch.query.read(cx).value().to_string();
    let visible = filter_groups(&groups, &options, &query);

    // The combobox trigger (`ComboboxTrigger` as an outline `sm` button).
    let dark = theme(cx).is_dark();
    let selected = options.get(value).cloned();
    let trigger_label: AnyElement = match &selected {
        Some(option) => div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .child(thumbnail(&option.thumbnail_url, 20., cx))
            .child(avatar_name(Some(option), cx))
            .into_any_element(),
        None => div()
            .truncate()
            .text_color(p.get("muted-foreground"))
            .child(t("dialog.launch.avatar_switch.placeholder", cx))
            .into_any_element(),
    };
    let width = switch.width.clone();
    let bounds = switch.trigger.clone();
    let measure = {
        canvas(
            move |b, _, _| {
                width.set(css(b.size.width));
                bounds.set(b);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    };
    let press_dialog = dialog.clone();
    let combo_trigger = div()
        .id("launch-avatar-switch-trigger")
        .relative()
        .flex()
        .w_full()
        .min_w_0()
        .h(px(28.))
        .items_center()
        .justify_between()
        .gap(px(4.))
        .px(px(10.))
        .rounded(radius_md())
        .border_1()
        .border_color(if dark {
            p.get("input")
        } else {
            p.get("border")
        })
        .bg(if dark {
            p.alpha("input", 30.)
        } else {
            p.get("background")
        })
        .text_size(px(12.8))
        .line_height(px(text::XS_LINE))
        .when(disabled, |el| el.opacity(0.5))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(|s| {
                    s.bg(if dark {
                        p.alpha("input", 50.)
                    } else {
                        p.get("muted")
                    })
                })
                .on_click(move |_, window, cx| {
                    press_dialog.update(cx, |d, cx| d.toggle_picker(window, cx));
                })
        })
        .child(measure)
        .child(trigger_label)
        .child(icon("chevron-down", 16., p.get("muted-foreground")));

    let popup = (switch.picker_open && !disabled).then(|| {
        let dp = theme(cx).dark_palette().clone();
        let popup_width = (switch.width.get() - 1.2).max(120.);
        let ids = AvatarSwitch::visible_ids(&visible);
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut position = 0usize;
        for group in &visible {
            rows.push(
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .text_size(px(text::XS))
                    .text_color(dp.get("muted-foreground"))
                    .child(t(group.kind.label_key(), cx))
                    .into_any_element(),
            );
            for id in &group.items {
                let option = options.get(id).cloned();
                let pick_dialog = dialog.clone();
                let hover_dialog = dialog.clone();
                let pick_id = id.clone();
                let at = position;
                position += 1;
                let chosen = value == id;
                if switch.highlighted == Some(at) && switch.follow.replace(false) {
                    // The smooth-scroll canvas is child 0; the first option
                    // brings its group's heading with it.
                    let child = if at == 0 { 1 } else { rows.len() + 1 };
                    switch.scroll.scroll_to_item(child);
                }
                rows.push(
                    div()
                        .id(ElementId::from(SharedString::from(format!(
                            "launch-avatar-option-{at}"
                        ))))
                        .relative()
                        .flex()
                        .w_full()
                        .items_center()
                        .gap(px(8.))
                        .pl(px(6.))
                        .pr(px(32.))
                        .py(px(4.))
                        .rounded(radius_md())
                        .text_size(px(text::SM))
                        .line_height(px(text::SM_LINE))
                        .text_color(dp.get("popover-foreground"))
                        .cursor_pointer()
                        .when(switch.highlighted == Some(at), |el| {
                            el.bg(dp.alpha("foreground", 10.))
                        })
                        .child(thumbnail(
                            option
                                .as_ref()
                                .map(|o| o.thumbnail_url.as_str())
                                .unwrap_or(""),
                            28.,
                            cx,
                        ))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .child(avatar_name(option.as_ref(), cx)),
                        )
                        .when(chosen, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .right(px(8.))
                                    .top_0()
                                    .bottom_0()
                                    .flex()
                                    .items_center()
                                    .child(icon("check", 16., dp.get("popover-foreground"))),
                            )
                        })
                        .on_hover(move |hovered, _, cx| {
                            if *hovered {
                                hover_dialog.update(cx, |d, cx| {
                                    d.avatars.highlighted = Some(at);
                                    cx.notify();
                                });
                            }
                        })
                        .on_click(move |_, _, cx| {
                            let id = pick_id.clone();
                            pick_dialog.update(cx, |d, cx| d.pick_avatar(&id, cx));
                        })
                        .into_any_element(),
                );
            }
        }
        let empty = ids.is_empty().then(|| {
            div()
                .py(px(8.))
                .flex()
                .justify_center()
                .text_size(px(text::SM))
                .text_color(dp.get("muted-foreground"))
                .child(if switch.fetching {
                    t("common.loading", cx)
                } else {
                    t("common.no_matching_records", cx)
                })
        });
        let viewport = div()
            .id("launch-avatar-list")
            .size_full()
            .min_h_0()
            .max_h(px(LIST_HEIGHT))
            .flex()
            .flex_col()
            .p(px(4.));
        let list = tracked_list(viewport, &switch.scroll, rows, window, cx)
            .flex()
            .flex_col()
            .max_h(px(LIST_HEIGHT));
        let close_dialog = dialog.clone();
        let trigger_bounds = switch.trigger.clone();
        div().absolute().top_full().left_0().child(
            deferred(
                anchored().child(
                    div()
                        .id("launch-avatar-popup")
                        .occlude()
                        .mt(px(6.))
                        .w(px(popup_width))
                        .flex()
                        .flex_col()
                        .rounded(radius_lg())
                        .bg(dp.get("popover"))
                        .text_color(dp.get("popover-foreground"))
                        .shadow(ring_shadow_md(&dp, true))
                        .on_mouse_down_out(move |event, _, cx| {
                            // A press on the trigger is left to its click,
                            // which closes; closing here would reopen it.
                            // Dilated by the trigger's border.
                            if trigger_bounds
                                .get()
                                .dilate(px(1.))
                                .contains(&event.position)
                            {
                                return;
                            }
                            close_dialog.update(cx, |d, cx| d.close_picker(cx));
                        })
                        .child(div().m(px(4.)).mb_0().child(TextInput::new(&switch.query)))
                        .children(empty)
                        .child(list),
                ),
            )
            .with_priority(1),
        )
    });

    let keys = dialog.clone();
    let field = div()
        .id("launch-avatar-field")
        .relative()
        .min_w_0()
        .flex_1()
        .capture_key_down(move |event: &KeyDownEvent, _, cx| {
            let picker_open = keys.read(cx).avatars.picker_open;
            if !picker_open {
                return;
            }
            match event.keystroke.key.as_str() {
                "down" | "up" => {
                    let down = event.keystroke.key == "down";
                    keys.update(cx, |d, cx| d.step_avatar(down, cx));
                }
                "enter" => keys.update(cx, |d, cx| d.pick_highlighted_avatar(cx)),
                "escape" => keys.update(cx, |d, cx| d.close_picker(cx)),
                _ => return,
            }
            cx.stop_propagation();
        })
        .child(combo_trigger)
        .children(popup);

    let content = div()
        .mx(px(-4.))
        .mb(px(-4.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .p(px(4.))
                .child(field)
                .child(info_hint(
                    "launch-avatar-switch-hint",
                    t("dialog.launch.avatar_switch.hint", cx),
                    cx,
                )),
        )
        .into_any_element();

    vrcx_0_native_kit::panels::Collapsible::new("launch-avatar-switch", open)
        .mt(px(-8.))
        .trigger(trigger)
        .content(content)
        .into_any_element()
}

/// The ids the popup lists after the search, in order (for the keys).
pub(super) fn visible_ids_for(switch: &AvatarSwitch, session: &Session, cx: &App) -> Vec<String> {
    let current = CurrentAvatar::of(session);
    let (groups, options) = build_groups(&current, &switch.own, &switch.favorites);
    let query = switch.query.read(cx).value().to_string();
    AvatarSwitch::visible_ids(&filter_groups(&groups, &options, &query))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn option(id: &str, name: &str) -> AvatarOption {
        AvatarOption {
            id: id.into(),
            name: name.into(),
            thumbnail_url: String::new(),
        }
    }

    #[test]
    fn option_needs_an_id_and_falls_back_to_it_for_the_name() {
        let named = avatar_option_of(&json!({"id": " avtr_a ", "name": " Fox "}), "").unwrap();
        assert_eq!((named.id.as_str(), named.name.as_str()), ("avtr_a", "Fox"));
        let unnamed = avatar_option_of(&json!({"id": "avtr_b"}), "").unwrap();
        assert_eq!(unnamed.name, "avtr_b");
        assert!(avatar_option_of(&json!({"id": "  "}), "").is_none());
        assert!(avatar_option_of(&json!({"name": "x"}), "").is_none());
    }

    #[test]
    fn groups_put_the_current_avatar_first_and_skip_duplicates() {
        let current = CurrentAvatar {
            id: "avtr_a".into(),
            name: "Current".into(),
            thumbnail_url: String::new(),
        };
        let own = [option("avtr_a", "Mine A"), option("avtr_b", "Mine B")];
        let favorites = [option("avtr_b", "Fav B"), option("avtr_c", "Fav C")];
        let (groups, by_id) = build_groups(&current, &own, &favorites);
        let kinds: Vec<_> = groups.iter().map(|g| g.kind).collect();
        assert_eq!(
            kinds,
            [GroupKind::Current, GroupKind::Own, GroupKind::Favorite]
        );
        assert_eq!(groups[0].items, ["avtr_a"]);
        assert_eq!(groups[1].items, ["avtr_b"]);
        assert_eq!(groups[2].items, ["avtr_c"]);
        // The profile's name wins over the inventory's.
        assert_eq!(by_id["avtr_a"].name, "Current");
        assert_eq!(by_id["avtr_b"].name, "Mine B");
    }

    #[test]
    fn current_avatar_keeps_the_known_name_when_the_profile_has_none() {
        let current = CurrentAvatar {
            id: "avtr_a".into(),
            ..Default::default()
        };
        let (_, by_id) = build_groups(&current, &[option("avtr_a", "Mine A")], &[]);
        assert_eq!(by_id["avtr_a"].name, "Mine A");
    }

    #[test]
    fn empty_groups_are_left_out_and_the_search_filters_by_name() {
        let current = CurrentAvatar::default();
        let own = [option("avtr_a", "Red Fox"), option("avtr_b", "Blue Cat")];
        let (groups, by_id) = build_groups(&current, &own, &[]);
        assert_eq!(groups.len(), 1);
        let found = filter_groups(&groups, &by_id, " fox ");
        assert_eq!(found[0].items, ["avtr_a"]);
        assert!(filter_groups(&groups, &by_id, "dog").is_empty());
        assert_eq!(filter_groups(&groups, &by_id, "")[0].items.len(), 2);
    }
}
