//! `UserDialogInfoTab`: the current status (`UserDialogPresenceSection`),
//! notes and memo, the bio, profile details and the activity summary.

use gpui::{
    div, prelude::*, AnyElement, App, Div, Entity, FontWeight, RenderOnce, SharedString, Window,
};
use serde_json::Value;
use vrcx_0_native_kit::components::{
    icon, separator, Button, ButtonSize, ButtonVariant, Expandable,
};
use vrcx_0_native_kit::dates::{
    format_date_time, time_to_text, DateOptions, FormatStyle, TimeUnitLabels,
};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, Popover};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::{radius_md, radius_xl, theme};
use vrcx_0_native_kit::timeline::{Timeline, TimelineGeometry};

use super::{actions, b, s, Represented, UserDialog};
use crate::entity::actions::{open_group, open_world, WorldTarget};
use crate::entity::instance::{ActionVariant, InstanceActionBar, InstanceTarget};
use crate::entity::location::Location;
use crate::entity::text::{date_prefs, translatable_text, Density};
use crate::entity::user::image_url;
use crate::feed::avatar_author::{avatar_info, open_author, AvatarInfo};
use crate::roster::Place;

const DASH: &str = "\u{2014}";

/// An `InfoStat`'s `onClick`.
type OnClick = Option<Box<dyn Fn(&mut Window, &mut App)>>;

/// `replaceBioSymbols`: VRChat's full-width stand-ins back to ASCII,
/// runs of spaces collapsed, the end trimmed.
pub(super) fn bio_symbols(text: &str) -> String {
    const SYMBOLS: [(char, char); 27] = [
        ('@', '＠'),
        ('#', '＃'),
        ('$', '＄'),
        ('%', '％'),
        ('&', '＆'),
        ('=', '＝'),
        ('+', '＋'),
        ('/', '⁄'),
        ('\\', '＼'),
        (';', ';'),
        (':', '˸'),
        (',', '‚'),
        ('?', '？'),
        ('!', 'ǃ'),
        ('"', '＂'),
        ('<', '≺'),
        ('>', '≻'),
        ('.', '․'),
        ('^', '＾'),
        ('{', '｛'),
        ('}', '｝'),
        ('[', '［'),
        (']', '］'),
        ('(', '（'),
        (')', '）'),
        ('|', '｜'),
        ('*', '∗'),
    ];
    let mapped: String = text
        .chars()
        .map(|c| {
            SYMBOLS
                .iter()
                .find(|(_, wide)| *wide == c)
                .map_or(c, |(ascii, _)| *ascii)
        })
        .collect();
    let mut out = String::with_capacity(mapped.len());
    let mut last_space = false;
    for c in mapped.chars() {
        if c == ' ' {
            if !last_space {
                out.push(c);
            }
            last_space = true;
        } else {
            out.push(c);
            last_space = false;
        }
    }
    out.trim_end().to_string()
}

/// `formatLocalizedActivityDate`: medium date and time, `—` when unset.
fn activity_date(value: &str, d: &UserDialog, cx: &App) -> String {
    let options = DateOptions {
        date_style: Some(FormatStyle::Medium),
        time_style: Some(FormatStyle::Medium),
        ..DateOptions::new()
    };
    let prefs = date_prefs(d.session.read(cx));
    format_date_time(value, &options, &prefs, None, DASH)
}

/// `formatStatsDuration`.
fn stats_duration(ms: f64) -> String {
    if ms > 0. {
        time_to_text(ms, false, &TimeUnitLabels::default(), " ")
    } else {
        DASH.into()
    }
}

/// `InfoPanel`: a small card with a title, an optional action, and the
/// content in a column.
fn info_panel(
    title: SharedString,
    action: Option<AnyElement>,
    gap: f32,
    children: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(12.))
        .py(px(12.))
        .rounded(radius_xl())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.alpha("card", 40.))
        .text_size(px(14.))
        .child(
            div()
                .flex()
                .min_w_0()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .px(px(12.))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.get("foreground"))
                        .child(title),
                )
                .children(action),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap(px(gap))
                .px(px(12.))
                .children(children),
        )
        .into_any_element()
}

