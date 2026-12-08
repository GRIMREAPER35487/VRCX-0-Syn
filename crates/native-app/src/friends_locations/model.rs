//! The pure half of the friends-locations page: `friendsLocationsConfig.ts`,
//! `friendsLocationsDensity.ts`, `friendsLocationsRows.ts` with its
//! `friends-locations-rows/` helpers, `friendsLocationsSearch.ts`,
//! `friendsLocationsSections.ts` and `friendsLocationsWorlds.ts`.
//!
//! Friends are the roster's [`Friend`]s. The WebView's friend records can
//! carry a `worldName`, `groupName` or `locationName`; the native roster
//! keeps none of them, so a friend's world and group names are empty here
//! and the display pieces look names up by id instead.

// The ports mirror their TypeScript counterparts, fields and helpers included.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet};

use vrcx_0_native_kit::i18n::interpolate;

use crate::roster::{locale_compare, sort_friends, sort_status, status_of, Friend, Place};

/// `t(key, params)` for the text of a section, or a plain function.
pub type Tr<'a> = &'a dyn Fn(&str, &[(&str, String)]) -> String;

/// `localized`: the translation, or the English fallback without one.
pub fn localized(tr: Option<Tr>, key: &str, fallback: &str, values: &[(&str, String)]) -> String {
    match tr {
        Some(t) => interpolate(&t(key, values), values),
        None => interpolate(fallback, values),
    }
}

// ------------------------------------------------------------ Config

/// `FRIENDS_LOCATIONS_SEGMENTS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Segment {
    Online,
    Favorite,
    SameInstance,
    Active,
    Offline,
}

impl Segment {
    pub const ALL: [Segment; 5] = [
        Segment::Online,
        Segment::Favorite,
        Segment::SameInstance,
        Segment::Active,
        Segment::Offline,
    ];

    pub fn value(self) -> &'static str {
        match self {
            Segment::Online => "online",
            Segment::Favorite => "favorite",
            Segment::SameInstance => "same-instance",
            Segment::Active => "active",
            Segment::Offline => "offline",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Segment::Online => "view.friends_locations.online",
            Segment::Favorite => "view.friends_locations.favorite",
            Segment::SameInstance => "view.friends_locations.same_instance",
            Segment::Active => "view.friends_locations.active",
            Segment::Offline => "view.friends_locations.offline",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    /// `isFriendsLocationsSegment`.
    pub fn parse(value: &str) -> Option<Segment> {
        Self::ALL.into_iter().find(|s| s.value() == value)
    }
}

/// `buildFriendsLocationsSegmentOptions`: every segment, in order, with its
/// count (0 for a missing one).
pub fn segment_options(counts: &HashMap<&str, usize>) -> Vec<(Segment, usize)> {
    Segment::ALL
        .into_iter()
        .map(|s| (s, counts.get(s.value()).copied().unwrap_or(0)))
        .collect()
}

/// `parseConfigArray`: the non-empty strings of a JSON array.
pub fn parse_config_array(value: &str) -> Vec<String> {
    serde_json::from_str::<Vec<serde_json::Value>>(value)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| v.as_str().filter(|s| !s.is_empty()).map(String::from))
        .collect()
}

/// `FriendsLocationsViewMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    People,
    Worlds,
}

impl ViewMode {
    /// `sanitizeFriendsLocationsViewMode`.
    pub fn sanitize(value: &str) -> ViewMode {
        if value == "worlds" {
            ViewMode::Worlds
        } else {
            ViewMode::People
        }
    }

    pub fn value(self) -> &'static str {
        match self {
            ViewMode::People => "people",
            ViewMode::Worlds => "worlds",
        }
    }
}

// ------------------------------------------------------------ Density

/// `FriendsLocationsDensity`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    Standard,
    Compact,
    Dense,
}

/// `layout`: a card, or the one-line item of the dense density.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardLayout {
    Card,
    Item,
}

/// What a card shows (`FriendsLocationsCardContentMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ContentMode {
    #[default]
    Full,
    Status,
    Identity,
}

/// One `DENSITY_CONFIGS` entry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DensityConfig {
    pub value: Density,
    pub layout: CardLayout,
    pub avatar_size: f32,
    pub dot_size: f32,
    pub title_font_size: f32,
    pub card_padding: f32,
    pub card_gap: f32,
    pub card_inner_gap: f32,
    pub grid_gap: f32,
    pub grid_min_width: f32,
    pub world_thumbnail_width: f32,
    pub world_chip_lines: u8,
    pub row_height: f32,
    pub status_only_row_height: f32,
    pub identity_row_height: f32,
    pub location_line_clamp: usize,
    pub status_line_clamp: usize,
    pub show_status_description: bool,
}

pub const DEFAULT_DENSITY: Density = Density::Compact;

impl Density {
    /// `FRIENDS_LOCATIONS_DENSITY_OPTIONS`.
    pub const ALL: [Density; 3] = [Density::Standard, Density::Compact, Density::Dense];

