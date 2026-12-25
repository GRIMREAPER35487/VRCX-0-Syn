//! `WorldInfoSections`: Personal (memo, visits), Stats, Release,
//! Technical and Tags.

use gpui::{div, prelude::*, AnyElement, App, Entity, SharedString, Window};
use vrcx_0_native_kit::components::{
    avatar_group_count, icon, AvatarGroup, AvatarSize, Badge, BadgeVariant, Button, ButtonSize,
    ButtonVariant,
};
use vrcx_0_native_kit::dates::{
    format_date_filter_or_fallback, time_to_text, DateFilter, TimeUnitLabels,
};
use vrcx_0_native_kit::entity_dialog::{
    entity_dialog_tab_content, entity_info_section, entity_info_sections, EntityInfoBlock,
    EntityInfoGrid, GridSpan,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::theme;

use super::header::{favorite_rate_text, platform_name, visible_tags};
use super::{actions, b, group_digits, num, s, strings, WorldDialog};
use crate::entity::json::first_text;
use crate::entity::memo::{entity_memo_textarea, SaveMemo};
use crate::entity::text::date_prefs;
use crate::entity::user::image_url;

const VISITOR_AVATAR_LIMIT: usize = 6;
const NAME_PREVIEW_LIMIT: usize = 3;
/// `ExpandableText lines={2}` on the AI disclosure.
const DISCLOSURE_LINES: usize = 2;

/// `WORLD_AI_TAG_LABELS`.
const AI_TAG_LABELS: [(&str, &str); 4] = [
    ("ai_code", "AI Code"),
    ("ai_assets", "AI Assets"),
    ("ai_other", "AI Other"),
    ("ai_none", "AI None"),
];

/// `worldAiTagLabels`: the standard AI tags, in their fixed order.
fn ai_tag_labels(tags: &[String]) -> Vec<String> {
    AI_TAG_LABELS
        .iter()
        .filter(|(tag, _)| tags.iter().any(|t| t == tag))
        .map(|(_, label)| label.to_string())
        .collect()
}

/// `ExpandableText` over the AI disclosure, with a toggle when the text runs
/// longer than two lines (the web measures the overflow; this guesses from
/// the length and the line breaks, as the group dialog does).
fn disclosure_text(
    text: String,
    expanded: bool,
    this: &Entity<WorldDialog>,
    cx: &App,
) -> AnyElement {
    let color = theme(cx).palette().get("content-secondary");
    let long =
        text.chars().count() > DISCLOSURE_LINES * 64 || text.lines().count() > DISCLOSURE_LINES;
    let this = this.clone();
    div()
        .min_w_0()
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(19.25))
                .text_color(color)
                .when(!expanded, |el| el.line_clamp(DISCLOSURE_LINES))
                .child(text),
        )
        .when(long || expanded, |el| {
            el.child(
                div().flex().mt(px(4.)).child(
                    Button::new(
                        "world-dialog-ai-disclosure-expand",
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
                            d.ai_disclosure_expanded = !d.ai_disclosure_expanded;
                            cx.notify();
                        })
                    }),
                ),
            )
        })
        .into_any_element()
}

/// `presentNumber`.
fn present(n: f64) -> String {
    if n > 0. {
        group_digits(n as i64)
    } else {
        String::new()
    }
}

/// `formatPreviousInstanceCount`.
fn visit_count(n: usize) -> String {
    if n >= 9999 {
        "9999+".into()
    } else {
        n.to_string()
    }
}

/// `friendVisitSummary`.
fn visit_summary(names: &[String], friend_count: i64) -> String {
    let names: Vec<&str> = names
        .iter()
        .take(NAME_PREVIEW_LIMIT)
        .map(String::as_str)
        .filter(|n| !n.is_empty())
        .collect();
    if names.is_empty() {
        return String::new();
    }
    let overflow = friend_count - names.len() as i64;
    let preview = names.join(", ");
    if overflow > 0 {
        format!("{preview} +{overflow}")
    } else {
        preview
    }
}

fn badges(tags: &[String]) -> AnyElement {
    div()
        .mt(px(4.))
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .children(
            tags.iter()
                .map(|tag| Badge::new(tag.clone()).variant(BadgeVariant::Outline)),
        )
        .into_any_element()
}

