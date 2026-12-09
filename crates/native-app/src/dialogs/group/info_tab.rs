//! The Overview tab (`GroupDialogTabPanels`' `overview` panel): the banner,
//! the description, the open instances button, the announcement, the rules,
//! the recent events and the basics
//! (`GroupOverviewSection`, `ExpandableText`, `GroupAnnouncementPanel`).

use gpui::{
    div, prelude::*, AnyElement, App, Context, Div, ElementId, Entity, FontWeight, SharedString,
    Window,
};
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{format_date_filter_or_fallback, DateFilter};
use vrcx_0_native_kit::entity_dialog::{
    entity_dialog_tab_content, EntityInfoBlock, EntityInfoGrid,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, theme};

use super::{s, strings, GroupDialog};
use crate::entity::actions::{image_preview, open_user};
use crate::entity::text::{date_prefs, translatable_text, Density};
use crate::entity::user::image_url;

/// `GroupOverviewSection`: a titled bordered card with an optional action.
fn section(
    title: impl Into<SharedString>,
    action: Option<AnyElement>,
    body: impl IntoElement,
    cx: &App,
) -> Div {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(8.))
        .rounded(radius_md())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.alpha("card", 40.))
        .p(px(12.))
        .child(
            div()
                .flex()
                .min_w_0()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.get("foreground"))
                        .child(title.into()),
                )
                .children(action),
        )
        .child(div().min_w_0().child(body))
}

/// `ExpandableText`: `lines` lines, with a toggle when the text runs
/// longer (the web measures the overflow; this guesses from the length and
/// the line breaks).
fn expandable(
    d: &GroupDialog,
    this: &Entity<GroupDialog>,
    key: &'static str,
    text: String,
    lines: usize,
    size: f32,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let expanded = d.expanded.contains(key);
    let long = text.chars().count() > lines * 64 || text.lines().count() > lines;
    let this = this.clone();
    div()
        .min_w_0()
        .child(
            div()
                .text_size(px(size))
                .text_color(p.get("muted-foreground"))
                .when(!expanded, |el| el.line_clamp(lines))
                .child(text),
        )
        .when(long || expanded, |el| {
            el.child(
                div().mt(px(4.)).child(
                    Button::new(
                        (ElementId::from("group-dialog-expand"), key),
                        t(
                            if expanded {
                                "dialog.group.posts.collapse"
                            } else {
                                "dialog.group.posts.expand"
                            },
                            cx,
                        ),
                    )
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Xs)
                    .on_click(move |_, _, cx| {
                        this.update(cx, |d, cx| {
                            if !d.expanded.remove(key) {
                                d.expanded.insert(key);
                            }
                            cx.notify();
                        })
                    }),
                ),
            )
        })
        .into_any_element()
}

/// A translatable text section (`TranslatableText` around a
/// `GroupOverviewSection` with an `ExpandableText`).
#[allow(clippy::too_many_arguments)]
fn text_section(
    d: &GroupDialog,
    this: &Entity<GroupDialog>,
    key: &'static str,
    title: SharedString,
    source: &str,
    lines: usize,
    size: f32,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let entity_id = s(d.group.as_ref(), "id").to_string();
    let parts = translatable_text(
        (ElementId::from("group-dialog-translation"), key),
        source,
        &entity_id,
        Density::Button,
        window,
        cx,
    );
    let body = div()
        .flex()
        .flex_col()
        .min_w_0()
        .children(parts.meta)
        .child(expandable(d, this, key, parts.text, lines, size, cx))
        .children(parts.error);
    section(title, parts.action, body, cx)
}

/// `announcementUserId` / `announcementUserLabel` for `author` or `editor`.
fn announcement_user(announcement: &Value, key: &str) -> (String, String) {
    let nested = announcement.get(key).filter(|n| n.is_object());
    let first = |values: Vec<&str>| {
        values
            .into_iter()
            .find(|v| !v.is_empty())
            .unwrap_or("")
            .to_string()
    };
    let id = first(vec![
        s(Some(announcement), &format!("{key}Id")),
        s(Some(announcement), &format!("{key}UserId")),
        s(nested, "id"),
        s(nested, "userId"),
    ]);
    let label = first(vec![
        s(Some(announcement), &format!("{key}DisplayName")),
        s(Some(announcement), &format!("{key}Name")),
        s(Some(announcement), &format!("{key}Username")),
    ]);
    (id, label)
}