    pub fn value(self) -> &'static str {
        match self {
            Density::Standard => "standard",
            Density::Compact => "compact",
            Density::Dense => "dense",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Density::Standard => "view.friends_locations.density_options.standard",
            Density::Compact => "view.friends_locations.density_options.compact",
            Density::Dense => "view.friends_locations.density_options.dense",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|d| *d == self).unwrap_or(1)
    }

    /// `sanitizeFriendsLocationsDensity`: unknown values read compact.
    pub fn sanitize(value: &str) -> Density {
        Self::ALL
            .into_iter()
            .find(|d| d.value() == value.trim())
            .unwrap_or(DEFAULT_DENSITY)
    }

    /// `getFriendsLocationsDensityConfig`.
    pub fn config(self) -> DensityConfig {
        match self {
            Density::Standard => DensityConfig {
                value: self,
                layout: CardLayout::Card,
                avatar_size: 44.,
                dot_size: 15.,
                title_font_size: 15.,
                card_padding: 10.,
                card_gap: 8.,
                card_inner_gap: 4.,
                grid_gap: 12.,
                grid_min_width: 200.,
                world_thumbnail_width: 176.,
                world_chip_lines: 2,
                row_height: 116.,
                status_only_row_height: 96.,
                identity_row_height: 64.,
                location_line_clamp: 2,
                status_line_clamp: 1,
                show_status_description: true,
            },
            Density::Compact => DensityConfig {
                value: self,
                layout: CardLayout::Card,
                avatar_size: 36.,
                dot_size: 15.,
                title_font_size: 14.,
                card_padding: 8.,
                card_gap: 6.,
                card_inner_gap: 4.,
                grid_gap: 8.,
                grid_min_width: 180.,
                world_thumbnail_width: 160.,
                world_chip_lines: 1,
                row_height: 104.,
                status_only_row_height: 80.,
                identity_row_height: 56.,
                location_line_clamp: 1,
                status_line_clamp: 1,
                show_status_description: true,
            },
            Density::Dense => DensityConfig {
                value: self,
                layout: CardLayout::Item,
                avatar_size: 32.,
                dot_size: 15.,
                title_font_size: 14.,
                card_padding: 8.,
                card_gap: 8.,
                card_inner_gap: 4.,
                grid_gap: 6.,
                grid_min_width: 180.,
                world_thumbnail_width: 128.,
                world_chip_lines: 1,
                row_height: 72.,
                status_only_row_height: 52.,
                identity_row_height: 52.,
                location_line_clamp: 1,
                status_line_clamp: 0,
                show_status_description: false,
            },
        }
    }
}

/// `getFriendsLocationsCardRowHeight`.
pub fn card_row_height(config: &DensityConfig, mode: ContentMode) -> f32 {
    match mode {
        ContentMode::Identity => config.identity_row_height,
        ContentMode::Status => config.status_only_row_height,
        ContentMode::Full => config.row_height,
    }
}

// ------------------------------------------------------------ Rows

/// `resolveWorldIdCandidate`: the first value that is a world id.
pub fn resolve_world_id_candidate(values: &[&str]) -> String {
    values
        .iter()
        .map(|v| v.trim())
        .find(|v| v.starts_with("wrld_"))
        .unwrap_or("")
        .to_string()
}

/// `isRawWorldReference`.
pub fn is_raw_world_reference(value: &str) -> bool {
    !resolve_world_id_candidate(&[value]).is_empty()
}

/// `resolveDisplayWorldName`: the first readable name that is not an id.
pub fn resolve_display_world_name(values: &[&str]) -> String {
    values
        .iter()
        .map(|v| v.trim())
        .find(|v| !v.is_empty() && !is_raw_world_reference(v))
        .unwrap_or("")
        .to_string()
}

/// `resolveFriendWorldName`: none (see the module's note).
pub fn friend_world_name(_friend: Option<&Friend>) -> String {
    String::new()
}

/// `resolveFriendGroupName`: none (see the module's note).
pub fn friend_group_name(_friend: Option<&Friend>) -> String {
    String::new()
}

/// `uniqueFriendsById`: the first of each id.
pub fn unique_friends_by_id(friends: Vec<Friend>) -> Vec<Friend> {
    let mut seen = HashSet::new();
    friends
        .into_iter()
        .filter(|f| f.id.trim().is_empty() || seen.insert(f.id.trim().to_string()))
        .collect()
}

/// `FriendLocationTarget`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Target {
    pub raw_location: String,
    pub place: Place,
    pub world_id: String,
    pub group_id: String,
    pub instance_id: String,
    pub access_type_name: String,
    pub is_offline: bool,
    pub is_private: bool,
    pub is_traveling: bool,
}

/// `locationTarget`.
pub fn location_target(raw_location: &str) -> Target {
    let place = Place::parse(raw_location);
    Target {
        raw_location: raw_location.to_string(),
        world_id: if raw_location.is_empty() || place.is_offline || place.is_private {
            String::new()
        } else {
            resolve_world_id_candidate(&[&place.world_id])
        },
        group_id: place.group_id.clone(),
        instance_id: place.instance_id.clone(),
        access_type_name: place.access_type_name.clone(),
        is_offline: raw_location.is_empty() || place.is_offline,
        is_private: place.is_private,
        is_traveling: place.is_traveling,
        place,
    }
}

/// `friendLocationTarget`: the game-log location when given, else the
/// presence's (the destination while traveling).
pub fn friend_location_target(friend: &Friend, local_location: &str) -> Target {
    location_target(&if local_location.is_empty() {
        friend.presence.location_tag(true, false)
    } else {
        local_location.to_string()
    })
}

/// `isFriendInPrivateLocation`.
pub fn is_friend_in_private_location(friend: &Friend, local_location: &str) -> bool {
    friend_location_target(friend, local_location).is_private
}

/// `partitionFriendsByPrivateLocation`: (visible, private).
pub fn partition_by_private_location(
    friends: Vec<Friend>,
    local_location_of: &dyn Fn(&str) -> String,
) -> (Vec<Friend>, Vec<Friend>) {
    let mut visible = Vec::new();
    let mut private = Vec::new();
    for friend in friends {
        if is_friend_in_private_location(&friend, &local_location_of(friend.id.trim())) {
            private.push(friend);
        } else {
            visible.push(friend);
        }
    }
    (visible, private)
}