/// `InfoStat`'s label over its value (`—` when empty), or `body` in its
/// place.
fn stat_text(
    label: SharedString,
    value: Option<String>,
    body: Option<AnyElement>,
    cx: &App,
) -> Div {
    let p = theme(cx).palette().clone();
    div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_size(px(13.))
                .line_height(px(13. * 1.375))
                .text_color(p.get("content-tertiary"))
                .child(label),
        )
        .child(body.unwrap_or_else(|| {
            div()
                .truncate()
                .text_size(px(14.))
                .line_height(px(14. * 1.375))
                .text_color(p.get("content-secondary"))
                .child(
                    value
                        .filter(|v| !v.is_empty())
                        .unwrap_or_else(|| DASH.into()),
                )
                .into_any_element()
        }))
}

/// `InfoStat`: a label over its value (`—` when empty), or `body` in its
/// place; with `on_click` a ghost button with a chevron.
fn info_stat(
    id: impl Into<SharedString>,
    label: SharedString,
    value: Option<String>,
    body: Option<AnyElement>,
    on_click: OnClick,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let inner = stat_text(label, value, body, cx);
    let row = div()
        .id(id.into())
        .flex()
        .min_w_0()
        .items_start()
        .mx(px(-8.))
        .px(px(8.))
        .py(px(6.))
        .rounded(radius_md())
        .child(inner);
    match on_click {
        Some(f) => {
            let muted = p.get("muted-foreground");
            row.cursor_pointer()
                .hover(|el| el.bg(p.get("state-hover-surface")))
                .on_click(move |_, window, cx| f(window, cx))
                .child(
                    div()
                        .ml(px(8.))
                        .flex_none()
                        .self_center()
                        .opacity(0.4)
                        .child(icon("chevron-right", 16., muted)),
                )
                .into_any_element()
        }
        None => row.into_any_element(),
    }
}

/// The friendship stat as a popover trigger: the stat with a chevron that
/// brightens while the history is open.
#[derive(IntoElement)]
struct HistoryTrigger {
    label: SharedString,
    value: String,
    expanded: bool,
}

impl Expandable for HistoryTrigger {
    fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
}

impl RenderOnce for HistoryTrigger {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let hover = p.get("state-hover-surface");
        let expanded = self.expanded;
        div()
            .id("user-dialog-relationship")
            .flex()
            .min_w_0()
            .items_start()
            .mx(px(-8.))
            .px(px(8.))
            .py(px(6.))
            .rounded(radius_md())
            .cursor_pointer()
            .hover(|el| el.bg(hover))
            .child(stat_text(self.label, Some(self.value), None, cx))
            .child(
                div()
                    .ml(px(8.))
                    .flex_none()
                    .self_center()
                    .opacity(if expanded { 0.8 } else { 0.4 })
                    .child(icon("chevron-right", 16., muted)),
            )
    }
}

/// `UserRelationshipStat`: the latest friend or unfriend date, a popover
/// with the whole history when the friend log has any.
fn relationship_stat(d: &UserDialog, cx: &App) -> Option<AnyElement> {
    let latest = d.relationship.first();
    let raw = latest
        .map(|e| e.created_at.as_str())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| friended_at(d));
    let date = activity_date(raw, d, cx);
    if date == DASH {
        return None;
    }
    let label = t(
        if latest.is_some_and(|e| e.unfriend) {
            "dialog.user.info.unfriended"
        } else {
            "dialog.user.info.friended"
        },
        cx,
    );
    if latest.is_none() {
        return Some(info_stat(
            "user-dialog-friended",
            label,
            Some(date),
            None,
            None,
            cx,
        ));
    }
    let entries: Vec<(SharedString, String)> = d
        .relationship
        .iter()
        .map(|e| {
            let key = if e.unfriend {
                "view.friend_log.filters.Unfriend"
            } else {
                "view.friend_log.filters.Friend"
            };
            (t(key, cx), activity_date(&e.created_at, d, cx))
        })
        .collect();
    let title = t("dialog.user.info.relationship_history", cx);
    let p = theme(cx).palette().clone();
    Some(
        Popover::new(
            "user-dialog-relationship-history",
            HistoryTrigger {
                label,
                value: date,
                expanded: false,
            },
        )
        .align(Align::End)
        .width(256.)
        .flush()
        .content(move |_, window, cx| {
            let muted = p.get("muted-foreground");
            let mut timeline = Timeline::new(0).geometry(TimelineGeometry {
                indent: 20.,
                gap: 12.,
                indicator_size: 8.,
                indicator_top: 4.,
                axis: -10.,
                line_top: 14.,
                line_trim: 12.,
                ring_width: 2.,
            });
            for (name, when) in entries {
                timeline = timeline.item(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(name),
                        )
                        .child(
                            div()
                                .mt(px(2.))
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(muted)
                                .child(when),
                        ),
                );
            }
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(12.))
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .id("user-dialog-relationship-scroll")
                        .max_h(px(288.))
                        .smooth_scroll_y(window, cx)
                        .child(timeline),
                )
        })
        .into_any_element(),
    )
}

