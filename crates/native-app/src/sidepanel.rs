//! `SidePanel`: the friends panel right of the workspace. The signed-in
//! user's header (`SidePanelSelfHeader`), the filter field, the friends
//! list (`FriendsSidebar`: favourites, same instance, online, active,
//! offline) and the tab rail.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, relative, AnyElement, App, ClickEvent, Context, Entity, FocusHandle,
    FontWeight, KeyDownEvent, SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_native_kit::components::{
    icon, tab_stop_with, Button, ButtonSize, ButtonVariant, Checkbox, Ring, Switch,
};
use vrcx_0_native_kit::dates::{time_to_text, TimeUnitLabels};
use vrcx_0_native_kit::i18n::{t, t_count};
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::overlay::{Align, ContextMenu, Popover, Select, Side, Tipped, Tooltip};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::sidebar_list::{
    instance_header, sidebar_section, sidebar_skeleton, sidebar_spacer, SidebarList, SkeletonShape,
};
use vrcx_0_native_kit::theme::{radius_md, text, theme, Palette};
use vrcx_0_native_kit::virtual_list::VirtualListState;

use crate::dialogs::side_panel_group_order;
use crate::entity::actions::toast;
use crate::entity::decorations::{profile_avatar_frame, profile_nameplate};
use crate::entity::location::{access_label, region_badge};
use crate::entity::user::{image_url, status_dot, trust_color, UserStatusAvatar};
use crate::entity::UserHoverCard;
use crate::roster::{self, Friend, Kind, Place, Prefs, Row};
use crate::session::Session;

/// The open-section config keys (`groupToggleKeys`); `sameInstance` stores
/// "collapsed", so its value is inverted.
const GROUP_KEYS: [(&str, &str, bool); 5] = [
    ("favorites", "isFriendsGroupFavorites", true),
    ("online", "isFriendsGroupOnline", true),
    ("active", "isFriendsGroupActive", false),
    ("offline", "isFriendsGroupOffline", true),
    ("sameInstance", "sidebarGroupByInstanceCollapsed", false),
];

/// The sort methods the selects offer (`sortOptions`), with their labels.
const SORT_OPTIONS: [(&str, &str); 7] = [
    (
        "Sort Alphabetically",
        "view.settings.appearance.side_panel.sorting.alphabetical",
    ),
    (
        "Sort by Status",
        "view.settings.appearance.side_panel.sorting.status",
    ),
    (
        "Sort Private to Bottom",
        "view.settings.appearance.side_panel.sorting.private_to_bottom",
    ),
    (
        "Sort by Last Active",
        "view.settings.appearance.side_panel.sorting.last_active",
    ),
    (
        "Sort by Last Seen",
        "view.settings.appearance.side_panel.sorting.last_seen",
    ),
    (
        "Sort by Time in Instance",
        "view.settings.appearance.side_panel.sorting.time_in_instance",
    ),
    (
        "Sort by Location",
        "view.settings.appearance.side_panel.sorting.location",
    ),
];
const SORT_KEYS: [&str; 3] = [
    "sidebarSortMethod1",
    "sidebarSortMethod2",
    "sidebarSortMethod3",
];

/// `FRIEND_REFRESH_COOLDOWN_MS`.
const REFRESH_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(30);

/// The settings the popover edits that `roster::Prefs` does not carry.
#[derive(Clone)]
struct Extra {
    /// `isSidebarDivideByFriendGroup`.
    divide_by_group: bool,
    /// `sidebarSortMethod1..3` as stored (`toSidePanelSortMethod`).
    sorts: [String; 3],
    /// `sidebarFavoriteGroupOrder`.
    group_order: Vec<String>,
}

impl Default for Extra {
    fn default() -> Self {
        Self {
            divide_by_group: false,
            sorts: [
                "Sort by Status".into(),
                "Sort Alphabetically".into(),
                String::new(),
            ],
            group_order: Vec::new(),
        }
    }
}

/// `toSidePanelSortMethod`: a known method, "None", or empty.
fn normalize_sort(value: &str) -> String {
    if value == "None" || SORT_OPTIONS.iter().any(|(m, _)| *m == value) {
        value.to_string()
    } else {
        String::new()
    }
}

/// The methods `roster::Prefs` sorts by: the chosen ones, in order.
fn sort_methods(sorts: &[String; 3]) -> Vec<String> {
    sorts
        .iter()
        .filter(|m| !m.is_empty() && *m != "None")
        .cloned()
        .collect()
}

/// `parseConfigArray`.
fn parse_config_array(value: &str) -> Vec<String> {
    serde_json::from_str::<Vec<serde_json::Value>>(value)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| v.as_str().map(String::from))
        .collect()
}

pub struct SidePanel {
    session: Entity<Session>,
    list: VirtualListState,
    rows: Rc<RefCell<Vec<Row>>>,
    filter: Entity<InputState>,
    prefs: Prefs,
    extra: Extra,
    /// The prefs were requested (the backend was up).
    prefs_loaded: bool,
    prefs_rev: u64,
    /// The settings popover's Advanced section is open.
    advanced_open: bool,
    /// `isRefreshing`, and `friendRefreshCooldownUntil`.
    refreshing: bool,
    cooldown_until: Option<std::time::Instant>,
    /// What the rows were last built from: roster revision, prefs revision,
    /// filter, current location.
    built: Option<(u64, u64, String, String)>,
    _subs: Vec<Subscription>,
}

