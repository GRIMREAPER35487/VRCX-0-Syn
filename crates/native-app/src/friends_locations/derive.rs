//! `useFriendsLocationsPageDerivedState`: the segments, the visible
//! sections, the virtual rows (people view) and the world groups (worlds
//! view), from the roster and the page's filters. Pure: the page runs it
//! when its inputs change and keeps the rows.

// The ports mirror their TypeScript counterparts, fields and helpers included.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::App;
use vrcx_0_native_kit::i18n::{interpolate, t};

use super::model::{
    build_favorite_group_labels, build_friend_sections, build_friend_world_groups,
    build_same_instance_sections, card_row_height, compare_favorite_groups, matches_search,
    partition_by_private_location, sort_active_by_prefs, sort_by_prefs, unique_friends_by_id,
    ContentMode, DensityConfig, FavoriteLabels, Grouping, Section, SectionKind, Segment, Tr,
    ViewMode, WorldGroup,
};
use crate::roster::{Friend, Kind, Place, Roster};

/// `sectionHeaderGap`, `sectionHeaderTopGap`, `sectionHeaderBaseHeight`.
pub const HEADER_GAP: f32 = 4.;
pub const HEADER_TOP_GAP: f32 = 16.;
pub const HEADER_HEIGHT: f32 = 40.;
/// `cardGridEdgeInset`.
pub const GRID_EDGE_INSET: f32 = 1.;

/// The translations the derived state reads, resolved once.
pub struct Texts(HashMap<&'static str, String>);

const KEYS: [&str; 13] = [
    "location.offline",
    "location.private",
    "location.traveling",
    "view.friend_list.label.world",
    "view.friends_locations.favorite",
    "view.friends_locations.favorite_friends",
    "view.friends_locations.other_online",
    "view.friends_locations.all_matching_friends",
    "view.friends_locations.no_favorite_group",
    "view.friends_locations.favorite_group_segment",
    "view.friends_locations.friend_is_not_in_hydrated_favorite_group",
    "view.friends_locations.local_group",
    "common.affinity.favorite",
];

impl Texts {
    pub fn load(cx: &App) -> Self {
        Self(
            KEYS.iter()
                .map(|key| (*key, t(key, cx).to_string()))
                .collect(),
        )
    }

    /// `t(key, params)`.
    pub fn get(&self, key: &str, params: &[(&str, String)]) -> String {
        interpolate(self.0.get(key).map(String::as_str).unwrap_or(key), params)
    }
}

/// What a section header shows (the section without its friends).
#[derive(Clone, Debug, PartialEq)]
pub struct HeaderInfo {
    pub key: String,
    pub group_key: String,
    pub title: String,
    pub count: usize,
    pub raw_location: String,
    pub world_id: String,
    pub group_id: String,
    pub collapsed: bool,
    pub display_instance_info: bool,
}

impl HeaderInfo {
    fn of(section: &Section) -> Self {
        Self {
            key: section.key.clone(),
            group_key: section.group_key.clone(),
            title: section.title.clone(),
            count: section.friends.len(),
            raw_location: section.raw_location.clone(),
            world_id: section.world_id.clone(),
            group_id: section.group_id.clone(),
            collapsed: section.collapsed,
            display_instance_info: section.display_instance_info,
        }
    }
}

/// `FriendsLocationsVirtualRow`, and the worlds view's rows.
#[derive(Clone, Debug, PartialEq)]
pub enum VRow {
    GroupHeader {
        key: String,
        top_gap: f32,
        info: HeaderInfo,
    },
    Header {
        key: String,
        top_gap: f32,
        info: HeaderInfo,
    },
    Divider {
        key: String,
        height: f32,
    },
    Cards {
        key: String,
        top_gap: f32,
        grid_row_height: f32,
        columns: usize,
        mode: ContentMode,
        display_instance_info: bool,
        friends: Vec<Friend>,
    },
    /// A world and its instances (worlds view).
    World {
        key: String,
        group: Rc<WorldGroup>,
        first: bool,
    },
    /// The private friends' chips (worlds view).
    Chips {
        key: String,
        friends: Rc<Vec<Friend>>,
    },
}

impl VRow {
    pub fn key(&self) -> &str {
        match self {
            VRow::GroupHeader { key, .. }
            | VRow::Header { key, .. }
            | VRow::Divider { key, .. }
            | VRow::Cards { key, .. }
            | VRow::World { key, .. }
            | VRow::Chips { key, .. } => key,
        }
    }

    /// The row's height when known (`height`); worlds rows are measured.
    pub fn height(&self, grid_gap: f32) -> Option<f32> {
        match self {
            VRow::GroupHeader { top_gap, .. } | VRow::Header { top_gap, .. } => {
                Some(HEADER_HEIGHT + top_gap)
            }
            VRow::Divider { height, .. } => Some(*height),
            VRow::Cards {
                top_gap,
                grid_row_height,
                ..
            } => Some(grid_row_height + grid_gap + top_gap),
            VRow::World { .. } | VRow::Chips { .. } => None,
        }
    }
}

pub struct Input<'a> {
    pub roster: &'a Roster,
    pub segment: Segment,
    pub search: &'a str,
    pub view_mode: ViewMode,
    pub show_same_in_online: bool,
    pub show_favs_in_online: bool,
    pub divide_by_group: bool,
    pub selected_groups: &'a [String],
    pub group_order: &'a [String],
    pub sort_methods: &'a [String],
    /// Favourite groups (key, label): remote, then `local:<id>`.
    pub group_items: &'a [(String, String)],
    pub collapsed: &'a HashSet<String>,
    pub current_user: Option<&'a Friend>,
    pub current_location: &'a str,
    pub columns: usize,
    pub density: DensityConfig,
    pub texts: &'a Texts,
}

