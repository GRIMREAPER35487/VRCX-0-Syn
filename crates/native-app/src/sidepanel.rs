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
use vrcx_0_native_kit::components::{icon, tab_stop_with, Button, ButtonSize, ButtonVariant, Ring};
use vrcx_0_native_kit::dates::{time_to_text, TimeUnitLabels};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::overlay::{ContextMenu, Side, Tooltip};
use vrcx_0_native_kit::sidebar_list::{
    instance_header, sidebar_section, sidebar_skeleton, sidebar_spacer, SidebarList, SkeletonShape,
};
use vrcx_0_native_kit::theme::{radius_md, text, theme, Palette};
use vrcx_0_native_kit::virtual_list::VirtualListState;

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

pub struct SidePanel {
    session: Entity<Session>,
    list: VirtualListState,
    rows: Rc<RefCell<Vec<Row>>>,
    filter: Entity<InputState>,
    prefs: Prefs,
    prefs_rev: u64,
    /// What the rows were last built from: roster revision, prefs revision,
    /// filter, current location.
    built: Option<(u64, u64, String, String)>,
    _subs: Vec<Subscription>,
}

impl SidePanel {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = input_state(&t("side_panel.filter_friends", cx), "", window, cx);
        let subs = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe_in(&filter, window, |_, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        let this = Self {
            session,
            list: VirtualListState::new(53.),
            rows: Rc::default(),
            filter,
            prefs: Prefs::default(),
            prefs_rev: 0,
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
    fn load_prefs(&self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let loaded = backend
                .call(|h| {
                    let mut prefs = Prefs {
                        group_by_instance: h.config_bool("sidebarGroupByInstance", true),
                        hide_friends_in_same_instance: h
                            .config_bool("isHideFriendsInSameInstance", true),
                        same_instance_above_favorites: h
                            .config_bool("isSameInstanceAboveFavorites", false),
                        compact_rows: h.config_bool("sidebarCompactRows", false),
                        sort_methods: [
                            ("sidebarSortMethod1", "Sort by Status"),
                            ("sidebarSortMethod2", "Sort Alphabetically"),
                            ("sidebarSortMethod3", ""),
                        ]
                        .iter()
                        .map(|(k, d)| h.config_string(k, d))
                        .filter(|m| !m.is_empty())
                        .collect(),
                        favorite_groups: serde_json::from_str(
                            &h.config_string("sidebarFavoriteGroups", "[]"),
                        )
                        .unwrap_or_default(),
                        ..Prefs::default()
                    };
                    for (id, key, fallback) in GROUP_KEYS {
                        let value = h.config_bool(key, fallback);
                        prefs
                            .open
                            .insert(id, if id == "sameInstance" { !value } else { value });
                    }
                    prefs
                })
                .await;
            if let Some(prefs) = loaded {
                let _ = this.update(cx, |panel, cx| {
                    panel.prefs = prefs;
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
        let settings = div()
            .id("rail-settings")
            .flex()
            .items_center()
            .justify_center()
            .size(px(36.))
            .rounded(radius_md())
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(icon("ellipsis", 16., muted));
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