impl SidePanel {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = input_state(&t("side_panel.filter_friends", cx), "", window, cx);
        let subs = vec![
            cx.observe(&session, |panel, _, cx| {
                // The backend may come up after the panel; read the prefs then.
                if !panel.prefs_loaded {
                    panel.load_prefs(cx);
                }
                cx.notify();
            }),
            cx.subscribe_in(&filter, window, |_, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        let mut this = Self {
            session,
            list: VirtualListState::new(53.),
            rows: Rc::default(),
            filter,
            prefs: Prefs::default(),
            extra: Extra::default(),
            prefs_loaded: false,
            prefs_rev: 0,
            advanced_open: false,
            refreshing: false,
            cooldown_until: None,
            built: None,
            _subs: subs,
        };
        this.load_prefs(cx);
        // `FriendLocationTimer`: the elapsed times move in 30s steps.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(30))
                .await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        })
        .detach();
        this
    }

    /// `useFriendsSidebarPreferences` + the side panel's `prefs`: plain
    /// config keys.
    fn load_prefs(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.prefs_loaded = true;
        cx.spawn(async move |this, cx| {
            let loaded = backend
                .call(|h| {
                    let defaults = Extra::default();
                    let extra = Extra {
                        divide_by_group: h.config_bool("isSidebarDivideByFriendGroup", false),
                        sorts: std::array::from_fn(|i| {
                            normalize_sort(&h.config_string(SORT_KEYS[i], &defaults.sorts[i]))
                        }),
                        group_order: parse_config_array(
                            &h.config_string("sidebarFavoriteGroupOrder", "[]"),
                        ),
                    };
                    let mut prefs = Prefs {
                        group_by_instance: h.config_bool("sidebarGroupByInstance", true),
                        hide_friends_in_same_instance: h
                            .config_bool("isHideFriendsInSameInstance", true),
                        same_instance_above_favorites: h
                            .config_bool("isSameInstanceAboveFavorites", false),
                        compact_rows: h.config_bool("sidebarCompactRows", false),
                        sort_methods: sort_methods(&extra.sorts),
                        favorite_groups: parse_config_array(
                            &h.config_string("sidebarFavoriteGroups", "[]"),
                        ),
                        ..Prefs::default()
                    };
                    for (id, key, fallback) in GROUP_KEYS {
                        let value = h.config_bool(key, fallback);
                        prefs
                            .open
                            .insert(id, if id == "sameInstance" { !value } else { value });
                    }
                    (prefs, extra)
                })
                .await;
            if let Some((prefs, extra)) = loaded {
                let _ = this.update(cx, |panel, cx| {
                    panel.prefs = prefs;
                    panel.extra = extra;
                    panel.prefs_rev += 1;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// `toggleSection`: flips a section and stores it.
    fn toggle_section(&mut self, id: &'static str, open: bool, cx: &mut Context<Self>) {
        self.prefs.open.insert(id, open);
        self.prefs_rev += 1;
        if let Some((_, key, _)) = GROUP_KEYS.iter().find(|(g, _, _)| *g == id) {
            let stored = if id == "sameInstance" { !open } else { open };
            let session = self.session.clone();
            session.update(cx, |s, cx| {
                s.set_config(vec![(key, stored.to_string())], cx)
            });
        }
        cx.notify();
    }

    /// Rebuilds the rows when the roster, prefs, filter or location changed.
    fn sync_rows(&mut self, cx: &mut Context<Self>) {
        let query = self.filter.read(cx).value().to_string();
        let s = self.session.read(cx);
        let key = (
            s.roster_revision,
            self.prefs_rev,
            query.clone(),
            s.current_location.clone(),
        );
        if self.built.as_ref() == Some(&key) {
            return;
        }
        let rows = roster::build_rows(&s.roster, &self.prefs, &query, &s.current_location);
        let keys = rows
            .iter()
            .enumerate()
            .map(|(i, r)| row_key(i, r))
            .collect();
        *self.rows.borrow_mut() = rows;
        self.list.set_rows(keys, "friends");
        self.built = Some(key);
    }
}

/// A stable list key per row.
fn row_key(ix: usize, row: &Row) -> SharedString {
    match row {
        Row::Section { id, .. } => format!("section:{id}"),
        Row::InstanceHeader { location, .. } => format!("instance:{location}"),
        Row::Friend { id, section, .. } => format!("friend:{section}:{id}"),
        Row::Skeleton => format!("skeleton:{ix}"),
        Row::Footer => "footer".into(),
    }
    .into()
}

// ---------------------------------------------------------------- Helpers

/// `StaticSidebarLocation` / `getLocationText`: the region badge, then
/// "World · Access", "Private", "Traveling" or "Offline" (age-gated
/// instances: a lock and "Age restricted").
fn location_line(
    tag: &str,
    traveling_to: &str,
    session: &Entity<Session>,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let target = if tag == "traveling" && !traveling_to.is_empty() {
        traveling_to
    } else {
        tag
    };
    let place = Place::parse(target);
    let s = session.read(cx);
    let age_visible = s.pref_bool("isAgeGatedInstancesVisible", true);
    if place.age_gate && !age_visible {
        return div()
            .flex()
            .items_center()
            .gap(px(4.))
            .min_w(px(0.))
            .child(icon("lock", 14., p.get("muted-foreground")))
            .child(
                div()
                    .truncate()
                    .child(t("dialog.user.info.instance_age_restricted", cx)),
            )
            .into_any_element();
    }
    let text: String = if place.is_offline {
        t("location.offline", cx).into()
    } else if place.is_private {
        t("location.private", cx).into()
    } else if place.is_traveling {
        t("location.traveling", cx).into()
    } else if !place.world_id.is_empty() {
        let names = session.read(cx).names.clone();
        let name = names
            .world(&place.world_id, session, cx)
            .unwrap_or_else(|| place.world_id.clone());
        if place.instance_id.is_empty() {
            name
        } else {
            format!("{name} · {}", access_label(&place.access_type_name, cx))
        }
    } else {
        String::new()
    };
    if text.is_empty() {
        return div()
            .child("-")
            .text_color(gpui::transparent_black())
            .into_any_element();
    }
    let badge = (place.is_real_instance && !place.is_private)
        .then(|| region_badge(&place.region, &p))
        .flatten();
    div()
        .flex()
        .items_center()
        .min_w(px(0.))
        .when(tag == "traveling", |el| {
            el.child(
                div()
                    .mr(px(4.))
                    .child(icon("loader-circle", 14., p.get("content-secondary"))),
            )
        })
        .children(badge)
        .child(div().flex_1().min_w(px(0.)).truncate().child(text))
        .into_any_element()
}

/// `FriendLocationTimer`: time in the current instance.
fn location_timer(since_ms: Option<f64>, traveling: bool, p: &Palette) -> AnyElement {
    let text = match since_ms {
        Some(since) => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as f64)
                .unwrap_or(since);
            let elapsed = (now - since).max(0.);
            let sub_minute = elapsed < 60_000.;
            let step = if sub_minute { 30_000. } else { 60_000. };
            time_to_text(
                (elapsed / step).floor() * step,
                sub_minute,
                &TimeUnitLabels::default(),
                " ",
            )
        }
        None => "-".into(),
    };
    div()
        .flex()
        .items_center()
        .min_w(px(0.))
        .when(traveling, |el| {
            el.child(
                div()
                    .mr(px(4.))
                    .child(icon("loader-circle", 12., p.get("muted-foreground"))),
            )
        })
        .child(
            div()
                .truncate()
                .text_color(p.get("muted-foreground"))
                .child(text),
        )
        .into_any_element()
}

/// `FriendRow` (`SidebarUserRowContent` in a ghost button): avatar, the
/// trust-coloured name, and the subline (location, timer or status
/// description).
#[allow(clippy::too_many_arguments)]
fn friend_row(
    friend: &Friend,
    grouped: bool,
    compact: bool,
    since_ms: Option<f64>,
    local_location: &str,
    focus: FocusHandle,
    session: &Entity<Session>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let s = session.read(cx);
    let endpoint = s.endpoint.clone();
    let name_color = trust_color(friend.trust, &s.preferences);
    let show_frame = s.pref_bool("showSidebarAvatarFrame", true);
    let show_nameplate = s.pref_bool("showSidebarNameplate", true);
    let recently = s.recently_online(&friend.id);

    // `resolveFriendRowLocationState`.
    let presence = &friend.presence;
    let state = if !local_location.is_empty() {
        Kind::Online
    } else {
        presence.kind
    };
    let api_location = if presence.kind == Kind::Active {
        String::new()
    } else {
        presence.location_tag(false, false)
    };
    let location = if local_location.is_empty() {
        api_location
    } else {
        local_location.to_string()
    };
    let parsed = Place::parse(&location);
    let traveling = location == "traveling";
    let menu_location = location.clone();
    let traveling_to = if traveling {
        presence.traveling_tag()
    } else {
        String::new()
    };
    let pending_offline = presence.kind == Kind::PendingOffline;
    let active_or_offline = matches!(
        presence.section(),
        roster::Section::Active | roster::Section::Offline
    ) && local_location.is_empty();
    let _ = state;
    let timer = grouped && !active_or_offline;
    let show_location = !location.is_empty()
        && !pending_offline
        && !timer
        && (!active_or_offline || parsed.is_real_instance || traveling);

    let subline: Option<AnyElement> = if timer {
        Some(location_timer(since_ms, traveling, &p))
    } else if show_location {
        Some(location_line(&location, &traveling_to, session, cx))
    } else {
        let text: String = if pending_offline {
            t("side_panel.pending_offline", cx).into()
        } else {
            friend.status_description.clone()
        };
        (!text.is_empty()).then(|| div().truncate().child(text).into_any_element())
    };

    let dot = if friend.is_friend {
        status_dot(presence, &friend.status, &p)
    } else {
        None
    };
    let hover = p.get("state-hover-surface");
    let (avatar, name_size, name_line, sub_size, sub_line) = if compact {
        (32., 13., 18., 11., 14.)
    } else {
        (40., text::SM, 20., text::XS, text::XS_LINE)
    };
    // `useDecorationHover`, `useRecentlyOnline`: decorations play while the
    // row is hovered, for 3s after the friend comes online, or traveling.
    let row_id = SharedString::from(format!("friend-{}", friend.id));
    let hovered = window.use_keyed_state(
        SharedString::from(format!("{row_id}-deco-hover")),
        cx,
        |_, _| false,
    );
    if let Some(left) = recently {
        let session = session.downgrade();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(left).await;
            let _ = session.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }
    let active = *hovered.read(cx) || recently.is_some() || (show_location && traveling);
    let frame_id = if show_frame {
        friend.icon_frame.trim()
    } else {
        ""
    };
    let nameplate_id = if show_nameplate {
        friend.nameplate.trim()
    } else {
        ""
    };
    let frame = (!frame_id.is_empty())
        .then(|| {
            profile_avatar_frame(
                SharedString::from(format!("{row_id}-frame")),
                frame_id,
                active,
                avatar,
                session,
                window,
                cx,
            )
        })
        .flatten();
    let nameplate = (!nameplate_id.is_empty())
        .then(|| {
            profile_nameplate(
                SharedString::from(format!("{row_id}-nameplate")),
                nameplate_id,
                active,
                p.get("vrcx-0-main-content-surface"),
                8.,
                session,
                window,
                cx,
            )
        })
        .flatten();
    let mut avatar_el =
        UserStatusAvatar::sized(image_url(&friend.icon_url, 64, &endpoint), avatar).dot(dot);
    if let Some(frame) = frame {
        avatar_el = avatar_el.frame(frame);
    }
    let row = div()
        .id(row_id.clone())
        .relative()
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
        .flex()
        .items_center()
        .gap(px(8.))
        .w_full()
        .map(|el| {
            if compact {
                el.px(px(6.)).py(px(4.))
            } else {
                el.p(px(6.))
            }
        })
        .rounded(radius_md())
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .when(pending_offline, |el| el.opacity(0.6))
        .children(nameplate)
        .child(avatar_el)
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .overflow_hidden()
                .child(
                    div()
                        .truncate()
                        .text_size(px(name_size))
                        .line_height(px(name_line))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(name_color)
                        .child(friend.shown_name().to_string()),
                )
                .when_some(subline, |el, sub| {
                    el.child(
                        div()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_size(px(sub_size))
                            .line_height(px(sub_line))
                            .text_color(p.get("content-secondary"))
                            .child(sub),
                    )
                }),
        )
        .on_click({
            let (id, name) = (friend.id.clone(), friend.shown_name().to_string());
            move |_: &ClickEvent, window, cx| {
                crate::entity::actions::open_user((id.clone(), name.clone()), window, cx)
            }
        });
    // Focusable for the arrow keys; Enter opens the profile.
    let open: vrcx_0_native_kit::components::Activate = {
        let (id, name) = (friend.id.clone(), friend.shown_name().to_string());
        std::rc::Rc::new(move |window, cx| {
            crate::entity::actions::open_user((id.clone(), name.clone()), window, cx)
        })
    };
    let row = tab_stop_with(
        row,
        focus,
        Ring::standard(&p),
        radius_md(),
        Some(open),
        window,
    );
    // `FriendActionItems` on right click.
    let row = {
        let (id, name, sess) = (
            friend.id.clone(),
            friend.shown_name().to_string(),
            session.clone(),
        );
        ContextMenu::deferred(
            SharedString::from(format!("{row_id}-menu")),
            row,
            move |_, cx| {
                crate::entity::friend_actions::friend_menu(&id, &name, &menu_location, &sess, cx)
            },
        )
        .width(224.)
    };
    UserHoverCard::new(
        SharedString::from(format!("{row_id}-hover")),
        friend.id.clone(),
        row,
    )
    .into_any_element()
}

// ------------------------------------------------------------ Settings

impl SidePanel {
    /// `updateBoolPreference`: applies live and stores the key.
    fn set_bool(&mut self, key: &'static str, value: bool, cx: &mut Context<Self>) {
        match key {
            "sidebarGroupByInstance" => self.prefs.group_by_instance = value,
            "isHideFriendsInSameInstance" => self.prefs.hide_friends_in_same_instance = value,
            "isSameInstanceAboveFavorites" => self.prefs.same_instance_above_favorites = value,
            "sidebarCompactRows" => self.prefs.compact_rows = value,
            "isSidebarDivideByFriendGroup" => self.extra.divide_by_group = value,
            _ => return,
        }
        self.store(vec![(key, value.to_string())], cx);
    }

    /// `updateStringPreference` for sort slot `slot` (0..3).
    fn set_sort(&mut self, slot: usize, value: &str, cx: &mut Context<Self>) {
        self.extra.sorts[slot] = value.to_string();
        self.prefs.sort_methods = sort_methods(&self.extra.sorts);
        self.store(vec![(SORT_KEYS[slot], value.to_string())], cx);
    }

    /// `JSON.stringify` of a string array.
    fn array_json(values: &[String]) -> String {
        serde_json::to_string(values).unwrap_or_else(|_| "[]".into())
    }

    /// Bumps the prefs revision (the rows rebuild), writes the config
    /// entries and redraws.
    fn store(&mut self, entries: Vec<(&'static str, String)>, cx: &mut Context<Self>) {
        self.prefs_rev += 1;
        let session = self.session.clone();
        session.update(cx, |s, cx| s.set_config(entries, cx));
        cx.notify();
    }

    /// `resolveSelectedFavoriteGroupKeys`.
    fn resolved_groups(&self, cx: &App) -> Vec<String> {
        let all = &self.session.read(cx).favorite_group_items;
        let existing: Vec<String> = self
            .prefs
            .favorite_groups
            .iter()
            .filter(|k| !k.is_empty() && all.iter().any(|(a, _)| a == *k))
            .cloned()
            .collect();
        if existing.is_empty() {
            all.iter().map(|(k, _)| k.clone()).collect()
        } else {
            existing
        }
    }

    /// `toggleFavoriteGroup` + `normalizeFavoriteGroupsChange`.
    fn toggle_favorite_group(&mut self, key: &str, checked: bool, cx: &mut Context<Self>) {
        let mut selected = self.resolved_groups(cx);
        if checked {
            if !selected.iter().any(|k| k == key) {
                selected.push(key.to_string());
            }
        } else {
            selected.retain(|k| k != key);
        }
        let all: Vec<String> = self
            .session
            .read(cx)
            .favorite_group_items
            .iter()
            .map(|(k, _)| k.clone())
            .collect();
        selected.retain(|k| all.contains(k));
        if selected.len() >= all.len() && all.iter().all(|k| selected.contains(k)) {
            selected.clear();
        }
        let json = Self::array_json(&selected);
        self.prefs.favorite_groups = selected;
        self.store(vec![("sidebarFavoriteGroups", json)], cx);
    }

    /// `orderedFavoriteGroupItems` for the stored `order`.
    fn ordered_groups(&self, order: &[String], cx: &App) -> Vec<(String, String)> {
        let items = &self.session.read(cx).favorite_group_items;
        let resolved = self.resolved_groups(cx);
        let mut selected: Vec<&String> = resolved.iter().collect();
        let mut out = Vec::new();
        for key in order {
            if let Some(i) = selected.iter().position(|k| *k == key) {
                if let Some(item) = items.iter().find(|(k, _)| k == key) {
                    out.push(item.clone());
                    selected.remove(i);
                }
            }
        }
        for key in selected {
            if let Some(item) = items.iter().find(|(k, _)| k == key) {
                out.push(item.clone());
            }
        }
        out
    }

    /// `confirmFavoriteGroupOrder`.
    fn set_group_order(&mut self, keys: Vec<String>, cx: &mut Context<Self>) {
        let mut next = keys;
        for key in &self.extra.group_order {
            if !next.contains(key) {
                next.push(key.clone());
            }
        }
        self.write_group_order(next, cx);
    }

    fn write_group_order(&mut self, order: Vec<String>, cx: &mut Context<Self>) {
        let json = Self::array_json(&order);
        self.extra.group_order = order;
        self.store(vec![("sidebarFavoriteGroupOrder", json)], cx);
    }

    /// `onOpenFavoriteGroupOrderDialog`.
    fn open_group_order(&self, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.ordered_groups(&self.extra.group_order, cx);
        let defaults = self.ordered_groups(&[], cx);
        let (confirm, reset) = (cx.entity().downgrade(), cx.entity().downgrade());
        side_panel_group_order::open(
            items,
            defaults,
            Rc::new(move |keys, cx| {
                let _ = confirm.update(cx, |panel, cx| panel.set_group_order(keys, cx));
            }),
            Rc::new(move |cx| {
                let _ = reset.update(cx, |panel, cx| panel.write_group_order(Vec::new(), cx));
            }),
            window,
            cx,
        );
    }

    /// `refreshFriends`: `refreshFriendAndFavoriteSnapshots` behind a 30s
    /// cooldown.
    fn refresh_friends(&mut self, cx: &mut Context<Self>) {
        if self.refreshing {
            return;
        }
        if let Some(until) = self.cooldown_until {
            let left = until.saturating_duration_since(std::time::Instant::now());
            if !left.is_zero() {
                let secs = left.as_secs_f64().ceil().max(1.) as i64;
                let title = t_count(
                    "side_panel.refresh_available_in_seconds",
                    secs,
                    &[("count", secs.to_string())],
                    cx,
                );
                toast(ToastKind::Info, title, cx);
                return;
            }
        }
        let s = self.session.read(cx);
        let signed_in = s.ready() && s.current_user.is_object();
        let backend = s.backend.clone();
        let Some(backend) = backend.filter(|_| signed_in) else {
            let title = t(
                "side_panel.empty.no_authenticated_user_snapshot_is_available",
                cx,
            );
            toast(ToastKind::Error, title, cx);
            return;
        };
        self.refreshing = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(|h| async move {
                    h.refresh_social_baseline()
                        .await
                        .map(|out| out.favorites_snapshot.map(|s| s.into_value()))
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.refreshing = false;
                match result {
                    Some(Ok(snapshot)) => {
                        panel.cooldown_until = Some(std::time::Instant::now() + REFRESH_COOLDOWN);
                        if let Some(snapshot) = snapshot {
                            panel.session.update(cx, |s, cx| {
                                s.apply_favorites_snapshot(&snapshot);
                                cx.notify();
                            });
                        }
                        let title = t(
                            "side_panel.success.friend_and_favorite_snapshots_refreshed",
                            cx,
                        );
                        toast(ToastKind::Success, title, cx);
                    }
                    other => {
                        let title: SharedString = match other {
                            Some(Err(message)) if !message.is_empty() => message.into(),
                            _ => t("component.side_panel.toast.failed_to_refresh_friends", cx),
                        };
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// What the settings popover draws, copied out of the panel so the
/// popover's content (built when it opens) owns it.
struct SettingsView {
    prefs: Prefs,
    extra: Extra,
    advanced_open: bool,
    refreshing: bool,
    groups: Vec<(String, String)>,
    selected: Vec<String>,
    favorites_loaded: bool,
}

/// `SidePanelSettingRow`: the label left, the control right.
fn setting_row(label: SharedString, control: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .text_size(px(text::SM))
        .child(div().min_w(px(0.)).child(label))
        .child(control)
}

fn settings_separator(p: &Palette) -> gpui::Div {
    div().h(px(1.)).w_full().bg(p.get("border"))
}

fn settings_heading(label: SharedString, p: &Palette, dim: bool) -> gpui::Div {
    div()
        .text_size(px(text::XS))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if dim {
            p.alpha("muted-foreground", 70.)
        } else {
            p.get("muted-foreground")
        })
        .child(label.to_uppercase())
}

/// `SortSelect`: None plus the seven methods; `disabled` while the sort
/// before it is empty.
fn sort_select(
    slot: usize,
    value: &str,
    disabled: bool,
    panel: &Entity<SidePanel>,
    cx: &App,
) -> gpui::Div {
    let mut options: Vec<SharedString> = vec![t("dialog.gallery_select.none", cx)];
    options.extend(SORT_OPTIONS.iter().map(|(_, key)| t(key, cx)));
    let selected = SORT_OPTIONS
        .iter()
        .position(|(m, _)| *m == value)
        .map_or(0, |i| i + 1);
    let panel = panel.clone();
    let select = Select::new(("side-sort", slot), options, selected, 264.)
        .small()
        .on_change(move |i, _, cx| {
            let method = i
                .checked_sub(1)
                .and_then(|i| SORT_OPTIONS.get(i))
                .map_or("", |(m, _)| *m);
            panel.update(cx, |p, cx| p.set_sort(slot, method, cx));
        });
    div()
        .relative()
        .when(disabled, |el| el.opacity(0.5))
        .child(select)
        .when(disabled, |el| {
            el.child(
                div()
                    .id(("side-sort-off", slot))
                    .absolute()
                    .size_full()
                    .top_0()
                    .left_0()
                    .occlude()
                    .cursor_not_allowed(),
            )
        })
}

/// `SidePanelSettingsPopover`'s content (`w-72 p-3`, `gap-2.5`).
fn settings_content(
    view: SettingsView,
    panel: Entity<SidePanel>,
    close: impl Fn(&mut Window, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let SettingsView {
        prefs,
        extra,
        advanced_open,
        refreshing,
        groups,
        selected,
        favorites_loaded,
    } = view;
    let max_h = (f32::from(window.viewport_size().height) - 96.).max(160.);

    let bool_row = |id: &'static str, label: &str, key: &'static str, value: bool, invert: bool| {
        let panel = panel.clone();
        setting_row(
            t(label, cx),
            Switch::new(id, value ^ invert).on_change(move |checked, _, cx| {
                panel.update(cx, |p, cx| p.set_bool(key, checked ^ invert, cx));
            }),
        )
    };

    let refresh_panel = panel.clone();
    let refresh = Button::new("side-panel-refresh", t("side_panel.refresh_tooltip", cx))
        .variant(ButtonVariant::Outline)
        .size(ButtonSize::Sm)
        .icon("refresh-cw")
        .loading(refreshing)
        .disabled(refreshing)
        .on_click({
            let close = close.clone();
            move |_, window, cx| {
                close(window, cx);
                refresh_panel.update(cx, |p, cx| p.refresh_friends(cx));
            }
        });

    let mut body = div()
        .id("side-panel-settings-body")
        .flex()
        .flex_col()
        .gap(px(10.))
        .max_h(px(max_h))
        .overflow_y_scroll()
        .child(div().flex().flex_col().child(refresh))
        .child(settings_separator(&p))
        .child(settings_heading(
            t("side_panel.settings.display", cx),
            &p,
            false,
        ))
        .child(bool_row(
            "side-panel-group-by-instance",
            "side_panel.settings.group_by_instance",
            "sidebarGroupByInstance",
            prefs.group_by_instance,
            false,
        ));
    if prefs.group_by_instance {
        body = body
            .child(bool_row(
                "side-panel-hide-friends-in-same-instance",
                "side_panel.settings.show_grouped_friends",
                "isHideFriendsInSameInstance",
                prefs.hide_friends_in_same_instance,
                true,
            ))
            .child(bool_row(
                "side-panel-same-instance-above-favorites",
                "side_panel.settings.same_instance_above_favorites",
                "isSameInstanceAboveFavorites",
                prefs.same_instance_above_favorites,
                false,
            ))
            .child(settings_separator(&p));
    }
    body = body
        .child(bool_row(
            "side-panel-split-favorite-friends",
            "side_panel.settings.split_favorite_friends",
            "isSidebarDivideByFriendGroup",
            extra.divide_by_group,
            false,
        ))
        .child(bool_row(
            "side-panel-compact-rows",
            "side_panel.settings.compact_rows",
            "sidebarCompactRows",
            prefs.compact_rows,
            false,
        ))
        .child(settings_separator(&p));

    // The Advanced toggle (`ChevronDown` rotates when open).
    let advanced_panel = panel.clone();
    let muted = p.get("muted-foreground");
    body = body.child(
        div()
            .id("side-panel-advanced")
            .flex()
            .items_center()
            .justify_between()
            .cursor_pointer()
            .text_size(px(text::XS))
            .font_weight(FontWeight::MEDIUM)
            .text_color(muted)
            .hover(|s| s.opacity(0.8))
            .child(t("side_panel.settings.advanced", cx).to_uppercase())
            .child(icon(
                if advanced_open {
                    "chevron-up"
                } else {
                    "chevron-down"
                },
                16.,
                muted,
            ))
            .on_click(move |_, _, cx| {
                advanced_panel.update(cx, |p, cx| {
                    p.advanced_open = !p.advanced_open;
                    cx.notify();
                });
            }),
    );

    if advanced_open {
        let sort = |slot: usize, cx: &App| {
            let disabled = slot > 0 && {
                let before = &extra.sorts[slot - 1];
                before.is_empty() || before == "None"
            };
            sort_select(slot, &extra.sorts[slot], disabled, &panel, cx)
        };
        let label = match selected
            .first()
            .and_then(|k| groups.iter().find(|(g, _)| g == k))
        {
            Some((_, name)) if selected.len() > 1 => format!("{name} +{}", selected.len() - 1),
            Some((_, name)) => name.clone(),
            None => String::new(),
        };
        let header: SharedString = if label.is_empty() {
            t("side_panel.settings.favorite_groups_placeholder", cx)
        } else {
            label.into()
        };
        let list = if groups.is_empty() {
            let text = if favorites_loaded {
                t("view.favorite.empty.no_favorite_groups_loaded", cx)
            } else {
                t("common.loading", cx)
            };
            div()
                .px(px(6.))
                .py(px(4.))
                .text_size(px(text::XS))
                .text_color(muted)
                .child(text)
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .children(groups.iter().map(|(key, name)| {
                    let (check_panel, label_panel, k1, k2) =
                        (panel.clone(), panel.clone(), key.clone(), key.clone());
                    let checked = selected.contains(key);
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(6.))
                        .py(px(4.))
                        .rounded(radius_md())
                        .text_size(px(text::XS))
                        .child(
                            Checkbox::new(SharedString::from(format!("side-fav-{key}")), checked)
                                .on_change(move |c, _, cx| {
                                    check_panel
                                        .update(cx, |p, cx| p.toggle_favorite_group(&k1, c, cx));
                                }),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("side-fav-label-{key}")))
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    label_panel.update(cx, |p, cx| {
                                        let now = p.resolved_groups(cx).contains(&k2);
                                        p.toggle_favorite_group(&k2, !now, cx)
                                    });
                                })
                                .child(name.clone()),
                        )
                }))
                .into_any_element()
        };
        let edit_panel = panel.clone();
        body = body
            .child(settings_heading(
                t("side_panel.settings.sorting", cx),
                &p,
                true,
            ))
            .child(sort(0, cx))
            .child(sort(1, cx))
            .child(sort(2, cx))
            .child(settings_separator(&p))
            .child(settings_heading(
                t("side_panel.settings.favorites_section", cx),
                &p,
                true,
            ))
            .child(
                div()
                    .rounded(radius_md())
                    .border_1()
                    .border_color(p.get("border"))
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(6.))
                            .border_b_1()
                            .border_color(p.get("border"))
                            .text_size(px(text::XS))
                            .text_color(muted)
                            .child(header),
                    )
                    .child(
                        div()
                            .id("side-fav-list")
                            .max_h(px(240.))
                            .overflow_y_scroll()
                            .p(px(4.))
                            .child(list),
                    ),
            )
            .when(extra.divide_by_group, |el| {
                el.child(
                    Button::new(
                        "side-panel-edit-group-order",
                        t("side_panel.settings.edit_group_order", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .disabled(groups.is_empty() || selected.is_empty())
                    .on_click(move |_, window, cx| {
                        edit_panel.update(cx, |p, cx| p.open_group_order(window, cx));
                    }),
                )
            });
    }
    body.into_any_element()
}

impl SidePanel {
    /// `SidePanelSelfHeader`: `ml-2 pt-4 pb-2 pl-2`, the user's avatar,
    /// name with a chevron, and the status description.
    fn self_header(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = theme(cx).palette().clone();
        let s = self.session.read(cx);
        let user = &s.current_user;
        let me = Friend::from_record(user, user.get("$presence").filter(|v| v.is_object()))?;
        let name_color = trust_color(me.trust, &s.preferences);
        let dot = user
            .get("$presence")
            .filter(|v| v.is_object())
            .and_then(|_| status_dot(&me.presence, &me.status, &p));
        let url = image_url(&me.icon_url, 64, &s.endpoint);
        let description = me.status_description.clone();
        let muted = p.get("content-tertiary");
        let hover = p.get("state-hover-surface");
        Some(
            div()
                .flex_none()
                .flex()
                .items_center()
                .ml(px(8.))
                .pt(px(16.))
                .pb(px(8.))
                .pl(px(8.))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w(px(0.))
                        .items_center()
                        .gap(px(10.))
                        .mr(px(6.))
                        .p(px(6.))
                        .rounded(px(10.))
                        .child(UserStatusAvatar::sized(url, 40.).dot(dot))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(0.))
                                .gap(px(2.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(2.))
                                        .min_w(px(0.))
                                        .text_color(muted)
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(text::SM))
                                                .line_height(px(20.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(name_color)
                                                .child(me.shown_name().to_string()),
                                        )
                                        .child(icon("chevron-down", 14., muted)),
                                )
                                .child(
                                    div()
                                        .h(px(16.))
                                        .truncate()
                                        .text_size(px(text::XS))
                                        .line_height(px(16.))
                                        .text_color(if description.is_empty() {
                                            p.get("content-disabled")
                                        } else {
                                            p.get("content-secondary")
                                        })
                                        .child(if description.is_empty() {
                                            t("component.friends_sidebar.modal.edit_status_description", cx).to_string()
                                        } else {
                                            description
                                        }),
                                ),
                        ),
                )
                // `SidePanelSelfAccountMenu`: `w-9`, a ghost `icon-sm`
                // `MoreHorizontal`.
                .child(
                    div().flex_none().flex().justify_center().w(px(36.)).child(Tooltip::new(
                        "self-more",
                        div()
                            .id("self-more-button")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(32.))
                            .rounded(radius_md())
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .child(icon("ellipsis", 16., p.get("muted-foreground"))),
                        t("side_panel.self_more_actions", cx),
                    )),
                )
                .into_any_element(),
        )
    }

    /// The tab rail: `w-9 py-1.5 gap-0.5`, the Friends tab (online count),
    /// Groups, the custom-tabs `+`, and the settings button at the bottom.
    fn rail(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let s = self.session.read(cx);
        let online = s
            .roster
            .friends
            .values()
            .filter(|f| f.presence.section() == roster::Section::Online)
            .count();
        let total = s.roster.friends.len();
        let groups = s.group_instance_count;
        let fg = p.get("foreground");
        let muted = p.get("muted-foreground");
        let hover = p.get("state-hover-surface");
        let tab = |id: &'static str,
                   icon_name: &'static str,
                   label: Option<String>,
                   active: bool,
                   tip: SharedString| {
            let button = div()
                .id(id)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .w_full()
                .py(px(6.))
                .rounded(radius_md())
                .cursor_pointer()
                .text_color(if active { fg } else { muted })
                .when(active, |el| el.bg(p.get("secondary")))
                .when(!active, |el| el.hover(move |s| s.bg(hover)))
                .child(icon(icon_name, 18., if active { fg } else { muted }))
                .when_some(label, |el, label| {
                    el.child(div().text_size(px(10.)).line_height(px(10.)).child(label))
                });
            Tooltip::new(id, button, tip)
                .side(Side::Left)
                .into_any_element()
        };
        let plus = div()
            .id("rail-plus")
            .flex()
            .items_center()
            .justify_center()
            .size(px(36.))
            .rounded(radius_md())
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(icon("plus", 16., muted));
        let panel = cx.entity();
        let view = {
            let s = self.session.read(cx);
            let groups = s.favorite_group_items.clone();
            let favorites_loaded = s.roster.loaded;
            SettingsView {
                prefs: self.prefs.clone(),
                extra: self.extra.clone(),
                advanced_open: self.advanced_open,
                refreshing: self.refreshing,
                selected: self.resolved_groups(cx),
                groups,
                favorites_loaded,
            }
        };
        let trigger = Tipped::new(
            "rail-settings-tip",
            Button::new("rail-settings", "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Icon)
                .icon("ellipsis")
                .loading(self.refreshing),
            t("side_panel.settings.display", cx),
        )
        .side(Side::Left);
        let settings = Popover::new("rail-settings-popover", trigger)
            .width(288.)
            .align(Align::End)
            .content(move |close, window, cx| {
                div().p(px(2.)).child(settings_content(
                    view,
                    panel,
                    move |w, c| close(w, c),
                    window,
                    cx,
                ))
            });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.))
            .w(px(36.))
            .py(px(6.))
            .child(tab(
                "rail-friends",
                "user-round",
                Some(online.to_string()),
                true,
                format!("{} {online}/{total}", t("side_panel.friends", cx)).into(),
            ))
            .child(tab(
                "rail-groups",
                "users-round",
                Some(groups.to_string()),
                false,
                format!("{} {groups}", t("side_panel.groups", cx)).into(),
            ))
            .child(
                Tooltip::new(
                    "rail-plus-tip",
                    plus,
                    t("side_panel.settings.custom_tabs.configure", cx),
                )
                .side(Side::Left),
            )
            .child(div().mt_auto().child(settings))
            .into_any_element()
    }
}

