//! `BoopEmojiDialog` (`src/components/dialogs/BoopEmojiDialog.tsx`) as
//! `boopFriend` opens it (`modalStore.boopPrompt`, then
//! `friendActionService.deliverFriendBoop`): pick an emoji from the recent,
//! default, custom (VRC+) or inventory tabs, or none, and send the boop.
//!
//! The shell draws no host for app dialogs, so this one opens in the
//! window's dialog layer (`WindowExt::open_dialog`), styled like the kit's
//! `Dialog`.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, BoxShadow, Context, Entity, ObjectFit, SharedString,
    Window,
};
use gpui_component::dialog::Dialog;
use gpui_component::WindowExt;
use serde_json::{json, Value};
use vrcx_0_application::media::InventoryItemsCollectInput;
use vrcx_0_application::remote::{MediaFileListParams, MediaFileTag};
use vrcx_0_application::social::NotificationBoopDismissInput;
use vrcx_0_contracts::{resolve_config_key, ConfigWriteEntry};
use vrcx_0_core::OwnerId;
use vrcx_0_native_kit::components::{
    dashed_border, icon, spinner_sized, Button, ButtonSize, ButtonVariant, Tabs,
};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::AnimatedImage;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::theme::{radius_xl, text, theme};
use vrcx_0_native_kit::tile::{tile_check, TileShell};

use crate::entity::actions::toast;
use crate::entity::user::image_url;
use crate::entity::AppSession;
use crate::session::Session;

/// `RECENT_BOOP_EMOJIS_CONFIG_KEY` / `_LIMIT` (`boopRecentService`).
const RECENT_KEY: &str = "VRCX_boopRecentEmojis";
const RECENT_LIMIT: usize = 10;

/// `vrchatDefaultEmojis`: name and preview file on the VRChat wiki.
const DEFAULT_EMOJIS: &[(&str, &str)] = &[
    ("Angry", "Angry.webp"),
    ("Blushing", "Blush.webp"),
    ("Crying", "Crying.webp"),
    ("Frown", "Frown.webp"),
    ("Hand Wave", "Handwave.webp"),
    ("Hang Ten", "Summer_Hangten.webp"),
    ("In Love", "Inlove.webp"),
    ("Jack O Lantern", "Fall_Jackolantern.webp"),
    ("Kiss", "Kiss.webp"),
    ("Laugh", "Laugh.webp"),
    ("Skull", "Fall_Skull.webp"),
    ("Smile", "Smile.webp"),
    ("Spooky Ghost", "Fall_Ghost.webp"),
    ("Stoic", "Stoic.webp"),
    ("Sunglasses", "Sunglasses.webp"),
    ("Thinking", "Thinking.webp"),
    ("Thumbs Down", "Dislike.webp"),
    ("Thumbs Up", "Like.webp"),
    ("Tongue Out", "Tongue.webp"),
    ("Wow", "Wow.webp"),
    ("Arrow Point", "Accessibility_Arrow.webp"),
    ("Can't see", "Accessibility_Blind.webp"),
    ("Hourglass", "Accessibility_Hourglass.webp"),
    ("Keyboard", "Accessibility_Keyboard.webp"),
    ("No Headphones", "Accessibility_Deafened.webp"),
    ("No Mic", "Accessibility_Muted.webp"),
    ("Portal", "Accessibility_Portal.webp"),
    ("Shush", "Accessibility_Shush.webp"),
    ("Bats", "Fall_Bat.webp"),
    ("Cloud", "Cloud.webp"),
    ("Fire", "Fire.webp"),
    ("Snow Fall", "Winter_Snowflake.webp"),
    ("Snowball", "Snowball_-_emoji_animation_type.gif"),
    ("Splash", "Summer_Splash.webp"),
    ("Web", "Fall_Web.webp"),
    ("Beer", "Beer.webp"),
    ("Candy", "Fall_Candy.webp"),
    ("Candy Cane", "Winter_Candycane.webp"),
    ("Candy Corn", "Fall_CandyCorn.webp"),
    ("Champagne", "Winter_Champagneclink.webp"),
    ("Drink", "Summer_Coconut_Drink.webp"),
    ("Gingerbread", "Winter_Gingerbreadman.webp"),
    ("Ice Cream", "Summer_Icecream.webp"),
    ("Pineapple", "Summer_Pineapple.webp"),
    ("Pizza", "Pizza.webp"),
    ("Tomato", "Tomato.webp"),
    ("Beachball", "Summer_Beachball.webp"),
    ("Coal", "Winter_Coal.webp"),
    ("Confetti", "Winter_ConfettiPopper.webp"),
    ("Gift", "Gift.webp"),
    ("Gifts", "Winter_Gifts.webp"),
    ("Life Ring", "Lifering.webp"),
    ("Mistletoe", "Winter_Mistletoe.webp"),
    ("Money", "Money.webp"),
    ("Neon Shades", "Summer_Neonshades.webp"),
    ("Sun Lotion", "Summer_Sunlotion.webp"),
    ("Boo", "Fall_BOO.webp"),
    ("Broken Heart", "Brokenheart.webp"),
    ("Exclamation", "Exclaim.webp"),
    ("Go", "Go.webp"),
    ("Heart", "Love.webp"),
    ("Music Note", "Music.webp"),
    ("Question", "Question.webp"),
    ("Stop", "Stop.webp"),
    ("Zzz", "ZZZZ.webp"),
];

