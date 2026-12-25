//! `SidePanel`: the friends panel right of the workspace. The signed-in
//! user's header (`SidePanelSelfHeader`), the filter field, the friends
//! list (`FriendsSidebar`: favourites, same instance, online, active,
//! offline) and the tab rail.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{
    div, prelude::*, relative, Animation, AnimationExt, AnyElement, App, ClickEvent, Context,
    ElementId, Entity, FocusHandle, FontWeight, KeyDownEvent, SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_native_kit::components::{
    icon, tab_stop_with, Button, ButtonSize, ButtonVariant, Checkbox, Ring, Switch,
};
use vrcx_0_native_kit::dates::{time_to_text, TimeUnitLabels};
use vrcx_0_native_kit::i18n::{current_locale, t, t_count};
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::overlay::{Align, ContextMenu, Popover, Select, Side, Tipped, Tooltip};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::sidebar_list::{
    instance_header, sidebar_message, sidebar_section, sidebar_skeleton, sidebar_spacer,
    SidebarList, SkeletonShape,
};
use vrcx_0_native_kit::theme::{radius_md, text, theme, Palette};
use vrcx_0_native_kit::virtual_list::VirtualListState;

use crate::dialogs::side_panel_group_order;
use crate::entity::actions::toast;
use crate::entity::decorations::{profile_avatar_frame, profile_nameplate};
use crate::entity::location::{access_label, region_badge};
use crate::entity::user::{image_url, status_dot, trust_color, UserStatusAvatar};
use crate::entity::UserHoverCard;
use crate::revisions::{ConfigSeen, Seen, Topic};
use crate::roster::{self, Friend, Kind, LocationTime, Place, Prefs, Row};
use crate::session::Session;
use crate::settings::fields::locale_changed;
use crate::sidepanel_groups::GroupsTab;
use crate::sidepanel_tabs::{self as tabs, TabItem, TabKind, WorldRooms, WorldRoomsTab};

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
                "Sort Private to Bottom".into(),
                "Sort by Status".into(),
                "Sort Alphabetically".into(),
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
    rows: Rc<RefCell<Vec<PanelRow>>>,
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
    built: Option<(u64, u64, String, String, String)>,
    /// `sidebarTabStore.activeTab`.
    active_tab: String,
    /// `sidebarTabLayout` (the config key), once read.
    layout: Vec<TabItem>,
    layout_requested: bool,
    /// Writes of the layout by others (the world dialog's pin).
    layout_seen: ConfigSeen,
    /// The language the filter's placeholder was set in.
    locale: &'static str,
    /// The Groups tab and the world-rooms tabs (made on first use), and the
    /// world profiles they and the rail read.
    groups: Option<Entity<GroupsTab>>,
    /// Who the Groups tab last refreshed instances for, and when.
    groups_refreshed: Option<(SharedString, std::time::Instant)>,
    world_tabs: HashMap<String, Entity<WorldRoomsTab>>,
    world_rooms: WorldRooms,
    /// Worlds edited in their dialog.
    worlds_seen: Seen,
    models: Rc<RefCell<RowModels>>,
    counts: RosterCounts,
    pulses: Pulses,
    _subs: Vec<Subscription>,
}

/// The status dots are drawn without a session to read: the panel, which
/// lives as long as the app, passes the preference on.
fn sync_status_shapes(session: &Entity<Session>, cx: &mut App) {
    let on = session
        .read(cx)
        .pref_bool("accessibleStatusIndicators", false);
    crate::entity::user::set_accessible_status(on, cx);
}

impl SidePanel {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = input_state(&t("side_panel.filter_friends", cx), "", window, cx);
        let subs = vec![
            cx.observe(&session, |panel, session, cx| {
                sync_status_shapes(&session, cx);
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
            active_tab: tabs::FRIENDS.into(),
            layout: tabs::default_layout(),
            layout_requested: false,
            layout_seen: ConfigSeen::new(&[tabs::LAYOUT_KEY]),
            locale: current_locale(cx),
            groups: None,
            groups_refreshed: None,
            world_tabs: Default::default(),
            world_rooms: WorldRooms::default(),
            worlds_seen: Seen::new(Topic::Worlds),
            models: Rc::default(),
            counts: RosterCounts::default(),
            pulses: Pulses::default(),
            _subs: subs,
        };
        this.load_prefs(cx);
        sync_status_shapes(&this.session, cx);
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
                            .config_bool("isHideFriendsInSameInstance", false),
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
            self.session.update(cx, |s, cx| {
                s.set_config(vec![(key, stored.to_string())], cx)
            });
        }
        cx.notify();
    }

    /// Rebuilds the rows when the roster, prefs, filter or location changed.
    fn sync_rows(&mut self, cx: &mut Context<Self>) {
        let query = self.filter.read(cx).value().to_string();
        let s = self.session.read(cx);
        // A favourite tab's rows come from its source groups.
        let sources = self.active_collection();
        let tab = match &sources {
            Some(sources) => format!("{}|{}", self.active_tab, sources.join(",")),
            // The split favourites' headers: groups renamed, or the language.
            None if self.extra.divide_by_group => format!(
                "{}|{:?}|{}",
                tabs::FRIENDS,
                s.favorite_group_items,
                current_locale(cx)
            ),
            None => tabs::FRIENDS.to_string(),
        };
        let key = (
            s.roster_revision,
            self.prefs_rev,
            query.clone(),
            s.current_location.clone(),
            tab.clone(),
        );
        if self.built.as_ref() == Some(&key) {
            return;
        }
        let rows: Vec<PanelRow> = match &sources {
            Some(sources) => {
                tabs::collection_rows(&s.roster, sources, &self.prefs, &query, &s.current_location)
                    .0
                    .into_iter()
                    .map(PanelRow::Row)
                    .collect()
            }
            None => {
                let rows = roster::build_rows(&s.roster, &self.prefs, &query, &s.current_location);
                if self.extra.divide_by_group {
                    let groups = section_groups(
                        &s.favorite_group_items,
                        &self.resolved_groups(cx),
                        &self.extra.group_order,
                    );
                    split_favorites(
                        rows,
                        &groups,
                        &s.roster,
                        t("side_panel.favorite", cx).to_string(),
                    )
                } else {
                    rows.into_iter().map(PanelRow::Row).collect()
                }
            }
        };
        let keys = rows
            .iter()
            .enumerate()
            .map(|(i, r)| panel_row_key(i, r))
            .collect();
        *self.rows.borrow_mut() = rows;
        self.list.set_rows(keys, format!("friends:{tab}"));
        self.built = Some(key);
    }

