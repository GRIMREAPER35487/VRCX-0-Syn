//! The Notification page's data rules, without any drawing: the type list
//! and its menu sections (`NOTIFICATION_TYPES`, `NotificationViewParts.tsx`),
//! the seen / expired / lifecycle predicates (`notificationSeen.ts`,
//! `notificationLifecycle.ts`), the filters (`notificationRows.ts`,
//! `useNotificationRows.ts`), the day and group folding
//! (`notificationGroups.ts`, `NotificationFeed.tsx`) and the row's view model
//! (`notificationViewModel.ts`).

use serde_json::Value;
use vrcx_0_contracts::notifications::NotificationListItemOutput;
use vrcx_0_native_kit::dates::parse_date;

use crate::entity::user::image_url;
use crate::roster::Place;

/// `NotificationRow`.
pub type Row = NotificationListItemOutput;

/// `NOTIFICATION_TYPES`.
pub const TYPES: [&str; 36] = [
    "requestInvite",
    "invite",
    "requestInviteResponse",
    "inviteResponse",
    "invite.instance.contentGated",
    "friendRequest",
    "ignoredFriendRequest",
    "message",
    "boop",
    "event.announcement",
    "groupChange",
    "group.announcement",
    "group.event.created",
    "group.event.starting",
    "group.post",
    "group.informative",
    "group.invite",
    "group.joinRequest",
    "group.transfer",
    "group.queueReady",
    "moderation.warning.group",
    "moderation.report.closed",
    "moderation.contentrestriction",
    "moderation.notice",
    "moderation.sanction",
    "votetokick",
    "instance.closed",
    "economy.alert",
    "economy.received.gift",
    "badge.earned",
    "vrcplus.gift",
    "avatarreview.success",
    "avatarreview.failure",
    "promo.redeem",
    "twitchdrop.fulfilled",
    "text.adventure",
];

/// `NOTIFICATION_TYPE_SECTIONS`: label key and types.
const SECTIONS: [(&str, &[&str]); 4] = [
    (
        "view.notification.feed.section.social",
        &[
            "friendRequest",
            "ignoredFriendRequest",
            "invite",
            "requestInvite",
            "inviteResponse",
            "requestInviteResponse",
            "invite.instance.contentGated",
            "message",
            "boop",
        ],
    ),
    (
        "view.notification.feed.section.group",
        &[
            "groupChange",
            "group.announcement",
            "group.event.created",
            "group.event.starting",
            "group.post",
            "group.informative",
            "group.invite",
            "group.joinRequest",
            "group.transfer",
            "group.queueReady",
            "event.announcement",
        ],
    ),
    (
        "view.notification.feed.section.moderation",
        &[
            "moderation.warning.group",
            "moderation.report.closed",
            "moderation.contentrestriction",
            "moderation.notice",
            "moderation.sanction",
            "votetokick",
        ],
    ),
    (
        "view.notification.feed.section.other",
        &[
            "instance.closed",
            "economy.alert",
            "economy.received.gift",
            "badge.earned",
            "vrcplus.gift",
            "avatarreview.success",
            "avatarreview.failure",
            "promo.redeem",
            "twitchdrop.fulfilled",
            "text.adventure",
        ],
    ),
];

/// `sectionedNotificationTypes`: the menu's sections; types the sections
/// miss land in the last one.
pub fn sectioned_types() -> Vec<(&'static str, Vec<&'static str>)> {
    let assigned: Vec<&str> = SECTIONS
        .iter()
        .flat_map(|(_, t)| t.iter().copied())
        .collect();
    let last = SECTIONS.len() - 1;
    SECTIONS
        .iter()
        .enumerate()
        .map(|(i, (label, types))| {
            let mut kept: Vec<&'static str> = types
                .iter()
                .copied()
                .filter(|t| TYPES.contains(t))
                .collect();
            if i == last {
                kept.extend(TYPES.iter().copied().filter(|t| !assigned.contains(t)));
            }
            (*label, kept)
        })
        .filter(|(_, types)| !types.is_empty())
        .collect()
}

/// `notificationTypeLabelKey`.
pub fn type_label_key(kind: &str) -> String {
    let name = if kind == "invite.instance.contentGated" {
        "inviteInstanceContentGated"
    } else {
        kind
    };
    format!("view.notification.filters.{name}")
}