/// `AdaptiveTextBlock` / `TextScroll`: pre-wrapped muted text, scrolling
/// past `max_h`.
fn text_block(
    id: &'static str,
    text: String,
    max_h: f32,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .id(id)
        .max_h(px(max_h))
        .smooth_scroll_y(window, cx)
        .text_size(px(13.))
        .line_height(px(18.))
        .text_color(p.get("muted-foreground"))
        .whitespace_normal()
        .child(if text.trim().is_empty() {
            DASH.to_string()
        } else {
            text
        })
        .into_any_element()
}

/// `UserDialogPresenceSection`.
fn presence_section(
    d: &UserDialog,
    this: &Entity<UserDialog>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let location = d.presence_location(cx);
    if location.is_empty() {
        return None;
    }
    let p = theme(cx).palette().clone();
    let session = d.session.clone();
    let endpoint = session.read(cx).endpoint.clone();
    let place = Place::parse(&location);
    let profile = d.profile.as_ref();
    let world_title = [
        s(profile, "worldName"),
        s(profile, "$worldName"),
        s(d.world.as_ref(), "name"),
        place.world_id.as_str(),
    ]
    .into_iter()
    .find(|v| !v.is_empty())
    .unwrap_or("")
    .to_string();
    let mut children: Vec<AnyElement> = Vec::new();
    if location.contains(':') {
        let thumb_raw = match s(d.world.as_ref(), "thumbnailImageUrl") {
            "" => s(d.world.as_ref(), "imageUrl"),
            url => url,
        };
        let thumb = if thumb_raw.is_empty() {
            String::new()
        } else {
            image_url(thumb_raw, 256, &endpoint)
        };
        let open = {
            let (target, title) = (location.clone(), world_title.clone());
            move |window: &mut Window, cx: &mut App| {
                open_world(
                    WorldTarget {
                        target: target.clone(),
                        title: title.clone(),
                        ..Default::default()
                    },
                    window,
                    cx,
                )
            }
        };
        let open_thumb = open.clone();
        let placeholder = icon("image", 24., p.get("muted-foreground")).opacity(0.5);
        let instance = d.instance.clone();
        let short_name = [s(instance.as_ref(), "shortName"), place.short_name.as_str()]
            .into_iter()
            .find(|v| !v.is_empty())
            .unwrap_or("")
            .to_string();
        let target = InstanceTarget {
            short_name,
            world_name: s(profile, "worldName").to_string(),
            ..InstanceTarget::new(location.clone())
        };
        let players = crate::entity::instance::user_count(instance.as_ref());
        let capacity = crate::entity::instance::capacity(instance.as_ref());
        let friend_count = session
            .read(cx)
            .roster
            .friends
            .values()
            .filter(|f| {
                f.presence
                    .location
                    .as_ref()
                    .is_some_and(|l| l.tag == location)
            })
            .count();
        let refresh_this = this.clone();
        // DELIBERATE divergence from the TSX `UserDialogPresenceSection`: the
        // count / friends / tag summary gets its own row between the world
        // title and the location rather than trailing the action buttons, so
        // it never overflows the card.
        let summary = InstanceActionBar::new("user-dialog-instance-summary", target.clone())
            .instance(instance.clone())
            .friend_count(friend_count)
            .counts(players, capacity)
            .count_left()
            .show_launch(false)
            .show_invite(false)
            .show_refresh(false);
        let mut bar = InstanceActionBar::new("user-dialog-instance-bar", target)
            .instance(instance)
            .friend_count(friend_count)
            .counts(players, capacity)
            .count_left()
            .variant(ActionVariant::Prominent)
            .show_summary(false)
            .refresh_tooltip(t("dialog.user.info.refresh_instance_info", cx))
            .on_refresh(std::rc::Rc::new(move |_, _, cx| {
                refresh_this.update(cx, |d, cx| d.refresh_location(cx));
                None
            }));
        // `showHistory={Boolean(previousInstances.length)}`,
        // `onHistory={onShowInstanceHistory}`.
        if super::instance_history_tab::cached_count(&d.user_id) > 0 {
            let history_this = this.clone();
            bar = bar.history(move |_, cx| history_this.update(cx, |d, cx| d.open_history(cx)));
        }
        children.push(
            div()
                .flex()
                .min_w_0()
                .gap(px(12.))
                .child(
                    div()
                        .id("user-dialog-world-thumb")
                        .flex()
                        .flex_none()
                        .w(px(96.))
                        .h(px(72.))
                        .items_center()
                        .justify_center()
                        .overflow_hidden()
                        .rounded(radius_md())
                        .bg(p.get("muted"))
                        .cursor_pointer()
                        .on_click(move |_, window, cx| open_thumb(window, cx))
                        .child(if thumb.is_empty() {
                            placeholder.into_any_element()
                        } else {
                            RemoteImage::new(thumb)
                                .size_hint(96.)
                                .fallback(
                                    icon("image", 24., p.get("muted-foreground")).opacity(0.5),
                                )
                                .rounded(6.)
                                .into_any_element()
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .min_h(px(72.))
                        .justify_between()
                        .gap(px(6.))
                        .child(
                            div()
                                .id("user-dialog-world-title")
                                .min_w_0()
                                .truncate()
                                .cursor_pointer()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.alpha("foreground", 90.))
                                .hover(|el| el.text_color(p.get("foreground")))
                                .on_click(move |_, window, cx| open(window, cx))
                                .child(world_title.clone()),
                        )
                        // Instance summary row between the title and the
                        // location (see the DELIBERATE note above).
                        .child(
                            div()
                                .flex()
                                .text_size(px(13.))
                                .text_color(p.get("muted-foreground"))
                                .child(summary),
                        )
                        .child(
                            div()
                                .flex()
                                .min_w_0()
                                .items_center()
                                .gap(px(12.))
                                .text_size(px(13.))
                                .text_color(p.get("muted-foreground"))
                                .child(
                                    Location::new(
                                        "user-dialog-presence-location",
                                        location.clone(),
                                        &session,
                                    )
                                    .hint(world_title)
                                    .group_hint(s(d.instance.as_ref(), "groupName").to_string())
                                    .context_menu(),
                                ),
                        )
                        .child(bar),
                )
                .into_any_element(),
        );
    } else {
        children.push(
            div()
                .flex()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap_x(px(8.))
                .gap_y(px(4.))
                .text_size(px(14.))
                .child(
                    Location::new("user-dialog-presence-location", location.clone(), &session)
                        .hint(s(profile, "worldName").to_string())
                        .disable_tooltip()
                        .context_menu()
                        .launch_actions(),
                )
                .into_any_element(),
        );
    }
    children.extend(super::location_panel::users_list(d, &location, window, cx));
    Some(info_panel(
        t("dialog.user.info.current_status", cx),
        None,
        12.,
        children,
        cx,
    ))
}

/// `UserDialogNotesPanel`.
fn notes_panel(
    d: &UserDialog,
    this: &Entity<UserDialog>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let p = theme(cx).palette().clone();
    let session = d.session.read(cx);
    let note = s(d.profile.as_ref(), "note").to_string();
    let show_note = !note.is_empty() && !session.pref_bool("hideUserNotes", false);
    let show_memo = !d.memo.trim().is_empty() && !session.pref_bool("hideUserMemos", false);
    if !show_note && !show_memo {
        return None;
    }
    let both = show_note && show_memo;
    let title = t(
        if both {
            "dialog.user.info.notes_memo"
        } else if show_note {
            "dialog.user.info.note"
        } else {
            "dialog.user.info.memo"
        },
        cx,
    );
    let tertiary = p.get("content-tertiary");
    let sub_label = |text: SharedString| {
        div()
            .mb(px(4.))
            .truncate()
            .text_size(px(13.))
            .text_color(tertiary)
            .child(text)
    };
    let mut body = div().flex().flex_col().min_w_0().gap(px(12.));
    if show_note {
        body = body.child(
            div()
                .min_w_0()
                .when(both, |el| {
                    el.child(sub_label(t("dialog.user.info.note", cx)))
                })
                .child(text_block("user-dialog-note", note, 160., window, cx)),
        );
    }
    if both {
        body = body.child(separator(cx));
    }
    if show_memo {
        body = body.child(
            div()
                .min_w_0()
                .when(both, |el| {
                    el.child(sub_label(t("dialog.user.info.memo", cx)))
                })
                .child(text_block(
                    "user-dialog-memo",
                    d.memo.clone(),
                    160.,
                    window,
                    cx,
                )),
        );
    }
    let this = this.clone();
    let clickable = div()
        .id("user-dialog-notes")
        .mx(px(-8.))
        .p(px(8.))
        .rounded(radius_md())
        .cursor_pointer()
        .hover(|el| el.bg(p.get("state-hover-surface")))
        .on_click(move |_, window, cx| actions::edit_memo(&this, window, cx))
        .child(body);
    Some(info_panel(
        title,
        None,
        12.,
        vec![clickable.into_any_element()],
        cx,
    ))
}

/// `UserDialogBioPanel` with `TranslatableText`.
fn bio_panel(d: &UserDialog, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let profile = d.profile.as_ref();
    let bio = bio_symbols(s(profile, "bio"));
    let me = d.is_current_user(cx);
    if bio.trim().is_empty() && !me {
        return None;
    }
    let parts = translatable_text(
        "user-dialog-bio-translation",
        &bio,
        &d.user_id,
        Density::Button,
        window,
        cx,
    );
    let action = if me {
        let muted = theme(cx).palette().get("muted-foreground");
        let edit = hint_tooltip(
            "user-dialog-edit-bio",
            Button::new("user-dialog-edit-bio-button", "")
                .icon("pencil")
                .size(ButtonSize::IconXsMd)
                .variant(ButtonVariant::Ghost)
                .text_color(muted)
                .on_click(|_, window, cx| super::profile_edit::open(window, cx)),
            t("dialog.user.actions.edit_profile", cx),
        );
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .children(parts.action)
                .child(edit)
                .into_any_element(),
        )
    } else {
        parts.action
    };
    let mut children: Vec<AnyElement> = Vec::new();
    children.extend(parts.meta);
    children.push(
        div()
            .min_w_0()
            .child(text_block("user-dialog-bio", parts.text, 208., window, cx))
            .children(parts.error)
            .into_any_element(),
    );
    Some(info_panel(
        t("dialog.user.info.bio", cx),
        action,
        12.,
        children,
        cx,
    ))
}