/// `defaultEmojiId`.
fn default_emoji_id(name: &str) -> String {
    format!("default_{}", name.replace(' ', "_").to_lowercase())
}

/// `defaultEmojiChoices`.
fn default_choices() -> Vec<Choice> {
    DEFAULT_EMOJIS
        .iter()
        .map(|(name, file)| Choice {
            kind: EmojiKind::Default,
            id: default_emoji_id(name),
            image_url: format!("https://wiki-files.vrchat.com/{file}"),
            name: (*name).to_string(),
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EmojiKind {
    Default,
    File,
    Inventory,
}

impl EmojiKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::File => "file",
            Self::Inventory => "inventory",
        }
    }
    fn parse(value: &str) -> Option<Self> {
        match value {
            "default" => Some(Self::Default),
            "file" => Some(Self::File),
            "inventory" => Some(Self::Inventory),
            _ => None,
        }
    }
}

/// `BoopEmojiChoice`.
#[derive(Clone, Debug, PartialEq)]
struct Choice {
    kind: EmojiKind,
    id: String,
    image_url: String,
    name: String,
}

impl Choice {
    /// `isSameBoopEmoji`.
    fn same(&self, other: &Choice) -> bool {
        self.kind == other.kind && self.id == other.id
    }
    fn to_json(&self) -> Value {
        json!({
            "kind": self.kind.as_str(),
            "id": self.id,
            "imageUrl": self.image_url,
            "name": self.name,
        })
    }
}

/// `toBoopEmojiSendParams`: `(emojiId, inventoryItemId)`.
fn send_params(choice: Option<&Choice>) -> (String, String) {
    match choice {
        None => (String::new(), String::new()),
        Some(c) if c.kind == EmojiKind::Inventory => (String::new(), c.id.clone()),
        Some(c) => (c.id.clone(), String::new()),
    }
}

fn str_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// `parseBoopEmojiChoice`.
fn parse_choice(value: &Value) -> Option<Choice> {
    let kind = EmojiKind::parse(value.get("kind")?.as_str()?)?;
    let id = str_of(value, "id").trim().to_string();
    if id.is_empty() {
        return None;
    }
    if kind == EmojiKind::Default {
        let (name, file) = DEFAULT_EMOJIS
            .iter()
            .find(|(name, _)| default_emoji_id(name) == id)?;
        return Some(Choice {
            kind,
            id,
            image_url: format!("https://wiki-files.vrchat.com/{file}"),
            name: (*name).to_string(),
        });
    }
    let image_url = str_of(value, "imageUrl").trim().to_string();
    if image_url.is_empty() {
        return None;
    }
    Some(Choice {
        kind,
        id,
        image_url,
        name: str_of(value, "name").to_string(),
    })
}

/// `normalizeRecentBoopEmojis`: parsed, de-duplicated, at most ten.
fn normalize_recent(values: &[Value]) -> Vec<Choice> {
    let mut next: Vec<Choice> = Vec::new();
    for value in values {
        if let Some(choice) = parse_choice(value) {
            if !next.iter().any(|known| known.same(&choice)) {
                next.push(choice);
            }
        }
    }
    next.truncate(RECENT_LIMIT);
    next
}