pub struct Derived {
    pub segments: Vec<(Segment, usize)>,
    pub rows: Vec<VRow>,
    pub world_groups: Vec<WorldGroup>,
    pub private_world_friends: Vec<Friend>,
    pub has_visible_sections: bool,
    pub is_loading: bool,
    /// The visible sections (people view), for tests and callers.
    pub sections: Vec<Section>,
}

/// `cardGridColumns` for a content width.
pub fn grid_columns(width: f32, density: &DensityConfig) -> usize {
    let available = (width - GRID_EDGE_INSET * 2.).max(0.);
    let columns = ((available + density.grid_gap) / (density.grid_min_width + density.grid_gap))
        .floor() as usize;
    columns.max(1)
}

fn trimmed(id: &str) -> &str {
    id.trim()
}

fn id_set(friends: &[Friend]) -> HashSet<String> {
    friends.iter().map(|f| trimmed(&f.id).to_string()).collect()
}

fn local_game_location(roster: &Roster, id: &str) -> String {
    roster
        .location_times
        .get(id)
        .filter(|t| t.source == "gameLog")
        .map(|t| t.location.trim().to_string())
        .unwrap_or_default()
}

/// `buildSameInstanceFriendGroups` (`includeCurrentUser`): instances with
/// two friends, or one in ours, the busiest first.
fn same_instance_groups(
    candidates: &[Friend],
    roster: &Roster,
    current_location: &str,
) -> Vec<(String, Vec<Friend>)> {
    let mut groups: Vec<(String, Vec<Friend>)> = Vec::new();
    for friend in candidates {
        let time = roster.location_times.get(&friend.id);
        let local = time
            .filter(|t| t.source == "gameLog")
            .map(|t| t.location.trim().to_string())
            .unwrap_or_default();
        if local.is_empty() && friend.presence.kind != Kind::Online {
            continue;
        }
        let location = if !local.is_empty() {
            local
        } else if let Some(t) = time {
            t.location.trim().to_string()
        } else {
            friend.presence.live_instance_tag(true)
        };
        if !Place::parse(&location).is_real_instance {
            continue;
        }
        match groups.iter_mut().find(|(l, _)| *l == location) {
            Some((_, list)) => list.push(friend.clone()),
            None => groups.push((location, vec![friend.clone()])),
        }
    }
    let mut out: Vec<(String, Vec<Friend>)> = groups
        .into_iter()
        .filter(|(location, list)| {
            let min = if !current_location.is_empty() && location == current_location {
                1
            } else {
                2
            };
            list.len() >= min
        })
        .collect();
    out.sort_by_key(|g| std::cmp::Reverse(g.1.len()));
    out
}

struct Ctx<'a> {
    input: &'a Input<'a>,
    selected_keys: HashSet<String>,
    stay: &'a dyn Fn(&str) -> Option<f64>,
}

