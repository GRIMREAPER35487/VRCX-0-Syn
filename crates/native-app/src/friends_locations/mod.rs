//! The `friends-locations` page (`FriendsLocationsPage.tsx`): the friends
//! of the roster by location, as cards in a virtual list (people view) or
//! grouped by world (worlds view).
//!
//! The pure logic is [`model`] (config, density, rows, search, sections,
//! worlds) and [`derive`] (`useFriendsLocationsPageDerivedState`); the
//! pieces are [`card`], [`parts`] and [`worlds`]. The page keeps the
//! derived rows until what they come from changes (the roster revision, the
//! preferences, the filters, the column count).
//!
//! The density is stored in config as `VRCX_nativeFriendLocationDensity`
//! (the WebView keeps it in localStorage). The sidebar's preferences are
//! read again a few seconds apart, so a change in the side panel shows
//! here (`onPreferenceChanged`).

mod card;
mod derive;
mod model;
mod parts;
pub(crate) mod worlds;

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, prelude::*, AnyElement, App, Context, Entity, SharedString, Subscription,
    WeakEntity, Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_native_kit::components::separator;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::overlay::MenuItem;
use vrcx_0_native_kit::page::{
    loading_state, page_scaffold, page_toolbar, page_toolbar_row, toolbar_actions,
    toolbar_search_state, toolbar_segmented, toolbar_tabs, toolbar_view_menu, toolbar_views,
    SegmentOption, ToolbarSearch,
};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::sidebar_list::SidebarList;
use vrcx_0_native_kit::theme::theme;
use vrcx_0_native_kit::virtual_list::VirtualListState;

use self::card::{friend_card, short_units, CardColors, CardCtx, CardModels, Wakes};
use self::derive::{derive, grid_columns, Derived, Input, Texts, VRow};
use self::model::{parse_config_array, Density, KnownNames, Segment, ViewMode, WorldGroup};
use self::parts::{empty, group_header, section_header, Callback};
use self::worlds::{friend_chips, world_section, Populations, WorldCtx};
use crate::entity::actions::{self, WorldTarget};
use crate::entity::friend_actions;
use crate::revisions::ConfigSeen;
use crate::roster::Friend;
use crate::session::Session;
use crate::settings::fields::locale_changed;

/// Where the density is kept.
const DENSITY_KEY: &str = "VRCX_nativeFriendLocationDensity";
/// How long the sidebar's preferences are trusted.
const PREFS_REFRESH: Duration = Duration::from_secs(5);

/// The sidebar preferences the page reads.
#[derive(Clone, Debug, Default, PartialEq)]
struct SidebarPrefs {
    divide_by_group: bool,
    selected_groups: Vec<String>,
    group_order: Vec<String>,
    /// `sidebarSortMethod1..3`, the empty ones dropped.
    sort_methods: Vec<String>,
}

/// What the rows were last built from.
#[derive(Clone, PartialEq)]
struct BuildKey {
    revision: u64,
    prefs_rev: u64,
    segment: Segment,
    search: String,
    view_mode: ViewMode,
    show_same: bool,
    show_favs: bool,
    density: Density,
    collapsed: Vec<String>,
    columns: usize,
    location: String,
    me: Option<Friend>,
    /// `Names::known_count` while searching.
    names: usize,
    /// The language of the titles and card labels in the rows.
    locale: &'static str,
}

pub struct FriendsLocationsPage {
    session: Entity<Session>,
    search: Entity<InputState>,
    /// The language the search placeholder was set in.
    locale: &'static str,
    search_text: String,
    segment: Segment,
    view_mode: ViewMode,
    density: Density,
    show_same: bool,
    show_favs: bool,
    sidebar: SidebarPrefs,
    prefs_rev: u64,
    /// The page's own preferences were read (`preferencesReady`).
    ready: bool,
    prefs_requested: bool,
    prefs_read_at: Option<Instant>,
    collapsed: HashSet<String>,
    list: VirtualListState,
    rows: Rc<RefCell<Vec<Rc<VRow>>>>,
    /// What the cards drawn since `rows` were built are made of.
    models: CardModels,
    wakes: Wakes,
    /// The roster's world and group ids, read at this roster revision for a
    /// search.
    search_ids: Option<(u64, Vec<String>, Vec<String>)>,
    segments: Vec<(Segment, usize)>,
    has_visible: bool,
    is_loading: bool,
    built: Option<BuildKey>,
    /// The list's width, measured while drawing.
    width: f32,
    texts: Rc<Texts>,
    populations: Populations,
    /// The page's own preferences, which the other friends locations view
    /// writes too.
    saved_seen: ConfigSeen,
    _subs: Vec<Subscription>,
}