/// `parseRecentBoopEmojis`.
fn parse_recent(raw: &str) -> Vec<Choice> {
    match serde_json::from_str::<Value>(if raw.trim().is_empty() { "[]" } else { raw }) {
        Ok(Value::Array(values)) => normalize_recent(&values),
        _ => Vec::new(),
    }
}

/// `recordRecentBoopEmoji`: the choice first, then the rest.
fn recorded_recent(current: &[Choice], choice: &Choice) -> String {
    let mut values = vec![choice.to_json()];
    values.extend(
        current
            .iter()
            .filter(|known| !known.same(choice))
            .map(Choice::to_json),
    );
    let next: Vec<Value> = normalize_recent(&values)
        .iter()
        .map(Choice::to_json)
        .collect();
    Value::Array(next).to_string()
}

/// `normalizeCustomEmoji` (`getFileImageUrl`): the last version's file URL
/// at 128px.
fn custom_emoji(file: &Value) -> Option<Choice> {
    let id = str_of(file, "id");
    let version_url = file
        .get("versions")
        .and_then(Value::as_array)
        .and_then(|v| v.last())
        .and_then(|v| v.get("file"))
        .map(|f| str_of(f, "url"))
        .unwrap_or("");
    let url = [version_url, str_of(file, "url"), str_of(file, "imageUrl")]
        .into_iter()
        .find(|u| !u.is_empty())
        .unwrap_or("");
    if id.is_empty() || url.is_empty() {
        return None;
    }
    Some(Choice {
        kind: EmojiKind::File,
        id: id.to_string(),
        image_url: image_url(url, 128, ""),
        name: String::new(),
    })
}

/// `normalizeInventoryEmoji` (`resolveInventoryImageUrl`,
/// `resolveInventoryName`).
fn inventory_emoji(item: &Value) -> Option<Choice> {
    let pick = |paths: &[(&str, &str)]| {
        paths
            .iter()
            .map(|(parent, key)| {
                let host = if parent.is_empty() {
                    Some(item)
                } else {
                    item.get(*parent)
                };
                host.map(|h| str_of(h, key)).unwrap_or("")
            })
            .find(|s| !s.is_empty())
            .unwrap_or("")
            .to_string()
    };
    let url = pick(&[
        ("", "imageUrl"),
        ("", "thumbnailUrl"),
        ("item", "imageUrl"),
        ("item", "thumbnailUrl"),
        ("template", "imageUrl"),
        ("template", "thumbnailUrl"),
        ("metadata", "imageUrl"),
    ]);
    let id = str_of(item, "id");
    let file_id = item
        .get("metadata")
        .map(|m| str_of(m, "fileId"))
        .unwrap_or("");
    if id.is_empty() || url.is_empty() || file_id.is_empty() {
        return None;
    }
    Some(Choice {
        kind: EmojiKind::Inventory,
        id: id.to_string(),
        image_url: image_url(&url, 128, ""),
        name: pick(&[
            ("", "name"),
            ("item", "name"),
            ("template", "name"),
            ("", "displayName"),
            ("", "id"),
        ]),
    })
}

/// `unwrapVrchatResponse`'s failure: a non-2xx status or an `error` in the
/// body, as its message.
fn response_error(status: i32, data: &str, fallback: &str) -> Option<String> {
    let json = serde_json::from_str::<Value>(data).ok();
    let api_error = json
        .as_ref()
        .and_then(|j| j.get("error"))
        .filter(|e| e.is_object() || e.as_str().is_some_and(|s| !s.trim().is_empty()));
    if (200..300).contains(&status) && api_error.is_none() {
        return None;
    }
    let message = api_error
        .and_then(|e| {
            e.as_str()
                .map(str::to_string)
                .or_else(|| e.get("message").and_then(Value::as_str).map(str::to_string))
        })
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| format!("{fallback} ({status})"));
    Some(message)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Recent,
    Default,
    Custom,
    Inventory,
}

/// `useEmojiRows`' state.
#[derive(Default)]
struct Rows {
    rows: Vec<Choice>,
    loading: bool,
    error: String,
    request: u64,
}