    /// The source groups of the active favourite-collection tab.
    fn active_collection(&self) -> Option<Vec<String>> {
        self.layout.iter().find_map(|item| match &item.kind {
            TabKind::Favorites { sources, .. } if item.id == self.active_tab => {
                Some(sources.clone())
            }
            _ => None,
        })
    }

    /// `hydrateSidebarTabLayout`: reads `sidebarTabLayout` once the backend
    /// is up.
    fn ensure_layout(&mut self, cx: &mut Context<Self>) {
        if self.layout_requested {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.layout_requested = true;
        cx.spawn(async move |this, cx| {
            let stored = backend
                .call(|h| h.config_string(tabs::LAYOUT_KEY, "[]"))
                .await;
            if let Some(stored) = stored {
                let _ = this.update(cx, |panel, cx| {
                    panel.layout =
                        tabs::written_layout(cx).unwrap_or_else(|| tabs::normalize_str(&stored));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Takes the layout another view wrote. Call it before changing
    /// `self.layout`, so an older copy is never stored over a newer one.
    fn sync_layout(&mut self, cx: &App) {
        if self.layout_seen.changed() {
            if let Some(layout) = tabs::written_layout(cx) {
                self.layout = layout;
            }
        }
    }

    /// `saveSidebarTabLayout`.
    fn save_layout(&mut self, layout: Vec<TabItem>, cx: &mut Context<Self>) {
        self.layout = tabs::normalize(&layout);
        tabs::write_layout(&self.session, &self.layout, cx);
        self.layout_seen.mark();
        cx.notify();
    }

    /// `setTabVisibilityFromMenu`: Friends stays visible; Groups and the
    /// custom tabs follow `visible`.
    fn set_tab_visible(&mut self, id: &str, visible: bool, cx: &mut Context<Self>) {
        self.sync_layout(cx);
        let layout = self
            .layout
            .iter()
            .cloned()
            .map(|mut item| {
                if item.is_friends() {
                    item.visible = true;
                } else if item.id == id {
                    item.visible = visible;
                }
                item
            })
            .collect();
        self.save_layout(layout, cx);
    }

    /// `setActiveTab`: a tab starts with an empty filter; the Groups tab
    /// asks for fresh instances (`useSidePanelActiveTab`).
    fn set_active_tab(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab == id {
            return;
        }
        self.active_tab = id.to_string();
        self.apply_placeholder(window, cx);
        self.filter.update(cx, |s, cx| s.set_value("", window, cx));
        if id == tabs::GROUPS {
            if let Some(groups) = &self.groups {
                groups.update(cx, |g, cx| g.load_saved(cx));
            }
            let user_id = self.session.read(cx).user_id.clone();
            let recent = self.groups_refreshed.as_ref().is_some_and(|(id, at)| {
                *id == user_id && at.elapsed() < std::time::Duration::from_secs(60)
            });
            let backend = self.session.read(cx).backend.clone();
            if let Some(backend) = backend.filter(|_| !recent) {
                self.groups_refreshed = Some((user_id, std::time::Instant::now()));
                cx.background_spawn(async move {
                    let _ = backend
                        .call_async(|h| async move { h.refresh_runtime_group_instances().await })
                        .await;
                })
                .detach();
            }
        }
        cx.notify();
    }

    /// The filter placeholder of the active tab.
    fn apply_placeholder(&self, window: &mut Window, cx: &mut Context<Self>) {
        let key = if self.active_tab == tabs::GROUPS {
            "side_panel.filter_groups"
        } else if self
            .layout
            .iter()
            .any(|i| i.id == self.active_tab && matches!(i.kind, TabKind::WorldRooms { .. }))
        {
            "side_panel.filter_instances"
        } else {
            "side_panel.filter_friends"
        };
        let text = t(key, cx);
        self.filter
            .update(cx, |s, cx| s.set_placeholder(text, window, cx));
    }

    /// `onOpenCustomTabsDialog`.
    fn open_custom_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_layout(cx);
        // What the dialog's draft started from.
        let base = self.layout.clone();
        let groups = self.session.read(cx).favorite_group_items.clone();
        let panel = cx.entity().downgrade();
        crate::dialogs::side_panel_tabs::open(
            self.layout.clone(),
            groups,
            self.session.clone(),
            self.world_rooms.clone(),
            Rc::new(move |layout, cx| {
                let _ = panel.update(cx, |panel, cx| {
                    panel.sync_layout(cx);
                    let layout = tabs::merge_layout(&base, &layout, &panel.layout);
                    panel.save_layout(layout, cx);
                });
            }),
            window,
            cx,
        );
    }
}

/// A row of the friends list: the roster's, or one of the split favourites.
#[derive(Clone, Debug, PartialEq)]
enum PanelRow {
    Row(Row),
    /// `favorite-group-header`; `key` is the group's.
    GroupHeader {
        key: String,
        label: String,
        count: usize,
    },
    /// A favourite under one of its groups.
    GroupFriend {
        key: String,
        id: String,
    },
}

fn panel_row_key(ix: usize, row: &PanelRow) -> SharedString {
    match row {
        PanelRow::Row(row) => row_key(ix, row),
        PanelRow::GroupHeader { key, .. } => format!("favorite-group:{key}").into(),
        // The group is part of the id: a friend may be in two.
        PanelRow::GroupFriend { key, id } => format!("friend:favorites:{key}:{id}").into(),
    }
}

/// `favoriteGroupSections`' order: the selected remote groups (those in the
/// stored order first, the rest by label), then the selected local ones
/// (those in the order first, the rest as they are).
fn section_groups(
    items: &[(String, String)],
    selected: &[String],
    order: &[String],
) -> Vec<(String, String)> {
    let position = |key: &str| order.iter().position(|k| k == key);
    let mut groups: Vec<(String, String)> = items
        .iter()
        .filter(|(key, _)| selected.contains(key))
        .cloned()
        .collect();
    groups.sort_by(|(a, a_label), (b, b_label)| {
        let local = a.starts_with("local:");
        local
            .cmp(&b.starts_with("local:"))
            .then_with(|| match (position(a), position(b)) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) if local => std::cmp::Ordering::Equal,
                (None, None) => roster::locale_compare(a_label, b_label),
            })
    });
    groups
}

/// `buildFavoriteRows` with the list split: the favourites section's rows
/// under a header per group, in the order they came; a favourite in no
/// group goes under `ungrouped` at the end.
fn split_favorites(
    rows: Vec<Row>,
    groups: &[(String, String)],
    roster: &roster::Roster,
    ungrouped: String,
) -> Vec<PanelRow> {
    let is_favorite =
        |row: &Row| matches!(row, Row::Friend { section, .. } if *section == "favorites");
    let favorites: Vec<&str> = rows
        .iter()
        .filter_map(|row| match row {
            Row::Friend { id, section, .. } if *section == "favorites" => Some(id.as_str()),
            _ => None,
        })
        .collect();
    let mut split = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let push = |split: &mut Vec<PanelRow>, key: &str, label: &str, ids: &[&str]| {
        if ids.is_empty() {
            return;
        }
        split.push(PanelRow::GroupHeader {
            key: key.to_string(),
            label: label.to_string(),
            count: ids.len(),
        });
        split.extend(ids.iter().map(|id| PanelRow::GroupFriend {
            key: key.to_string(),
            id: id.to_string(),
        }));
    };
    for (key, label) in groups {
        let members: HashSet<&str> = match key.strip_prefix("local:") {
            Some(id) => roster.local_favorites.get(id),
            None => roster.favorite_groups.get(key),
        }
        .into_iter()
        .flatten()
        .map(|id| id.trim())
        .collect();
        let ids: Vec<&str> = favorites
            .iter()
            .copied()
            .filter(|id| members.contains(id))
            .collect();
        seen.extend(ids.iter().copied());
        push(&mut split, key, label, &ids);
    }
    let rest: Vec<&str> = favorites
        .iter()
        .copied()
        .filter(|id| !seen.contains(id))
        .collect();
    push(&mut split, "ungrouped", &ungrouped, &rest);

    let mut out = Vec::new();
    for row in &rows {
        if is_favorite(row) {
            // The whole split list takes the first favourite's place.
            out.append(&mut split);
        } else {
            out.push(PanelRow::Row(row.clone()));
        }
    }
    out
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

/// The friends whose "just came online" moment has a redraw waiting at its
/// end, so the frames drawn meanwhile do not each start another.
type Pulses = Rc<RefCell<HashSet<String>>>;

/// Counts of the roster the rail draws, kept until the roster or the
/// favourites change.
#[derive(Default)]
struct RosterCounts {
    revision: u64,
    online: Option<usize>,
    /// By source groups ([`tabs::collection_count`]).
    collections: HashMap<Vec<String>, usize>,
}

impl RosterCounts {
    fn sync(&mut self, revision: u64) {
        if self.revision != revision {
            *self = Self {
                revision,
                ..Self::default()
            };
        }
    }

    fn online(&mut self, session: &Session) -> usize {
        self.sync(session.roster_revision);
        *self.online.get_or_insert_with(|| {
            session
                .roster
                .friends
                .values()
                .filter(|f| f.presence.section() == roster::Section::Online)
                .count()
        })
    }

    fn collection(&mut self, sources: &[String], session: &Session) -> usize {
        self.sync(session.roster_revision);
        if let Some(count) = self.collections.get(sources) {
            return *count;
        }
        let count = tabs::collection_count(sources, &session.roster);
        self.collections.insert(sources.to_vec(), count);
        count
    }
}

/// What a friend's row draws of the roster, worked out once per change.
struct RowModel {
    friend: Friend,
    name: SharedString,
    description: SharedString,
    /// The friend's entry in `location_times` this was made from.
    time: Option<LocationTime>,
    /// `resolveFriendRowLocationState`: where the friend is, by our game's
    /// log when it knows, else by the API.
    location: String,
    from_game_log: bool,
    traveling: bool,
    /// `location`, or where a traveling friend is going when known.
    place: Place,
}

impl RowModel {
    fn new(friend: &Friend, time: Option<&LocationTime>) -> Self {
        let local = time
            .filter(|t| t.source == "gameLog")
            .map(|t| t.location.as_str())
            .unwrap_or_default();
        let from_game_log = !local.is_empty();
        let location = if from_game_log {
            local.to_string()
        } else if friend.presence.kind == Kind::Active {
            String::new()
        } else {
            friend.presence.location_tag(false, false)
        };
        let traveling = location == "traveling";
        let going_to = if traveling {
            friend.presence.traveling_tag()
        } else {
            String::new()
        };
        Self {
            name: friend.shown_name().to_string().into(),
            description: friend.status_description.clone().into(),
            friend: friend.clone(),
            time: time.cloned(),
            from_game_log,
            traveling,
            place: Place::parse(location_target(&location, &going_to)),
            location,
        }
    }
}

/// The [`RowModel`]s of the rows drawn lately, by friend.
#[derive(Default)]
struct RowModels {
    revision: u64,
    models: HashMap<String, Rc<RowModel>>,
}

impl RowModels {
    /// Far more than are on screen at once.
    const MAX: usize = 256;

    fn get(&mut self, id: &str, session: &Session) -> Option<Rc<RowModel>> {
        if self.revision != session.roster_revision {
            self.revision = session.roster_revision;
            self.models.clear();
        }
        // The times that come with the startup snapshot leave the revision
        // as it was, so an entry is also checked against its friend's time.
        let time = session.roster.location_times.get(id);
        if let Some(model) = self.models.get(id) {
            if model.time.as_ref() == time {
                return Some(model.clone());
            }
        }
        let model = Rc::new(RowModel::new(session.roster.friends.get(id)?, time));
        if self.models.len() >= Self::MAX {
            self.models.clear();
        }
        self.models.insert(id.to_string(), model.clone());
        Some(model)
    }
}

/// The location a line shows: where a traveling friend is going when known.
fn location_target<'a>(tag: &'a str, traveling_to: &'a str) -> &'a str {
    if tag == "traveling" && !traveling_to.is_empty() {
        traveling_to
    } else {
        tag
    }
}

/// `StaticSidebarLocation` / `getLocationText`: the region badge, then
/// "World · Access", "Private", "Traveling" or "Offline" (age-gated
/// instances: a lock and "Age restricted").
pub(crate) fn location_line(
    tag: &str,
    traveling_to: &str,
    session: &Entity<Session>,
    cx: &mut App,
) -> AnyElement {
    let place = Place::parse(location_target(tag, traveling_to));
    place_line(&place, tag == "traveling", session, cx)
}

/// [`location_line`] for a location already parsed.
fn place_line(
    place: &Place,
    traveling: bool,
    session: &Entity<Session>,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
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
        .when(traveling, |el| {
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
    row_id: SharedString,
    model: &Rc<RowModel>,
    grouped: bool,
    compact: bool,
    pulses: &Pulses,
    focus: FocusHandle,
    session: &Entity<Session>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let friend = &model.friend;
    let s = session.read(cx);
    let endpoint = s.endpoint.clone();
    let name_color = trust_color(friend.trust, &s.preferences);
    let show_frame = s.pref_bool("showSidebarAvatarFrame", true);
    let show_nameplate = s.pref_bool("showSidebarNameplate", true);
    let recently = s.recently_online(&friend.id);

    // `resolveFriendRowLocationState`.
    let presence = &friend.presence;
    let traveling = model.traveling;
    let pending_offline = presence.kind == Kind::PendingOffline;
    let active_or_offline = matches!(
        presence.section(),
        roster::Section::Active | roster::Section::Offline
    ) && !model.from_game_log;
    let timer = grouped && !active_or_offline;
    let show_location = !model.location.is_empty()
        && !pending_offline
        && !timer
        && (!active_or_offline || model.place.is_real_instance || traveling);

    let subline: Option<AnyElement> = if timer {
        let since_ms = model.time.as_ref().and_then(|t| t.since_ms);
        Some(location_timer(since_ms, traveling, &p))
    } else if show_location {
        Some(place_line(&model.place, traveling, session, cx))
    } else {
        let text = if pending_offline {
            t("side_panel.pending_offline", cx)
        } else {
            model.description.clone()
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
    let hovered = window.use_keyed_state(
        SharedString::from(format!("{row_id}-deco-hover")),
        cx,
        |_, _| false,
    );
    if let Some(left) = recently.filter(|_| pulses.borrow_mut().insert(friend.id.clone())) {
        let (session, pulses, id) = (session.downgrade(), pulses.clone(), friend.id.clone());
        cx.spawn(async move |cx| {
            cx.background_executor().timer(left).await;
            // A moment that began again meanwhile gets its own redraw.
            pulses.borrow_mut().remove(&id);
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
                if *hovered.read(cx) {
                    p.get("vrcx-0-main-content-surface").blend(hover)
                } else {
                    p.get("vrcx-0-main-content-surface")
                },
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
        .debug_selector(|| row_id.to_string())
        .relative()
        .on_hover(move |over, _, cx| {
            hovered.update(cx, |h, cx| {
                if *h != *over {
                    *h = *over;
                    cx.notify();
                }
            })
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
                        .child(model.name.clone()),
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
            let model = model.clone();
            move |_: &ClickEvent, window, cx| open_row(&model, window, cx)
        });
    // Focusable for the arrow keys; Enter opens the profile.
    let open: vrcx_0_native_kit::components::Activate = {
        let model = model.clone();
        Rc::new(move |window, cx| open_row(&model, window, cx))
    };
    let row = tab_stop_with(
        row,
        focus,
        Ring::standard(&p),
        radius_md(),
        Some(open),
        window,
    );
    let row = if pending_offline {
        pending_offline_blink(
            SharedString::from(format!("{row_id}-pending-blink")),
            row,
            session,
            cx,
        )
    } else {
        row.into_any_element()
    };
    // `FriendActionItems` on right click.
    let row = {
        let (model, sess) = (model.clone(), session.clone());
        ContextMenu::deferred(
            SharedString::from(format!("{row_id}-menu")),
            row,
            move |_, cx| {
                crate::entity::friend_actions::friend_menu(
                    &model.friend.id,
                    &model.name,
                    &model.location,
                    &sess,
                    cx,
                )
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

/// Opens the profile of a row's friend.
fn open_row(model: &RowModel, window: &mut Window, cx: &mut App) {
    let target = (model.friend.id.clone(), model.name.to_string());
    crate::entity::actions::open_user(target, window, cx)
}

/// `PENDING_OFFLINE_BLINK` (`usePendingOfflineBlink`): `dimBlink(child,
/// { opacity: .6, halfCycles: 5, halfCycleMs: 650 })`, ease-in-out
/// alternating, resting at the dimmed 0.6 (`[data-pending-offline] >
/// :not([data-dim-exempt])`). Skipped under `reduce-effects`
/// (`reducedMotionAndBlur`); the caller keeps its static 0.6 then.
pub(crate) fn pending_offline_blink<E>(
    id: impl Into<ElementId>,
    el: E,
    session: &Entity<Session>,
    cx: &App,
) -> AnyElement
where
    E: Styled + IntoElement + 'static,
{
    const OPACITY: f32 = 0.6;
    const HALF_CYCLES: u32 = 5;
    const HALF_CYCLE_MS: u64 = 650;
    if session.read(cx).pref_bool("reducedMotionAndBlur", false) {
        return el.into_any_element();
    }
    el.with_animation(
        id,
        Animation::new(std::time::Duration::from_millis(
            HALF_CYCLE_MS * u64::from(HALF_CYCLES),
        )),
        |el, delta| {
            let half = (delta * HALF_CYCLES as f32).min(HALF_CYCLES as f32);
            let index = (half.floor() as u32).min(HALF_CYCLES - 1);
            let eased = gpui::ease_in_out(half - index as f32);
            let dim = 1. - OPACITY;
            el.opacity(if index.is_multiple_of(2) {
                1. - eased * dim
            } else {
                OPACITY + eased * dim
            })
        },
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
        self.session.update(cx, |s, cx| s.set_config(entries, cx));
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

/// `SidebarAutoHideSetting`: only in sidebar window mode, where the
/// platform docks the window to the screen edge.
fn auto_hide_row(p: &Palette, cx: &mut App) -> Option<gpui::Div> {
    use crate::platform::sidebar_mode;
    let state = sidebar_mode::auto_hide_state();
    if !sidebar_mode::sidebar_mode(cx) || !state.supported {
        return None;
    }
    let description = t(
        if state.failed {
            "side_panel.settings.auto_hide.paused"
        } else {
            "side_panel.settings.auto_hide.description"
        },
        cx,
    );
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(setting_row(
                t("side_panel.settings.auto_hide.label", cx),
                Switch::new("sidebar-auto-hide", state.enabled)
                    .disabled(!state.hydrated)
                    .on_change(|checked, _, cx| {
                        sidebar_mode::set_auto_hide_enabled(checked, cx, |result, cx| {
                            if result.is_err() {
                                toast(
                                    ToastKind::Error,
                                    t("side_panel.settings.auto_hide.save_failed", cx),
                                    cx,
                                );
                            }
                            cx.refresh_windows();
                        });
                    }),
            ))
            .child(
                div()
                    .text_size(px(text::XS))
                    .text_color(p.get("muted-foreground"))
                    .child(description),
            ),
    )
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
    // `SortSelect placeholder`: the first slot's own, then "Then by".
    let placeholder = match slot {
        0 => t(
            "view.settings.appearance.side_panel.sorting.placeholder",
            cx,
        ),
        1 => t("side_panel.settings.sort_secondary", cx),
        _ => t("side_panel.settings.sort_tertiary", cx),
    };
    let select = Select::new(("side-sort", slot), options, selected, 264.)
        .small()
        .placeholder(placeholder)
        .disabled(disabled)
        .on_change(move |i, _, cx| {
            let method = i
                .checked_sub(1)
                .and_then(|i| SORT_OPTIONS.get(i))
                .map_or("", |(m, _)| *m);
            panel.update(cx, |p, cx| p.set_sort(slot, method, cx));
        });
    div().relative().child(select)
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
    let max_h = (css(window.viewport_size().height) - 96.).max(160.);

    let auto_hide = auto_hide_row(&p, cx);
    let (smooth_scroll, smooth_glide) =
        vrcx_0_native_kit::smooth_scroll::smooth_parts("side-panel-settings-body", window, cx);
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
        .on_click(move |_, window, cx| {
            close(window, cx);
            refresh_panel.update(cx, |p, cx| p.refresh_friends(cx));
        });

    let mut body = div()
        .id("side-panel-settings-body")
        .flex()
        .flex_col()
        .gap(px(10.))
        .max_h(px(max_h))
        .overflow_y_scroll()
        .track_scroll(&smooth_scroll)
        .child(smooth_glide)
        .child(div().flex().flex_col().child(refresh))
        .child(settings_separator(&p))
        .child(settings_heading(
            t("side_panel.settings.display", cx),
            &p,
            false,
        ))
        .children(auto_hide)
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
                            .smooth_scroll_y(window, cx)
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
    /// The visible tabs of the layout, and the active one among them
    /// (`useSidePanelTabData`: the first tab when the active one is gone).
    fn visible_tabs(&self) -> Vec<TabItem> {
        tabs::visible_tabs(&self.layout)
    }

    fn settings_view(&self, cx: &App) -> SettingsView {
        let s = self.session.read(cx);
        SettingsView {
            prefs: self.prefs.clone(),
            extra: self.extra.clone(),
            advanced_open: self.advanced_open,
            refreshing: self.refreshing,
            selected: self.resolved_groups(cx),
            groups: s.favorite_group_items.clone(),
            favorites_loaded: s.roster.loaded,
        }
    }

    /// The tab rail: `w-9 py-1.5 gap-0.5`, a tab per visible layout item
    /// (Friends with the online count, Groups, favourite collections and
    /// world rooms), the custom-tabs `+`, and the settings button at the
    /// bottom. Right click a tab to hide it or configure the tabs.
    fn rail(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let (online, total, groups) = {
            let s = self.session.read(cx);
            (
                self.counts.online(s),
                s.roster.friends.len(),
                s.group_instance_count,
            )
        };
        let fg = p.get("foreground");
        let muted = p.get("muted-foreground");
        let hover = p.get("state-hover-surface");
        let panel_weak = cx.entity().downgrade();
        let mut tab_els: Vec<AnyElement> = Vec::new();
        for item in self.visible_tabs() {
            let active = item.id == self.active_tab;
            let color = if active { fg } else { muted };
            let label = item.label(cx);
            let glyph = || icon(&tabs::glyph(&item.icon), 18., color).into_any_element();
            let (content, tip): (AnyElement, SharedString) = match &item.kind {
                TabKind::Friends => (
                    rail_content(glyph(), Some(online.to_string())),
                    format!("{label} {online}/{total}").into(),
                ),
                TabKind::Groups => (
                    rail_content(glyph(), Some(groups.to_string())),
                    format!("{label} {groups}").into(),
                ),
                TabKind::Favorites { sources, .. } => {
                    let count = self.counts.collection(sources, self.session.read(cx));
                    (
                        rail_content(glyph(), Some(count.to_string())),
                        format!("{label} {count}").into(),
                    )
                }
                TabKind::WorldRooms { world_id, .. } => {
                    let session = self.session.clone();
                    let cover = self.world_rooms.cover(world_id, 18., &session, cx);
                    let count = self.world_rooms.count(world_id, &session, cx);
                    (
                        rail_content(cover, count.map(|n| n.to_string())),
                        label.into(),
                    )
                }
            };
            let id = SharedString::from(format!("rail-tab-{}", item.id));
            let click_id = item.id.clone();
            let click_panel = panel_weak.clone();
            let button = div()
                .id(id.clone())
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .w_full()
                .py(px(6.))
                .rounded(radius_md())
                .cursor_pointer()
                .text_color(color)
                .when(active, |el| el.bg(p.get("secondary")))
                .when(!active, |el| el.hover(move |s| s.bg(hover)))
                .child(content)
                .on_click(move |_, window, cx| {
                    let _ = click_panel
                        .update(cx, |panel, cx| panel.set_active_tab(&click_id, window, cx));
                });
            // `ContextMenuContent`: hide (not Friends), then Customize tabs.
            let menu_panel = panel_weak.clone();
            let (hide_id, hide_key, can_hide) = (
                item.id.clone(),
                if item.kind == TabKind::Groups {
                    "side_panel.settings.custom_tabs.hide_groups"
                } else {
                    "side_panel.settings.custom_tabs.hide_tab"
                },
                !item.is_friends(),
            );
            let button = ContextMenu::deferred(
                SharedString::from(format!("rail-tab-menu-{}", item.id)),
                button,
                move |_, cx| {
                    use vrcx_0_native_kit::overlay::{MenuEntry, MenuItem};
                    let mut entries: Vec<MenuEntry> = Vec::new();
                    if can_hide {
                        let (panel, id) = (menu_panel.clone(), hide_id.clone());
                        entries.push(
                            MenuItem::new(t(hide_key, cx))
                                .icon("eye-off")
                                .on_select(move |_, cx| {
                                    let _ =
                                        panel.update(cx, |p, cx| p.set_tab_visible(&id, false, cx));
                                })
                                .into(),
                        );
                        entries.push(MenuEntry::Separator);
                    }
                    let panel = menu_panel.clone();
                    entries.push(
                        MenuItem::new(t("side_panel.settings.custom_tabs.configure", cx))
                            .icon("sliders-horizontal")
                            .on_select(move |window, cx| {
                                let _ = panel.update(cx, |p, cx| p.open_custom_tabs(window, cx));
                            })
                            .into(),
                    );
                    entries
                },
            )
            .width(176.);
            tab_els.push(
                Tooltip::new(id, button, tip)
                    .side(Side::Left)
                    .into_any_element(),
            );
        }
        let plus_panel = panel_weak;
        let plus = div()
            .id("rail-plus")
            .flex()
            .items_center()
            .justify_center()
            .size(px(36.))
            .rounded(radius_md())
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(icon("plus", 16., muted))
            .on_click(move |_, window, cx| {
                let _ = plus_panel.update(cx, |p, cx| p.open_custom_tabs(window, cx));
            });
        let panel = cx.entity();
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
                let view = panel.read(cx).settings_view(cx);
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
            .children(tab_els)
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

/// `FavoriteGroupHeaderRow`: "label - count".
fn favorite_group_header(label: &str, count: usize, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    div()
        .w_full()
        .px(px(6.))
        .py(px(4.))
        .truncate()
        .text_size(px(text::XS))
        .line_height(px(text::XS_LINE))
        .text_color(p.get("muted-foreground"))
        .child(format!("{label} - {count}"))
        .into_any_element()
}

/// A rail tab's icon (or cover) over its count (`text-[10px]`).
fn rail_content(glyph: AnyElement, count: Option<String>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(2.))
        .child(glyph)
        .when_some(count, |el, count| {
            el.child(div().text_size(px(10.)).line_height(px(10.)).child(count))
        })
        .into_any_element()
}

impl Render for SidePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_layout(cx);
        self.sync_layout(cx);
        if self.worlds_seen.changed() {
            self.world_rooms.expire();
        }
        if locale_changed(&mut self.locale, cx) {
            self.apply_placeholder(window, cx);
        }
        // The first visible tab when the active one is hidden or gone.
        let visible = self.visible_tabs();
        if !visible.iter().any(|t| t.id == self.active_tab) {
            if let Some(first) = visible.first() {
                let id = first.id.clone();
                self.set_active_tab(&id, window, cx);
            }
        }
        let active_kind = visible
            .iter()
            .find(|t| t.id == self.active_tab)
            .map(|t| t.kind.clone());
        self.sync_rows(cx);
        let p = theme(cx).palette().clone();
        let header = crate::sidepanel_self::header(&self.session, window, cx);

        let (rows, session, panel, models, pulses) = (
            self.rows.clone(),
            self.session.clone(),
            cx.entity().downgrade(),
            self.models.clone(),
            self.pulses.clone(),
        );
        let compact = self.prefs.compact_rows;
        let list_state = self.list.clone();
        let list = SidebarList::new("friends-list", &self.list, move |ix, window, cx| {
            let Some(row) = rows.borrow().get(ix).cloned() else {
                return div().into_any_element();
            };
            let friend = |id: String,
                          grouped: bool,
                          row_id: SharedString,
                          window: &mut Window,
                          cx: &mut App| {
                let focus = list_state.row_focus(&row_id, cx);
                let model = models.borrow_mut().get(&id, session.read(cx));
                let Some(model) = model else {
                    return div().into_any_element();
                };
                friend_row(
                    row_id, &model, grouped, compact, &pulses, focus, &session, window, cx,
                )
            };
            let row = match row {
                PanelRow::Row(row) => row,
                PanelRow::GroupHeader { label, count, .. } => {
                    return favorite_group_header(&label, count, cx);
                }
                PanelRow::GroupFriend { key, id } => {
                    let row_id = SharedString::from(format!("friend:favorites:{key}:{id}"));
                    return friend(id, false, row_id, window, cx);
                }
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
                    // The section is part of the id: a favourite in a shared
                    // instance has a row in both.
                    let row_id = SharedString::from(format!("friend:{section}:{id}"));
                    friend(id, grouped, row_id, window, cx)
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

        // The active tab's body: the friends list (also a favourite tab's),
        // the Groups tab or a world's rooms.
        let body: AnyElement = match active_kind {
            Some(TabKind::Groups) => {
                let (session, filter) = (self.session.clone(), self.filter.clone());
                let groups = self
                    .groups
                    .get_or_insert_with(|| cx.new(|cx| GroupsTab::new(session, filter, window, cx)))
                    .clone();
                groups.into_any_element()
            }
            Some(TabKind::WorldRooms { world_id, .. }) => {
                let (session, filter, store) = (
                    self.session.clone(),
                    self.filter.clone(),
                    self.world_rooms.clone(),
                );
                let key = world_id.clone();
                let tab = self
                    .world_tabs
                    .entry(key)
                    .or_insert_with(|| {
                        cx.new(|cx| {
                            WorldRoomsTab::new(session, store, world_id, filter, window, cx)
                        })
                    })
                    .clone();
                tab.into_any_element()
            }
            Some(TabKind::Favorites { sources, .. }) => {
                let s = self.session.read(cx);
                let empty = s.roster.loaded && self.counts.collection(&sources, s) == 0;
                let message = empty.then(|| {
                    div().px(px(6.)).pt(px(4.)).child(sidebar_message(
                        t(
                            "side_panel.settings.custom_tabs.empty_favorite_collection",
                            cx,
                        ),
                        cx,
                    ))
                });
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .children(message)
                    .child(div().flex_1().min_h(px(0.)).child(list))
                    .into_any_element()
            }
            _ => list.into_any_element(),
        };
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
            .child(header)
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
                            .child(div().flex_1().min_h(px(0.)).w(relative(1.)).child(body)),
                    )
                    .child(self.rail(cx)),
            )
    }
}

/// The panel on made-up friends, driven by a simulated mouse in a test
/// window: no account, backend or real window.
#[cfg(test)]
mod row_tests {
    use std::cell::RefCell;

    use gpui::{point, px, Modifiers, TestAppContext, VisualTestContext};
    use serde_json::json;

    use super::*;
    use crate::entity::actions::EntityActions;

    const INSTANCE: &str = "wrld_00000000-0000-4000-8000-00000000a001:12345~region(us)";
    /// Aria, a favourite, and Bram, both in [`INSTANCE`].
    const ARIA: &str = "usr_aria";
    const ARIA_ROWS: [&str; 2] = ["friend:favorites:usr_aria", "friend:sameInstance:usr_aria"];

    fn fake_session() -> Session {
        let friend = |id: &str, name: &str| {
            let location = serde_json::to_value(vrcx_0_core::location::parse_location(INSTANCE));
            json!({
                "userId": id,
                "record": { "id": id, "displayName": name, "status": "active" },
                "presence": { "rev": 1, "view": {
                    "kind": "online", "platform": "standalonewindows", "onlineSinceMs": null,
                    "place": { "location": location.unwrap(), "travelingTo": null },
                } },
            })
        };
        let mut session = Session::default();
        session.roster.apply_projection(&json!({
            "patches": [friend(ARIA, "Aria Vale"), friend("usr_bram", "Bram Okoye")],
        }));
        session
            .roster
            .apply_favorites(&json!({ "favoriteFriendIds": [ARIA] }));
        session.roster.loaded = true;
        session
    }

    fn frame(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }

    #[test]
    fn favourites_split_under_each_of_their_groups() {
        let friend = |id: &str, section: &'static str| Row::Friend {
            id: id.into(),
            section,
            grouped: false,
        };
        let mut roster = roster::Roster::default();
        roster
            .favorite_groups
            .insert("group_b".into(), vec!["a".into(), "b".into()]);
        roster.local_favorites.insert("1".into(), vec!["b".into()]);
        let items = [
            ("group_a".to_string(), "Zed".to_string()),
            ("group_b".to_string(), "Bee".to_string()),
            ("local:1".to_string(), "Mine".to_string()),
        ];
        let all: Vec<String> = items.iter().map(|(k, _)| k.clone()).collect();
        let groups = section_groups(&items, &all, &[]);
        assert_eq!(groups[0].0, "group_b");
        assert_eq!(groups[2].0, "local:1");
        assert_eq!(
            section_groups(&items, &all, &["group_a".to_string()])[0].0,
            "group_a"
        );

        let rows = vec![
            friend("a", "favorites"),
            friend("b", "favorites"),
            friend("c", "favorites"),
            friend("a", "online"),
        ];
        let split = split_favorites(rows, &groups, &roster, "Rest".into());
        let keys: Vec<String> = split
            .iter()
            .enumerate()
            .map(|(i, r)| panel_row_key(i, r).to_string())
            .collect();
        assert_eq!(
            keys,
            [
                "favorite-group:group_b",
                "friend:favorites:group_b:a",
                "friend:favorites:group_b:b",
                "favorite-group:local:1",
                "friend:favorites:local:1:b",
                "favorite-group:ungrouped",
                "friend:favorites:ungrouped:c",
                "friend:online:a",
            ]
        );
    }

    #[test]
    fn row_models_follow_the_roster_and_the_location_times() {
        let mut session = fake_session();
        let mut models = RowModels::default();
        let first = models.get(ARIA, &session).unwrap();
        assert_eq!(first.name, "Aria Vale");
        assert_eq!(first.location, INSTANCE);
        assert!(first.place.is_real_instance && !first.from_game_log);
        assert!(Rc::ptr_eq(&first, &models.get(ARIA, &session).unwrap()));
        assert!(models.get("usr_nobody", &session).is_none());

        // A time alone, as the startup snapshot brings it: same revision.
        let time = LocationTime {
            location: "wrld_b:1".into(),
            since_ms: Some(5.),
            source: "gameLog".into(),
        };
        session
            .roster
            .location_times
            .insert(ARIA.to_string(), time.clone());
        let timed = models.get(ARIA, &session).unwrap();
        assert_eq!(timed.location, "wrld_b:1");
        assert_eq!(timed.place.world_id, "wrld_b");
        assert_eq!(timed.time, Some(time));
        assert!(timed.from_game_log);

        session.roster.friends.get_mut(ARIA).unwrap().display_name = "Aria".into();
        session.roster_revision += 1;
        assert_eq!(models.get(ARIA, &session).unwrap().name, "Aria");
    }

    #[test]
    fn roster_counts_follow_the_revision() {
        let mut session = fake_session();
        session
            .roster
            .local_favorites
            .insert("1".into(), vec![ARIA.into()]);
        let sources = ["local:1".to_string()];
        let mut counts = RosterCounts::default();
        assert_eq!(counts.online(&session), 2);
        assert_eq!(counts.collection(&sources, &session), 1);

        session.roster.friends.remove(ARIA);
        session.roster_revision += 1;
        assert_eq!(counts.online(&session), 1);
        assert_eq!(counts.collection(&sources, &session), 0);
    }

    #[gpui::test]
    fn both_rows_of_a_favourite_in_a_shared_instance_hover_and_click(cx: &mut TestAppContext) {
        let opened: Rc<RefCell<Vec<String>>> = Rc::default();
        // Every change of a row's hover state, the panel's only `bool`s.
        let hovers: Rc<RefCell<Vec<bool>>> = Rc::default();
        cx.update(|cx| {
            vrcx_0_native_kit::init(vrcx_0_native_kit::theme::Mode::Dark, cx);
            let log = opened.clone();
            cx.set_global(EntityActions {
                open_user: Some(Rc::new(move |(id, _), _, _| log.borrow_mut().push(id))),
                ..Default::default()
            });
            let log = hovers.clone();
            cx.observe_new::<bool>(move |_, _, cx| {
                let log = log.clone();
                let this = cx.entity();
                cx.observe(&this, move |over, _, _| {
                    log.borrow_mut().push(*over);
                    // Rows that undo each other's state redraw for ever.
                    assert!(log.borrow().len() < 50, "the highlight flickers");
                })
                .detach();
            })
            .detach();
        });
        let session = cx.new(|_| fake_session());
        let (_, cx) = cx.add_window_view(|window, cx| SidePanel::new(session, window, cx));
        frame(cx);
        frame(cx);

        for row in ARIA_ROWS {
            let bounds = cx
                .debug_bounds(row)
                .unwrap_or_else(|| panic!("{row} is not drawn"));
            cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
            frame(cx);
            hovers.borrow_mut().clear();
            for step in 0..6 {
                let at = bounds.center() + point(px(step as f32), px(0.));
                cx.simulate_mouse_move(at, None, Modifiers::default());
                frame(cx);
            }
            assert_eq!(*hovers.borrow(), [true], "{row}: the highlight flickers");

            opened.borrow_mut().clear();
            cx.simulate_click(bounds.center(), Modifiers::default());
            assert_eq!(*opened.borrow(), [ARIA], "{row}: the click is lost");
        }
    }
}