/// `UserDialogProfileLinksPanel`.
fn profile_links_panel(d: &UserDialog, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let profile = d.profile.as_ref();
    let me = d.is_current_user(cx);
    let endpoint = d.session.read(cx).endpoint.clone();
    let mut children: Vec<AnyElement> = Vec::new();
    // `avatarInfo`: the current user's avatar, or another user's resolved
    // from their `iconUrl` (`useAvatarImageInfo`).
    let user_id = s(profile, "id").to_string();
    let avatar_row: Option<(AvatarInfo, String, Vec<String>)> = if me {
        let name = [s(profile, "currentAvatarName"), s(profile, "avatarName")]
            .into_iter()
            .find(|v| !v.is_empty())
            .unwrap_or("")
            .to_string();
        let url = [
            s(profile, "currentAvatarImageUrl"),
            s(profile, "currentAvatarThumbnailImageUrl"),
        ]
        .into_iter()
        .find(|v| !v.is_empty())
        .unwrap_or("")
        .to_string();
        let tags = profile
            .and_then(|p| p.get("currentAvatarTags"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(|t| t.strip_prefix("content_").unwrap_or(t).to_string())
                    .collect()
            })
            .unwrap_or_default();
        (!name.is_empty()).then(|| {
            (
                AvatarInfo {
                    name,
                    ..Default::default()
                },
                url,
                tags,
            )
        })
    } else {
        let icon_url = s(profile, "iconUrl").to_string();
        if icon_url.is_empty() {
            None
        } else {
            let info = avatar_info(&d.session, &icon_url, "", "", cx);
            (!info.resolving && !info.failed && !info.name.is_empty()).then_some((
                info,
                icon_url,
                Vec::new(),
            ))
        }
    };
    let has_avatar = avatar_row.is_some();
    if let Some((info, url, tags)) = avatar_row {
        let raw = [
            s(profile, "currentAvatarThumbnailImageUrl"),
            s(profile, "currentAvatarImageUrl"),
            url.as_str(),
        ]
        .into_iter()
        .find(|v| !v.is_empty())
        .unwrap_or("");
        let thumb = if raw.is_empty() {
            String::new()
        } else {
            image_url(raw, 128, &endpoint)
        };
        let locked = !info.owner.is_empty() && info.owner == user_id;
        let link = {
            let (session, info, url, user_id) = (
                d.session.clone(),
                info.clone(),
                url.clone(),
                user_id.clone(),
            );
            move |window: &mut Window, cx: &mut App| {
                open_author(&session, &url, &info, &user_id, window, cx)
            }
        };
        let hover = p.get("foreground");
        let body = div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .when(!thumb.is_empty(), |el| {
                el.child(
                    div()
                        .size(px(40.))
                        .flex_none()
                        .rounded(radius_md())
                        .overflow_hidden()
                        .child(RemoteImage::new(thumb).size_hint(40.).rounded(6.)),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .id("user-dialog-avatar-link")
                            .flex()
                            .min_w_0()
                            .items_center()
                            .gap(px(4.))
                            .cursor_pointer()
                            .text_size(px(14.))
                            .text_color(p.get("content-secondary"))
                            .hover(|el| el.text_color(hover))
                            .on_click(move |_, window, cx| link(window, cx))
                            .when(locked, |el| {
                                el.child(icon("lock", 12., p.get("muted-foreground")))
                            })
                            .child(div().min_w_0().truncate().child(info.name.clone())),
                    )
                    .when(!tags.is_empty(), |el| {
                        el.child(
                            div()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(p.get("muted-foreground"))
                                .child(tags.join(", ")),
                        )
                    }),
            )
            .into_any_element();
        children.push(info_stat(
            "user-dialog-avatar-info",
            t("dialog.user.info.avatar_info", cx),
            None,
            Some(body),
            None,
            cx,
        ));
    }
    if !me {
        children.push(info_stat(
            "user-dialog-avatar-cloning",
            t("dialog.user.info.avatar_cloning", cx),
            Some(
                t(
                    if b(profile, "allowAvatarCopying") {
                        "dialog.user.info.avatar_cloning_allow"
                    } else {
                        "dialog.user.info.avatar_cloning_deny"
                    },
                    cx,
                )
                .to_string(),
            ),
            None,
            None,
            cx,
        ));
    }
    if has_avatar || !me {
        children.push(separator(cx).into_any_element());
    }
    // Represented group.
    let group_body = match &d.represented {
        Represented::Running => div()
            .text_size(px(13.))
            .text_color(p.get("muted-foreground"))
            .child(t("dialog.user.loading.loading", cx))
            .into_any_element(),
        Represented::Ready(Some(group)) if b(Some(group), "isRepresenting") => {
            let group_id = s(Some(group), "groupId").to_string();
            let name = match s(Some(group), "name") {
                "" => "Group".to_string(),
                n => n.to_string(),
            };
            let icon_raw = s(Some(group), "iconUrl");
            let icon_url = if icon_raw.is_empty() {
                String::new()
            } else {
                image_url(icon_raw, 128, &endpoint)
            };
            let fallback = div()
                .size(px(40.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius_md())
                .bg(p.get("muted"))
                .child(icon("users-round", 20., p.get("muted-foreground")));
            let owner = s(Some(group), "ownerId") == s(profile, "id");
            let members = group
                .get("memberCount")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let title = name.clone();
            div()
                .id("user-dialog-represented-group")
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    open_group((group_id.clone(), title.clone()), window, cx)
                })
                .child(if icon_url.is_empty() {
                    fallback.into_any_element()
                } else {
                    div()
                        .size(px(40.))
                        .flex_none()
                        .rounded(radius_md())
                        .overflow_hidden()
                        .child(
                            RemoteImage::new(icon_url)
                                .size_hint(40.)
                                .fallback(fallback)
                                .rounded(6.),
                        )
                        .into_any_element()
                })
                .child(
                    div()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .min_w_0()
                                .items_center()
                                .gap(px(6.))
                                .when(owner, |el| {
                                    el.child(hint_tooltip(
                                        "user-dialog-group-owner",
                                        icon("crown", 14., p.get("muted-foreground")),
                                        t("dialog.group.label.owner_2", cx),
                                    ))
                                })
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.get("foreground"))
                                        .child(name),
                                ),
                        )
                        .when(members > 0, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .text_size(px(13.))
                                    .text_color(p.get("content-tertiary"))
                                    .child(icon("users", 12., p.get("content-tertiary")))
                                    // `GroupMemberCount`: just the number
                                    // (the label is only aria text).
                                    .child(members.to_string()),
                            )
                        }),
                )
                .into_any_element()
        }
        _ => div()
            .text_size(px(13.))
            .text_color(p.get("muted-foreground"))
            .child(DASH)
            .into_any_element(),
    };
    children.push(info_stat(
        "user-dialog-represented",
        t("dialog.user.info.represented_group", cx),
        None,
        Some(group_body),
        None,
        cx,
    ));
    let home = s(profile, "homeLocation").to_string();
    if !super::offline_like(&home) {
        let session = d.session.clone();
        children.push(separator(cx).into_any_element());
        children.push(info_stat(
            "user-dialog-home",
            t("dialog.user.info.home_location", cx),
            None,
            Some(
                div()
                    .text_size(px(14.))
                    .child(
                        Location::new("user-dialog-home-location", home, &session)
                            .disable_tooltip()
                            .context_menu()
                            .launch_actions(),
                    )
                    .into_any_element(),
            ),
            None,
            cx,
        ));
    }
    info_panel(
        t("dialog.user.info.profile_details", cx),
        None,
        12.,
        children,
        cx,
    )
}