/// `{ label, meta }` of `resolveLocationSummary`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub label: String,
    pub meta: String,
}

/// `resolveLocationSummary`.
pub fn resolve_location_summary(friend: &Friend, tr: Option<Tr>) -> Summary {
    let traveling_to = friend.presence.traveling_tag();
    if !traveling_to.is_empty() {
        let instance_name = Place::parse(&traveling_to).instance_name;
        return Summary {
            label: friend_world_name(Some(friend)),
            meta: if instance_name.is_empty() {
                traveling_to
            } else {
                instance_name
            },
        };
    }
    summarize_location(
        &friend.presence.location_tag(false, false),
        Some(friend),
        tr,
    )
}

/// `summarizeLocation`.
pub fn summarize_location(location: &str, friend: Option<&Friend>, tr: Option<Tr>) -> Summary {
    let place = Place::parse(location);
    if location.is_empty() || place.is_offline {
        return Summary {
            label: localized(tr, "location.offline", "Offline", &[]),
            meta: String::new(),
        };
    }
    if place.is_private {
        return Summary {
            label: localized(tr, "location.private", "Private", &[]),
            meta: String::new(),
        };
    }
    if place.is_traveling {
        let world = friend_world_name(friend);
        return Summary {
            label: localized(tr, "location.traveling", "Traveling", &[]),
            meta: if world.is_empty() {
                location.to_string()
            } else {
                world
            },
        };
    }
    Summary {
        label: friend_world_name(friend),
        meta: [
            friend_group_name(friend),
            place.access_type_name.clone(),
            place.instance_name.clone(),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} "),
    }
}

/// `resolveWorldDialogTarget`: the instance tag for a real instance, else
/// the world id.
pub fn world_dialog_target(raw_location: &str, world_id: &str) -> String {
    let raw = raw_location.trim();
    let world = world_id.trim();
    let parsed = Place::parse(raw);
    if parsed.is_real_instance && !parsed.tag.is_empty() {
        return parsed.tag;
    }
    let parsed_world = resolve_world_id_candidate(&[&parsed.world_id]);
    resolve_world_id_candidate(&[world, &parsed_world, raw])
}

/// `isSameInstanceLocation`.
pub fn is_same_instance_location(left: &str, right: &str) -> bool {
    let (left, right) = (left.trim(), right.trim());
    if left.is_empty() || right.is_empty() {
        return false;
    }
    if left == right {
        return true;
    }
    let (l, r) = (Place::parse(left), Place::parse(right));
    !l.world_id.is_empty()
        && !r.world_id.is_empty()
        && !l.instance_id.is_empty()
        && !r.instance_id.is_empty()
        && l.world_id == r.world_id
        && l.instance_id == r.instance_id
}

// ------------------------------------------------------------ Search

/// `matchesFriendLocationSearch`.
pub fn matches_search(friend: &Friend, query: &str, favorite_ids: &HashSet<String>) -> bool {
    if query.is_empty() {
        return true;
    }
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let location = resolve_location_summary(friend, None);
    let target = friend_location_target(friend, "");
    let has = |text: &str| text.to_lowercase().contains(&query);
    has(&friend.display_name)
        || has(&friend.username)
        || has(&friend.status_description)
        || has(&target.world_id)
        || has(&target.raw_location)
        || has(&location.label)
        || has(&location.meta)
        || (query == "favorite" && favorite_ids.contains(friend.id.trim()))
}

// ------------------------------------------------------------ Sections

/// A section's kind (`type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SectionKind {
    #[default]
    Plain,
    FavoriteGroup,
    CollapsibleGroup,
}

/// `FriendsLocationsSection`.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub key: String,
    pub kind: SectionKind,
    pub group_key: String,
    pub title: String,
    pub description: String,
    pub friends: Vec<Friend>,
    pub world_id: String,
    pub group_id: String,
    pub raw_location: String,
    pub collapsed: bool,
    pub top_divider: bool,
    /// `displayInstanceInfo !== false`.
    pub display_instance_info: bool,
    pub content_mode: ContentMode,
}

impl Section {
    pub fn new(key: impl Into<String>, title: impl Into<String>, friends: Vec<Friend>) -> Self {
        Self {
            key: key.into(),
            kind: SectionKind::Plain,
            group_key: String::new(),
            title: title.into(),
            description: String::new(),
            friends,
            world_id: String::new(),
            group_id: String::new(),
            raw_location: String::new(),
            collapsed: false,
            top_divider: false,
            display_instance_info: true,
            content_mode: ContentMode::Full,
        }
    }
}

/// `FavoriteGroupLabelsByFriendId`.
pub type FavoriteLabels = HashMap<String, Vec<String>>;

fn append_label(labels: &mut FavoriteLabels, friend_id: &str, label: &str) {
    let (id, label) = (friend_id.trim(), label.trim());
    if id.is_empty() || label.is_empty() {
        return;
    }
    let list = labels.entry(id.to_string()).or_default();
    if !list.iter().any(|l| l == label) {
        list.push(label.to_string());
    }
}