/// `GroupPostUserButton`: a label and the user's name, opening their
/// dialog; nothing without a known name.
fn user_button(
    d: &GroupDialog,
    id_key: &'static str,
    id: String,
    name: String,
    label: SharedString,
    cx: &App,
) -> Option<AnyElement> {
    let p = theme(cx).palette().clone();
    let name = if name.is_empty() {
        d.session
            .read(cx)
            .roster
            .friends
            .get(&id)
            .map(|f| f.display_name.clone())
            .unwrap_or_default()
    } else {
        name
    };
    if name.is_empty() || name == id {
        return None;
    }
    let target = (id, name.clone());
    Some(
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(label)
            .child(
                div()
                    .id(id_key)
                    .cursor_pointer()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.get("foreground"))
                    .on_click(move |_, window, cx| open_user(target.clone(), window, cx))
                    .child(name),
            )
            .into_any_element(),
    )
}

/// `GroupAnnouncementPanel`.
fn announcement_section(
    d: &GroupDialog,
    this: &Entity<GroupDialog>,
    announcement: &Value,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let endpoint = d.session.read(cx).endpoint.clone();
    let prefs = date_prefs(d.session.read(cx));
    let date =
        |value: &str| format_date_filter_or_fallback(value, DateFilter::Long, &prefs, "", value);
    let a = Some(announcement);
    let title = {
        let own = s(a, "title");
        if own.is_empty() {
            t("dialog.group.info.announcement", cx).to_string()
        } else {
            own.to_string()
        }
    };
    let entity_id = {
        let own = s(a, "id");
        if own.is_empty() {
            s(d.group.as_ref(), "id")
        } else {
            own
        }
        .to_string()
    };
    let parts = translatable_text(
        "group-dialog-announcement-translation",
        s(a, "text"),
        &entity_id,
        Density::Button,
        window,
        cx,
    );
    let text = if parts.text.is_empty() {
        "\u{2014}".to_string()
    } else {
        parts.text.clone()
    };

    let raw_image = s(a, "imageUrl").to_string();
    let image = (!raw_image.is_empty()).then(|| {
        let preview = image_url(&raw_image, 1024, &endpoint);
        let preview_title = title.clone();
        div()
            .id("group-dialog-announcement-image")
            .flex_none()
            .size(px(64.))
            .overflow_hidden()
            .rounded(radius_md())
            .cursor_pointer()
            .on_click(move |_, window, cx| {
                image_preview((preview.clone(), preview_title.clone()), window, cx)
            })
            .child(
                RemoteImage::new(image_url(&raw_image, 128, &endpoint))
                    .size_hint(64.)
                    .rounded(6.),
            )
    });

    // `announcementRoleNames`.
    let role_ids = strings(a, "roleIds");
    let roles = d
        .group
        .as_ref()
        .and_then(|g| g.get("roles"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let role_names: Vec<String> = role_ids
        .iter()
        .map(|id| {
            roles
                .iter()
                .find(|r| s(Some(r), "id") == id)
                .map(|r| {
                    let name = s(Some(r), "name");
                    if name.is_empty() { "Role" } else { name }.to_string()
                })
                .unwrap_or_else(|| id.clone())
        })
        .filter(|n| !n.is_empty())
        .collect();

    let (author_id, author_name) = announcement_user(announcement, "author");
    let (editor_id, editor_name) = announcement_user(announcement, "editor");
    let created = s(a, "createdAt");
    let updated = s(a, "updatedAt");
    let dated = |label: SharedString, value: String| {
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(label)
            .child(div().text_color(p.get("content-secondary")).child(value))
            .into_any_element()
    };
    let mut meta: Vec<AnyElement> = Vec::new();
    if !role_names.is_empty() {
        meta.push(
            div()
                .max_w_full()
                .child(Badge::new(role_names.join(", ")).variant(BadgeVariant::Outline))
                .into_any_element(),
        );
    }
    if !author_id.is_empty() || !author_name.is_empty() {
        let label = t("table.import.author", cx);
        if author_id.is_empty() {
            meta.push(
                div()
                    .flex()
                    .gap(px(4.))
                    .child(label)
                    .child(
                        div()
                            .text_color(p.get("foreground"))
                            .child(author_name.clone()),
                    )
                    .into_any_element(),
            );
        } else {
            meta.extend(user_button(
                d,
                "group-dialog-announcement-author",
                author_id,
                author_name,
                label,
                cx,
            ));
        }
    }
    if !editor_id.is_empty() || !editor_name.is_empty() {
        let label = t("dialog.group.posts.edited_by", cx);
        if editor_id.is_empty() {
            meta.push(
                div()
                    .flex()
                    .gap(px(4.))
                    .child(label)
                    .child(
                        div()
                            .text_color(p.get("foreground"))
                            .child(editor_name.clone()),
                    )
                    .into_any_element(),
            );
        } else {
            meta.extend(user_button(
                d,
                "group-dialog-announcement-editor",
                editor_id,
                editor_name,
                label,
                cx,
            ));
        }
    }
    if !created.is_empty() {
        meta.push(dated(t("dialog.group.posts.created_at", cx), date(created)));
    }
    if !updated.is_empty() {
        meta.push(dated(t("dialog.group.posts.edited_at", cx), date(updated)));
    }

    let body = div()
        .flex()
        .flex_col()
        .min_w_0()
        .text_size(px(14.))
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(title.clone()),
        )
        .child(
            div()
                .mt(px(6.))
                .flex()
                .min_w_0()
                .items_start()
                .gap(px(8.))
                .children(image)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .children(parts.meta)
                        .child(expandable(d, this, "announcement", text, 2, 12., cx))
                        .children(parts.error),
                ),
        )
        .child(
            div()
                .mt(px(6.))
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(8.))
                .gap_y(px(4.))
                .text_size(px(12.))
                .text_color(muted)
                .children(meta),
        );
    section(
        t("dialog.group.info.announcement", cx),
        parts.action,
        body,
        cx,
    )
}

