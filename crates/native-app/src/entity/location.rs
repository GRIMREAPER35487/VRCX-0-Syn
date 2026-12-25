//! `Location`: a location tag as "World · Access (Group)", with its region
//! badge, closed and strict marks, links to the world and group, and the
//! location context menu. `useResolvedLocation`, `useLocationMetadata`
//! (one entry), `LocationDisplay` and `LocationContextMenu`.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Entity, FontWeight, Hsla, SharedString, StyleRefinement,
    Window,
};
use serde_json::Value;
use vrcx_0_core::location::instance_parts;
use vrcx_0_native_kit::components::{icon, spinner_sized};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::{ContextMenu, MenuEntry, MenuItem, Tooltip};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{theme, Palette};

use super::actions::{self, WorldTarget};
use crate::names::Lookup;
use crate::roster::Place;
use crate::session::Session;

// ------------------------------------------------------------ Model

/// `normalizeLocationValue` then `resolveLocationTarget`: the traveling
/// destination stands in for `traveling` when given.
pub fn resolve_target(location: &str, traveling: Option<&str>) -> String {
    let location = location.trim();
    match traveling {
        Some(to) if location == "traveling" => to.trim().to_string(),
        _ => location.to_string(),
    }
}

/// `translateAccessType` with `accessTypeLocaleKeyMap`.
pub fn access_label(name: &str, cx: &App) -> String {
    let key = match name {
        "public" => "dialog.new_instance.access_type_public",
        "group" => "dialog.new_instance.access_type_group",
        "friends+" => "dialog.new_instance.access_type_friend_plus",
        "friends" => "dialog.new_instance.access_type_friend",
        "invite+" => "dialog.new_instance.access_type_invite_plus",
        "invite" => "dialog.new_instance.access_type_invite",
        "groupPublic" => "dialog.new_instance.group_access_type_public",
        "groupPlus" => "dialog.new_instance.group_access_type_plus",
        "groupMembers" => "dialog.new_instance.group_access_type_members",
        _ => return name.to_string(),
    };
    if name == "groupPublic" || name == "groupPlus" {
        let group = t("dialog.new_instance.access_type_group", cx).to_string();
        let sub = t(key, cx).to_string();
        return if sub.starts_with(&group) {
            sub
        } else {
            format!("{group} {sub}")
        };
    }
    t(key, cx).to_string()
}

/// `getLocationText`: "Offline", "Private", "Traveling", or the world
/// (hint, name or id) with " · Access" for an instance.
pub fn location_text(
    place: &Place,
    hint: &str,
    world_name: &str,
    access: &str,
    offline: &str,
    private: &str,
    traveling: &str,
) -> String {
    if place.is_offline {
        return offline.into();
    }
    if place.is_private {
        return private.into();
    }
    if place.is_traveling {
        return traveling.into();
    }
    if !hint.is_empty() {
        return if place.instance_id.is_empty() {
            hint.into()
        } else {
            format!("{hint} · {access}")
        };
    }
    if !place.world_id.is_empty() {
        let name = if world_name.is_empty() {
            &place.world_id
        } else {
            world_name
        };
        return if place.instance_id.is_empty() {
            name.into()
        } else {
            format!("{name} · {access}")
        };
    }
    String::new()
}

/// `resolveRegion`: none for offline, private and traveling; `us` for an
/// instance without one.
pub fn resolve_region(place: &Place) -> String {
    if place.is_offline || place.is_private || place.is_traveling {
        return String::new();
    }
    if !place.region.is_empty() {
        return place.region.clone();
    }
    if !place.instance_id.is_empty() {
        return "us".into();
    }
    String::new()
}

fn is_world_id(text: &str) -> bool {
    // `wrld_` + a UUID, alone or before `:` / whitespace.
    text.split(|c: char| c == ':' || c.is_whitespace())
        .any(|part| {
            part.strip_prefix("wrld_").is_some_and(|uuid| {
                let groups: Vec<&str> = uuid.split('-').collect();
                groups.len() == 5
                    && [8, 4, 4, 4, 12]
                        .iter()
                        .zip(&groups)
                        .all(|(n, g)| g.len() == *n && g.chars().all(|c| c.is_ascii_hexdigit()))
            })
        })
}