/// `buildFavoriteGroupLabelsByFriendId`. `groups` are the favourite
/// friend groups (key, label); `local` the local favourites in order.
pub fn build_favorite_group_labels(
    groups: &[(String, String)],
    grouped_ids: &HashMap<String, Vec<String>>,
    local: &[(String, Vec<String>)],
    tr: Option<Tr>,
) -> FavoriteLabels {
    let mut labels = FavoriteLabels::new();
    for (key, label) in groups {
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let label = if label.is_empty() { key } else { label };
        for id in grouped_ids.get(key).into_iter().flatten() {
            append_label(&mut labels, id, label);
        }
    }
    for (name, ids) in local {
        let name = if name.is_empty() {
            localized(tr, "view.friends_locations.favorite", "Favorites", &[])
        } else {
            name.clone()
        };
        let label = localized(
            tr,
            "view.friends_locations.local_group",
            "Local: {name}",
            &[("name", name)],
        );
        for id in ids {
            append_label(&mut labels, id, &label);
        }
    }
    labels
}

/// `compareFavoriteGroups`: configured order first, then by label.
pub fn compare_favorite_groups(
    left: &(String, String),
    right: &(String, String),
    order: &[String],
) -> std::cmp::Ordering {
    let li = order.iter().position(|k| *k == left.0);
    let ri = order.iter().position(|k| *k == right.0);
    match (li, ri) {
        (Some(l), Some(r)) => l.cmp(&r),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => {
            let name = |g: &(String, String)| {
                if g.1.is_empty() {
                    g.0.clone()
                } else {
                    g.1.clone()
                }
            };
            locale_compare(&name(left), &name(right))
        }
    }
}

const FRIEND_SORT_METHODS: [&str; 8] = [
    "Sort Alphabetically",
    "Sort Private to Bottom",
    "Sort by Status",
    "Sort by Last Active",
    "Sort by Last Seen",
    "Sort by Time in Instance",
    "Sort by Location",
    "None",
];

/// `sortFriendsBySidebarPrefs`: a sorted copy; unknown methods are
/// dropped and none leaves the order.
pub fn sort_by_prefs(
    friends: &[Friend],
    methods: &[String],
    stay_since: &dyn Fn(&str) -> Option<f64>,
) -> Vec<Friend> {
    let methods: Vec<String> = methods
        .iter()
        .filter(|m| FRIEND_SORT_METHODS.contains(&m.as_str()))
        .cloned()
        .collect();
    if methods.is_empty() {
        return friends.to_vec();
    }
    let mut refs: Vec<&Friend> = friends.iter().collect();
    sort_friends(&mut refs, &methods, stay_since);
    refs.into_iter().cloned().collect()
}

/// `compareByActiveStatus`.
fn compare_active_status(a: &Friend, b: &Friend) -> std::cmp::Ordering {
    let rank = |f: &Friend| match status_of(&f.status) {
        s @ ("join me" | "ask me" | "busy") => s,
        _ => "active",
    };
    sort_status(rank(a), rank(b))
}

/// `sortActiveFriendsBySidebarPrefs`.
pub fn sort_active_by_prefs(
    friends: &[Friend],
    methods: &[String],
    stay_since: &dyn Fn(&str) -> Option<f64>,
) -> Vec<Friend> {
    let mut sorted = sort_by_prefs(friends, methods, stay_since);
    sorted.sort_by(compare_active_status);
    sorted
}

/// `resolveFavoriteGroupLabels`.
fn resolve_favorite_labels(
    friend: &Friend,
    labels: &FavoriteLabels,
    favorite_ids: &HashSet<String>,
    tr: Option<Tr>,
) -> Vec<String> {
    let id = friend.id.trim();
    if id.is_empty() {
        return Vec::new();
    }
    if let Some(found) = labels.get(id).filter(|l| !l.is_empty()) {
        return found.clone();
    }
    if favorite_ids.contains(id) {
        vec![localized(
            tr,
            "view.friends_locations.favorite",
            "Favorites",
            &[],
        )]
    } else {
        Vec::new()
    }
}

/// `resolveInstanceSectionDescriptor`: a section with no friends yet.
fn instance_descriptor(target: &Target, summary: &Summary, tr: Option<Tr>) -> Section {
    let mut s = Section::new("instance:unknown", "", Vec::new());
    if target.is_offline {
        s.key = "instance:offline".into();
        s.title = localized(tr, "location.offline", "Offline", &[]);
        return s;
    }
    if target.is_private {
        let id = if !target.world_id.is_empty() {
            &target.world_id
        } else if !target.raw_location.is_empty() {
            &target.raw_location
        } else {
            "private"
        };
        s.key = format!("instance:private:{id}");
        s.title = localized(tr, "location.private", "Private", &[]);
        s.world_id = target.world_id.clone();
        s.raw_location = target.raw_location.clone();
        return s;
    }
    if target.is_traveling {
        let id = if target.raw_location.is_empty() {
            "traveling"
        } else {
            &target.raw_location
        };
        s.key = format!("instance:traveling:{id}");
        s.title = localized(tr, "location.traveling", "Traveling", &[]);
        s.description = summary.meta.clone();
        s.world_id = target.world_id.clone();
        s.group_id = target.group_id.clone();
        s.raw_location = target.raw_location.clone();
        return s;
    }
    if !target.world_id.is_empty() {
        let id = if target.raw_location.is_empty() {
            &target.world_id
        } else {
            &target.raw_location
        };
        s.key = format!("instance:{id}");
        s.title = [summary.label.as_str(), target.world_id.as_str()]
            .into_iter()
            .find(|v| !v.is_empty())
            .map(String::from)
            .unwrap_or_else(|| localized(tr, "view.friend_list.label.world", "World", &[]));
        s.description = summary.meta.clone();
        s.world_id = target.world_id.clone();
        s.group_id = target.group_id.clone();
        s.raw_location = target.raw_location.clone();
        return s;
    }
    let id = [
        summary.label.as_str(),
        target.raw_location.as_str(),
        "unknown",
    ]
    .into_iter()
    .find(|v| !v.is_empty())
    .unwrap_or("unknown");
    s.key = format!("instance:{id}");
    s.title = summary.label.clone();
    s.description = summary.meta.clone();
    s.raw_location = target.raw_location.clone();
    s
}