/// `resolveFriendedAt`: the first friend date the profile carries.
fn friended_at(d: &UserDialog) -> &str {
    let log = d.friended_from_log();
    if !log.is_empty() {
        return log;
    }
    let stats = s(Some(&d.stats), "friendedAt");
    if !stats.is_empty() {
        return stats;
    }
    let p = d.profile.as_ref();
    [
        "friendedAt",
        "friended_at",
        "friendDate",
        "friend_date",
        "friendAt",
        "friend_at",
        "friendSince",
        "friend_since",
        "friendshipCreatedAt",
        "friendship_created_at",
        "friendshipDate",
    ]
    .into_iter()
    .map(|k| s(p, k))
    .find(|v| !v.is_empty())
    .unwrap_or("")
}

/// `UserDialogActivitySummaryPanel`.
fn activity_panel(d: &UserDialog, this: &Entity<UserDialog>, cx: &App) -> AnyElement {
    let profile = d.profile.as_ref();
    let me = d.is_current_user(cx);
    let num = |k: &str| {
        d.stats
            .get(k)
            .and_then(Value::as_f64)
            .or_else(|| profile.and_then(|p| p.get(k)).and_then(Value::as_f64))
            .unwrap_or(0.)
    };
    let time_spent = num("timeSpent");
    let join_count = num("joinCount");
    let last_seen = match s(Some(&d.stats), "lastSeen") {
        "" => s(profile, "lastSeen"),
        v => v,
    };
    let last_activity = activity_date(s(profile, "last_activity"), d, cx);
    let mut stats: Vec<AnyElement> = Vec::new();
    if !me {
        stats.push(info_stat(
            "user-dialog-last-seen",
            t("dialog.user.info.last_seen", cx),
            Some(activity_date(last_seen, d, cx)),
            None,
            None,
            cx,
        ));
    }
    if last_activity != DASH {
        // `onOpenFeed` for friends: the Feed tab (`setTab('feed')`).
        let open_feed: OnClick = d.is_friend(cx).then(|| {
            let this = this.clone();
            Box::new(move |_: &mut Window, cx: &mut App| {
                this.update(cx, |d, cx| {
                    d.open_feed(cx);
                })
            }) as _
        });
        stats.push(info_stat(
            "user-dialog-last-activity",
            t("dialog.user.info.last_activity", cx),
            Some(last_activity),
            None,
            open_feed,
            cx,
        ));
    }
    // `onOpenInstanceHistory`: the hidden instance history tab.
    let history = || -> OnClick {
        let this = this.clone();
        Some(Box::new(move |_: &mut Window, cx: &mut App| {
            this.update(cx, |d, cx| d.open_history(cx))
        }))
    };
    if me {
        let text = stats_duration(time_spent);
        if text != DASH {
            stats.push(info_stat(
                "user-dialog-play-time",
                t("dialog.user.info.play_time", cx),
                Some(text),
                None,
                history(),
                cx,
            ));
        }
    } else {
        stats.push(info_stat(
            "user-dialog-join-count",
            t("dialog.user.info.join_count", cx),
            Some(if join_count > 0. {
                format!("{join_count}")
            } else {
                DASH.into()
            }),
            None,
            if join_count > 0. { history() } else { None },
            cx,
        ));
        stats.push(info_stat(
            "user-dialog-time-together",
            t("dialog.user.info.time_together", cx),
            Some(stats_duration(time_spent)),
            None,
            None,
            cx,
        ));
        stats.extend(relationship_stat(d, cx));
    }
    if me {
        stats.push(info_stat(
            "user-dialog-credits",
            t("dialog.user.info.vrc_credits", cx),
            d.credits
                .map(crate::dialogs::world::store_tab::format_credits),
            None,
            Some(Box::new({
                let session = d.session.clone();
                let this = this.clone();
                move |window, cx| {
                    this.update(cx, |d, cx| d.load_credits(cx));
                    crate::dialogs::tools::purchase_history::open(&session, window, cx)
                }
            })),
            cx,
        ));
    }
    info_panel(
        t("dialog.user.info.activity_summary", cx),
        None,
        4.,
        vec![div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(4.))
            .children(stats)
            .into_any_element()],
        cx,
    )
}

/// `UserDialogInfoTab`: two columns from `xl` (1280px), the right one
/// 18rem.
pub(super) fn info_tab(
    d: &UserDialog,
    this: &Entity<UserDialog>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let wide = css(window.viewport_size().width) >= 1280.;
    let mut left: Vec<AnyElement> = Vec::new();
    left.extend(presence_section(d, this, window, cx));
    left.extend(notes_panel(d, this, window, cx));
    left.extend(bio_panel(d, window, cx));
    let right = vec![profile_links_panel(d, cx), activity_panel(d, this, cx)];
    let column = |children: Vec<AnyElement>| {
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(16.))
            .children(children)
    };
    let grid = if wide {
        div()
            .flex()
            .min_w_0()
            .gap(px(16.))
            .child(column(left).flex_1())
            .child(column(right).w(px(288.)).flex_none())
    } else {
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(16.))
            .child(column(left))
            .child(column(right))
    };
    entity_dialog_tab_content("user-dialog-info", window, cx)
        .pt(px(12.))
        .child(grid)
        .into_any_element()
}