impl Ctx<'_> {
    fn sort(&self, friends: &[Friend]) -> Vec<Friend> {
        sort_by_prefs(friends, self.input.sort_methods, self.stay)
    }

    /// `groupFavoriteFriends`.
    fn group_favorite_friends(
        &self,
        friends: &[Friend],
        key_prefix: &str,
        ungrouped_title: String,
    ) -> Vec<Section> {
        let input = self.input;
        let by_id: HashMap<&str, &Friend> = friends.iter().map(|f| (trimmed(&f.id), f)).collect();
        let mut seen: HashSet<String> = HashSet::new();
        let mut sections = Vec::new();

        let mut remote: Vec<(String, String)> = Vec::new();
        let mut local: Vec<(String, String)> = Vec::new();
        for (key, label) in input.group_items {
            if key.is_empty() || !self.selected_keys.contains(key) {
                continue;
            }
            let entry = (
                key.clone(),
                if label.is_empty() {
                    key.clone()
                } else {
                    label.clone()
                },
            );
            if key.starts_with("local:") {
                local.push(entry);
            } else {
                remote.push(entry);
            }
        }
        remote.sort_by(|l, r| compare_favorite_groups(l, r, input.group_order));
        local.sort_by(|l, r| compare_favorite_groups(l, r, input.group_order));

        for (key, label) in remote.into_iter().chain(local) {
            let members = match key.strip_prefix("local:") {
                Some(id) => input.roster.local_favorites.get(id),
                None => input.roster.favorite_groups.get(&key),
            };
            let in_group: Vec<Friend> = members
                .into_iter()
                .flatten()
                .filter_map(|id| by_id.get(trimmed(id)).map(|f| (*f).clone()))
                .collect();
            if in_group.is_empty() {
                continue;
            }
            for friend in &in_group {
                seen.insert(trimmed(&friend.id).to_string());
            }
            let mut section =
                Section::new(format!("{key_prefix}:{key}"), label, self.sort(&in_group));
            section.kind = SectionKind::FavoriteGroup;
            section.collapsed = input.collapsed.contains(&key);
            section.group_key = key;
            sections.push(section);
        }
        let ungrouped: Vec<Friend> = friends
            .iter()
            .filter(|f| !seen.contains(trimmed(&f.id)))
            .cloned()
            .collect();
        if !ungrouped.is_empty() {
            let mut section = Section::new(
                format!("{key_prefix}:ungrouped"),
                ungrouped_title,
                self.sort(&ungrouped),
            );
            section.kind = SectionKind::FavoriteGroup;
            section.group_key = "ungrouped".into();
            section.collapsed = input.collapsed.contains("ungrouped");
            sections.push(section);
        }
        sections
    }
}

fn flat_section(friends: Vec<Friend>, mode: ContentMode) -> Section {
    let mut section = Section::new("flat", "", friends);
    section.display_instance_info = false;
    section.content_mode = mode;
    section
}