/// `buildSameInstanceSections`: a section per instance group.
pub fn build_same_instance_sections(
    groups: Vec<(String, Vec<Friend>)>,
    display_instance_info: bool,
    tr: Option<Tr>,
) -> Vec<Section> {
    groups
        .into_iter()
        .filter(|(_, friends)| !friends.is_empty())
        .map(|(location, friends)| {
            let summary = summarize_location(&location, friends.first(), tr);
            let mut s = instance_descriptor(&location_target(&location), &summary, tr);
            s.key = format!("instance:{location}");
            s.raw_location = location;
            s.display_instance_info = display_instance_info;
            s.friends = friends;
            s
        })
        .collect()
}

/// How `buildFriendSections` groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grouping {
    Flat,
    FavoriteGroup,
    Instance,
}

/// `buildFriendSections`.
pub fn build_friend_sections(
    friends: Vec<Friend>,
    grouping: Grouping,
    favorite_ids: &HashSet<String>,
    labels: &FavoriteLabels,
    tr: Option<Tr>,
) -> Vec<Section> {
    if grouping == Grouping::Flat {
        return vec![Section::new(
            "flat",
            localized(
                tr,
                "view.friends_locations.all_matching_friends",
                "All matching friends",
                &[],
            ),
            friends,
        )];
    }
    let mut sections: Vec<Section> = Vec::new();
    let upsert = |sections: &mut Vec<Section>, descriptor: Section, friend: Friend| match sections
        .iter_mut()
        .find(|s| s.key == descriptor.key)
    {
        Some(existing) => existing.friends.push(friend),
        None => {
            let mut section = descriptor;
            section.friends = vec![friend];
            sections.push(section);
        }
    };
    for friend in friends {
        if grouping == Grouping::FavoriteGroup {
            let found = resolve_favorite_labels(&friend, labels, favorite_ids, tr);
            let label = if found.is_empty() {
                localized(
                    tr,
                    "view.friends_locations.no_favorite_group",
                    "No favorite group",
                    &[],
                )
            } else {
                found.join(" / ")
            };
            let mut descriptor = Section::new(format!("favorite:{label}"), label, Vec::new());
            descriptor.description = if found.is_empty() {
                localized(
                    tr,
                    "view.friends_locations.friend_is_not_in_hydrated_favorite_group",
                    "Friend is not in a hydrated favorite group.",
                    &[],
                )
            } else {
                localized(
                    tr,
                    "view.friends_locations.favorite_group_segment",
                    "Favorite group segment",
                    &[],
                )
            };
            upsert(&mut sections, descriptor, friend);
            continue;
        }
        let descriptor = instance_descriptor(
            &friend_location_target(&friend, ""),
            &resolve_location_summary(&friend, tr),
            tr,
        );
        upsert(&mut sections, descriptor, friend);
    }
    sections.sort_by(|left, right| {
        let (lo, ro) = (
            left.key.starts_with("instance:offline"),
            right.key.starts_with("instance:offline"),
        );
        match (lo, ro) {
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            _ => locale_compare(&left.title, &right.title),
        }
    });
    sections
}

// ------------------------------------------------------------ Worlds

/// `FriendsLocationsWorldInstance`.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldInstance {
    pub location: String,
    pub group_id: String,
    pub group_name: String,
    pub is_current: bool,
    pub friends: Vec<Friend>,
}

/// `FriendsLocationsWorldGroup`.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldGroup {
    pub world_id: String,
    pub name_hint: String,
    pub friend_count: usize,
    pub instances: Vec<WorldInstance>,
}