impl FriendsLocationsPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t("view.friends_locations.search_placeholder", cx).to_string();
        let search = toolbar_search_state(Some(&placeholder), window, cx);
        let subs = vec![
            cx.observe(&session, |page, _, cx| {
                // The backend may come up after the page.
                if !page.prefs_requested {
                    page.load_prefs(false, cx);
                }
                cx.notify();
            }),
            cx.subscribe_in(&search, window, |page, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    if page.search_text != value {
                        page.search_text = value;
                        cx.notify();
                    }
                }
            }),
        ];
        let mut page = Self {
            session,
            search,
            locale: vrcx_0_native_kit::i18n::current_locale(cx),
            search_text: String::new(),
            segment: Segment::Online,
            view_mode: ViewMode::People,
            density: Density::Compact,
            show_same: true,
            show_favs: true,
            sidebar: SidebarPrefs::default(),
            prefs_rev: 0,
            ready: false,
            prefs_requested: false,
            prefs_read_at: None,
            collapsed: HashSet::new(),
            list: VirtualListState::new(100.),
            rows: Rc::default(),
            models: CardModels::default(),
            wakes: Wakes::default(),
            search_ids: None,
            segments: Vec::new(),
            has_visible: false,
            is_loading: true,
            built: None,
            width: 0.,
            texts: Rc::new(Texts::load(cx)),
            populations: Populations::default(),
            saved_seen: ConfigSeen::new(&[
                "FriendLocationShowSameInstance",
                "FriendLocationShowFavoritesInOnline",
                "FriendLocationViewMode",
                DENSITY_KEY,
                // The side panel's, which this page follows.
                "isSidebarDivideByFriendGroup",
                "sidebarFavoriteGroups",
                "sidebarFavoriteGroupOrder",
                "sidebarSortMethod1",
                "sidebarSortMethod2",
                "sidebarSortMethod3",
            ]),
            _subs: subs,
        };
        page.load_prefs(false, cx);
        // `FriendInstanceTimer`: the elapsed times move in 30s steps.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_secs(30))
                .await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        })
        .detach();
        page
    }

    // ------------------------------------------------------------ Preferences

    /// `useFriendsLocationsPreferences`: the page's own preferences once
    /// (and when `reread`), the sidebar's whenever asked.
    fn load_prefs(&mut self, reread: bool, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.prefs_requested = true;
        self.prefs_read_at = Some(Instant::now());
        let own = reread || !self.ready;
        cx.spawn(async move |this, cx| {
            let loaded = backend
                .call(|h| {
                    let sorts: Vec<String> = [
                        ("sidebarSortMethod1", "Sort Private to Bottom"),
                        ("sidebarSortMethod2", "Sort by Status"),
                        ("sidebarSortMethod3", "Sort Alphabetically"),
                    ]
                    .into_iter()
                    .map(|(key, fallback)| h.config_string(key, fallback))
                    .filter(|m| !m.is_empty() && m != "None")
                    .collect();
                    (
                        h.config_bool("FriendLocationShowSameInstance", true),
                        h.config_bool("FriendLocationShowFavoritesInOnline", true),
                        h.config_string("FriendLocationViewMode", "people"),
                        h.config_string(DENSITY_KEY, ""),
                        SidebarPrefs {
                            divide_by_group: h.config_bool("isSidebarDivideByFriendGroup", false),
                            selected_groups: parse_config_array(
                                &h.config_string("sidebarFavoriteGroups", "[]"),
                            ),
                            group_order: parse_config_array(
                                &h.config_string("sidebarFavoriteGroupOrder", "[]"),
                            ),
                            sort_methods: sorts,
                        },
                    )
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                if let Some((same, favs, mode, density, sidebar)) = loaded {
                    if own {
                        page.show_same = same;
                        page.show_favs = favs;
                        page.view_mode = ViewMode::sanitize(&mode);
                        page.density = Density::sanitize(&density);
                    }
                    if page.sidebar != sidebar {
                        page.sidebar = sidebar;
                        page.prefs_rev += 1;
                    }
                }
                page.ready = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads the sidebar's preferences again once they are stale.
    fn refresh_prefs(&mut self, cx: &mut Context<Self>) {
        if self.prefs_requested
            && self
                .prefs_read_at
                .is_some_and(|at| at.elapsed() > PREFS_REFRESH)
        {
            self.load_prefs(false, cx);
        }
    }

    fn store(&mut self, key: &str, value: String, cx: &mut Context<Self>) {
        self.session
            .update(cx, |s, cx| s.set_config(vec![(key, value)], cx));
        self.saved_seen.mark();
    }

    fn set_view_mode(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        if self.view_mode != mode {
            self.view_mode = mode;
            self.store("FriendLocationViewMode", mode.value().into(), cx);
            cx.notify();
        }
    }

    fn set_density(&mut self, density: Density, cx: &mut Context<Self>) {
        if self.density != density {
            self.density = density;
            self.store(DENSITY_KEY, density.value().into(), cx);
            cx.notify();
        }
    }

    fn toggle_same(&mut self, cx: &mut Context<Self>) {
        self.show_same = !self.show_same;
        self.store(
            "FriendLocationShowSameInstance",
            self.show_same.to_string(),
            cx,
        );
        cx.notify();
    }

    fn toggle_favs(&mut self, cx: &mut Context<Self>) {
        self.show_favs = !self.show_favs;
        self.store(
            "FriendLocationShowFavoritesInOnline",
            self.show_favs.to_string(),
            cx,
        );
        cx.notify();
    }

    /// `toggleCollapsibleGroup`.
    fn toggle_group(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.collapsed.remove(key) {
            self.collapsed.insert(key.to_string());
        }
        cx.notify();
    }

    // ------------------------------------------------------------ Rows

    /// Rebuilds the rows when what they come from changed.
    fn sync_rows(&mut self, cx: &mut Context<Self>) {
        let density = self.density.config();
        let columns = grid_columns(self.width, &density);
        let (revision, location, me) = {
            let s = self.session.read(cx);
            let me = s
                .current_user
                .get("id")
                .and_then(|v| v.as_str())
                .filter(|id| !id.is_empty() && *id == s.user_id.as_ref())
                .and_then(|_| s.current_user.get("$presence").filter(|p| p.is_object()))
                .and_then(|presence| Friend::from_record(&s.current_user, Some(presence)));
            (s.roster_revision, friend_actions::invite_location(s), me)
        };
        let mut collapsed: Vec<String> = self.collapsed.iter().cloned().collect();
        collapsed.sort();
        // A search also matches world and group names, so it asks for those
        // no card has shown yet.
        if self.search_text.trim().chars().count() > 1 {
            if self
                .search_ids
                .as_ref()
                .is_none_or(|(at, ..)| *at != revision)
            {
                let (worlds, groups): (HashSet<_>, HashSet<_>) = self
                    .session
                    .read(cx)
                    .roster
                    .friends
                    .values()
                    .map(|friend| self::model::friend_location_target(friend, ""))
                    .map(|target| (target.world_id, target.group_id))
                    .unzip();
                self.search_ids = Some((
                    revision,
                    worlds.into_iter().collect(),
                    groups.into_iter().collect(),
                ));
            }
            if let Some((_, worlds, groups)) = &self.search_ids {
                let names = self.session.read(cx).names.clone();
                names.fetch_unknown(worlds, groups, &self.session, cx);
            }
        }
        // Names that arrive while searching can add matches.
        let names = if self.search_text.trim().is_empty() {
            0
        } else {
            self.session.read(cx).names.known_count()
        };
        let key = BuildKey {
            locale: vrcx_0_native_kit::i18n::current_locale(cx),
            names,
            revision,
            prefs_rev: self.prefs_rev,
            segment: self.segment,
            search: self.search_text.clone(),
            view_mode: self.view_mode,
            show_same: self.show_same,
            show_favs: self.show_favs,
            density: self.density,
            collapsed,
            columns,
            location,
            me,
        };
        if self.built.as_ref() == Some(&key) {
            return;
        }
        let texts = Texts::load(cx);
        let (rows, segments, has_visible, is_loading) = {
            let s = self.session.read(cx);
            let world = |id: &str| s.names.known_world(id);
            let group = |id: &str| s.names.known_group(id);
            let input = Input {
                names: KnownNames {
                    world: &world,
                    group: &group,
                },
                roster: &s.roster,
                segment: self.segment,
                search: &self.search_text,
                view_mode: self.view_mode,
                show_same_in_online: self.show_same,
                show_favs_in_online: self.show_favs,
                divide_by_group: self.sidebar.divide_by_group,
                selected_groups: &self.sidebar.selected_groups,
                group_order: &self.sidebar.group_order,
                sort_methods: &self.sidebar.sort_methods,
                group_items: &s.favorite_group_items,
                collapsed: &self.collapsed,
                current_user: key.me.as_ref(),
                current_location: &key.location,
                columns,
                density,
                texts: &texts,
            };
            let Derived {
                rows,
                segments,
                has_visible_sections,
                is_loading,
                ..
            } = derive(&input);
            (rows, segments, has_visible_sections, is_loading)
        };
        let keys: Vec<SharedString> = rows
            .iter()
            .map(|r| SharedString::from(r.key().to_string()))
            .collect();
        // Scroll back to the top when the segment, search, flags or view
        // change (`resetScrollTop`).
        let reset = format!(
            "{}|{}|{}|{}|{}",
            self.view_mode.value(),
            self.segment.value(),
            self.search_text.trim(),
            self.show_same,
            self.show_favs
        );
        *self.rows.borrow_mut() = rows.into_iter().map(Rc::new).collect();
        self.models.borrow_mut().clear();
        self.list.set_rows(keys, reset);
        self.segments = segments;
        self.has_visible = has_visible;
        self.is_loading = is_loading;
        self.texts = Rc::new(texts);
        self.built = Some(key);
    }

    // ------------------------------------------------------------ Toolbar

    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let views = [
            SegmentOption::new(t("view.friends_locations.view_people", cx)).icon("layout-grid"),
            SegmentOption::new(t("view.friends_locations.view_worlds", cx)).icon("globe"),
        ];
        let view_toggle = {
            let page = page.clone();
            toolbar_segmented(
                "friends-locations-view",
                &views,
                Some(if self.view_mode == ViewMode::People {
                    0
                } else {
                    1
                }),
                true,
                move |i, _, cx| {
                    let _ = page.update(cx, |p, cx| {
                        p.set_view_mode(
                            if i == 0 {
                                ViewMode::People
                            } else {
                                ViewMode::Worlds
                            },
                            cx,
                        )
                    });
                },
            )
        };
        let tabs = (self.view_mode == ViewMode::People).then(|| {
            let options: Vec<SegmentOption> = Segment::ALL
                .iter()
                .map(|segment| {
                    let count = self
                        .segments
                        .iter()
                        .find(|(s, _)| s == segment)
                        .map_or(0, |(_, n)| *n);
                    SegmentOption::new(t(segment.label_key(), cx)).count(count)
                })
                .collect();
            let page = page.clone();
            toolbar_tabs(
                "friends-locations-tabs",
                &options,
                self.segment.index(),
                move |i, _, cx| {
                    let _ = page.update(cx, |p, cx| {
                        p.segment = Segment::ALL[i.min(Segment::ALL.len() - 1)];
                        cx.notify();
                    });
                },
            )
        });
        let search = {
            let page = page.clone();
            ToolbarSearch::new("friends-locations-search", &self.search).on_clear(move |_, cx| {
                let _ = page.update(cx, |p, cx| {
                    p.search_text.clear();
                    cx.notify();
                });
            })
        };

        // `ToolbarViewMenu`: the two switches and the density.
        let mut menu = toolbar_view_menu("friends-locations-view-menu", cx)
            .entry(
                MenuItem::new(t("view.friends_locations.show_same_instance_in_online", cx))
                    .checked(self.show_same)
                    .keep_open()
                    .on_select({
                        let page = page.clone();
                        move |_, cx| {
                            let _ = page.update(cx, |p, cx| p.toggle_same(cx));
                        }
                    }),
            )
            .entry(
                MenuItem::new(t("view.friends_locations.show_favorites_in_online", cx))
                    .checked(self.show_favs)
                    .keep_open()
                    .on_select({
                        let page = page.clone();
                        move |_, cx| {
                            let _ = page.update(cx, |p, cx| p.toggle_favs(cx));
                        }
                    }),
            )
            .separator()
            .label(t("view.friends_locations.density", cx));
        for density in Density::ALL {
            let page = page.clone();
            menu = menu.entry(
                MenuItem::new(t(density.label_key(), cx))
                    .checked(self.density == density)
                    .keep_open()
                    .on_select(move |_, cx| {
                        let _ = page.update(cx, |p, cx| p.set_density(density, cx));
                    }),
            );
        }

        page_toolbar()
            .child(
                page_toolbar_row()
                    .child(
                        toolbar_views()
                            .flex_wrap()
                            .child(view_toggle)
                            .children(tabs),
                    )
                    .child(search)
                    .child(toolbar_actions().child(menu)),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------ Body

    /// The list: the rows draw from `rows` as they scroll into view.
    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let page: WeakEntity<Self> = cx.weak_entity();
        let (session, rows, width, density) = (
            self.session.clone(),
            self.rows.clone(),
            self.width,
            self.density.config(),
        );
        let s = self.session.read(cx);
        let card_ctx = CardCtx {
            session: session.clone(),
            density,
            texts: self.texts.clone(),
            models: self.models.clone(),
            wakes: self.wakes.clone(),
            names: s.names.clone(),
            endpoint: s.endpoint.clone(),
            current_user_id: s.user_id.to_string(),
            can_send_invite: friend_actions::can_send_invite(s),
            can_boop: s
                .current_user
                .get("isBoopingEnabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            show_frame: s.pref_bool("showFriendsLocationsPeopleAvatarFrame", true),
            show_nameplate: s.pref_bool("showFriendsLocationsPeopleNameplate", false),
            short_units: short_units(cx),
            colors: CardColors::load(cx),
        };
        let world_ctx = WorldCtx {
            session: session.clone(),
            wakes: self.wakes.clone(),
            density,
            populations: self.populations.clone(),
            notify: {
                let page = page.clone();
                Rc::new(move |cx: &mut App| {
                    let _ = page.update(cx, |_, cx| cx.notify());
                })
            },
            show_frame: s.pref_bool("showFriendsLocationsWorldsAvatarFrame", true),
            show_nameplate: s.pref_bool("showFriendsLocationsWorldsNameplate", true),
        };
        let content_width = (width - 8.).max(0.);
        SidebarList::new(
            "friends-locations-list",
            &self.list,
            move |ix, window, cx| {
                let Some(row) = rows.borrow().get(ix).cloned() else {
                    return div().into_any_element();
                };
                let toggle = |group_key: String, page: &WeakEntity<Self>| -> Callback {
                    let page = page.clone();
                    Rc::new(move |_, cx| {
                        let _ = page.update(cx, |p, cx| p.toggle_group(&group_key, cx));
                    })
                };
                match &*row {
                    VRow::GroupHeader { key, top_gap, info } => group_header(
                        SharedString::from(key),
                        info,
                        *top_gap,
                        toggle(info.group_key.clone(), &page),
                        cx,
                    ),
                    VRow::Header { key, top_gap, info } => {
                        let on_world: Callback = {
                            let (location, world_id, title) = (
                                info.raw_location.clone(),
                                info.world_id.clone(),
                                info.title.clone(),
                            );
                            Rc::new(move |window, cx| {
                                actions::open_world(
                                    WorldTarget {
                                        target: model::world_dialog_target(&location, &world_id),
                                        title: title.clone(),
                                        ..WorldTarget::default()
                                    },
                                    window,
                                    cx,
                                )
                            })
                        };
                        let on_group: Callback = {
                            let group_id = info.group_id.clone();
                            Rc::new(move |window, cx| {
                                actions::open_group((group_id.clone(), String::new()), window, cx)
                            })
                        };
                        section_header(key, info, *top_gap, &session, on_world, on_group, cx)
                    }
                    VRow::Divider { height, .. } => div()
                        .h(px(*height))
                        .w_full()
                        .flex()
                        .items_center()
                        .child(div().w_full().child(separator(cx)))
                        .into_any_element(),
                    VRow::Cards {
                        key,
                        top_gap,
                        grid_row_height,
                        columns,
                        mode,
                        display_instance_info,
                        friends,
                    } => {
                        let (gap, grid_row_height) = (density.grid_gap, *grid_row_height);
                        let mut grid = div()
                            .flex()
                            .gap(px(gap))
                            .w_full()
                            .h(px(grid_row_height))
                            .p(px(1.))
                            .overflow_hidden();
                        let count = friends.len();
                        for friend in friends {
                            grid = grid.child(div().flex_1().min_w(px(0.)).h_full().child(
                                friend_card(
                                    &card_ctx,
                                    friend,
                                    *mode,
                                    *display_instance_info,
                                    key,
                                    window,
                                    cx,
                                ),
                            ));
                        }
                        for _ in count..*columns {
                            grid = grid.child(div().flex_1().min_w(px(0.)));
                        }
                        div()
                            .w_full()
                            .h(px(grid_row_height + gap + top_gap))
                            .pt(px(*top_gap))
                            .child(grid)
                            .into_any_element()
                    }
                    VRow::World { group, first, .. } => {
                        world_row(&world_ctx, group, *first, content_width, window, cx)
                    }
                    VRow::Chips { key, friends } => {
                        let two_line = density.world_chip_lines == 2;
                        div()
                            .w_full()
                            .pt(px(8.))
                            .child(friend_chips(
                                &world_ctx,
                                friends,
                                two_line,
                                key,
                                content_width,
                                window,
                                cx,
                            ))
                            .into_any_element()
                    }
                }
            },
        )
        .padding(0., 0., 0.)
        .into_any_element()
    }

    /// The body under the toolbar: loading, the list or the empty state.
    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.ready {
            return div().into_any_element();
        }
        // `load.isError`: the roster failed to load; its detail, else the
        // generic bootstrap message.
        if let Some(detail) = self.session.read(cx).roster_error.clone() {
            let detail = if detail.trim().is_empty() {
                t(
                    "view.friend_list.success.roster_bootstrap_did_not_complete",
                    cx,
                )
                .to_string()
            } else {
                detail
            };
            return empty(
                t("view.friend_list.error.friend_locations_failed_to_load", cx).to_string(),
                detail,
                cx,
            );
        }
        if self.is_loading {
            return loading_state(
                "friends-locations-loading",
                t("view.friends_locations.loading_more", cx),
                EmptyVariant::Page,
                cx,
            )
            .into_any_element();
        }
        if self.has_visible {
            return self.list(cx);
        }
        let hydrating = self.segment == Segment::Favorite && !self.session.read(cx).roster.loaded;
        empty(
            t(
                "view.friend_list.empty.no_friends_match_the_current_filters",
                cx,
            )
            .to_string(),
            t(
                if hydrating {
                    "view.friend_list.label.favorites_are_still_hydrating"
                } else {
                    "view.friend_list.label.try_a_different_segment_or_broaden_the_search_query"
                },
                cx,
            )
            .to_string(),
            cx,
        )
    }
}

/// One world of the worlds view, between rules.
fn world_row(
    ctx: &WorldCtx,
    group: &WorldGroup,
    first: bool,
    width: f32,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let border = theme(cx).palette().alpha("border", 60.);
    div()
        .w_full()
        .pt(px(if first { 4. } else { 16. }))
        .pb(px(16.))
        .px(px(4.))
        .when(!first, |el| el.border_t_1().border_color(border))
        .child(world_section(ctx, group, width - 8., window, cx))
        .into_any_element()
}

impl Render for FriendsLocationsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if locale_changed(&mut self.locale, cx) {
            let text = t("view.friends_locations.search_placeholder", cx);
            self.search
                .update(cx, |s, cx| s.set_placeholder(text, window, cx));
        }
        if self.ready && self.saved_seen.changed() {
            self.load_prefs(true, cx);
        }
        self.refresh_prefs(cx);
        self.sync_rows(cx);
        let page = cx.weak_entity();
        // The list's width sets the columns.
        let measure = canvas(
            move |bounds, _, cx| {
                let width = css(bounds.size.width);
                let _ = page.update(cx, |page, cx| {
                    if (page.width - width).abs() > 0.5 {
                        page.width = width;
                        cx.notify();
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let toolbar = self.toolbar(cx);
        let body = self.body(cx);
        page_scaffold(false).pb(px(0.)).child(toolbar).child(
            div()
                .relative()
                .flex_1()
                .min_h(px(0.))
                .child(measure)
                .child(div().size_full().child(body)),
        )
    }
}