/// `normalizeWorldNameHint`: a hint that is just the id or tag is no hint.
fn world_name_hint(hint: &str, place: &Place, current: &str) -> String {
    let hint = hint.trim();
    if hint.is_empty()
        || hint == place.world_id
        || hint == place.tag
        || hint == current
        || is_world_id(hint)
    {
        return String::new();
    }
    hint.to_string()
}

/// `normalizeGroupNameHint`: a hint that is just the group id is no hint.
fn group_name_hint(hint: &str, group_id: &str) -> String {
    let hint = hint.trim();
    let is_group_id = hint.strip_prefix("grp_").is_some_and(|uuid| {
        let groups: Vec<&str> = uuid.split('-').collect();
        groups.len() == 5 && uuid.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
    });
    if hint.is_empty() || hint == group_id || is_group_id {
        return String::new();
    }
    hint.to_string()
}

fn text_of<'a>(v: Option<&'a Value>, keys: &[&str]) -> &'a str {
    let Some(v) = v else { return "" };
    keys.iter()
        .find_map(|k| {
            let mut cur = v;
            for part in k.split('.') {
                cur = cur.get(part)?;
            }
            cur.as_str().map(str::trim).filter(|s| !s.is_empty())
        })
        .unwrap_or("")
}

/// `findCachedInstance` over `buildCachedInstanceMap(groupInstances)`: the
/// cached record for the tag, or for its `world:instance` key.
pub fn find_cached_instance<'a>(instances: &'a [Value], location: &str) -> Option<&'a Value> {
    let location = location.trim();
    if location.is_empty() {
        return None;
    }
    let wanted = instance_parts(location);
    instances.iter().find(|instance| {
        let tag = text_of(Some(instance), &["location", "tag", "$location.tag"]);
        !tag.is_empty() && (tag == location || (wanted.is_some() && instance_parts(tag) == wanted))
    })
}

/// `useLocationMetadata` for one location.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocationMeta {
    pub region: String,
    pub instance_name: String,
    pub is_closed: bool,
    pub group_name: String,
    pub group_name_pending: bool,
    pub world_name: String,
    pub world_name_hint: String,
    pub world_name_pending: bool,
}

