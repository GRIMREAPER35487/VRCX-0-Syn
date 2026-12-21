//! `GroupDialogHeaderSection`: the rail card (the icon, the name, short
//! code, languages and owner, the primary action, `SavedGroupFavoriteButton`
//! and the actions menu, the verified and join state badges, the metrics and
//! the `EntityFactList`).

use gpui::{div, prelude::*, AnyElement, App, Entity, FontWeight, SharedString, Window};
use serde_json::Value;
use vrcx_0_contracts::vrchat_requests::GroupMemberVisibility;
use vrcx_0_native_kit::components::{
    icon, separator, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
};
use vrcx_0_native_kit::entity_dialog::{
    entity_action_item, entity_action_sub, entity_fact_action, entity_fact_list,
    entity_link_fact_row, EntityActionDropdown, EntityFactRow, EntityFactValue, EntityOverviewCard,
};
use vrcx_0_native_kit::extras::MONO;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, DropdownMenu, MenuEntry, MenuItem};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, theme};

use super::{actions, num, s, strings, value_label, GroupDialog, View};
use crate::entity::actions::image_preview;
use crate::entity::instance::language_name;
use crate::entity::user::image_url;

/// `vrchatGroupUrl`.
fn vrchat_group_url(id: &str) -> String {
    if id.is_empty() {
        return String::new();
    }
    let encoded: String = id
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect();
    format!("https://vrchat.com/home/group/{encoded}")
}

/// `group.url || vrchatGroupUrl(group.id)`.
pub(super) fn group_url(group: Option<&Value>) -> String {
    let url = s(group, "url");
    if !url.is_empty() {
        return url.to_string();
    }
    vrchat_group_url(s(group, "id"))
}

/// `${id.slice(0, 12)}…${id.slice(-4)}`.
fn compact_id(id: &str) -> String {
    let chars: Vec<char> = id.chars().collect();
    let head: String = chars.iter().take(12).collect();
    let tail: String = chars[chars.len().saturating_sub(4)..].iter().collect();
    format!("{head}\u{2026}{tail}")
}

/// One of the rail's metrics: a muted label over a medium value.
fn rail_metric(label: SharedString, value: String, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    div()
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_size(px(12.))
                .text_color(p.get("muted-foreground"))
                .child(label),
        )
        .child(
            div()
                .truncate()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .child(value),
        )
        .into_any_element()
}

/// `SavedGroupFavoriteButton`.
fn favorite_button(d: &GroupDialog, this: &Entity<GroupDialog>, cx: &App) -> AnyElement {
    let group_id = d.group_id.clone();
    let current = d.saved.iter().find(|c| c.group_ids.contains(&group_id));
    let busy = d.saved_busy;
    let trigger = Button::new("group-dialog-favorite", "")
        .icon("star")
        .size(ButtonSize::Icon)
        .variant(if current.is_some() {
            ButtonVariant::Secondary
        } else {
            ButtonVariant::Outline
        })
        .geometry(36., 0., 6.)
        .disabled(busy);
    let mut menu = DropdownMenu::new("group-dialog-favorite-menu", trigger)
        .align(Align::End)
        .width(256.);
    match current {
        Some(collection) => {
            let this = this.clone();
            menu = menu.label(collection.name.clone()).entry(
                MenuItem::new(t("saved_group_favorites.remove", cx))
                    .icon("trash-2")
                    .destructive()
                    .disabled(busy)
                    .on_select(move |_, cx| actions::remove_from_collection(&this, cx)),
            );
        }
        None => {
            menu = menu.label(t("saved_group_favorites.choose_collection", cx));
            for collection in &d.saved {
                let (this, id) = (this.clone(), collection.id.clone());
                menu = menu.entry(
                    MenuItem::new(collection.name.clone())
                        .disabled(busy)
                        .on_select(move |_, cx| actions::add_to_collection(&this, id.clone(), cx)),
                );
            }
            if !d.saved.is_empty() {
                menu = menu.separator();
            }
            let this = this.clone();
            menu = menu.entry(
                MenuItem::new(t("saved_group_favorites.new_collection", cx))
                    .icon("plus")
                    .disabled(busy)
                    .on_select(move |window, cx| actions::create_and_add(&this, window, cx)),
            );
        }
    }
    hint_tooltip(
        "group-dialog-favorite-tip",
        menu,
        t("saved_group_favorites.toggle", cx),
    )
    .into_any_element()
}