/// `sanitizeNotificationFilters`: only known types, from the saved JSON.
pub fn sanitize_filters(saved: &str) -> Vec<String> {
    serde_json::from_str::<Vec<Value>>(saved)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .filter(|t| TYPES.contains(&t.as_str()))
        .collect()
}

/// `NotificationQuickFilter`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Quick {
    #[default]
    All,
    Action,
    Unread,
}

impl Quick {
    pub fn name(self) -> &'static str {
        match self {
            Quick::All => "all",
            Quick::Action => "action",
            Quick::Unread => "unread",
        }
    }
    /// `sanitizeQuickFilter`.
    pub fn parse(value: &str) -> Self {
        match value {
            "action" => Quick::Action,
            "unread" => Quick::Unread,
            _ => Quick::All,
        }
    }
}

// ------------------------------------------------------------ Predicates

/// `getNotificationTs`: `created_at ?? createdAt` in ms, 0 when unset.
pub fn timestamp_ms(row: &Row) -> i64 {
    let raw = if row.created_at_legacy.is_empty() {
        &row.created_at
    } else {
        &row.created_at_legacy
    };
    if raw.is_empty() {
        return 0;
    }
    if let Ok(n) = raw.parse::<f64>() {
        let n = n as i64;
        return if n > 1_000_000_000_000 { n } else { n * 1000 };
    }
    parse_date(raw).map_or(0, |t| t.as_millisecond())
}

/// `isNotificationExpired` (the list always carries `expired`).
pub fn is_expired(row: &Row) -> bool {
    row.expired
}

/// `isUnseenNotification`.
pub fn is_unseen(row: &Row) -> bool {
    let action_required_v1 = row.version != 2 && row.r#type == "friendRequest";
    (row.version == 2 || action_required_v1) && !row.seen && !is_expired(row)
}