struct BoopDialog {
    session: Entity<Session>,
    user_id: String,
    label: String,
    vrc_plus: bool,
    choice: Option<Choice>,
    source: Source,
    sending: bool,
    defaults: Vec<Choice>,
    recent: Rows,
    custom: Rows,
    inventory: Rows,
}

/// `isLocalUserVrcPlusSupporter`: `$isVRCPlus` or the `system_supporter`
/// tag.
fn is_vrc_plus(user: &Value) -> bool {
    user.get("$isVRCPlus")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || user
            .get("tags")
            .and_then(Value::as_array)
            .is_some_and(|tags| tags.iter().any(|t| t.as_str() == Some("system_supporter")))
}

impl BoopDialog {
    fn new(
        session: Entity<Session>,
        user_id: String,
        label: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let vrc_plus = is_vrc_plus(&session.read(cx).current_user);
        let mut dialog = Self {
            session,
            user_id,
            label,
            vrc_plus,
            choice: None,
            source: Source::Default,
            sending: false,
            defaults: default_choices(),
            recent: Rows::default(),
            custom: Rows::default(),
            inventory: Rows::default(),
        };
        dialog.load(Source::Recent, cx);
        if vrc_plus {
            dialog.load(Source::Custom, cx);
        }
        dialog.load(Source::Inventory, cx);
        dialog
    }

    fn rows_mut(&mut self, source: Source) -> Option<&mut Rows> {
        match source {
            Source::Recent => Some(&mut self.recent),
            Source::Custom => Some(&mut self.custom),
            Source::Inventory => Some(&mut self.inventory),
            Source::Default => None,
        }
    }