/// The `EntityActionDropdown` of `GroupDialogHeaderSection`.
fn action_menu(
    d: &GroupDialog,
    v: &View,
    this: &Entity<GroupDialog>,
    url: &str,
    cx: &App,
) -> AnyElement {
    let is = |name: &str| d.action_status == name;
    let group = d.group.as_ref();
    let is_private = s(group, "privacy") == "private";
    let item = |label: SharedString, glyph: &str| entity_action_item(label).icon(glyph.to_string());
    let on = |f: fn(&Entity<GroupDialog>, &mut App)| {
        let this = this.clone();
        move |_: &mut Window, cx: &mut App| f(&this, cx)
    };
    let on_w = |f: fn(&Entity<GroupDialog>, &mut Window, &mut App)| {
        let this = this.clone();
        move |window: &mut Window, cx: &mut App| f(&this, window, cx)
    };

    let mut entries: Vec<MenuEntry> = Vec::new();
    entries.push(
        item(t("common.actions.refresh", cx), "refresh-cw")
            .disabled(is("refresh"))
            .on_select(on(actions::refresh))
            .into(),
    );
    if !url.is_empty() {
        let (copy_url, open_url, copy_id) =
            (url.to_string(), url.to_string(), s(group, "id").to_string());
        entries.push(
            item(t("dialog.group.actions.share", cx), "share-2")
                .on_select(move |_, cx| {
                    actions::copy_group_text(&copy_url, "dialog.group.info.url", cx)
                })
                .into(),
        );
        entries.push(
            item(t("common.actions.open_link", cx), "external-link")
                .on_select(move |_, cx| cx.open_url(&open_url))
                .into(),
        );
        entries.push(
            item(t("dialog.group.info.id_tooltip", cx), "copy")
                .on_select(move |_, cx| {
                    actions::copy_group_text(&copy_id, "dialog.group.info.id", cx)
                })
                .into(),
        );
    }
    if v.is_member {
        entries.push(MenuEntry::Separator);
        let represent = {
            let this = this.clone();
            let next = !v.is_representing;
            move |_: &mut Window, cx: &mut App| actions::represent(&this, next, cx)
        };
        entries.push(
            item(
                t(
                    if v.is_representing {
                        "dialog.group.actions.unrepresent_tooltip"
                    } else {
                        "dialog.group.actions.represent_tooltip"
                    },
                    cx,
                ),
                "tag",
            )
            .disabled(is("represent") || is_private)
            .on_select(represent)
            .into(),
        );
        let subscribe = {
            let this = this.clone();
            let next = !v.is_subscribed;
            move |_: &mut Window, cx: &mut App| actions::subscribe(&this, next, cx)
        };
        entries.push(
            item(
                t(
                    if v.is_subscribed {
                        "dialog.group.actions.unsubscribe"
                    } else {
                        "dialog.group.actions.subscribe"
                    },
                    cx,
                ),
                if v.is_subscribed { "bell-off" } else { "bell" },
            )
            .disabled(is("member-props"))
            .on_select(subscribe)
            .into(),
        );
        if v.can_edit_profile {
            entries.push(
                item(t("dialog.group.actions.edit_profile", cx), "pencil")
                    .disabled(is("profile"))
                    .on_select(on_w(super::profile_edit::open))
                    .into(),
            );
            entries.push(
                item(t("dialog.group.actions.edit_profile_media", cx), "image")
                    .disabled(is("profile"))
                    .on_select({
                        let this = this.clone();
                        move |_, cx| this.update(cx, |d, cx| d.open_media(cx))
                    })
                    .into(),
            );
        }
        if v.can_invite {
            entries.push(
                item(
                    t("dialog.group.actions.invite_to_group", cx),
                    "message-square",
                )
                .on_select(on_w(actions::invite))
                .into(),
            );
        }
        if v.can_manage_posts {
            entries.push(
                item(t("dialog.group.actions.create_post", cx), "ticket")
                    .on_select(on_w(super::post_editor::open_create))
                    .into(),
            );
        }
        if v.can_manage_calendar {
            entries.push(
                item(t("dialog.group.actions.create_event", cx), "calendar-plus")
                    .on_select(on_w(super::event_editor::open_create))
                    .into(),
            );
        }
        entries.push(
            item(
                t(
                    if v.can_manage_roles {
                        "dialog.group.actions.manage_roles"
                    } else {
                        "dialog.group.actions.view_roles"
                    },
                    cx,
                ),
                "key-round",
            )
            .on_select(on_w(super::roles_dialog::open))
            .into(),
        );
        if v.can_moderate {
            // `onOpenModeration`: closes the dialog and navigates to
            // `/tools/group-moderation/<id>`; the route has no parameter
            // here, so the page opens on its group picker.
            entries.push(
                item(t("dialog.group.actions.moderation_tools", cx), "settings")
                    .on_select(on_w(actions::open_moderation))
                    .into(),
            );
        }
        if v.can_set_visibility {
            entries.push(MenuEntry::Separator);
            let busy = is("member-props");
            let mut sub: Vec<MenuEntry> = Vec::new();
            for (value, name, key) in [
                (
                    GroupMemberVisibility::Visible,
                    "visible",
                    "dialog.group.actions.visibility_everyone",
                ),
                (
                    GroupMemberVisibility::Friends,
                    "friends",
                    "dialog.group.actions.visibility_friends",
                ),
                (
                    GroupMemberVisibility::Hidden,
                    "hidden",
                    "dialog.group.actions.visibility_hidden",
                ),
            ] {
                let checked = v.member_visibility == name;
                let this = this.clone();
                sub.push(
                    MenuItem::new(t(key, cx))
                        .checked(checked)
                        .disabled(busy)
                        // `onCheckedChange`: only turning one on acts.
                        .on_select(move |_, cx| {
                            if !checked {
                                actions::visibility(&this, value, cx)
                            }
                        })
                        .into(),
                );
            }
            entries.push(
                entity_action_sub(t("dialog.group.actions.visibility", cx), sub)
                    .icon("user")
                    .disabled(busy)
                    .into(),
            );
        }
        if v.can_leave || v.can_delete {
            entries.push(MenuEntry::Separator);
            let delete = v.can_delete;
            entries.push(
                item(
                    t(
                        if delete {
                            "dialog.group.actions.delete"
                        } else {
                            "dialog.group.actions.leave"
                        },
                        cx,
                    ),
                    if delete { "trash-2" } else { "log-out" },
                )
                .destructive()
                .disabled(is("leave") || is("delete"))
                .on_select(on_w(if delete {
                    actions::delete
                } else {
                    actions::leave
                }))
                .into(),
            );
        }
    } else {
        entries.push(MenuEntry::Separator);
        let blocked = v.is_blocked;
        let this = this.clone();
        let mut block = item(
            t(
                if blocked {
                    "dialog.group.actions.unblock"
                } else {
                    "dialog.group.actions.block"
                },
                cx,
            ),
            if blocked { "shield" } else { "shield-off" },
        )
        .disabled(is("block"))
        .on_select(move |window, cx| actions::block(&this, !blocked, window, cx));
        if blocked {
            block = block.destructive();
        }
        entries.push(block.into());
    }
    EntityActionDropdown::new("group-dialog-actions")
        .busy(d.busy())
        .entries(entries)
        .into_any_element()
}