/// `WorldDialogInfoTab`.
pub(super) fn info_tab(
    d: &WorldDialog,
    this: &Entity<WorldDialog>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let world = d.world.as_ref();
    let prefs = date_prefs(d.session.read(cx));
    let date =
        |value: &str| format_date_filter_or_fallback(value, DateFilter::Long, &prefs, "", value);
    let mut sections = entity_info_sections();

    // Personal.
    let on_save: SaveMemo = actions::save_memo(this);
    let mut personal = EntityInfoGrid::new("world-dialog-personal").item(
        GridSpan::Full,
        entity_memo_textarea(
            // Its own field per world: a draft is never another's.
            SharedString::from(format!("world-dialog-memo-{}", d.world_id())),
            t("dialog.world.info.memo", cx),
            &d.memo,
            &t("dialog.world.info.memo_placeholder", cx),
            Some(on_save),
            window,
            cx,
        ),
    );
    if let Some(last) = d.previous.first().map(|r| date(&r.created_at)) {
        if !last.is_empty() {
            personal = personal.block(
                EntityInfoBlock::new(
                    "world-dialog-last-visited",
                    t("dialog.world.info.last_visited", cx),
                )
                .value(last),
            );
        }
    }
    if !d.previous.is_empty() {
        let this = this.clone();
        personal = personal.block(
            EntityInfoBlock::new(
                "world-dialog-visits",
                t("dialog.world.info.visit_count", cx),
            )
            .value(visit_count(d.previous.len()))
            .on_click(move |_, cx| this.update(cx, |d, cx| d.set_tab("visit-history", cx))),
        );
    }
    // `totalVisitTime`: the seconds-as-ms sum of the previous instances.
    let total: f64 = d.previous.iter().map(|r| r.time as f64).sum();
    if total > 0. {
        personal = personal.block(
            EntityInfoBlock::new(
                "world-dialog-time-spent",
                t("dialog.world.info.time_spent", cx),
            )
            .value(time_to_text(total, false, &TimeUnitLabels::default(), " ")),
        );
    }
    if let Some(visits) = d.friend_visits.as_ref().filter(|v| v.friend_count > 0) {
        let p = theme(cx).palette().clone();
        let endpoint = d.session.read(cx).endpoint.clone();
        let mut group = AvatarGroup::new();
        for row in visits.friends.iter().take(VISITOR_AVATAR_LIMIT) {
            let session = d.session.read(cx);
            let url = session
                .roster
                .friends
                .get(&row.user_id)
                .map(|f| f.icon_url.clone())
                .filter(|u| !u.is_empty())
                .map(|u| image_url(&u, 64, &endpoint))
                .unwrap_or_default();
            let initial: String = row.display_name.chars().take(1).collect();
            group = group.child(
                div()
                    .size(px(24.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(p.get("muted"))
                    .child(
                        RemoteImage::new(url).size_hint(24.).rounded(12.).fallback(
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(13.))
                                .text_color(p.get("muted-foreground"))
                                .child(initial),
                        ),
                    ),
            );
        }
        let extra = visits.friend_count as usize;
        if extra > VISITOR_AVATAR_LIMIT {
            group = group.child(avatar_group_count(
                format!("+{}", extra - VISITOR_AVATAR_LIMIT),
                AvatarSize::Sm,
                cx,
            ));
        }
        let names: Vec<String> = visits
            .friends
            .iter()
            .map(|r| r.display_name.clone())
            .collect();
        personal = personal.block(
            EntityInfoBlock::new(
                "world-dialog-friends-visited",
                t("dialog.world.info.friends_visited", cx),
            )
            .wide()
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(14.))
                            .child(group_digits(visits.friend_count)),
                    )
                    .child(group)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .text_color(p.get("muted-foreground"))
                            .child(visit_summary(&names, visits.friend_count)),
                    ),
            ),
        );
        let last = date(&visits.last_visited_at);
        if !last.is_empty() {
            personal = personal.block(
                EntityInfoBlock::new(
                    "world-dialog-friends-last-visited",
                    t("dialog.world.info.friends_last_visited", cx),
                )
                .value(last),
            );
        }
    }
    sections = sections.child(entity_info_section(
        t("dialog.world.info.sections.personal", cx),
        personal,
        cx,
    ));

    // Stats.
    let occupants = num(world, "occupants");
    let (public, private) = (
        num(world, "publicOccupants"),
        num(world, "privateOccupants"),
    );
    let occupant_hint = (occupants > 0. && (public > 0. || private > 0.)).then(|| {
        format!(
            "{} \u{b7} {}",
            t_with(
                "dialog.world.instances.public_count",
                &[("count", (public as i64).to_string())],
                cx
            ),
            t_with(
                "dialog.world.instances.private_count",
                &[("count", (private as i64).to_string())],
                cx
            ),
        )
    });
    let (favorites, visits) = (num(world, "favorites"), num(world, "visits"));
    let rate = if visits > 0. && favorites > 0. {
        (favorites / visits * 100.).round() as i64
    } else {
        0
    };
    let (capacity, recommended) = (num(world, "capacity"), num(world, "recommendedCapacity"));
    let capacity_text = if recommended > 0. && capacity > 0. {
        t_with(
            "dialog.world.info.capacity_value",
            &[
                ("recommended", (recommended as i64).to_string()),
                ("max", (capacity as i64).to_string()),
            ],
            cx,
        )
        .to_string()
    } else {
        present(if recommended > 0. {
            recommended
        } else {
            capacity
        })
    };
    let mut stats = EntityInfoGrid::new("world-dialog-stats").block({
        let mut block =
            EntityInfoBlock::new("world-dialog-players", t("dialog.world.info.players", cx))
                .value(present(occupants));
        if let Some(hint) = occupant_hint {
            block = block.hint(hint);
        }
        block
    });
    stats = stats.block({
        let mut block = EntityInfoBlock::new(
            "world-dialog-favorites",
            t("dialog.world.info.favorites", cx),
        )
        .value(present(favorites));
        if favorites > 0. && rate > 0 {
            block = block.hint(favorite_rate_text(rate, cx));
        }
        block
    });
    stats = stats.block(
        EntityInfoBlock::new(
            "world-dialog-visit-total",
            t("dialog.world.info.visits", cx),
        )
        .value(present(visits)),
    );
    if !capacity_text.is_empty() {
        stats = stats.block(
            EntityInfoBlock::new("world-dialog-capacity", t("dialog.world.info.capacity", cx))
                .value(capacity_text),
        );
    }
    sections = sections.child(entity_info_section(
        t("dialog.world.info.sections.stats", cx),
        stats,
        cx,
    ));

    // Release.
    let mut release = EntityInfoGrid::new("world-dialog-release");
    let status = if b(world, "isLabs") {
        t("dialog.world.tags.labs", cx).to_string()
    } else {
        match s(world, "releaseStatus") {
            "public" => t("dialog.world.tags.public", cx).to_string(),
            "private" => t("dialog.world.tags.private", cx).to_string(),
            _ => String::new(),
        }
    };
    if !status.is_empty() {
        release = release.block(
            EntityInfoBlock::new(
                "world-dialog-release-status",
                t("dialog.world.info.release_status", cx),
            )
            .value(status),
        );
    }
    let version = num(world, "version");
    if version > 0. {
        release = release.block(
            EntityInfoBlock::new("world-dialog-version", t("dialog.world.info.version", cx))
                .value((version as i64).to_string()),
        );
    }
    let first = |keys: [&str; 2]| first_text(keys.into_iter().map(|k| s(world, k)));
    release = release
        .block(
            EntityInfoBlock::new(
                "world-dialog-updated",
                t("dialog.world.info.last_updated", cx),
            )
            .value(date(&first(["updatedAt", "updated_at"]))),
        )
        .block(
            EntityInfoBlock::new(
                "world-dialog-created",
                t("dialog.world.info.created_at", cx),
            )
            .value(date(&first(["createdAt", "created_at"]))),
        );
    let labs = s(world, "labsPublicationDate");
    if !labs.is_empty() && labs != "none" {
        release = release.block(
            EntityInfoBlock::new(
                "world-dialog-labs-date",
                t("dialog.world.info.labs_publication_date", cx),
            )
            .value(date(labs)),
        );
    }
    let published = s(world, "publicationDate");
    if !published.is_empty() && published != "none" {
        release = release.block(
            EntityInfoBlock::new(
                "world-dialog-publication-date",
                t("dialog.world.info.publication_date", cx),
            )
            .value(date(published)),
        );
    }
    sections = sections.child(entity_info_section(
        t("dialog.world.info.sections.release", cx),
        release,
        cx,
    ));

    // Technical: the per-platform sizes (`fileAnalysis`), else the check.
    let platforms = strings(world, "platforms");
    if !platforms.is_empty() || d.has_persist || (d.cache.in_cache && !d.cache.size.is_empty()) {
        let mut tech = EntityInfoGrid::new("world-dialog-technical");
        for (i, platform) in platforms.iter().enumerate() {
            let size = super::file_analysis::size_for_platform(&d.analysis, platform);
            tech = tech.block(
                EntityInfoBlock::new(
                    SharedString::from(format!("world-dialog-platform-{i}")),
                    platform_name(platform).to_string(),
                )
                .value(if size.is_empty() {
                    "\u{2713}".to_string()
                } else {
                    size
                }),
            );
        }
        if d.has_persist {
            tech = tech.block(
                EntityInfoBlock::new(
                    "world-dialog-persist",
                    t("dialog.world.info.persistent_data", cx),
                )
                .value("\u{2713}"),
            );
        }
        if d.cache.in_cache && !d.cache.size.is_empty() {
            tech = tech.block(
                EntityInfoBlock::new("world-dialog-cache", t("dialog.world.info.cache_size", cx))
                    .value(d.cache.size.clone()),
            );
        }
        sections = sections.child(entity_info_section(
            t("dialog.world.info.sections.technical", cx),
            tech,
            cx,
        ));
    }

    // Tags.
    let author_tags: Vec<String> = strings(world, "tags")
        .iter()
        .filter_map(|tag| tag.strip_prefix("author_tag_").map(str::to_string))
        .collect();
    let ai_tags = ai_tag_labels(&strings(world, "tags"));
    let ai_disclosure = s(world, "aiDisclosure").trim().to_string();
    let visible = visible_tags(world, cx);
    let restrictions: Vec<String> = visible
        .restrictions
        .iter()
        .map(|(_, l)| l.clone())
        .collect();
    let attributes: Vec<String> = visible.attributes.iter().map(|(_, l)| l.clone()).collect();
    let preview = s(world, "previewYoutubeId");
    let preview_url = if preview.is_empty() {
        String::new()
    } else {
        format!("https://www.youtube.com/watch?v={preview}")
    };
    let domains = strings(world, "urlList");
    if !author_tags.is_empty()
        || !ai_tags.is_empty()
        || !ai_disclosure.is_empty()
        || !restrictions.is_empty()
        || !attributes.is_empty()
        || !domains.is_empty()
        || !preview_url.is_empty()
    {
        let mut grid = EntityInfoGrid::new("world-dialog-tags");
        let badge_block = |id: &'static str, key: &str, list: &[String], cx: &App| {
            EntityInfoBlock::new(id, t(key, cx))
                .full()
                .child(badges(list))
        };
        if !author_tags.is_empty() {
            grid = grid.block(badge_block(
                "world-dialog-author-tags",
                "dialog.world.info.author_tags",
                &author_tags,
                cx,
            ));
        }
        if !ai_tags.is_empty() {
            grid = grid.block(badge_block(
                "world-dialog-ai-tags",
                "dialog.world.info.ai_tags",
                &ai_tags,
                cx,
            ));
        }
        if !ai_disclosure.is_empty() {
            grid = grid.block(
                EntityInfoBlock::new(
                    "world-dialog-ai-disclosure",
                    t("dialog.world.info.ai_disclosure", cx),
                )
                .full()
                .child(disclosure_text(
                    ai_disclosure,
                    d.ai_disclosure_expanded,
                    this,
                    cx,
                )),
            );
        }
        for (id, key, list) in [
            (
                "world-dialog-restrictions",
                "dialog.world.info.restrictions",
                &restrictions,
            ),
            (
                "world-dialog-attributes",
                "dialog.world.info.attributes",
                &attributes,
            ),
        ] {
            if !list.is_empty() {
                grid = grid.block(badge_block(id, key, list, cx));
            }
        }
        if !preview_url.is_empty() {
            let muted = theme(cx).palette().get("muted-foreground");
            grid = grid.block(
                EntityInfoBlock::new(
                    "world-dialog-youtube",
                    t("dialog.world.info.youtube_preview", cx),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(14.))
                        .child("YouTube")
                        .child(icon("external-link", 14., muted)),
                )
                .on_click(move |_, cx| cx.open_url(&preview_url)),
            );
        }
        if !domains.is_empty() {
            grid = grid.block(
                EntityInfoBlock::new(
                    "world-dialog-domains",
                    t("dialog.allowed_video_player_domains.header", cx),
                )
                .full()
                .value(t_with(
                    "dialog.world.info.video_domains_count",
                    &[("count", domains.len().to_string())],
                    cx,
                ))
                .child(badges(&domains)),
            );
        }
        sections = sections.child(entity_info_section(
            t("dialog.world.info.sections.tags", cx),
            grid,
            cx,
        ));
    }
    entity_dialog_tab_content("world-dialog-info", window, cx)
        .child(sections)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_tags_keep_the_standard_ones_in_order() {
        let tags: Vec<String> = ["ai_other", "ai_code", "ai_deez_nuts", "system_approved"]
            .map(String::from)
            .to_vec();
        assert_eq!(ai_tag_labels(&tags), ["AI Code", "AI Other"]);
        assert!(ai_tag_labels(&["system_approved".to_string()]).is_empty());
    }

    #[test]
    fn summaries() {
        let names = vec![
            "A".to_string(),
            "B".to_string(),
            "C".to_string(),
            "D".to_string(),
        ];
        assert_eq!(visit_summary(&names, 4), "A, B, C +1");
        assert_eq!(visit_summary(&names[..2], 2), "A, B");
        assert_eq!(visit_count(12000), "9999+");
    }
}