/// `buildFriendWorldGroups`: friends by world, then instance; hidden
/// (offline, private) locations dropped; the current instance and its
/// world first, then the busiest.
pub fn build_friend_world_groups(
    friends: &[Friend],
    current_location: &str,
    local_location_of: &dyn Fn(&str) -> String,
) -> Vec<WorldGroup> {
    let mut groups: Vec<WorldGroup> = Vec::new();
    for friend in friends {
        let target = friend_location_target(friend, &local_location_of(&friend.id));
        if target.world_id.is_empty() || target.is_offline || target.is_private {
            continue;
        }
        let location = if target.raw_location.is_empty() {
            target.world_id.clone()
        } else {
            target.raw_location.clone()
        };
        let gi = match groups.iter().position(|g| g.world_id == target.world_id) {
            Some(i) => i,
            None => {
                groups.push(WorldGroup {
                    world_id: target.world_id.clone(),
                    name_hint: String::new(),
                    friend_count: 0,
                    instances: Vec::new(),
                });
                groups.len() - 1
            }
        };
        let group = &mut groups[gi];
        if group.name_hint.is_empty() {
            group.name_hint = friend_world_name(Some(friend));
        }
        group.friend_count += 1;
        let ii = match group.instances.iter().position(|i| i.location == location) {
            Some(i) => i,
            None => {
                group.instances.push(WorldInstance {
                    location: location.clone(),
                    group_id: target.group_id.clone(),
                    group_name: friend_group_name(Some(friend)),
                    is_current: is_same_instance_location(&location, current_location),
                    friends: Vec::new(),
                });
                group.instances.len() - 1
            }
        };
        let instance = &mut group.instances[ii];
        if instance.group_name.is_empty() {
            instance.group_name = friend_group_name(Some(friend));
        }
        instance.friends.push(friend.clone());
    }
    for group in &mut groups {
        group.instances.sort_by(|l, r| {
            if l.is_current != r.is_current {
                return if l.is_current {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Greater
                };
            }
            if l.friends.len() != r.friends.len() {
                return r.friends.len().cmp(&l.friends.len());
            }
            locale_compare(&l.location, &r.location)
        });
    }
    groups.sort_by(|l, r| {
        let lc = l.instances.first().is_some_and(|i| i.is_current);
        let rc = r.instances.first().is_some_and(|i| i.is_current);
        if lc != rc {
            return if lc {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        if l.friend_count != r.friend_count {
            return r.friend_count.cmp(&l.friend_count);
        }
        if l.instances.len() != r.instances.len() {
            return r.instances.len().cmp(&l.instances.len());
        }
        let name = |g: &WorldGroup| {
            if g.name_hint.is_empty() {
                g.world_id.clone()
            } else {
                g.name_hint.clone()
            }
        };
        locale_compare(&name(l), &name(r))
    });
    groups
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{json, Value};
    use vrcx_0_core::location::parse_location;

    /// A roster patch for one friend, as the roster's own tests build them.
    pub(crate) fn patch(id: &str, name: &str, status: &str, kind: &str, tag: &str) -> Value {
        json!({ "userId": id, "record": { "id": id, "displayName": name, "status": status },
            "presence": { "rev": 1, "view": match kind {
                "online" => json!({ "kind": "online", "platform": "standalonewindows", "onlineSinceMs": null,
                    "place": { "location": serde_json::to_value(parse_location(tag)).unwrap(), "travelingTo": null } }),
                "traveling" => json!({ "kind": "online", "platform": "standalonewindows", "onlineSinceMs": null,
                    "place": { "location": serde_json::to_value(parse_location("traveling")).unwrap(),
                        "travelingTo": if tag.is_empty() { Value::Null } else { serde_json::to_value(parse_location(tag)).unwrap() } } }),
                other => json!({ "kind": other }),
            } } })
    }

    pub(crate) fn friend(id: &str, kind: &str, tag: &str) -> Friend {
        let value = patch(id, id, "active", kind, tag);
        Friend::from_record(&value["record"], value["presence"].get("view")).unwrap()
    }

    fn named(id: &str, name: &str) -> Friend {
        let mut f = friend(id, "offline", "");
        f.display_name = name.into();
        f
    }

    fn ids(friends: &[Friend]) -> Vec<&str> {
        friends.iter().map(|f| f.id.as_str()).collect()
    }

    #[test]
    fn segment_options_keep_the_order_and_add_counts() {
        let counts: HashMap<&str, usize> = [
            ("online", 12),
            ("favorite", 3),
            ("same-instance", 2),
            ("active", 4),
            ("offline", 80),
        ]
        .into();
        let options: Vec<(&str, usize)> = segment_options(&counts)
            .into_iter()
            .map(|(s, n)| (s.value(), n))
            .collect();
        assert_eq!(
            options,
            [
                ("online", 12),
                ("favorite", 3),
                ("same-instance", 2),
                ("active", 4),
                ("offline", 80)
            ]
        );
        assert_eq!(Segment::parse("same-instance"), Some(Segment::SameInstance));
        assert_eq!(Segment::parse("bad"), None);
    }

    #[test]
    fn config_arrays_drop_empty_entries() {
        assert!(parse_config_array("bad json").is_empty());
        assert_eq!(
            parse_config_array(r#"["group_a","",null,"group_b"]"#),
            ["group_a", "group_b"]
        );
    }

    #[test]
    fn unknown_density_and_view_mode_fall_back() {
        assert_eq!(Density::sanitize("standard"), Density::Standard);
        assert_eq!(Density::sanitize("bad-value"), Density::Compact);
        assert_eq!(ViewMode::sanitize("worlds"), ViewMode::Worlds);
        assert_eq!(ViewMode::sanitize("x"), ViewMode::People);
        let dense = Density::Dense.config();
        assert_eq!(card_row_height(&dense, ContentMode::Full), 72.);
        assert_eq!(card_row_height(&dense, ContentMode::Status), 52.);
        assert_eq!(card_row_height(&dense, ContentMode::Identity), 52.);
    }

    #[test]
    fn readable_world_names_beat_ids() {
        assert_eq!(
            resolve_display_world_name(&["wrld_123", "Club Orion"]),
            "Club Orion"
        );
        assert_eq!(resolve_display_world_name(&["wrld_123"]), "");
    }

    #[test]
    fn friends_are_deduplicated_by_id() {
        let mut anonymous = friend("usr_x", "offline", "");
        anonymous.id.clear();
        let first = named("usr_1", "First");
        let dup = named("usr_1", "Duplicate");
        let rows = unique_friends_by_id(vec![first.clone(), dup, anonymous.clone()]);
        assert_eq!(rows, [first, anonymous]);
    }

    #[test]
    fn search_matches_friend_and_location_fields() {
        let favorites: HashSet<String> = ["usr_1".to_string()].into();
        let mut maple = friend("usr_1", "offline", "");
        maple.display_name = "Maple".into();
        maple.username = "maple_user".into();
        maple.status_description = "At the club".into();
        assert!(matches_search(&maple, "maple", &favorites));
        assert!(matches_search(&maple, "  CLUB ", &favorites));
        assert!(matches_search(&maple, "favorite", &favorites));
        assert!(!matches_search(&maple, "missing", &favorites));
        assert!(matches_search(&maple, "", &favorites));
        let here = friend("usr_2", "online", "wrld_123:456");
        assert!(matches_search(&here, "wrld_123", &favorites));
        assert!(matches_search(&here, "456", &favorites));
    }

    #[test]
    fn location_summaries_and_world_dialog_targets() {
        let s = |f: &Friend| resolve_location_summary(f, None);
        assert_eq!(
            s(&friend("a", "offline", "")),
            Summary {
                label: "Offline".into(),
                meta: String::new()
            }
        );
        assert_eq!(s(&friend("a", "online", "private")).label, "Private");
        let public = s(&friend("a", "online", "wrld_123:Room~group(grp_1)"));
        assert!(public.meta.contains("Room"));
        assert_eq!(world_dialog_target("wrld_123:456", ""), "wrld_123:456");
        assert_eq!(world_dialog_target("", "wrld_9"), "wrld_9");

        let traveling = s(&friend("a", "traveling", "wrld_456:789~region(use)"));
        assert_eq!(traveling.meta, "789");
        let nowhere = s(&friend("a", "traveling", ""));
        assert_eq!(
            nowhere,
            Summary {
                label: "Traveling".into(),
                meta: "traveling".into()
            }
        );

        let to_destination = friend_location_target(&friend("a", "traveling", "wrld_456:789"), "");
        assert!(!to_destination.is_traveling);
        assert_eq!(to_destination.raw_location, "wrld_456:789");
        assert_eq!(to_destination.world_id, "wrld_456");
        let unknown = friend_location_target(&friend("a", "traveling", ""), "");
        assert!(unknown.is_traveling);
        assert_eq!(unknown.world_id, "");
    }

    #[test]
    fn private_locations_are_separated_unless_seen_locally() {
        assert!(is_friend_in_private_location(
            &friend("a", "online", "private"),
            ""
        ));
        assert!(!is_friend_in_private_location(
            &friend("a", "online", ""),
            ""
        ));
        assert!(!is_friend_in_private_location(
            &friend("a", "online", "wrld_123:456"),
            ""
        ));
        assert!(!is_friend_in_private_location(
            &friend("a", "online", "private"),
            "wrld_seen:1"
        ));
        let visible = friend("usr_visible", "online", "wrld_123:456");
        let private = friend("usr_private", "online", "private");
        let seen = friend("usr_seen", "online", "private");
        let (v, p) = partition_by_private_location(
            vec![private.clone(), visible.clone(), seen.clone()],
            &|id| {
                if id == "usr_seen" {
                    "wrld_seen:1".into()
                } else {
                    String::new()
                }
            },
        );
        assert_eq!(v, [visible, seen]);
        assert_eq!(p, [private]);
    }

    #[test]
    fn flat_section_keeps_the_friends_as_they_are() {
        let friends = vec![named("usr_1", "Maple"), named("usr_2", "Cedar")];
        let sections = build_friend_sections(
            friends.clone(),
            Grouping::Flat,
            &HashSet::new(),
            &FavoriteLabels::new(),
            None,
        );
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].key, "flat");
        assert_eq!(sections[0].title, "All matching friends");
        assert_eq!(sections[0].friends, friends);
    }

    #[test]
    fn favorite_group_sections_fall_back_and_sort_by_title() {
        let labels = build_favorite_group_labels(
            &[("group_a".into(), "Raid Team".into())],
            &[("group_a".to_string(), vec!["usr_1".to_string()])].into(),
            &[("Local".into(), vec!["usr_2".into()])],
            None,
        );
        let friends = vec![
            named("usr_1", "Remote Favorite"),
            named("usr_2", "Local Favorite"),
            named("usr_3", "Ungrouped Favorite"),
            named("usr_4", "No Group"),
        ];
        let favorites: HashSet<String> = ["usr_3".to_string()].into();
        let sections =
            build_friend_sections(friends, Grouping::FavoriteGroup, &favorites, &labels, None);
        let got: Vec<(&str, &str, Vec<&str>)> = sections
            .iter()
            .map(|s| (s.key.as_str(), s.title.as_str(), ids(&s.friends)))
            .collect();
        assert_eq!(
            got,
            [
                ("favorite:Favorites", "Favorites", vec!["usr_3"]),
                ("favorite:Local: Local", "Local: Local", vec!["usr_2"]),
                (
                    "favorite:No favorite group",
                    "No favorite group",
                    vec!["usr_4"]
                ),
                ("favorite:Raid Team", "Raid Team", vec!["usr_1"]),
            ]
        );
    }

    #[test]
    fn instance_sections_keep_offline_at_the_bottom() {
        let friends = vec![
            friend("usr_offline", "offline", ""),
            friend("usr_public", "online", "wrld_public:123~group(grp_1)"),
            friend("usr_private", "online", "private"),
            friend("usr_traveling", "traveling", ""),
        ];
        let sections = build_friend_sections(
            friends,
            Grouping::Instance,
            &HashSet::new(),
            &FavoriteLabels::new(),
            None,
        );
        let keys: Vec<&str> = sections.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "instance:private:private",
                "instance:traveling:traveling",
                "instance:wrld_public:123~group(grp_1)",
                "instance:offline"
            ]
        );
        let public = &sections[2];
        assert_eq!(public.title, "wrld_public");
        assert_eq!(public.world_id, "wrld_public");
        assert_eq!(public.group_id, "grp_1");
        let traveling = &sections[1];
        assert_eq!(traveling.title, "Traveling");
        assert_eq!(traveling.world_id, "");
    }

    #[test]
    fn same_instance_sections_follow_the_groups() {
        let sections = build_same_instance_sections(
            vec![
                ("wrld_a:1".into(), vec![named("usr_1", "A")]),
                ("wrld_b:2".into(), Vec::new()),
            ],
            false,
            None,
        );
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].key, "instance:wrld_a:1");
        assert_eq!(sections[0].raw_location, "wrld_a:1");
        assert!(!sections[0].display_instance_info);
    }

    #[test]
    fn sorting_does_not_touch_the_input() {
        let friends = vec![named("usr_2", "Beta"), named("usr_1", "Alpha")];
        let none = |_: &str| None;
        let sorted = sort_by_prefs(&friends, &["Sort Alphabetically".to_string()], &none);
        assert_eq!(ids(&sorted), ["usr_1", "usr_2"]);
        assert_eq!(ids(&friends), ["usr_2", "usr_1"]);
        // No known method leaves the order.
        let same = sort_by_prefs(&friends, &["".to_string()], &none);
        assert_eq!(ids(&same), ["usr_2", "usr_1"]);
    }

    #[test]
    fn active_friends_sort_by_status_after_the_preferences() {
        let mut friends = Vec::new();
        for (id, name, status) in [
            ("usr_busy", "Busy", "busy"),
            ("usr_active", "Active", "active"),
            ("usr_join", "Join", "join me"),
            ("usr_ask", "Ask", "ask me"),
        ] {
            let mut f = named(id, name);
            f.status = status.into();
            friends.push(f);
        }
        let sorted =
            sort_active_by_prefs(&friends, &["Sort Alphabetically".to_string()], &|_| None);
        assert_eq!(
            ids(&sorted),
            ["usr_join", "usr_active", "usr_ask", "usr_busy"]
        );
    }

    #[test]
    fn configured_favorite_groups_come_first() {
        let mut rows = [
            ("group_b".to_string(), "Beta".to_string()),
            ("group_a".to_string(), "Alpha".to_string()),
            ("group_c".to_string(), "Aardvark".to_string()),
        ];
        rows.sort_by(|l, r| compare_favorite_groups(l, r, &["group_b".to_string()]));
        let keys: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(keys, ["group_b", "group_c", "group_a"]);
    }

    fn world_ids(groups: &[WorldGroup]) -> Vec<&str> {
        groups.iter().map(|g| g.world_id.as_str()).collect()
    }

    #[test]
    fn world_groups_nest_instances_and_drop_hidden_locations() {
        let friends = vec![
            friend("a", "online", "wrld_hot:1~region(jp)"),
            friend("b", "online", "wrld_hot:2~region(us)"),
            friend("c", "online", "wrld_hot:1~region(jp)"),
            friend("d", "online", "wrld_quiet:9"),
            friend("e", "online", "private"),
            friend("f", "offline", ""),
            friend("g", "online", ""),
        ];
        let groups = build_friend_world_groups(&friends, "", &|_| String::new());
        assert_eq!(world_ids(&groups), ["wrld_hot", "wrld_quiet"]);
        assert_eq!(groups[0].friend_count, 3);
        let hot: Vec<(&str, Vec<&str>)> = groups[0]
            .instances
            .iter()
            .map(|i| (i.location.as_str(), ids(&i.friends)))
            .collect();
        assert_eq!(
            hot,
            [
                ("wrld_hot:1~region(jp)", vec!["a", "c"]),
                ("wrld_hot:2~region(us)", vec!["b"])
            ]
        );
    }

    #[test]
    fn the_current_instance_and_its_world_come_first() {
        let friends = vec![
            friend("a", "online", "wrld_hot:1"),
            friend("b", "online", "wrld_hot:1"),
            friend("c", "online", "wrld_here:5"),
            friend("d", "online", "wrld_here:6"),
        ];
        let groups = build_friend_world_groups(&friends, "wrld_here:6", &|_| String::new());
        assert_eq!(world_ids(&groups), ["wrld_here", "wrld_hot"]);
        let here: Vec<(&str, bool)> = groups[0]
            .instances
            .iter()
            .map(|i| (i.location.as_str(), i.is_current))
            .collect();
        assert_eq!(here, [("wrld_here:6", true), ("wrld_here:5", false)]);
    }

    #[test]
    fn traveling_friends_join_their_destination() {
        let friends = vec![
            friend("a", "traveling", "wrld_dest:3"),
            friend("b", "online", "wrld_dest:3"),
        ];
        let groups = build_friend_world_groups(&friends, "", &|_| String::new());
        assert_eq!(groups.len(), 1);
        assert_eq!(ids(&groups[0].instances[0].friends), ["a", "b"]);
    }

    #[test]
    fn a_private_friend_seen_locally_joins_that_instance() {
        let friends = vec![
            friend("a", "online", "wrld_here:5"),
            friend("b", "online", "private"),
        ];
        let groups = build_friend_world_groups(&friends, "", &|id| {
            if id == "b" {
                "wrld_here:5".into()
            } else {
                String::new()
            }
        });
        assert_eq!(groups.len(), 1);
        assert_eq!(ids(&groups[0].instances[0].friends), ["a", "b"]);
    }

    #[test]
    fn same_instance_locations_compare_by_world_and_instance() {
        assert!(is_same_instance_location(" wrld_1:2 ", "wrld_1:2"));
        assert!(!is_same_instance_location("wrld_1:2", "wrld_1:3"));
        assert!(!is_same_instance_location("", "wrld_1:2"));
    }
}