    /// `useEmojiRows.load`: the newest request wins.
    fn load(&mut self, source: Source, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let Some(rows) = self.rows_mut(source) else {
            return;
        };
        rows.request += 1;
        rows.loading = true;
        rows.error.clear();
        let request = rows.request;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result: Result<Vec<Choice>, String> = match source {
                Source::Recent => backend
                    .call(|h| parse_recent(&h.config_string(&resolve_config_key(RECENT_KEY), "[]")))
                    .await
                    .ok_or_else(String::new),
                Source::Custom => backend
                    .call_async(|h| async move {
                        let params = MediaFileListParams {
                            n: Some(100),
                            tag: Some(MediaFileTag::Emoji),
                            ..Default::default()
                        };
                        let response = h
                            .vrchat_remote()
                            .media_files(params)
                            .await
                            .map_err(|e| e.to_string())?;
                        if let Some(e) =
                            response_error(response.status, &response.data, "Media request failed")
                        {
                            return Err(e);
                        }
                        Ok(match serde_json::from_str::<Value>(&response.data) {
                            Ok(Value::Array(files)) => {
                                files.iter().rev().filter_map(custom_emoji).collect()
                            }
                            _ => Vec::new(),
                        })
                    })
                    .await
                    .unwrap_or_else(|| Err(String::new())),
                Source::Inventory => backend
                    .call_async(|h| async move {
                        let input: InventoryItemsCollectInput = serde_json::from_value(json!({
                            "types": ["emoji"],
                            "notFlags": ["ugc"],
                            "archived": false,
                        }))
                        .map_err(|e| e.to_string())?;
                        let output = h
                            .media()
                            .collect_inventory_items(input)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(output
                            .items
                            .iter()
                            .filter_map(|item| inventory_emoji(&item.0))
                            .collect())
                    })
                    .await
                    .unwrap_or_else(|| Err(String::new())),
                Source::Default => Ok(Vec::new()),
            };
            let _ = this.update(cx, |d, cx| {
                let failed = t("dialog.boop_dialog.failed_to_load_emojis", cx).to_string();
                let Some(rows) = d.rows_mut(source) else {
                    return;
                };
                if rows.request != request {
                    return;
                }
                rows.loading = false;
                match result {
                    Ok(next) => rows.rows = next,
                    Err(e) => {
                        rows.rows.clear();
                        rows.error = if e.trim().is_empty() { failed } else { e };
                    }
                }
                if source == Source::Recent {
                    // The recent tab leads when there is one.
                    d.source = if !d.recent.rows.is_empty() {
                        Source::Recent
                    } else if d.source == Source::Recent {
                        Source::Default
                    } else {
                        d.source
                    };
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `toggleChoice`.
    fn toggle(&mut self, next: Choice, cx: &mut Context<Self>) {
        self.choice = match &self.choice {
            Some(current) if current.same(&next) => None,
            _ => Some(next),
        };
        cx.notify();
    }

    fn tabs(&self) -> Vec<Source> {
        let mut tabs = Vec::new();
        if !self.recent.rows.is_empty() {
            tabs.push(Source::Recent);
        }
        tabs.push(Source::Default);
        if self.vrc_plus {
            tabs.push(Source::Custom);
        }
        tabs.push(Source::Inventory);
        tabs
    }
}

/// `handleSend` with `boopFriend`'s `onSend`: the dialog closes with the
/// choice, then `deliverFriendBoop` runs and toasts its outcome.
fn send(state: &Entity<BoopDialog>, window: &mut Window, cx: &mut App) {
    let d = state.read(cx);
    if d.sending {
        return;
    }
    let (session, user_id, choice) = (d.session.clone(), d.user_id.clone(), d.choice.clone());
    state.update(cx, |d, cx| {
        d.sending = true;
        cx.notify();
    });
    window.close_dialog(cx);
    deliver(&session, user_id, choice, cx);
}

/// `deliverFriendBoop`: `dismissBoopNotifications`, then `sendBoopToUser`
/// (`appVrchatBoopSend`), recording the emoji as recent; then
/// `common.friend_action.boop_sent` or `failed_to_send_boop`.
fn deliver(session: &Entity<Session>, user_id: String, choice: Option<Choice>, cx: &mut App) {
    let s = session.read(cx);
    let Some(backend) = s.backend.clone() else {
        return toast(
            ToastKind::Error,
            t("common.friend_action.failed_to_send_boop", cx),
            cx,
        );
    };
    let owner = s.user_id.trim().to_string();
    cx.spawn(async move |cx| {
        let result = backend
            .call_async(move |h| async move {
                if !owner.is_empty() {
                    h.social()
                        .dismiss_boop_notifications(NotificationBoopDismissInput {
                            owner_user_id: OwnerId::new(owner),
                            endpoint: String::new(),
                            sender_user_id: user_id.clone(),
                        })
                        .await
                        .map_err(|e| e.to_string())?;
                }
                let (emoji_id, inventory_item_id) = send_params(choice.as_ref());
                let response = h
                    .vrchat_remote()
                    .boop(user_id, emoji_id, inventory_item_id)
                    .await
                    .map_err(|e| e.to_string())?;
                if let Some(e) = response_error(
                    response.status,
                    &response.data,
                    "VRChat notification request failed",
                ) {
                    return Err(e);
                }
                if let Some(choice) = choice {
                    let key = resolve_config_key(RECENT_KEY);
                    let current = parse_recent(&h.config_string(&key, "[]"));
                    let value = recorded_recent(&current, &choice);
                    let _ = h.config_set_values(vec![ConfigWriteEntry { key, value }]);
                }
                Ok(())
            })
            .await
            .unwrap_or_else(|| Err(String::new()));
        cx.update(|cx| match result {
            Ok(()) => toast(
                ToastKind::Success,
                t("common.friend_action.boop_sent", cx),
                cx,
            ),
            Err(e) => {
                let title = if e.trim().is_empty() {
                    t("common.friend_action.failed_to_send_boop", cx).to_string()
                } else {
                    e
                };
                toast(ToastKind::Error, title, cx)
            }
        });
    })
    .detach();
}

/// The dialog's content width: `sm:max-w-[min(92vw,46rem)]`.
const DIALOG_WIDTH: f32 = 736.;
/// `minmax(96px,1fr)` columns, `gap-2`.
const TILE_MIN: f32 = 96.;
const GAP: f32 = 8.;
/// A named tile: `p-2.5`, a `size-16` image, `gap-2`, a `text-xs` label.
const NAMED_TILE_HEIGHT: f32 = 10. + 64. + 8. + text::XS_LINE + 10. + 2.;

type OnClick = Rc<dyn Fn(&mut Window, &mut App)>;

/// One `EmojiChoice`.
struct Tile {
    id: SharedString,
    image: Option<String>,
    label: SharedString,
    image_only: bool,
    selected: bool,
    on_click: OnClick,
}

fn tile(tile: Tile, disabled: bool, size: f32, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let height = if tile.image_only {
        size
    } else {
        NAMED_TILE_HEIGHT
    };
    let picture: AnyElement = match &tile.image {
        Some(url) => {
            AnimatedImage::new(SharedString::from(format!("{}-img", tile.id)), url.clone())
                .fit(ObjectFit::Contain)
                .into_any_element()
        }
        // `BanIcon` in a dashed `size-12` circle.
        None => div()
            .relative()
            .size(px(48.))
            .flex()
            .items_center()
            .justify_center()
            .child(dashed_border(2., p.alpha("muted-foreground", 50.), 24., 0.))
            .child(icon("ban", 20., p.get("muted-foreground")))
            .into_any_element(),
    };
    let picture_box = div()
        .flex()
        .items_center()
        .justify_center()
        .map(|el| {
            if tile.image_only {
                el.size_full()
            } else {
                el.size(px(64.)).flex_none()
            }
        })
        .child(picture);
    let on_click = tile.on_click.clone();
    let shell = TileShell::new(tile.id.clone(), tile.selected, cx)
        .press()
        .inert(disabled)
        .on_activate(move |window, cx| on_click(window, cx))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.))
        .map(|el| {
            if tile.image_only {
                el.justify_center().p(px(12.))
            } else {
                el.p(px(10.))
            }
        })
        .when(tile.selected, |el| el.child(tile_check(cx)))
        .child(picture_box)
        .when(!tile.image_only, |el| {
            el.child(
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_center()
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(tile.label.clone()),
            )
        });
    div()
        .w_full()
        .h(px(height))
        .when(disabled, |el| el.opacity(0.5))
        .child(shell)
        .into_any_element()
}

impl Render for BoopDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let viewport = window.viewport_size();
        let tabs = self.tabs();
        let source = if tabs.contains(&self.source) {
            self.source
        } else {
            Source::Default
        };
        let this = cx.entity();

        // Header: `DialogTitle` and `DialogDescription`.
        let description: SharedString = if self.label.is_empty() {
            t("view.notification.action.send_boop", cx)
        } else {
            self.label.clone().into()
        };
        let header = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .line_height(px(text::BASE))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(t("dialog.boop_dialog.header", cx)),
            )
            .child(
                div()
                    .text_color(p.get("muted-foreground"))
                    .child(description),
            );