/// `resolveEntryMetadata`: names from the hint, the fetched profiles and
/// the cached group instance; pending while a fetch is out.
pub fn location_meta(
    place: &Place,
    current: &str,
    hint: &str,
    group_hint: &str,
    cached: Option<&Value>,
    world: &Lookup,
    group: &Lookup,
) -> LocationMeta {
    let shown_hint = world_name_hint(hint, place, current);
    let cached_world = world_name_hint(
        text_of(
            cached,
            &[
                "worldName",
                "world_name",
                "world.name",
                "ref.worldName",
                "ref.world.name",
                "$location.worldName",
                "$location.world.name",
            ],
        ),
        place,
        current,
    );
    let query_group = match group {
        Lookup::Known(name) => name.trim().to_string(),
        _ => String::new(),
    };
    let cached_group = group_name_hint(
        text_of(
            cached,
            &[
                "groupName",
                "group_name",
                "group.name",
                "group.displayName",
                "ref.groupName",
                "ref.group.name",
                "ref.group.displayName",
                "$location.groupName",
                "$location.group.name",
                "$location.group.displayName",
            ],
        ),
        &place.group_id,
    );
    let known_group = [
        group_name_hint(group_hint, &place.group_id),
        query_group,
        cached_group,
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .unwrap_or_default();
    let group_name_pending =
        !place.group_id.is_empty() && known_group.is_empty() && *group == Lookup::Pending;
    let group_name = if !known_group.is_empty() {
        known_group
    } else if group_name_pending {
        String::new()
    } else {
        place.group_id.clone()
    };
    let query_world = match world {
        Lookup::Known(name) => world_name_hint(name, place, current),
        _ => String::new(),
    };
    let world_name = [shown_hint.clone(), query_world, cached_world]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or_default();
    let instance_name = [
        text_of(
            cached,
            &[
                "displayName",
                "name",
                "instanceDisplayName",
                "$location.displayName",
            ],
        )
        .to_string(),
        place.instance_name.clone(),
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .unwrap_or_default();
    let is_closed = cached.is_some_and(|c| {
        ["closedAt", "closed_at"].iter().any(|k| {
            c.get(*k)
                .is_some_and(|v| !v.is_null() && v != "" && v != false)
        }) || c.get("isClosed").and_then(Value::as_bool).unwrap_or(false)
    });
    LocationMeta {
        region: resolve_region(place),
        instance_name,
        is_closed,
        group_name,
        group_name_pending,
        world_name_pending: !place.world_id.is_empty()
            && world_name.is_empty()
            && *world == Lookup::Pending,
        world_name,
        world_name_hint: shown_hint,
    }
}

/// A click handler kept to share between menu items.
pub type WindowAction = Rc<dyn Fn(&mut Window, &mut App)>;

// ------------------------------------------------------------ Pieces

/// `RegionCodeBadge`: `h-4 px-1 font-mono text-[10px] font-semibold
/// rounded border border-border/70 bg-muted/70 text-muted-foreground
/// mr-1.5`, titled "Region: X". Nothing for an unknown region.
pub fn region_badge(region: &str, p: &Palette) -> Option<gpui::Div> {
    let code = match region.trim().to_lowercase().as_str() {
        r @ ("us" | "use" | "usw" | "eu" | "jp") => r.to_uppercase(),
        _ => return None,
    };
    Some(
        div()
            .flex_none()
            .flex()
            .items_center()
            .h(px(16.))
            .px(px(4.))
            .mr(px(6.))
            .rounded(px(4.))
            .border_1()
            .border_color(p.alpha("border", 70.))
            .bg(p.alpha("muted", 70.))
            .text_color(p.get("muted-foreground"))
            .font_family("Consolas")
            .text_size(px(10.))
            .line_height(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(code),
    )
}

/// [`region_badge`] with its `title` (`component.region_code_badge.dynamic.region_value`).
pub fn region_code_badge(
    id: impl Into<gpui::ElementId>,
    region: &str,
    cx: &App,
) -> Option<AnyElement> {
    let p = theme(cx).palette();
    let badge = region_badge(region, p)?;
    let title = t_with(
        "component.region_code_badge.dynamic.region_value",
        &[("value", region.trim().to_uppercase())],
        cx,
    );
    Some(
        badge
            .id(id)
            .tooltip(vrcx_0_native_kit::components::title_tip(title))
            .into_any_element(),
    )
}

/// `LocationPendingText`'s placeholder: a pulsing `h-3 bg-muted
/// rounded-sm` bar.
fn pending_bar(width: f32, p: &Palette) -> AnyElement {
    div()
        .flex_none()
        .w(px(width))
        .h(px(12.))
        .rounded(px(4.))
        .bg(p.get("muted"))
        .into_any_element()
}

/// The Location props `Location.tsx` takes, as a builder.
#[derive(IntoElement)]
pub struct Location {
    id: SharedString,
    session: Entity<Session>,
    location: String,
    traveling: Option<String>,
    hint: String,
    group_hint: String,
    link: bool,
    disable_tooltip: bool,
    open_previous_instance_info: bool,
    context_menu: bool,
    show_instance_id: Option<bool>,
    launch_actions: bool,
    previous_instances_disabled: bool,
    group_link: bool,
    world_name_style: Option<(Hsla, FontWeight)>,
    extra_items: Vec<MenuEntry>,
    style: StyleRefinement,
}

impl Location {
    /// `id` keys the element (tooltips, menu); it must be unique per row.
    pub fn new(
        id: impl Into<SharedString>,
        location: impl Into<String>,
        session: &Entity<Session>,
    ) -> Self {
        Self {
            id: id.into(),
            session: session.clone(),
            location: location.into(),
            traveling: None,
            hint: String::new(),
            group_hint: String::new(),
            link: true,
            disable_tooltip: false,
            open_previous_instance_info: false,
            context_menu: false,
            show_instance_id: None,
            launch_actions: false,
            previous_instances_disabled: false,
            group_link: true,
            world_name_style: None,
            extra_items: Vec::new(),
            style: StyleRefinement::default(),
        }
    }
    /// `traveling`: where the user is going while `location` is
    /// "traveling".
    pub fn traveling(mut self, to: impl Into<String>) -> Self {
        self.traveling = Some(to.into());
        self
    }
    /// `hint`: the world's name when already known (or an 8-character
    /// short name with no location).
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }
    pub fn group_hint(mut self, hint: impl Into<String>) -> Self {
        self.group_hint = hint.into();
        self
    }
    /// `link={false}`: plain text, no world link.
    pub fn link(mut self, link: bool) -> Self {
        self.link = link;
        self
    }
    pub fn disable_tooltip(mut self) -> Self {
        self.disable_tooltip = true;
        self
    }
    /// `enableContextMenu`.
    pub fn context_menu(mut self) -> Self {
        self.context_menu = true;
        self
    }
    /// `showInstanceIdInLocation`; the preference when not set.
    pub fn show_instance_id(mut self, show: bool) -> Self {
        self.show_instance_id = Some(show);
        self
    }
    /// `showLaunchActions`: launch and self-invite items in the menu.
    pub fn launch_actions(mut self) -> Self {
        self.launch_actions = true;
        self
    }
    pub fn previous_instances_disabled(mut self, disabled: bool) -> Self {
        self.previous_instances_disabled = disabled;
        self
    }
    /// `showGroupLink={false}`.
    pub fn group_link(mut self, show: bool) -> Self {
        self.group_link = show;
        self
    }
    /// `worldNameClassName`: the world name in this colour and weight.
    pub fn world_name_style(mut self, color: Hsla, weight: FontWeight) -> Self {
        self.world_name_style = Some((color, weight));
        self
    }
    /// More `contextMenuExtraItems` (a log filter group).
    pub fn extra_entries(mut self, entries: impl IntoIterator<Item = MenuEntry>) -> Self {
        self.extra_items.extend(entries);
        self
    }
}

impl Styled for Location {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Location {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id.clone();
        let sub = |name: &str| SharedString::from(format!("{id}-{name}"));
        let session = self.session.clone();

        // `useResolvedLocation`.
        let current = resolve_target(&self.location, self.traveling.as_deref());
        let has_short_name_hint = current.is_empty() && self.hint.trim().chars().count() == 8;
        let is_traveling = self.traveling.is_some() && self.location.trim() == "traveling";
        let place = Rc::new(Place::parse(&current));
        let names = session.read(cx).names.clone();
        let world = names.world_lookup(&place.world_id, &session, cx);
        let group = names.group_lookup(&place.group_id, &session, cx);
        // Nothing below changes the app: the session and the palette are
        // borrowed, not copied for every line drawn.
        let cx: &App = cx;
        let p = theme(cx).palette();
        let s = session.read(cx);
        let prefs_ready = !s.preferences.is_null();
        let age_visible = s.pref_bool("isAgeGatedInstancesVisible", true);
        let global_show_id = s.pref_bool("showInstanceIdInLocation", false);
        let cached = find_cached_instance(&s.group_instances, &current);
        let meta = location_meta(
            &place,
            &current,
            &self.hint,
            &self.group_hint,
            cached,
            &world,
            &group,
        );
        let age_restricted = place.age_gate && !(prefs_ready && age_visible);
        let is_link = self.link
            && !place.is_private
            && !place.is_offline
            && (!current.is_empty() || has_short_name_hint);
        let access = access_label(&place.access_type_name, cx);
        let shown_hint = meta.world_name_hint.clone();
        // Only the one it shows is looked up.
        let label = |shown: bool, key: &str| {
            if shown {
                t(key, cx)
            } else {
                SharedString::default()
            }
        };
        let text = location_text(
            &place,
            &shown_hint,
            &meta.world_name,
            &access,
            &label(place.is_offline, "location.offline"),
            &label(place.is_private, "location.private"),
            &label(place.is_traveling, "location.traveling"),
        );
        let tooltip_content = (!meta.instance_name.is_empty()).then(|| {
            format!(
                "{}: #{}",
                t("dialog.new_instance.instance_id", cx),
                meta.instance_name
            )
        });
        let show_id = self.show_instance_id.unwrap_or(global_show_id);
        let world_title = if meta.world_name.is_empty() {
            meta.world_name_hint.clone()
        } else {
            meta.world_name.clone()
        };
        let can_open_world = is_link && (!place.world_id.is_empty() || has_short_name_hint);

        // `openWorld`.
        let open_world: WindowAction = {
            let place = place.clone();
            let current = current.clone();
            let hint = self.hint.trim().to_string();
            let title = world_title.clone();
            let exact = self.open_previous_instance_info;
            Rc::new(move |window, cx| {
                if !can_open_world {
                    return;
                }
                if exact {
                    actions::previous_instances((current.clone(), title.clone(), true), window, cx);
                    return;
                }
                if has_short_name_hint {
                    actions::direct_access(hint.clone(), window, cx);
                    return;
                }
                let target = if place.is_real_instance && !place.tag.is_empty() {
                    place.tag.clone()
                } else {
                    place.world_id.clone()
                };
                actions::open_world(
                    WorldTarget {
                        target,
                        title: title.clone(),
                        ..WorldTarget::default()
                    },
                    window,
                    cx,
                );
            })
        };

        let muted = p.get("muted-foreground");
        let mut root = div().flex().items_center().max_w_full().min_w_0();
        root.style().refine(&self.style);

        let content: AnyElement = if text.is_empty() {
            div()
                .text_color(gpui::transparent_black())
                .child("-")
                .into_any_element()
        } else if age_restricted {
            let el = div()
                .id(sub("age"))
                .flex()
                .items_center()
                .min_w_0()
                .gap(px(4.))
                .text_color(muted)
                .child(icon("lock", 14., muted))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(t("dialog.user.info.instance_age_restricted", cx)),
                );
            if self.disable_tooltip {
                el.into_any_element()
            } else {
                // The tooltip's own root does not shrink: a box that may
                // (`min-w-0`) and clips keeps the line inside its slot.
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        Tooltip::new(
                            sub("age-tip"),
                            el,
                            t("dialog.user.info.instance_age_restricted_tooltip", cx),
                        )
                        .intent(),
                    )
                    .into_any_element()
            }
        } else {
            let hl_name = if shown_hint.is_empty() {
                &meta.world_name
            } else {
                &shown_hint
            };
            let highlight = self
                .world_name_style
                .filter(|_| !hl_name.is_empty() && text.starts_with(hl_name.as_str()))
                .map(|style| (style, hl_name.clone()));
            let mut label = div().flex().items_center().min_w_0().overflow_hidden();
            if meta.world_name_pending {
                label = label.child(pending_bar(96., p));
            } else {
                label = match highlight {
                    Some(((color, weight), name)) => {
                        let rest = text[name.len()..].to_string();
                        label
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(color)
                                    .font_weight(weight)
                                    .child(name),
                            )
                            .child(div().min_w_0().truncate().child(rest))
                    }
                    None => label.child(div().min_w_0().truncate().child(text)),
                };
                if show_id && !meta.instance_name.is_empty() {
                    label = label.child(
                        div()
                            .flex_none()
                            .ml(px(4.))
                            .child(format!("· #{}", meta.instance_name)),
                    );
                }
                if self.group_link && (!meta.group_name.is_empty() || meta.group_name_pending) {
                    if meta.group_name_pending {
                        label = label.child(div().ml(px(4.)).child(pending_bar(64., p)));
                    } else {
                        let group_id = place.group_id.clone();
                        let group_name = meta.group_name.clone();
                        label = label.child(
                            div()
                                .id(sub("group"))
                                .min_w_0()
                                .truncate()
                                .ml(px(2.))
                                .cursor_pointer()
                                .child(format!("({})", meta.group_name))
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    if !group_id.trim().is_empty() {
                                        actions::open_group(
                                            (group_id.trim().to_string(), group_name.clone()),
                                            window,
                                            cx,
                                        );
                                    }
                                }),
                        );
                    }
                }
            }
            let fg = p.get("foreground");
            let open = open_world.clone();
            let trigger = div()
                .id(sub("trigger"))
                .flex()
                .flex_nowrap()
                .items_center()
                .max_w_full()
                .min_w_0()
                .overflow_hidden()
                .when(is_link, |el| {
                    el.cursor_pointer()
                        .hover(move |s| s.text_color(fg))
                        .on_click(move |_, window, cx| {
                            // Not a clickable row it sits in too.
                            cx.stop_propagation();
                            open(window, cx)
                        })
                })
                .when(!is_link, |el| el.cursor_default())
                .when(is_traveling, |el| {
                    el.child(
                        div()
                            .mr(px(4.))
                            .child(spinner_sized(sub("spin"), 14., muted)),
                    )
                })
                .child(label);
            let tip_disabled = self.disable_tooltip
                || tooltip_content.is_none()
                || show_id
                || meta.world_name_pending;
            let trigger: AnyElement = match tooltip_content.filter(|_| !tip_disabled) {
                // See the age-restricted line: the tooltip's root does not
                // shrink, so a box that may holds it.
                Some(content) => div()
                    .min_w_0()
                    .overflow_hidden()
                    .child(Tooltip::new(sub("tip"), trigger, content).intent())
                    .into_any_element(),
                None => trigger.into_any_element(),
            };
            let closed = meta.is_closed.then(|| {
                let mark = div().id(sub("closed")).flex_none().ml(px(8.)).child(icon(
                    "alert-triangle",
                    14.,
                    muted,
                ));
                if self.disable_tooltip {
                    mark.into_any_element()
                } else {
                    Tooltip::new(
                        sub("closed-tip"),
                        mark,
                        t("dialog.user.info.instance_closed", cx),
                    )
                    .intent()
                    .into_any_element()
                }
            });
            div()
                .flex()
                .items_center()
                .min_w_0()
                .overflow_hidden()
                .children(region_code_badge(sub("region"), &meta.region, cx))
                .child(trigger)
                .children(closed)
                .when(place.strict, |el| {
                    el.child(div().flex_none().ml(px(8.)).child(icon("lock", 14., muted)))
                })
                .into_any_element()
        };
        let root = root.child(content);

        let show_menu = self.context_menu && place.is_real_instance && !place.world_id.is_empty();
        if !show_menu {
            return root.into_any_element();
        }

        let menu = LocationMenu {
            session,
            place,
            current,
            title: world_title,
            group_name: meta.group_name,
            is_closed: meta.is_closed,
            open_world,
            can_open_world,
            exact: self.open_previous_instance_info,
            previous_instances_disabled: self.previous_instances_disabled,
            launch_actions: self.launch_actions,
        };
        // Taken once: an open menu builds its rows once per draw, and each
        // draw brings a new `Location` with its own.
        let extra = RefCell::new(self.extra_items);
        ContextMenu::deferred(sub("menu"), root, move |_, cx| {
            let mut entries = menu.entries(cx);
            entries.extend(extra.take());
            entries
        })
        .width(256.)
        .into_any_element()
    }
}