/// The whole derived state.
pub fn derive(input: &Input) -> Derived {
    let roster = input.roster;
    let tr_fn = |key: &str, params: &[(&str, String)]| input.texts.get(key, params);
    let tr: Option<Tr> = Some(&tr_fn);
    let stay = |id: &str| roster.location_times.get(id).and_then(|t| t.since_ms);
    let search_active = !input.search.trim().is_empty();
    let favorite_ids = &roster.favorites;

    // Favourite groups.
    let all_group_keys: Vec<&String> = input.group_items.iter().map(|(k, _)| k).collect();
    let chosen: HashSet<String> = input
        .selected_groups
        .iter()
        .filter(|k| all_group_keys.contains(k))
        .cloned()
        .collect();
    let selected_keys: HashSet<String> = if chosen.is_empty() {
        all_group_keys.iter().map(|k| (*k).clone()).collect()
    } else {
        chosen
    };
    let selected_favorite_ids: HashSet<String> = if all_group_keys.is_empty() {
        favorite_ids.clone()
    } else {
        let mut ids = HashSet::new();
        for key in &selected_keys {
            let members = match key.strip_prefix("local:") {
                Some(id) => roster.local_favorites.get(id),
                None => roster.favorite_groups.get(key),
            };
            for id in members.into_iter().flatten() {
                let id = id.trim();
                if !id.is_empty() {
                    ids.insert(id.to_string());
                }
            }
        }
        ids
    };
    let ctx = Ctx {
        input,
        selected_keys,
        stay: &stay,
    };

    // The roster's friends.
    let [online_raw, active_raw, offline_raw] = roster.ordering();
    let owned = |list: Vec<&Friend>| -> Vec<Friend> { list.into_iter().cloned().collect() };
    let online_friends = ctx.sort(&owned(online_raw));
    let need_all = search_active;
    let active_friends = if need_all || input.segment == Segment::Active {
        sort_active_by_prefs(&owned(active_raw), input.sort_methods, &stay)
    } else {
        owned(active_raw)
    };
    let offline_friends = if need_all || input.segment == Segment::Offline {
        ctx.sort(&owned(offline_raw))
    } else {
        owned(offline_raw)
    };

    let favorite_friends: Vec<Friend> = online_friends
        .iter()
        .filter(|f| selected_favorite_ids.contains(trimmed(&f.id)))
        .cloned()
        .collect();
    let exclusion_ids: &HashSet<String> = if input.selected_groups.is_empty() {
        favorite_ids
    } else {
        &selected_favorite_ids
    };
    let online_non_favorite: Vec<Friend> = online_friends
        .iter()
        .filter(|f| !exclusion_ids.contains(trimmed(&f.id)))
        .cloned()
        .collect();

    // Same-instance groups.
    let online_ids = id_set(&online_friends);
    let mut local_ids: Vec<&String> = roster
        .location_times
        .iter()
        .filter(|(id, t)| t.source == "gameLog" && !online_ids.contains(id.as_str()))
        .map(|(id, _)| id)
        .collect();
    local_ids.sort();
    let local_friends: Vec<Friend> = local_ids
        .into_iter()
        .filter_map(|id| roster.friends.get(id).cloned())
        .collect();
    let candidates = if local_friends.is_empty() {
        online_friends.clone()
    } else {
        ctx.sort(
            &online_friends
                .iter()
                .cloned()
                .chain(local_friends)
                .collect::<Vec<_>>(),
        )
    };
    let mut same_groups = same_instance_groups(&candidates, roster, input.current_location);
    if let Some(me) = input.current_user {
        for (location, friends) in &mut same_groups {
            if location == input.current_location {
                friends.retain(|f| f.id != me.id);
                friends.insert(0, me.clone());
            }
        }
    }
    let same_friends: Vec<Friend> = same_groups
        .iter()
        .flat_map(|(_, friends)| friends.iter().cloned())
        .collect();
    let same_ids = id_set(&same_friends);

    let online_segment_friends: &Vec<Friend> = if input.show_favs_in_online {
        &online_friends
    } else {
        &online_non_favorite
    };
    let online_without_same: Vec<Friend> = online_segment_friends
        .iter()
        .filter(|f| !same_ids.contains(trimmed(&f.id)))
        .cloned()
        .collect();
    let active_segment_friends: Vec<Friend> = active_friends
        .iter()
        .filter(|f| !same_ids.contains(trimmed(&f.id)))
        .cloned()
        .collect();
    let offline_segment_friends: Vec<Friend> = offline_friends
        .iter()
        .filter(|f| !same_ids.contains(trimmed(&f.id)))
        .cloned()
        .collect();

    let segments = vec![
        (
            Segment::Online,
            online_without_same.len()
                + if input.show_same_in_online {
                    same_friends.len()
                } else {
                    0
                },
        ),
        (Segment::Favorite, favorite_friends.len()),
        (Segment::SameInstance, same_friends.len()),
        (Segment::Active, active_segment_friends.len()),
        (Segment::Offline, offline_segment_friends.len()),
    ];

    // The friends the segment (or the search) shows.
    let visible_friends: Vec<Friend> = if search_active {
        unique_friends_by_id(
            favorite_friends
                .iter()
                .chain(&online_friends)
                .chain(&active_friends)
                .chain(&offline_friends)
                .cloned()
                .collect(),
        )
        .into_iter()
        .filter(|f| matches_search(f, input.search, favorite_ids))
        .collect()
    } else {
        let source: &[Friend] = match input.segment {
            Segment::Online => {
                if input.show_same_in_online {
                    online_segment_friends
                } else {
                    &online_without_same
                }
            }
            Segment::Favorite => &favorite_friends,
            Segment::SameInstance => &same_friends,
            Segment::Active => &active_segment_friends,
            Segment::Offline => &offline_segment_friends,
        };
        source.to_vec()
    };

    // Labels for the favourite-group sections.
    let remote_labels: Vec<(String, String)> = input
        .group_items
        .iter()
        .filter(|(k, _)| !k.starts_with("local:"))
        .cloned()
        .collect();
    let local_labels: Vec<(String, Vec<String>)> = input
        .group_items
        .iter()
        .filter_map(|(k, name)| {
            k.strip_prefix("local:").map(|id| {
                (
                    name.clone(),
                    roster.local_favorites.get(id).cloned().unwrap_or_default(),
                )
            })
        })
        .collect();
    let labels: FavoriteLabels =
        build_favorite_group_labels(&remote_labels, &roster.favorite_groups, &local_labels, tr);

    let local_location_of = |id: &str| local_game_location(roster, id);
    let favorite_title = input.texts.get("view.friends_locations.favorite", &[]);

    // The visible sections.
    let group_sections: Vec<Section> =
        if input.divide_by_group && input.segment == Segment::Favorite && !search_active {
            ctx.group_favorite_friends(&favorite_friends, "favorite", favorite_title)
        } else {
            Vec::new()
        };
    let status_mode = |mut s: Section| {
        s.content_mode = ContentMode::Status;
        s
    };
    let sections: Vec<Section> = if !group_sections.is_empty() {
        group_sections
    } else if !search_active && input.segment == Segment::SameInstance {
        let visible = id_set(&visible_friends);
        let groups: Vec<(String, Vec<Friend>)> = same_groups
            .iter()
            .map(|(location, friends)| {
                (
                    location.clone(),
                    friends
                        .iter()
                        .filter(|f| visible.contains(trimmed(&f.id)))
                        .cloned()
                        .collect(),
                )
            })
            .filter(|(_, friends): &(String, Vec<Friend>)| !friends.is_empty())
            .collect();
        build_same_instance_sections(groups, false, tr)
            .into_iter()
            .map(status_mode)
            .collect()
    } else if !search_active && input.segment == Segment::Online {
        let same_sections: Vec<Section> = if input.show_same_in_online && !same_friends.is_empty() {
            build_same_instance_sections(same_groups.clone(), false, tr)
                .into_iter()
                .map(status_mode)
                .collect()
        } else {
            Vec::new()
        };
        let remaining: &[Friend] = if input.show_same_in_online {
            &online_without_same
        } else {
            &visible_friends
        };
        let online_favorites: Vec<Friend> = remaining
            .iter()
            .filter(|f| exclusion_ids.contains(trimmed(&f.id)))
            .cloned()
            .collect();
        let (available, private) = partition_by_private_location(
            remaining
                .iter()
                .filter(|f| !exclusion_ids.contains(trimmed(&f.id)))
                .cloned()
                .collect(),
            &local_location_of,
        );
        let private_sections: Vec<Section> = if private.is_empty() {
            Vec::new()
        } else {
            let mut s = Section::new(
                "online:private-location",
                input.texts.get("location.private", &[]),
                private,
            );
            s.kind = SectionKind::CollapsibleGroup;
            s.group_key = "private-location".into();
            s.display_instance_info = false;
            s.content_mode = ContentMode::Status;
            s.collapsed = input.collapsed.contains("private-location");
            vec![s]
        };
        let favorite_sections: Vec<Section> = if input.divide_by_group {
            ctx.group_favorite_friends(
                &online_favorites,
                "online:favorite",
                input
                    .texts
                    .get("view.friends_locations.favorite_friends", &[]),
            )
        } else if online_favorites.is_empty() {
            Vec::new()
        } else {
            vec![Section::new(
                "online:favorites",
                input
                    .texts
                    .get("view.friends_locations.favorite_friends", &[]),
                online_favorites,
            )]
        };
        let remaining_sections: Vec<Section> = if available.is_empty() {
            Vec::new()
        } else {
            vec![Section::new(
                "online:remaining",
                input.texts.get("view.friends_locations.other_online", &[]),
                available,
            )]
        };
        same_sections
            .into_iter()
            .chain(favorite_sections)
            .chain(remaining_sections)
            .chain(private_sections)
            .collect()
    } else if !search_active && input.segment == Segment::Active {
        vec![flat_section(visible_friends.clone(), ContentMode::Status)]
    } else if !search_active && input.segment == Segment::Offline {
        vec![flat_section(visible_friends.clone(), ContentMode::Identity)]
    } else {
        build_friend_sections(
            visible_friends.clone(),
            Grouping::Flat,
            favorite_ids,
            &labels,
            tr,
        )
    };

    // The worlds view.
    let people = input.view_mode == ViewMode::People;
    let world_view_friends: Vec<Friend> = if people {
        Vec::new()
    } else {
        sort_active_by_prefs(
            &online_friends
                .iter()
                .filter(|f| matches_search(f, input.search, favorite_ids))
                .cloned()
                .collect::<Vec<_>>(),
            input.sort_methods,
            &stay,
        )
    };
    let mut world_groups = if people {
        Vec::new()
    } else {
        build_friend_world_groups(
            &world_view_friends,
            input.current_location,
            &local_location_of,
        )
    };
    if let (Some(me), false) = (input.current_user, people) {
        for group in &mut world_groups {
            for instance in &mut group.instances {
                if instance.is_current {
                    instance.friends.insert(0, me.clone());
                }
            }
        }
    }
    let private_world_friends = if people {
        Vec::new()
    } else {
        partition_by_private_location(world_view_friends, &local_location_of).1
    };

    let has_visible_sections = if people {
        sections.iter().any(|s| !s.friends.is_empty())
    } else {
        !world_groups.is_empty() || !private_world_friends.is_empty()
    };
    let is_loading = !roster.loaded && roster.friends.is_empty();

    // The rows.
    let rows = if people {
        build_rows(&sections, input)
    } else {
        build_world_rows(&world_groups, &private_world_friends, input, tr)
    };

    Derived {
        segments,
        rows,
        world_groups,
        private_world_friends,
        has_visible_sections,
        is_loading,
        sections,
    }
}