        // The tab list and, on custom and inventory, the refresh button.
        let labels: Vec<SharedString> = tabs
            .iter()
            .map(|s| match s {
                Source::Recent => t("dialog.boop_dialog.recent", cx),
                Source::Default => t("dialog.boop_dialog.default_emojis", cx),
                Source::Custom => t("dialog.inventory.custom", cx),
                Source::Inventory => t("dialog.boop_dialog.inventory_emojis", cx),
            })
            .collect();
        let selected = tabs.iter().position(|s| *s == source).unwrap_or(0);
        let tab_this = this.clone();
        let tab_sources = tabs.clone();
        let tab_list =
            Tabs::new("boop-tabs", labels)
                .selected(selected)
                .on_select(move |i, _, cx| {
                    if let Some(next) = tab_sources.get(i).copied() {
                        tab_this.update(cx, |d, cx| {
                            d.source = next;
                            cx.notify();
                        });
                    }
                });
        let refreshable = match source {
            Source::Custom => Some(&self.custom),
            Source::Inventory => Some(&self.inventory),
            _ => None,
        };
        let refresh = refreshable.map(|rows| {
            let refresh_this = this.clone();
            hint_tooltip(
                "boop-refresh-tip",
                Button::new("boop-refresh", "")
                    .icon("refresh-ccw")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::IconSm)
                    .disabled(rows.loading || self.sending)
                    .on_click(move |_, _, cx| {
                        refresh_this.update(cx, |d, cx| d.load(source, cx));
                    }),
                t("common.actions.refresh", cx),
            )
        });
        let tab_row = div()
            .flex()
            .min_h(px(32.))
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(tab_list)
            .children(refresh);

        // `EmojiChoiceGrid` for the active tab.
        let (rows, loading, empty_key, with_none): (&[Choice], bool, &str, bool) = match source {
            Source::Recent => (
                &self.recent.rows,
                false,
                "empty_state.search_no_results",
                true,
            ),
            Source::Default => (&self.defaults, false, "empty_state.search_no_results", true),
            Source::Custom => (
                &self.custom.rows,
                self.custom.loading,
                "empty_state.search_no_results",
                false,
            ),
            Source::Inventory => (
                &self.inventory.rows,
                self.inventory.loading,
                "dialog.boop_dialog.no_inventory_emojis",
                false,
            ),
        };
        let dialog_width = DIALOG_WIDTH.min(f32::from(viewport.width) - 32.).max(0.);
        // Content: the dialog's padding, then the grid's border and `p-2`.
        let inner = (dialog_width - 32. - 2. - 16.).max(TILE_MIN);
        let cols = (((inner + GAP) / (TILE_MIN + GAP)).floor() as u16).max(1);
        let size = (inner - GAP * f32::from(cols - 1)) / f32::from(cols);
        let centered = |content: AnyElement| {
            div()
                .flex()
                .h(px(112.))
                .items_center()
                .justify_center()
                .gap(px(8.))
                .text_color(p.get("muted-foreground"))
                .child(content)
        };
        let grid_body: AnyElement = if loading {
            centered(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(spinner_sized(
                        "boop-loading",
                        16.,
                        p.get("muted-foreground"),
                    ))
                    .child(t("view.notification.loading.loading_emojis", cx))
                    .into_any_element(),
            )
            .into_any_element()
        } else if rows.is_empty() {
            centered(t(empty_key, cx).into_any_element()).into_any_element()
        } else {
            let mut tiles: Vec<AnyElement> = Vec::new();
            if with_none {
                let none_this = this.clone();
                tiles.push(tile(
                    Tile {
                        id: "boop-none".into(),
                        image: None,
                        label: t("dialog.gallery_select.none", cx),
                        image_only: true,
                        selected: self.choice.is_none(),
                        on_click: Rc::new(move |_, cx| {
                            none_this.update(cx, |d, cx| {
                                d.choice = None;
                                cx.notify();
                            })
                        }),
                    },
                    self.sending,
                    size,
                    cx,
                ));
            }
            let emoji_label = t("dialog.gallery_icons.emoji", cx);
            for choice in rows {
                let pick_this = this.clone();
                let picked = choice.clone();
                tiles.push(tile(
                    Tile {
                        id: format!("boop-{}:{}", choice.kind.as_str(), choice.id).into(),
                        image: Some(choice.image_url.clone()),
                        label: if choice.name.is_empty() {
                            emoji_label.clone()
                        } else {
                            choice.name.clone().into()
                        },
                        image_only: choice.name.is_empty(),
                        selected: self.choice.as_ref().is_some_and(|c| c.same(choice)),
                        on_click: Rc::new(move |_, cx| {
                            let picked = picked.clone();
                            pick_this.update(cx, |d, cx| d.toggle(picked, cx));
                        }),
                    },
                    self.sending,
                    size,
                    cx,
                ));
            }
            div()
                .grid()
                .grid_cols(cols)
                .gap(px(GAP))
                .children(tiles)
                .into_any_element()
        };
        let grid = div()
            .id(("boop-grid", selected))
            .min_h_0()
            .max_h(viewport.height * 0.48)
            .overflow_y_scroll()
            .rounded(radius_xl())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.alpha("muted", 20.))
            .p(px(8.))
            .child(grid_body);

        let error = [&self.custom.error, &self.inventory.error]
            .into_iter()
            .find(|e| !e.is_empty())
            .cloned();

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .text_size(px(text::SM))
            .line_height(px(text::SM_LINE))
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .gap(px(12.))
                    .child(tab_row)
                    .child(grid)
                    .children(error.map(|e| div().text_color(p.get("destructive")).child(e))),
            )
    }
}