impl Render for SidePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_rows(cx);
        let p = theme(cx).palette().clone();
        let header = self.self_header(cx);

        let (rows, session, panel) = (
            self.rows.clone(),
            self.session.clone(),
            cx.entity().downgrade(),
        );
        let compact = self.prefs.compact_rows;
        let list_state = self.list.clone();
        let list = SidebarList::new("friends-list", &self.list, move |ix, window, cx| {
            let Some(row) = rows.borrow().get(ix).cloned() else {
                return div().into_any_element();
            };
            match row {
                Row::Section {
                    id,
                    title_key,
                    count,
                    open,
                } => {
                    let key = format!("section:{id}");
                    let focus = list_state.row_focus(&key, cx);
                    let panel = panel.clone();
                    sidebar_section(
                        SharedString::from(key),
                        t(title_key, cx),
                        count,
                        open,
                        ix == 0,
                        Some(focus),
                        move |next, _, cx| {
                            let _ =
                                panel.update(cx, |panel, cx| panel.toggle_section(id, next, cx));
                        },
                    )
                    .into_any_element()
                }
                Row::InstanceHeader {
                    location,
                    count,
                    current,
                } => {
                    let line = location_line(&location, "", &session, cx);
                    instance_header(line, count, current, cx).into_any_element()
                }
                Row::Friend {
                    id,
                    grouped,
                    section,
                } => {
                    let focus = list_state.row_focus(&format!("friend:{section}:{id}"), cx);
                    let s = session.read(cx);
                    let Some(friend) = s.roster.friends.get(&id).cloned() else {
                        return div().into_any_element();
                    };
                    let time = s.roster.location_times.get(&id);
                    let since = time.and_then(|t| t.since_ms);
                    let local = time
                        .filter(|t| t.source == "gameLog")
                        .map(|t| t.location.clone())
                        .unwrap_or_default();
                    friend_row(
                        &friend, grouped, compact, since, &local, focus, &session, window, cx,
                    )
                }
                Row::Skeleton => sidebar_skeleton(
                    ("friend-skeleton", ix),
                    SkeletonShape::Person { compact },
                    cx,
                )
                .into_any_element(),
                Row::Footer => sidebar_spacer().into_any_element(),
            }
        })
        .padding(0., 0., 0.);

        let empty_query = self.filter.read(cx).value().is_empty();
        let clear = {
            let filter = self.filter.clone();
            Button::new("side-filter-clear", "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconXs)
                .icon("x")
                .title(t("empty_state.clear_search", cx))
                .on_click(move |_, window, cx| {
                    filter.update(cx, |s, cx| s.set_value("", window, cx));
                })
        };
        let filter = TextInput::new(&self.filter)
            .compact(28., 13., 18.)
            .fill(p.get("surface-interactive"), p.get("border-subtle"))
            .map(|el| {
                if empty_query {
                    el.suffix(icon("search", 14., p.get("muted-foreground")))
                } else {
                    el.suffix(clear)
                }
            });
        let filter_state = self.filter.clone();
        let filter = div()
            .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    filter_state.update(cx, |s, cx| s.set_value("", window, cx));
                }
            })
            .child(filter);

        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .children(header)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.))
                    .min_w(px(0.))
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .min_h(px(0.))
                            .overflow_hidden()
                            .pb(px(8.))
                            .pl(px(8.))
                            .child(
                                div()
                                    .flex_none()
                                    .pt(px(4.))
                                    .pr(px(6.))
                                    .pb(px(8.))
                                    .pl(px(2.))
                                    .child(filter),
                            )
                            .child(div().flex_1().min_h(px(0.)).w(relative(1.)).child(list)),
                    )
                    .child(self.rail(cx)),
            )
    }
}