/// `virtualRows`.
fn build_rows(sections: &[Section], input: &Input) -> Vec<VRow> {
    let density = &input.density;
    let columns = input.columns.max(1);
    let mut rows: Vec<VRow> = Vec::new();
    for section in sections {
        if section.friends.is_empty() {
            continue;
        }
        let collapsible = matches!(
            section.kind,
            SectionKind::FavoriteGroup | SectionKind::CollapsibleGroup
        );
        if collapsible {
            let top_gap = if rows.is_empty() { 0. } else { HEADER_TOP_GAP };
            rows.push(VRow::GroupHeader {
                key: format!("group-header:{}", section.key),
                top_gap,
                info: HeaderInfo::of(section),
            });
            if section.collapsed {
                continue;
            }
        }
        if section.top_divider {
            rows.push(VRow::Divider {
                key: format!("divider:{}", section.key),
                height: (density.grid_gap * 2.).max(12.),
            });
        }
        let show_header = !collapsible && section.key != "flat";
        if show_header {
            let top_gap = if !rows.is_empty() && !section.top_divider {
                HEADER_TOP_GAP
            } else {
                0.
            };
            rows.push(VRow::Header {
                key: format!("header:{}", section.key),
                top_gap,
                info: HeaderInfo::of(section),
            });
        }
        let grid_row_height = card_row_height(density, section.content_mode);
        for (n, chunk) in section.friends.chunks(columns).enumerate() {
            rows.push(VRow::Cards {
                key: format!("cards:{}:{}", section.key, n * columns),
                top_gap: if show_header && n == 0 {
                    HEADER_GAP
                } else {
                    0.
                },
                grid_row_height,
                columns,
                mode: section.content_mode,
                display_instance_info: section.display_instance_info,
                friends: chunk.to_vec(),
            });
        }
    }
    rows
}