/// `DialogFooter`: Emoji manager on the left, Cancel and Send on the right,
/// on the kit dialog's muted band.
fn footer(state: &Entity<BoopDialog>, cx: &App) -> impl IntoElement {
    let p = theme(cx).palette().clone();
    let sending = state.read(cx).sending;
    let send_state = state.clone();
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
        .child(
            // `navigate('/tools/inventory')` has no hook in the native shell
            // yet, so this only closes the dialog.
            Button::new(
                "boop-emoji-manager",
                t("dialog.boop_dialog.emoji_manager", cx),
            )
            .variant(ButtonVariant::Outline)
            .disabled(sending)
            .on_click(|_, window, cx| window.close_dialog(cx)),
        )
        .child(div().flex_1())
        .child(
            Button::new("boop-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Secondary)
                .disabled(sending)
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
        .child(
            Button::new("boop-send", t("dialog.boop_dialog.send", cx))
                .loading(sending)
                .disabled(sending)
                .on_click(move |_, window, cx| send(&send_state, window, cx)),
        )
}

/// `ring-1 ring-foreground/10 shadow-md`, the kit dialog's edge.
fn ring(cx: &App) -> Vec<BoxShadow> {
    let p = theme(cx).palette();
    vec![
        BoxShadow {
            color: gpui::black().opacity(0.1),
            offset: gpui::point(px(0.), px(4.)),
            blur_radius: px(6.),
            spread_radius: px(-1.),
            inset: false,
        },
        BoxShadow {
            color: p.alpha("foreground", 10.),
            offset: gpui::point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(1.),
            inset: false,
        },
    ]
}

/// `boopFriend`'s `boopPrompt({ targetLabel: label || friendId })`: opens
/// the dialog for `user_id`.
pub fn open((user_id, label): (String, String), window: &mut Window, cx: &mut App) {
    let user_id = user_id.trim().to_string();
    if user_id.is_empty() {
        return;
    }
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    let label = if label.trim().is_empty() {
        user_id.clone()
    } else {
        label
    };
    let state = cx.new(|cx| BoopDialog::new(session, user_id, label, cx));
    window.open_dialog(cx, move |dialog: Dialog, window, cx| {
        let p = theme(cx).palette().clone();
        let width = DIALOG_WIDTH.min(f32::from(window.viewport_size().width) - 32.);
        dialog
            .width(px(width.max(0.)))
            .centered()
            .bg(p.get("popover"))
            .text_color(p.get("popover-foreground"))
            .border_0()
            .rounded(radius_xl())
            .shadow(ring(cx))
            .child(state.clone())
            .footer(footer(&state, cx))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_selected_sends_no_emoji() {
        assert_eq!(send_params(None), (String::new(), String::new()));
        let inventory = Choice {
            kind: EmojiKind::Inventory,
            id: "inv_1".into(),
            image_url: "u".into(),
            name: String::new(),
        };
        assert_eq!(
            send_params(Some(&inventory)),
            (String::new(), "inv_1".into())
        );
        let default = &default_choices()[0];
        assert_eq!(
            send_params(Some(default)),
            ("default_angry".to_string(), String::new())
        );
    }

    #[test]
    fn recent_keeps_ten_unique_with_the_newest_first() {
        let defaults = default_choices();
        let mut current = Vec::new();
        for c in defaults.iter().take(10) {
            current.push(c.clone());
        }
        let raw = recorded_recent(&current, &defaults[3]);
        let parsed = parse_recent(&raw);
        assert_eq!(parsed.len(), 10);
        assert!(parsed[0].same(&defaults[3]));
        let raw = recorded_recent(&current, &defaults[20]);
        let parsed = parse_recent(&raw);
        assert_eq!(parsed.len(), 10);
        assert!(parsed[0].same(&defaults[20]));
        assert!(!parsed.iter().any(|c| c.same(&defaults[9])));
    }

    #[test]
    fn default_ids_match_the_web() {
        assert_eq!(default_emoji_id("Can't see"), "default_can't_see");
        assert_eq!(default_emoji_id("Hand Wave"), "default_hand_wave");
        assert!(parse_recent("not json").is_empty());
    }

    #[test]
    fn response_errors_read_the_api_message() {
        assert_eq!(response_error(200, "{}", "x"), None);
        assert_eq!(
            response_error(403, r#"{"error":{"message":"nope"}}"#, "x"),
            Some("nope".into())
        );
        assert_eq!(response_error(500, "", "x"), Some("x (500)".into()));
    }
}