/// `LocationContextMenu`: what its rows need, kept until a right click.
struct LocationMenu {
    session: Entity<Session>,
    place: Rc<Place>,
    current: String,
    title: String,
    group_name: String,
    is_closed: bool,
    open_world: WindowAction,
    can_open_world: bool,
    exact: bool,
    previous_instances_disabled: bool,
    launch_actions: bool,
}

impl LocationMenu {
    fn new_instance(&self, self_invite: bool) -> impl Fn(&mut Window, &mut App) + 'static {
        let place = self.place.clone();
        let (title, group_name) = (self.title.clone(), self.group_name.clone());
        move |window, cx| {
            actions::open_world(
                WorldTarget {
                    target: place.world_id.clone(),
                    title: title.clone(),
                    new_instance: Some(self_invite),
                    defaults: Some((
                        place.group_id.clone(),
                        place.group_access_type.clone(),
                        group_name.clone(),
                        place.region.clone(),
                    )),
                },
                window,
                cx,
            )
        }
    }

    fn entries(&self, cx: &App) -> Vec<MenuEntry> {
        let place = &self.place;
        let share_url = format!("https://vrchat.com/home/world/{}", place.world_id);
        let follow_up = if self.session.read(cx).game_running {
            "dialog.world.actions.new_instance_and_open_ingame"
        } else {
            "dialog.world.actions.new_instance_and_self_invite"
        };
        let open = self.open_world.clone();
        let (current, title, exact) = (self.current.clone(), self.title.clone(), self.exact);
        let mut entries: Vec<MenuEntry> = vec![
            MenuItem::new(t("common.actions.view_details", cx))
                .icon("external-link")
                .disabled(!self.can_open_world)
                .on_select(move |window, cx| open(window, cx))
                .into(),
            MenuItem::new(t("dialog.world.actions.share", cx))
                .icon("share-2")
                .on_select(move |_, cx| {
                    let message = t("message.world.url_copied", cx);
                    actions::copy_text(&share_url, message, cx)
                })
                .into(),
            MenuEntry::Separator,
            MenuItem::new(t("dialog.world.actions.new_instance", cx))
                .icon("flag")
                .on_select(self.new_instance(false))
                .into(),
            MenuItem::new(t(follow_up, cx))
                .icon("message-square")
                .on_select(self.new_instance(true))
                .into(),
            MenuEntry::Separator,
            MenuItem::new(t("dialog.world.actions.show_previous_instances", cx))
                .icon("history")
                .disabled(self.previous_instances_disabled)
                .on_select(move |window, cx| {
                    actions::previous_instances((current.clone(), title.clone(), exact), window, cx)
                })
                .into(),
        ];
        if self.launch_actions {
            // `show_menu` checked the rest of `canUseInstance`.
            let can_use_instance = !place.instance_id.is_empty();
            let target = || {
                (
                    self.current.clone(),
                    place.short_name.clone(),
                    self.session.clone(),
                )
            };
            let launch = |desktop: bool| {
                let (location, short, _) = target();
                move |window: &mut Window, cx: &mut App| {
                    actions::launch((location.clone(), short.clone(), desktop), window, cx)
                }
            };
            let (location, short, session) = target();
            let (invite_location, invite_short, invite_session) = target();
            entries.extend([
                MenuEntry::Separator,
                MenuItem::new(t("dialog.instance.action.open_in_game", cx))
                    .icon("gamepad-2")
                    .disabled(self.is_closed || !can_use_instance)
                    .on_select(move |_, cx| actions::open_in_game(&location, &short, &session, cx))
                    .into(),
                MenuItem::new(t("dialog.launch.tile.vr", cx))
                    .icon("rectangle-goggles")
                    .disabled(!can_use_instance)
                    .on_select(launch(false))
                    .into(),
                MenuItem::new(t("dialog.launch.tile.desktop", cx))
                    .icon("monitor")
                    .disabled(!can_use_instance)
                    .on_select(launch(true))
                    .into(),
                MenuEntry::Separator,
                MenuItem::new(t("dialog.launch.self_invite", cx))
                    .icon("message-square")
                    .disabled(!can_use_instance)
                    .on_select(move |_, cx| {
                        actions::self_invite(&invite_location, &invite_short, &invite_session, cx)
                    })
                    .into(),
            ]);
        }
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const WORLD: &str = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";

    fn texts(place: &Place, hint: &str, name: &str) -> String {
        location_text(
            place,
            hint,
            name,
            "Public",
            "Offline",
            "Private",
            "Traveling",
        )
    }

    #[test]
    fn text_follows_get_location_text() {
        let instance = Place::parse(&format!("{WORLD}:12345~region(eu)"));
        assert_eq!(texts(&instance, "", "Home"), "Home · Public");
        assert_eq!(texts(&instance, "Hint", "Home"), "Hint · Public");
        assert_eq!(texts(&instance, "", ""), format!("{WORLD} · Public"));
        assert_eq!(texts(&Place::parse(WORLD), "", "Home"), "Home");
        assert_eq!(texts(&Place::parse("offline"), "", ""), "Offline");
        assert_eq!(texts(&Place::parse("private"), "", ""), "Private");
        assert_eq!(texts(&Place::parse(""), "", ""), "");
    }

    #[test]
    fn traveling_resolves_to_the_destination() {
        assert_eq!(resolve_target("traveling", Some(" x ")), "x");
        assert_eq!(resolve_target("traveling", None), "traveling");
        assert_eq!(resolve_target(" a ", Some("x")), "a");
    }

    #[test]
    fn region_defaults_to_us_for_instances() {
        assert_eq!(resolve_region(&Place::parse(&format!("{WORLD}:1"))), "us");
        assert_eq!(
            resolve_region(&Place::parse(&format!("{WORLD}:1~region(jp)"))),
            "jp"
        );
        assert_eq!(resolve_region(&Place::parse(WORLD)), "");
        assert_eq!(resolve_region(&Place::parse("private")), "");
    }

    #[test]
    fn hints_that_are_ids_are_dropped() {
        let place = Place::parse(&format!("{WORLD}:1"));
        assert_eq!(world_name_hint(WORLD, &place, ""), "");
        assert_eq!(world_name_hint("Home", &place, ""), "Home");
        assert_eq!(
            group_name_hint("grp_4cf554b4-430c-4f8f-b53e-1f294eed230b", "g"),
            ""
        );
        assert_eq!(group_name_hint("Club", "g"), "Club");
    }

    #[test]
    fn metadata_prefers_hint_then_query_then_cache() {
        let tag = format!("{WORLD}:1~group(grp_1)~groupAccessType(public)");
        let place = Place::parse(&tag);
        let cached = json!({
            "location": tag,
            "worldName": "Cached",
            "groupName": "Cached Group",
            "closedAt": "2026-01-01"
        });
        let meta = location_meta(
            &place,
            &tag,
            "",
            "",
            Some(&cached),
            &Lookup::Known("Queried".into()),
            &Lookup::Pending,
        );
        assert_eq!(meta.world_name, "Queried");
        assert_eq!(meta.group_name, "Cached Group");
        assert!(!meta.group_name_pending);
        assert!(meta.is_closed);
        let pending = location_meta(
            &place,
            &tag,
            "",
            "",
            None,
            &Lookup::Pending,
            &Lookup::Pending,
        );
        assert!(pending.world_name_pending);
        assert!(pending.group_name_pending);
        assert_eq!(pending.group_name, "");
        let missing = location_meta(
            &place,
            &tag,
            "",
            "",
            None,
            &Lookup::Missing,
            &Lookup::Missing,
        );
        assert!(!missing.world_name_pending);
        assert_eq!(missing.group_name, place.group_id);
    }

    #[test]
    fn cached_instances_match_by_world_and_instance() {
        let list = vec![json!({ "location": format!("{WORLD}:1~region(eu)") })];
        assert!(find_cached_instance(&list, &format!("{WORLD}:1~region(eu)")).is_some());
        // The key is `world:instanceId`, and the id keeps its `~` parts.
        assert!(find_cached_instance(&list, &format!("{WORLD}:1")).is_none());
        assert!(find_cached_instance(&list, &format!("{WORLD}:2")).is_none());
    }
}