/// `GroupDialogHeaderSection`.
pub(super) fn header(
    d: &GroupDialog,
    this: &Entity<GroupDialog>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let foreground = p.get("foreground");
    let group = d.group.as_ref();
    let v = d.view(cx);
    let endpoint = d.session.read(cx).endpoint.clone();
    let name = s(group, "name").to_string();
    let title = if !name.is_empty() {
        name.clone()
    } else if !d.title.is_empty() {
        d.title.clone()
    } else {
        "Group".to_string()
    };
    let url = group_url(group);
    let group_id = s(group, "id").to_string();

    // The icon (`iconUrl`, 256px), square, opening its preview.
    let raw_icon = s(group, "iconUrl");
    let icon_src = if raw_icon.is_empty() {
        String::new()
    } else {
        image_url(raw_icon, 256, &endpoint)
    };
    let preview_url = icon_src.clone();
    let media = {
        let preview_title = title.clone();
        let has_icon = !icon_src.is_empty();
        div().flex().justify_center().child(
            div()
                .id("group-dialog-icon")
                .flex()
                .size(px(256.))
                .flex_none()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .rounded(radius_lg())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.get("muted"))
                .when(has_icon, |el| {
                    el.cursor_pointer().on_click(move |_, window, cx| {
                        image_preview((preview_url.clone(), preview_title.clone()), window, cx)
                    })
                })
                .child(
                    RemoteImage::new(icon_src)
                        .size_hint(256.)
                        .rounded(8.)
                        .fallback(icon("users-round", 40., muted)),
                ),
        )
    };

    // The name, short code, languages and owner.
    let name_el = if name.is_empty() {
        div().min_w_0().child(title).into_any_element()
    } else {
        let copy = name;
        // The tooltip's wrapper does not shrink: a box that may holds it.
        div()
            .min_w_0()
            .overflow_hidden()
            .child(hint_tooltip(
                "group-dialog-name-tip",
                div()
                    .id("group-dialog-name")
                    .min_w_0()
                    .cursor_pointer()
                    .line_clamp(2)
                    .child(title)
                    .on_click(move |_, _, cx| {
                        actions::copy_group_text(&copy, "dialog.group.info.name", cx)
                    }),
                t("common.actions.copy", cx),
            ))
            .into_any_element()
    };
    let short_code = s(group, "shortCode");
    let discriminator = s(group, "discriminator");
    let subtitle = if !short_code.is_empty() && !discriminator.is_empty() {
        format!("{short_code}.{discriminator}")
    } else {
        s(group, "url").to_string()
    };
    let language_keys = super::language_keys(group.unwrap_or(&Value::Null));
    let languages_row = (!language_keys.is_empty()).then(|| {
        let count = language_keys.len();
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.))
            .text_color(muted)
            .child(icon("globe", 14., muted).opacity(0.7))
            .child(div().flex().flex_wrap().min_w_0().items_center().children(
                language_keys.iter().enumerate().map(|(i, key)| {
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .child(language_name(key, cx))
                        .when(i + 1 < count, |el| {
                            el.child(div().mx(px(4.)).opacity(0.5).child("\u{b7}"))
                        })
                }),
            ))
    });
    let owner_id = s(group, "ownerId").to_string();
    let owner_row = (!owner_id.is_empty()).then(|| {
        let label = if v.is_owner {
            "You".to_string()
        } else if v.owner_display_name != owner_id && !v.owner_display_name.is_empty() {
            v.owner_display_name.clone()
        } else {
            owner_id.clone()
        };
        let this = this.clone();
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.))
            .text_color(muted)
            .child(hint_tooltip(
                "group-dialog-owner-tip",
                div()
                    .flex_none()
                    .opacity(0.7)
                    .child(icon("crown", 14., muted)),
                t("dialog.group.label.owner_2", cx),
            ))
            .child(
                div().min_w_0().overflow_hidden().child(hint_tooltip(
                    "group-dialog-owner-link-tip",
                    div()
                        .id("group-dialog-owner")
                        .min_w_0()
                        .truncate()
                        .cursor_pointer()
                        .hover(move |s| s.text_color(foreground))
                        .on_click(move |_, window, cx| actions::open_owner(&this, window, cx))
                        .child(label),
                    t("dialog.group.action.open_group_owner_profile", cx),
                )),
            )
    });
    let title_block = div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .min_w_0()
                .items_start()
                .gap(px(6.))
                .text_size(px(18.))
                .line_height(px(22.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(name_el),
        )
        .when(!subtitle.is_empty(), |el| {
            el.child(
                div()
                    .font_family(MONO)
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(subtitle.clone()),
            )
        })
        .children(languages_row)
        .children(owner_row);

    // The primary action: cancel the request, join, or (un)represent.
    let primary = {
        let status = d.action_status.as_str();
        let this = this.clone();
        if v.member_status == "requested" {
            Button::new(
                "group-dialog-primary",
                t("dialog.group.actions.cancel_join_request_tooltip", cx),
            )
            .icon("x")
            .variant(ButtonVariant::Outline)
            .disabled(status == "cancel-request")
            .on_click(move |_, _, cx| actions::cancel_request(&this, cx))
        } else if !v.is_member {
            Button::new(
                "group-dialog-primary",
                t("dialog.group.actions.join_group_tooltip", cx),
            )
            .icon("log-in")
            .variant(ButtonVariant::Default)
            .disabled(!v.can_join || status == "join")
            .on_click(move |_, _, cx| actions::join(&this, cx))
        } else {
            let next = !v.is_representing;
            let is_private = s(group, "privacy") == "private";
            Button::new(
                "group-dialog-primary",
                t(
                    if v.is_representing {
                        "dialog.group.actions.unrepresent_tooltip"
                    } else {
                        "dialog.group.actions.represent_tooltip"
                    },
                    cx,
                ),
            )
            .icon("tag")
            .variant(if v.is_representing {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Outline
            })
            .disabled(status == "represent" || (!v.is_representing && is_private))
            .on_click(move |_, _, cx| actions::represent(&this, next, cx))
        }
        .size(ButtonSize::Lg)
    };
    let actions_row = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().flex_1().min_w_0().child(primary))
        .children((!group_id.is_empty()).then(|| favorite_button(d, this, cx)))
        .child(action_menu(d, &v, this, &url, cx));

    // The verified and join state badges.
    let notable_join = !v.join_state.is_empty() && v.join_state != "open";
    let verified = b_verified(group);
    let badges = (verified || notable_join).then(|| {
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .when(verified, |el| {
                el.child(
                    Badge::new(t("dialog.group.tags.verified", cx)).variant(BadgeVariant::Outline),
                )
            })
            .when(notable_join, |el| {
                el.child(
                    Badge::new(value_label("join_state", &v.join_state, cx))
                        .variant(BadgeVariant::Outline),
                )
            })
    });

    // The metrics.
    let membership = if v.member_status.is_empty() {
        s(group, "membershipStatus").to_string()
    } else {
        v.member_status
    };
    let metrics = div()
        .grid()
        .grid_cols(2)
        .gap_x(px(12.))
        .gap_y(px(8.))
        .child(rail_metric(
            t("dialog.group.info.members", cx),
            num(group, "memberCount").to_string(),
            cx,
        ))
        .child(rail_metric(
            t("dashboard.widget.feed_online", cx),
            num(group, "onlineMemberCount").to_string(),
            cx,
        ))
        .child(rail_metric(
            t("dialog.group.label.privacy", cx),
            value_label("privacy", s(group, "privacy"), cx),
            cx,
        ))
        .child(rail_metric(
            t("dialog.group.label.membership", cx),
            value_label("membership", &membership, cx),
            cx,
        ));

    // The facts: URL, ID and links.
    let facts = (!group_id.is_empty()).then(|| {
        let mut list = entity_fact_list(cx)
            .border_t_1()
            .border_color(p.get("stroke-subtle"))
            .pt(px(12.));
        if !url.is_empty() {
            let (open, copy) = (url.clone(), url.clone());
            let display = url
                .strip_prefix("https://")
                .or_else(|| url.strip_prefix("http://"))
                .unwrap_or(&url)
                .to_string();
            list = list.child(
                EntityFactRow::new(t("dialog.group.info.url", cx)).child(
                    EntityFactValue::new("group-dialog-fact-url", display)
                        .title(url.clone())
                        .child(entity_fact_action(
                            "group-dialog-open-url",
                            t("common.actions.open_link", cx),
                            "external-link",
                            move |_, cx| cx.open_url(&open),
                        ))
                        .child(entity_fact_action(
                            "group-dialog-copy-url",
                            t("common.actions.copy", cx),
                            "copy",
                            move |_, cx| {
                                actions::copy_group_text(&copy, "dialog.group.info.url", cx)
                            },
                        )),
                ),
            );
        }
        let copy_id = group_id.clone();
        list = list.child(
            EntityFactRow::new(t("dialog.group.info.id", cx)).child(
                EntityFactValue::new("group-dialog-fact-id", compact_id(&group_id))
                    .title(group_id.clone())
                    .child(entity_fact_action(
                        "group-dialog-copy-id",
                        t("dialog.group.info.id_tooltip", cx),
                        "copy",
                        move |_, cx| actions::copy_group_text(&copy_id, "dialog.group.info.id", cx),
                    )),
            ),
        );
        for (i, link) in strings(group, "links").iter().enumerate() {
            list = list.child(entity_link_fact_row(
                ("group-dialog-link", i),
                crate::entity::bio_link::fact(link),
                |link, _, cx| cx.open_url(link),
                |link, _, cx| actions::copy_group_text(link, "dialog.group.info.links", cx),
                cx,
            ));
        }
        list
    });

    let mut card = EntityOverviewCard::new().media(media);
    card = card.child(title_block).child(actions_row);
    if let Some(row) = badges {
        card = card.child(row);
    }
    card = card.child(separator(cx)).child(metrics);
    if let Some(f) = facts {
        card = card.child(f);
    }
    if !d.detail.is_empty() {
        card = card.child(separator(cx)).child(
            div()
                .text_size(px(12.))
                .text_color(muted)
                .child(d.detail.clone()),
        );
    }
    card.into_any_element()
}

fn b_verified(group: Option<&Value>) -> bool {
    super::b(group, "isVerified")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_urls() {
        assert_eq!(
            compact_id("grp_12345678-aaaa-bbbb-cccc-1234567890ab"),
            "grp_12345678\u{2026}90ab"
        );
        assert_eq!(compact_id("grp_1"), "grp_1\u{2026}rp_1");
        assert_eq!(
            vrchat_group_url("grp_x"),
            "https://vrchat.com/home/group/grp_x"
        );
        assert_eq!(vrchat_group_url(""), "");
    }
}