/// `isUnreadInvite`.
pub fn is_unread_invite(row: &Row) -> bool {
    matches!(row.r#type.as_str(), "invite" | "requestInvite") && !row.seen && !is_expired(row)
}

/// `canMarkNotificationRead`.
pub fn can_mark_read(row: &Row) -> bool {
    is_unseen(row) || is_unread_invite(row)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bucket {
    Action,
    Activity,
    System,
}

/// `getNotificationLifecycleBucket`.
pub fn lifecycle_bucket(kind: &str) -> Bucket {
    match kind {
        "friendRequest" | "invite" | "requestInvite" | "boop" | "group.invite"
        | "group.joinRequest" | "group.transfer" | "group.queueReady" => Bucket::Action,
        "inviteResponse" | "requestInviteResponse" | "message" | "ignoredFriendRequest" => {
            Bucket::Activity
        }
        _ => Bucket::System,
    }
}

/// `matchesQuickFilter`.
pub fn matches_quick(row: &Row, quick: Quick) -> bool {
    match quick {
        Quick::Unread => is_unseen(row),
        Quick::Action => lifecycle_bucket(&row.r#type) == Bucket::Action && !is_expired(row),
        Quick::All => true,
    }
}

/// A JSON field as text (`String(value ?? '').trim()`).
pub fn field(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// `matchesNotificationSearch`.
pub fn matches_search(row: &Row, search: &str) -> bool {
    let query = search.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let details = &row.details;
    [
        row.r#type.clone(),
        row.sender_username.clone(),
        row.sender_user_id.clone(),
        row.title.clone(),
        row.message.clone(),
        row.link_text.clone(),
        row.link.clone(),
        field(details, "worldName"),
        field(details, "worldId"),
        field(details, "inviteMessage"),
        field(details, "requestMessage"),
        field(details, "responseMessage"),
        field(&row.data, "groupName"),
        field(details, "senderDisplayName"),
    ]
    .iter()
    .any(|v| v.to_lowercase().contains(&query))
}

/// `filterNotificationRows`.
pub fn matches_filters(row: &Row, types: &[String], search: &str) -> bool {
    if !types.is_empty() && !types.contains(&row.r#type) {
        return false;
    }
    matches_search(row, search)
}

pub fn has_group_prefix(id: &str) -> bool {
    id.trim().starts_with("grp_")
}

/// `isUserId`: `usr_` and a UUID.
pub fn is_user_id(id: &str) -> bool {
    let id = id.trim();
    let Some(rest) = id.strip_prefix("usr_") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('-').collect();
    parts.len() == 5
        && [8usize, 4, 4, 4, 12]
            .iter()
            .zip(&parts)
            .all(|(n, p)| p.len() == *n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

// ------------------------------------------------------------ Folding

/// `NotificationFold`.
pub enum Fold {
    Single(usize),
    Group {
        /// `${key}:${first id}`.
        run_key: String,
        items: Vec<usize>,
    },
}

/// `foldNotifications` (no gathering across gaps): consecutive rows sharing
/// a `groupKey` fold into one group when there are at least two.
pub fn fold(rows: &[std::rc::Rc<Row>], indexes: &[usize]) -> Vec<Fold> {
    let mut runs: Vec<(String, Vec<usize>)> = Vec::new();
    for &ix in indexes {
        let key = rows[ix].group_key.clone().unwrap_or_default();
        match runs.last_mut() {
            Some((k, items)) if !key.is_empty() && *k == key => items.push(ix),
            _ => runs.push((key, vec![ix])),
        }
    }
    runs.into_iter()
        .map(|(key, items)| {
            if !key.is_empty() && items.len() > 1 {
                Fold::Group {
                    run_key: format!("{key}:{}", rows[items[0]].id),
                    items,
                }
            } else {
                Fold::Single(items[0])
            }
        })
        .collect()
}

// ------------------------------------------------------------ View model

#[derive(Clone, Debug, PartialEq)]
pub enum Actor {
    User {
        id: String,
        name: String,
        image_url: String,
    },
    Group {
        id: String,
        name: String,
        image_url: String,
    },
    System {
        name: String,
    },
}

impl Actor {
    pub fn name(&self) -> &str {
        match self {
            Actor::User { name, .. } | Actor::Group { name, .. } | Actor::System { name } => name,
        }
    }
    pub fn image(&self) -> &str {
        match self {
            Actor::User { image_url, .. } | Actor::Group { image_url, .. } => image_url,
            Actor::System { .. } => "",
        }
    }
    /// `actorKey` of `NotificationGroupSummary`.
    pub fn key(&self) -> String {
        match self {
            Actor::System { name } => format!("system:{name}"),
            Actor::User { id, name, .. } => {
                format!("user:{}", if id.is_empty() { name } else { id })
            }
            Actor::Group { id, name, .. } => {
                format!("group:{}", if id.is_empty() { name } else { id })
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    Compact,
    Broadcast,
    Fallback,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Context {
    pub location: String,
    pub world_name: String,
    pub group_name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub href: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmojiKind {
    Custom,
    Default,
    Inventory,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Emoji {
    pub id: String,
    pub image_url: String,
    pub kind: EmojiKind,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct View {
    /// Only broadcasts offer translation (`translatable`).
    pub template: Template,
    pub type_label_key: String,
    pub created_at: String,
    pub actor: Actor,
    pub headline: String,
    pub body: String,
    pub context: Option<Context>,
    pub emoji: Option<Emoji>,
    pub media: String,
    pub link: Option<Link>,
    pub unseen: bool,
    pub expired: bool,
}

const BROADCAST: [&str; 3] = [
    "group.announcement",
    "group.event.created",
    "group.event.starting",
];
const GROUP_EVENT: [&str; 2] = ["group.event.created", "group.event.starting"];
const INVITE: [&str; 6] = [
    "invite",
    "requestInvite",
    "friendRequest",
    "ignoredFriendRequest",
    "inviteResponse",
    "requestInviteResponse",
];
const SYSTEM_SENDER_NAME: &str = "VRChat";

/// `getNotificationLinkScheme`.
pub fn link_scheme(link: &str) -> String {
    let value = link.trim();
    match value.find(':') {
        Some(i) if i > 0 => value[..i].to_lowercase(),
        _ => String::new(),
    }
}

fn first(values: &[String]) -> String {
    values
        .iter()
        .find(|v| !v.trim().is_empty())
        .map(|v| v.trim().to_string())
        .unwrap_or_default()
}

/// A translator: key and params to text.
pub type Translate<'a> = dyn Fn(&str, &[(&str, String)]) -> String + 'a;

/// `getNotificationBodyText`: the `messageKey` translated with its params.
pub fn body_text(row: &Row, tr: &Translate) -> String {
    if row.r#type == "instance.closed" {
        return String::new();
    }
    let key = field(&row.details, "messageKey");
    if !key.is_empty() {
        let params: Vec<(&str, String)> = row
            .details
            .get("messageParams")
            .and_then(Value::as_object)
            .map(|o| {
                o.iter()
                    .map(|(k, v)| {
                        (
                            k.as_str(),
                            v.as_str().map_or_else(|| v.to_string(), str::to_string),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        return tr(&key, &params);
    }
    row.message.trim().to_string()
}

/// `rawImageUrl`.
fn raw_image_url(row: &Row) -> String {
    let url = first(&[field(&row.details, "imageUrl"), row.image_url.clone()]);
    if url.starts_with("default_") {
        String::new()
    } else {
        url
    }
}

/// `isGroupSender`.
fn is_group_sender(row: &Row) -> bool {
    let kind = row.r#type.trim();
    has_group_prefix(&row.sender_user_id)
        || kind == "event.announcement"
        || kind == "groupChange"
        || kind.starts_with("group.")
        || kind.starts_with("moderation.")
}

/// `getNotificationGroupId`: the group a notification is about.
pub fn notification_group_id(row: &Row) -> String {
    match group_actor(row, "") {
        Actor::Group { id, .. } => id,
        _ => String::new(),
    }
}

/// `eventResponseGroupId`.
fn event_response_group_id(row: &Row) -> String {
    for response in row.responses.as_array().into_iter().flatten() {
        if field(response, "type") != "link" {
            continue;
        }
        let link = field(response, "data");
        let Some(rest) = link.strip_prefix("event:") else {
            continue;
        };
        let group = rest.split(',').next().unwrap_or("").trim();
        if has_group_prefix(group) {
            return group.to_string();
        }
    }
    String::new()
}

fn group_actor(row: &Row, endpoint: &str) -> Actor {
    let sender = row.sender_user_id.trim();
    Actor::Group {
        id: first(&[
            field(&row.data, "groupId"),
            field(&row.data, "ownerId"),
            field(&row.details, "groupId"),
            event_response_group_id(row),
            if has_group_prefix(sender) {
                sender.to_string()
            } else {
                String::new()
            },
        ]),
        name: first(&[
            field(&row.data, "groupName"),
            field(&row.data, "ownerName"),
            field(&row.details, "groupName"),
            row.sender_username.clone(),
        ]),
        image_url: thumbnail(&raw_image_url(row), endpoint),
    }
}

fn user_actor(row: &Row, include_image: bool, endpoint: &str) -> Actor {
    Actor::User {
        id: row.sender_user_id.trim().to_string(),
        name: first(&[
            field(&row.details, "senderDisplayName"),
            field(&row.data, "senderDisplayName"),
            row.sender_username.clone(),
            row.sender_user_id.clone(),
        ]),
        // The list has no `senderUserIcon`: without a notification image the
        // roster or a cached profile supplies it.
        image_url: if include_image {
            thumbnail(&raw_image_url(row), endpoint)
        } else {
            String::new()
        },
    }
}

/// `thumbnailUrl`: `convertFileUrlToImageUrl(url, 64)`.
fn thumbnail(url: &str, endpoint: &str) -> String {
    if url.is_empty() {
        String::new()
    } else {
        image_url(url, 64, endpoint)
    }
}

fn boop_emoji(row: &Row, endpoint: &str) -> Option<Emoji> {
    let raw = first(&[field(&row.details, "imageUrl"), row.image_url.clone()]);
    let id = first(&[
        field(&row.details, "emojiId"),
        if raw.starts_with("default_") {
            raw.clone()
        } else {
            String::new()
        },
    ]);
    if id.is_empty() {
        let inventory = field(&row.details, "inventoryItemId");
        if inventory.is_empty() {
            return None;
        }
        return Some(Emoji {
            id: inventory,
            image_url: String::new(),
            kind: EmojiKind::Inventory,
            name: String::new(),
        });
    }
    if id.starts_with("default_") {
        return Some(Emoji {
            name: super::emoji::name(&id),
            image_url: super::emoji::preview_url(&id),
            id,
            kind: EmojiKind::Default,
        });
    }
    if raw.is_empty() {
        return None;
    }
    Some(Emoji {
        image_url: thumbnail(&raw, endpoint),
        kind: EmojiKind::Custom,
        name: id.clone(),
        id,
    })
}

/// `boopBody`: the legacy `" <emoji>"` suffix removed for default emoji.
fn boop_body(row: &Row, emoji: &Option<Emoji>) -> String {
    let body = row.message.trim().to_string();
    let Some(emoji) = emoji.as_ref().filter(|e| e.kind == EmojiKind::Default) else {
        return body;
    };
    let suffix = format!(" {}", emoji.id.trim_start_matches("default_"));
    match body.strip_suffix(&suffix) {
        Some(rest) => rest.trim_end().to_string(),
        None => body,
    }
}

fn build_link(row: &Row, actor: &Actor) -> Option<Link> {
    let href = row.link.trim().to_string();
    if href.is_empty() {
        return None;
    }
    if link_scheme(&href) == "user" {
        let target = href[href.find(':').map_or(0, |i| i + 1)..].trim();
        let actor_id = match actor {
            Actor::System { .. } => "",
            Actor::User { id, .. } | Actor::Group { id, .. } => id.as_str(),
        };
        if !target.is_empty() && target == actor_id {
            return None;
        }
    }
    Some(Link {
        text: first(&[row.link_text.clone(), href.clone()]),
        href,
    })
}

fn build_context(row: &Row, include_group: bool) -> Option<Context> {
    let location = first(&[
        field(&row.details, "worldId"),
        field(&row.data, "worldId"),
        row.location.clone(),
    ]);
    if location.is_empty() {
        return None;
    }
    Some(Context {
        location,
        world_name: first(&[
            field(&row.details, "worldName"),
            field(&row.data, "worldName"),
        ]),
        group_name: if include_group {
            first(&[
                field(&row.details, "groupName"),
                field(&row.data, "groupName"),
            ])
        } else {
            String::new()
        },
    })
}

fn invite_body(row: &Row) -> String {
    first(&[
        field(&row.details, "inviteMessage"),
        field(&row.details, "requestMessage"),
        field(&row.details, "responseMessage"),
    ])
}

/// `toNotificationViewModel`.
pub fn to_view(row: &Row, unknown_label: &str, endpoint: &str, tr: &Translate) -> View {
    let body = body_text(row, tr);
    let kind = row.r#type.trim().to_string();
    let base = |template, actor: Actor| View {
        template,
        type_label_key: type_label_key(if kind.is_empty() { "unknown" } else { &kind }),
        created_at: if row.created_at.trim().is_empty() {
            row.created_at_legacy.trim().to_string()
        } else {
            row.created_at.trim().to_string()
        },
        link: build_link(row, &actor),
        actor,
        headline: String::new(),
        body: String::new(),
        context: None,
        emoji: None,
        media: String::new(),
        unseen: is_unseen(row),
        expired: is_expired(row),
    };

    if kind.is_empty() || !TYPES.contains(&kind.as_str()) {
        let mut v = base(
            Template::Fallback,
            Actor::System {
                name: unknown_label.to_string(),
            },
        );
        v.body = first(&[body, row.title.clone()]);
        return v;
    }

    if BROADCAST.contains(&kind.as_str()) {
        let has_banner = GROUP_EVENT.contains(&kind.as_str());
        let mut actor = group_actor(row, endpoint);
        if has_banner {
            if let Actor::Group { image_url, .. } = &mut actor {
                image_url.clear();
            }
        }
        let mut v = base(Template::Broadcast, actor);
        v.link = None;
        v.headline = first(&[
            field(&row.data, "announcementTitle"),
            field(&row.data, "title"),
        ]);
        v.body = body;
        v.media = if has_banner {
            raw_image_url(row)
        } else {
            String::new()
        };
        return v;
    }

    if INVITE.contains(&kind.as_str()) {
        let mut v = base(Template::Compact, user_actor(row, true, endpoint));
        v.body = invite_body(row);
        v.context = build_context(row, false);
        return v;
    }

    if kind == "boop" || kind == "message" {
        let boop = kind == "boop";
        let emoji = if boop {
            boop_emoji(row, endpoint)
        } else {
            None
        };
        let mut v = base(Template::Compact, user_actor(row, !boop, endpoint));
        v.body = if boop { boop_body(row, &emoji) } else { body };
        v.context = build_context(row, true);
        v.emoji = emoji;
        return v;
    }

    let group = is_group_sender(row).then(|| group_actor(row, endpoint));
    let actor = match group {
        Some(Actor::Group {
            id,
            name,
            image_url,
        }) if !id.is_empty() || !name.is_empty() => Actor::Group {
            id,
            name,
            image_url,
        },
        None if !row.sender_user_id.trim().is_empty() => user_actor(row, true, endpoint),
        _ => Actor::System {
            name: first(&[row.title.clone(), SYSTEM_SENDER_NAME.to_string()]),
        },
    };
    let mut v = base(Template::Compact, actor);
    v.body = body;
    v.context = build_context(row, true);
    v
}

// ------------------------------------------------------------ Row actions

/// `getResponseLabel`'s localized texts.
pub fn response_text_key(text: &str) -> Option<&'static str> {
    match text.replace('\u{2019}', "'").to_lowercase().as_str() {
        "acknowledge and dismiss this notification" => {
            Some("view.notification.responses.acknowledge_and_dismiss")
        }
        "unsubscribe from this group's announcements"
        | "unsubscribe from this group's event announcements" => {
            Some("view.notification.responses.unsubscribe_announcements")
        }
        _ => None,
    }
}

/// `canDeclineNotification`.
pub fn can_decline(row: &Row) -> bool {
    let kind = row.r#type.as_str();
    !matches!(
        kind,
        "requestInviteResponse" | "inviteResponse" | "message" | "boop" | "groupChange"
    ) && !kind.contains("group.")
        && !kind.contains("moderation.")
        && !kind.contains("instance.")
        && !row.link.starts_with("economy.")
}

/// `shouldShowDeleteLog`.
pub fn show_delete_log(row: &Row) -> bool {
    !matches!(
        row.r#type.as_str(),
        "friendRequest" | "ignoredFriendRequest"
    ) || is_expired(row)
}

/// `getDismissResponse`: the `delete` response.
pub fn has_dismiss_response(row: &Row) -> bool {
    row.responses
        .as_array()
        .is_some_and(|r| r.iter().any(|x| field(x, "type") == "delete"))
}

/// `shouldOpenBoopReplyDialog`.
pub fn opens_boop_reply(row: &Row, response: &Value) -> bool {
    let kind = field(response, "type").to_lowercase();
    row.r#type == "boop"
        && (kind == "reply" || kind == "boop" || field(response, "icon") == "reply")
}

/// `getDiscIcon`.
pub fn disc_icon(row: &Row) -> &'static str {
    let kind = row.r#type.as_str();
    if kind == "event.announcement" || kind == "group.event.created" {
        "calendar"
    } else if kind.starts_with("moderation.") {
        "shield"
    } else if kind == "instance.closed" {
        "globe"
    } else if kind == "economy.alert" {
        "tag"
    } else if kind.starts_with("group.") || kind == "groupChange" {
        "users-round"
    } else {
        "bell"
    }
}

/// `getNotificationLinkIcon`.
pub fn link_icon(link: &str) -> &'static str {
    match link_scheme(link).as_str() {
        "user" => "user",
        "group" => "users-round",
        "event" => "calendar",
        "world" => "globe",
        "avatar" => "person-standing",
        _ => "external-link",
    }
}

/// `normalizeWorldTarget` (`notificationCenterUtils`).
pub fn normalize_world_target(value: &str) -> String {
    let text = value.trim();
    let place = Place::parse(text);
    if place.is_real_instance && !place.tag.is_empty() {
        return place.tag;
    }
    if !place.world_id.is_empty() {
        return place.world_id;
    }
    let head = text.split(':').next().unwrap_or("");
    if head.is_empty() {
        text.to_string()
    } else {
        head.to_string()
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use serde_json::json;

    use super::*;

    fn row(kind: &str) -> Row {
        Row {
            id: "n1".into(),
            version: 2,
            created_at: "2026-01-02T03:04:05.000Z".into(),
            created_at_legacy: "2026-01-02T03:04:05.000Z".into(),
            updated_at: String::new(),
            expires_at: String::new(),
            r#type: kind.into(),
            link: String::new(),
            link_text: String::new(),
            message: String::new(),
            title: String::new(),
            image_url: String::new(),
            seen: false,
            sender_user_id: "usr_00000000-0000-0000-0000-000000000001".into(),
            sender_username: "Sender".into(),
            receiver_user_id: String::new(),
            data: json!({}),
            responses: json!([]),
            details: json!({}),
            location: String::new(),
            expired: false,
            group_key: None,
        }
    }

    fn tr(key: &str, _: &[(&str, String)]) -> String {
        key.to_string()
    }

    #[test]
    fn unseen_follows_version_and_expiry() {
        let mut r = row("invite");
        assert!(is_unseen(&r));
        r.seen = true;
        assert!(!is_unseen(&r));
        let mut v1 = row("friendRequest");
        v1.version = 1;
        assert!(is_unseen(&v1));
        v1.version = 1;
        v1.r#type = "message".into();
        assert!(!is_unseen(&v1));
        let mut expired = row("invite");
        expired.expired = true;
        assert!(!is_unread_invite(&expired));
    }

    #[test]
    fn join_requests_name_their_group() {
        let mut r = row("group.joinRequest");
        assert_eq!(notification_group_id(&r), "");
        r.data = json!({"groupId": "grp_1", "groupName": "Group"});
        assert_eq!(notification_group_id(&r), "grp_1");
    }

    #[test]
    fn quick_filters() {
        let r = row("friendRequest");
        assert!(matches_quick(&r, Quick::Action));
        assert!(matches_quick(&r, Quick::Unread));
        assert!(!matches_quick(&row("message"), Quick::Action));
        let mut expired = row("friendRequest");
        expired.expired = true;
        assert!(!matches_quick(&expired, Quick::Action));
    }

    #[test]
    fn search_and_type_filters() {
        let mut r = row("invite");
        r.details = json!({"worldName": "Cool World"});
        assert!(matches_filters(&r, &[], "cool"));
        assert!(!matches_filters(&r, &["boop".into()], ""));
        assert!(matches_filters(&r, &["invite".into()], "sender"));
    }

    #[test]
    fn consecutive_group_keys_fold() {
        let mut rows: Vec<Rc<Row>> = (0..4).map(|i| Rc::new(row(&format!("t{i}")))).collect();
        for (i, r) in rows.iter_mut().enumerate() {
            let r = Rc::make_mut(r);
            r.id = format!("id{i}");
            r.group_key = Some(if i < 2 {
                "a".into()
            } else if i == 2 {
                "b".into()
            } else {
                String::new()
            });
        }
        let folds = fold(&rows, &[0, 1, 2, 3]);
        assert_eq!(folds.len(), 3);
        assert!(
            matches!(&folds[0], Fold::Group { run_key, items } if run_key == "a:id0" && items.len() == 2)
        );
        assert!(matches!(folds[1], Fold::Single(2)));
        assert!(matches!(folds[2], Fold::Single(3)));
    }

    #[test]
    fn view_model_picks_actor_by_type() {
        let v = to_view(&row("invite"), "Unknown", "", &tr);
        assert!(matches!(v.actor, Actor::User { ref name, .. } if name == "Sender"));
        let mut g = row("group.announcement");
        g.sender_user_id = "grp_00000000-0000-0000-0000-000000000002".into();
        g.data = json!({"groupName": "My Group", "announcementTitle": "Hi"});
        let v = to_view(&g, "Unknown", "", &tr);
        assert_eq!(v.template, Template::Broadcast);
        assert_eq!(v.headline, "Hi");
        assert!(matches!(v.actor, Actor::Group { ref name, .. } if name == "My Group"));
        let v = to_view(&row("nope"), "Unknown", "", &tr);
        assert_eq!(v.template, Template::Fallback);
        assert_eq!(v.actor.name(), "Unknown");
    }

    #[test]
    fn declining_is_limited_to_requests() {
        assert!(can_decline(&row("invite")));
        assert!(!can_decline(&row("boop")));
        assert!(!can_decline(&row("group.invite")));
    }

    #[test]
    fn sections_cover_every_type_once() {
        let all: Vec<&str> = sectioned_types().into_iter().flat_map(|(_, t)| t).collect();
        assert_eq!(all.len(), TYPES.len());
    }

    #[test]
    fn user_ids_need_a_uuid() {
        assert!(is_user_id("usr_00000000-0000-0000-0000-000000000001"));
        assert!(!is_user_id("usr_nope"));
    }
}