/// The worlds view: a row per world, then the private friends.
fn build_world_rows(
    groups: &[WorldGroup],
    private: &[Friend],
    input: &Input,
    tr: Option<Tr>,
) -> Vec<VRow> {
    let mut rows: Vec<VRow> = groups
        .iter()
        .enumerate()
        .map(|(i, group)| VRow::World {
            key: format!("world:{}", group.world_id),
            group: Rc::new(group.clone()),
            first: i == 0,
        })
        .collect();
    if !private.is_empty() {
        let collapsed = input.collapsed.contains("private-location");
        rows.push(VRow::GroupHeader {
            key: "group-header:worlds:private-location".into(),
            top_gap: if rows.is_empty() { 0. } else { HEADER_TOP_GAP },
            info: HeaderInfo {
                key: "worlds:private-location".into(),
                group_key: "private-location".into(),
                title: super::model::localized(tr, "location.private", "Private", &[]),
                count: private.len(),
                raw_location: String::new(),
                world_id: String::new(),
                group_id: String::new(),
                collapsed,
                display_instance_info: true,
            },
        });
        if !collapsed {
            rows.push(VRow::Chips {
                key: "chips:worlds:private-location".into(),
                friends: Rc::new(private.to_vec()),
            });
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::friends_locations::model::tests::patch;
    use crate::friends_locations::model::Density;
    use serde_json::json;

    fn texts() -> Texts {
        Texts(
            [
                ("location.private", "Private"),
                ("view.friends_locations.favorite", "Favorites"),
                (
                    "view.friends_locations.favorite_friends",
                    "Favorite Friends",
                ),
                (
                    "view.friends_locations.other_online",
                    "Other online friends",
                ),
                (
                    "view.friends_locations.all_matching_friends",
                    "All matching friends",
                ),
            ]
            .into_iter()
            .map(|(k, v)| (k, v.to_string()))
            .collect(),
        )
    }

    fn roster(patches: Vec<serde_json::Value>, favorites: &[&str]) -> Roster {
        let mut roster = Roster::default();
        roster.apply_projection(&json!({ "patches": patches }));
        roster.apply_favorites(&json!({ "favoriteFriendIds": favorites }));
        roster
    }

    fn run<'a>(
        roster: &'a Roster,
        texts: &'a Texts,
        collapsed: &'a HashSet<String>,
        segment: Segment,
        tune: impl FnOnce(&mut Input<'a>),
    ) -> Derived {
        let mut input = Input {
            roster,
            segment,
            search: "",
            view_mode: ViewMode::People,
            show_same_in_online: true,
            show_favs_in_online: true,
            divide_by_group: false,
            selected_groups: &[],
            group_order: &[],
            sort_methods: &[],
            group_items: &[],
            collapsed,
            current_user: None,
            current_location: "",
            columns: 2,
            density: Density::Compact.config(),
            texts,
        };
        tune(&mut input);
        derive(&input)
    }

    fn keys(derived: &Derived) -> Vec<&str> {
        derived.sections.iter().map(|s| s.key.as_str()).collect()
    }

    fn sample() -> Roster {
        roster(
            vec![
                patch("usr_fav", "Fav", "active", "online", "wrld_a:1"),
                patch("usr_plain", "Plain", "active", "online", "wrld_b:2"),
                patch("usr_private", "Hidden", "active", "online", "private"),
                patch("usr_active", "Idle", "active", "active", ""),
                patch("usr_off", "Gone", "offline", "offline", ""),
            ],
            &["usr_fav"],
        )
    }

    #[test]
    fn online_splits_favorites_remaining_and_private() {
        let (roster, texts, collapsed) = (sample(), texts(), HashSet::new());
        let derived = run(&roster, &texts, &collapsed, Segment::Online, |_| {});
        assert_eq!(
            keys(&derived),
            [
                "online:favorites",
                "online:remaining",
                "online:private-location"
            ]
        );
        let row_keys: Vec<&str> = derived.rows.iter().map(VRow::key).collect();
        assert_eq!(
            row_keys,
            [
                "header:online:favorites",
                "cards:online:favorites:0",
                "header:online:remaining",
                "cards:online:remaining:0",
                "group-header:online:private-location",
                "cards:online:private-location:0"
            ]
        );
        assert_eq!(
            derived.segments,
            vec![
                (Segment::Online, 3),
                (Segment::Favorite, 1),
                (Segment::SameInstance, 0),
                (Segment::Active, 1),
                (Segment::Offline, 1)
            ]
        );
    }

    #[test]
    fn hiding_favorites_from_online_removes_their_section() {
        let (roster, texts, collapsed) = (sample(), texts(), HashSet::new());
        let derived = run(&roster, &texts, &collapsed, Segment::Online, |i| {
            i.show_favs_in_online = false;
        });
        assert_eq!(
            keys(&derived),
            ["online:remaining", "online:private-location"]
        );
    }

    #[test]
    fn collapsed_private_group_keeps_only_its_header() {
        let (roster, texts) = (sample(), texts());
        let collapsed: HashSet<String> = ["private-location".to_string()].into();
        let derived = run(&roster, &texts, &collapsed, Segment::Online, |_| {});
        let last = derived.rows.last().unwrap();
        assert_eq!(last.key(), "group-header:online:private-location");
    }

    #[test]
    fn active_and_offline_segments_are_flat() {
        let (roster, texts, collapsed) = (sample(), texts(), HashSet::new());
        let active = run(&roster, &texts, &collapsed, Segment::Active, |_| {});
        assert_eq!(active.rows.len(), 1);
        assert_eq!(active.rows[0].key(), "cards:flat:0");
        assert_eq!(active.sections[0].content_mode, ContentMode::Status);
        let offline = run(&roster, &texts, &collapsed, Segment::Offline, |_| {});
        assert_eq!(offline.sections[0].content_mode, ContentMode::Identity);
    }

    #[test]
    fn a_search_flattens_across_the_roster() {
        let (roster, texts, collapsed) = (sample(), texts(), HashSet::new());
        let derived = run(&roster, &texts, &collapsed, Segment::Online, |i| {
            i.search = "gone";
        });
        assert_eq!(keys(&derived), ["flat"]);
        assert_eq!(derived.sections[0].friends[0].id, "usr_off");
        assert_eq!(derived.sections[0].title, "All matching friends");
    }

    #[test]
    fn current_user_sits_beside_one_friend_in_our_instance() {
        let roster = roster(
            vec![patch("usr_a", "A", "active", "online", "wrld_a:1")],
            &[],
        );
        let (texts, collapsed) = (texts(), HashSet::new());
        let me = crate::friends_locations::model::tests::friend("usr_me", "online", "wrld_a:1");
        let derived = run(&roster, &texts, &collapsed, Segment::SameInstance, |i| {
            i.current_user = Some(&me);
            i.current_location = "wrld_a:1";
        });
        assert_eq!(keys(&derived), ["instance:wrld_a:1"]);
        let ids: Vec<&str> = derived.sections[0]
            .friends
            .iter()
            .map(|f| f.id.as_str())
            .collect();
        assert_eq!(ids, ["usr_me", "usr_a"]);
        assert_eq!(derived.sections[0].content_mode, ContentMode::Status);
        assert!(!derived.sections[0].display_instance_info);
    }

    #[test]
    fn worlds_view_groups_online_friends_and_search_filters_them() {
        let (roster, texts, collapsed) = (sample(), texts(), HashSet::new());
        let derived = run(&roster, &texts, &collapsed, Segment::Online, |i| {
            i.view_mode = ViewMode::Worlds;
        });
        assert_eq!(derived.world_groups.len(), 2);
        assert_eq!(derived.private_world_friends.len(), 1);
        let row_keys: Vec<&str> = derived.rows.iter().map(VRow::key).collect();
        assert_eq!(
            row_keys,
            [
                "world:wrld_a",
                "world:wrld_b",
                "group-header:worlds:private-location",
                "chips:worlds:private-location"
            ]
        );
        let filtered = run(&roster, &texts, &collapsed, Segment::Online, |i| {
            i.view_mode = ViewMode::Worlds;
            i.search = "plain";
        });
        assert_eq!(filtered.world_groups.len(), 1);
        assert!(filtered.private_world_friends.is_empty());
    }

    #[test]
    fn grid_columns_follow_the_width() {
        let compact = Density::Compact.config();
        assert_eq!(grid_columns(0., &compact), 1);
        assert_eq!(grid_columns(400., &compact), 2);
        // (800 - 2 + 8) / (180 + 8) = 4.28
        assert_eq!(grid_columns(800., &compact), 4);
    }

    #[test]
    fn rows_use_the_section_geometry() {
        let (roster, texts, collapsed) = (sample(), texts(), HashSet::new());
        let derived = run(&roster, &texts, &collapsed, Segment::Online, |_| {});
        let gap = Density::Compact.config().grid_gap;
        // Header then cards: 40 + 0 (first), then 80 + 8 + 4 (status).
        assert_eq!(derived.rows[0].height(gap), Some(40.));
        assert_eq!(derived.rows[1].height(gap), Some(104. + 8. + 4.));
        assert_eq!(derived.rows[2].height(gap), Some(40. + 16.));
    }
}