/// The Overview tab.
pub(super) fn info_tab(
    d: &mut GroupDialog,
    this: &Entity<GroupDialog>,
    window: &mut Window,
    cx: &mut Context<GroupDialog>,
) -> AnyElement {
    let show_events = super::events_tab::start_summary(d, cx);
    let d = &*d;
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let group = d.group.as_ref();
    let endpoint = d.session.read(cx).endpoint.clone();
    let prefs = date_prefs(d.session.read(cx));
    let date =
        |value: &str| format_date_filter_or_fallback(value, DateFilter::Long, &prefs, "", value);
    let title = {
        let name = s(group, "name");
        if name.is_empty() { "Group" } else { name }.to_string()
    };

    // The banner (`bannerUrl`, 1024px), 6:1, opening its preview.
    let raw_banner = s(group, "bannerUrl");
    let banner_url = if raw_banner.is_empty() {
        String::new()
    } else {
        image_url(raw_banner, 1024, &endpoint)
    };
    let banner = {
        let has = !banner_url.is_empty();
        let preview = (banner_url.clone(), title.clone());
        div()
            .id("group-dialog-banner")
            .flex()
            .w_full()
            .aspect_ratio(6.)
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(radius_md())
            .bg(p.get("muted"))
            .when(has, |el| {
                el.cursor_pointer()
                    .on_click(move |_, window, cx| image_preview(preview.clone(), window, cx))
            })
            .child(
                RemoteImage::new(banner_url)
                    .size_hint(1024.)
                    .rounded(6.)
                    .fallback(icon("image", 24., muted)),
            )
    };

    let mut panel = entity_dialog_tab_content("group-dialog-overview", window, cx)
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(banner);

    let description = s(group, "description").to_string();
    if !description.is_empty() {
        panel = panel.child(text_section(
            d,
            this,
            "description",
            t("dialog.group.overview.description", cx),
            &description,
            4,
            14.,
            window,
            cx,
        ));
    }

    // The open instances button (`activeInstances`).
    let instance_count = d.active_instance_count(cx);
    if instance_count > 0 {
        let open = this.clone();
        let online = p.get("status-online");
        panel = panel.child(
            div()
                .id("group-dialog-open-instances")
                .flex()
                .items_center()
                .justify_between()
                .w_full()
                .px(px(12.))
                .py(px(10.))
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.alpha("card", 40.))
                .cursor_pointer()
                .hover(|s| s.bg(p.get("accent")))
                .on_click(move |_, _, cx| open.update(cx, |d, cx| d.set_tab("instances", cx)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(14.))
                        .child(div().size(px(8.)).rounded_full().bg(online))
                        .child(t_with(
                            "dialog.group.overview.open_instances",
                            &[("count", instance_count.to_string())],
                            cx,
                        )),
                )
                .child(icon("chevron-right", 16., muted).opacity(0.6)),
        );
    }

    // `announcement`: the group's posts' first, else its own.
    let announcement = group
        .and_then(|g| g.get("posts"))
        .and_then(Value::as_array)
        .and_then(|posts| posts.first())
        .filter(|a| a.is_object())
        .or_else(|| {
            group
                .and_then(|g| g.get("announcement"))
                .filter(|a| a.is_object())
        })
        .cloned();
    if let Some(a) = announcement
        .as_ref()
        .filter(|a| !s(Some(a), "id").is_empty() || !s(Some(a), "title").is_empty())
    {
        panel = panel.child(announcement_section(d, this, a, window, cx));
    }

    let rules = s(group, "rules").to_string();
    if !rules.is_empty() {
        panel = panel.child(text_section(
            d,
            this,
            "rules",
            t("dialog.group.info.rules", cx),
            &rules,
            3,
            14.,
            window,
            cx,
        ));
    }

    // The recent events (`GroupEventSummary`).
    if show_events {
        let open = this.clone();
        let action = Button::new(
            "group-dialog-open-events",
            t("dialog.group.overview.open_events", cx),
        )
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::Xs)
        .text_color(muted)
        .icon_end("chevron-right")
        .on_click(move |_, _, cx| open.update(cx, |d, cx| d.set_tab("events", cx)))
        .into_any_element();
        panel = panel.child(section(
            t("dialog.group.overview.recent_events", cx),
            Some(action),
            super::events_tab::events_summary(d, this, cx),
            cx,
        ));
    }

    // The basics.
    let mut grid = EntityInfoGrid::new("group-dialog-basics");
    let created = {
        let own = s(group, "createdAt");
        if own.is_empty() {
            s(group, "created_at")
        } else {
            own
        }
    };
    if !created.is_empty() {
        grid = grid.block(
            EntityInfoBlock::new(
                "group-dialog-created-at",
                t("dialog.group.info.created_at", cx),
            )
            .value(date(created)),
        );
    }
    if let Some(last) = d.previous.first().map(|r| date(&r.created_at)) {
        if !last.is_empty() {
            let this = this.clone();
            grid = grid.block(
                EntityInfoBlock::new(
                    "group-dialog-last-visited",
                    t("dialog.group.info.last_visited", cx),
                )
                .value(last)
                .on_click(move |_, cx| this.update(cx, |d, cx| d.set_tab("instance-history", cx))),
            );
        }
    }
    let roles = group
        .and_then(|g| g.get("roles"))
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    if roles > 0 {
        let this = this.clone();
        grid = grid.block(
            EntityInfoBlock::new("group-dialog-roles", t("dialog.group.info.roles", cx))
                .value(roles.to_string())
                .on_click(move |_, cx| this.update(cx, |d, cx| d.set_tab("members", cx))),
        );
    }
    let tags: Vec<String> = strings(group, "tags")
        .into_iter()
        .filter(|tag| !tag.starts_with("admin_"))
        .collect();
    if !tags.is_empty() {
        grid = grid.block(
            EntityInfoBlock::new("group-dialog-tags", t("dialog.avatar.info.tags", cx))
                .full()
                .value_element(
                    div().flex().flex_wrap().gap(px(6.)).children(
                        tags.iter()
                            .map(|tag| Badge::new(tag.clone()).variant(BadgeVariant::Outline)),
                    ),
                ),
        );
    }
    panel = panel.child(section(
        t("dialog.group.overview.basics", cx),
        None,
        grid,
        cx,
    ));
    panel.into_any_element()
}
