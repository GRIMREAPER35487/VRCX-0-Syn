//! Users as every list shows them: `UserStatusDot`, `UserStatusAvatar`,
//! `UserListItem` / `UserListItemText`, `AffinityBadge`, trust colours,
//! image URLs and `useRecentlyOnline`.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, ClickEvent, Div, ElementId, FontWeight, Hsla, SharedString,
    Window,
};
use serde_json::Value;
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, text, theme, Palette};

use crate::roster::{status_of, Kind, Presence, Trust};

/// `VRCHAT_API_DEFAULT_ENDPOINT`.
pub const DEFAULT_ENDPOINT: &str = "https://api.vrchat.cloud/api/1";

/// `convertFileUrlToImageUrl`: a VRChat `file/<id>/<ver>[/file]` or
/// `image/<id>/<ver>/<n>` URL as `{endpoint}/image/<id>/<ver>/<resolution>`.
pub fn image_url(url: &str, resolution: u32, endpoint: &str) -> String {
    let parts: Vec<&str> = url.trim_end_matches('/').split('/').collect();
    let is_file = |s: &str| {
        s.strip_prefix("file_")
            .is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
    };
    let is_num = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let n = parts.len();
    let found = (|| {
        // file/<id>/<ver>/file
        if n >= 4
            && parts[n - 1] == "file"
            && parts[n - 4] == "file"
            && is_file(parts[n - 3])
            && is_num(parts[n - 2])
        {
            return Some((parts[n - 3], parts[n - 2]));
        }
        // file/<id>/<ver>
        if n >= 3 && parts[n - 3] == "file" && is_file(parts[n - 2]) && is_num(parts[n - 1]) {
            return Some((parts[n - 2], parts[n - 1]));
        }
        // image/<id>/<ver>/<n>
        if n >= 4
            && parts[n - 4] == "image"
            && is_file(parts[n - 3])
            && is_num(parts[n - 2])
            && is_num(parts[n - 1])
        {
            return Some((parts[n - 3], parts[n - 2]));
        }
        None
    })();
    match found {
        Some((file, version)) => {
            let endpoint = if endpoint.is_empty() {
                DEFAULT_ENDPOINT
            } else {
                endpoint
            };
            format!(
                "{}/image/{file}/{version}/{resolution}",
                endpoint.trim_end_matches('/')
            )
        }
        None => url.to_string(),
    }
}

/// `#rrggbb` or `#rrggbbaa`.
pub fn hex(value: &str) -> Option<Hsla> {
    let digits = value.trim().strip_prefix('#')?;
    let v = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some(gpui::rgb(v).into()),
        8 => Some(gpui::rgba(v).into()),
        _ => None,
    }
}

/// `resolveTrustNameColour`: `preferences.trustColor[key]` or the default.
pub fn trust_color(trust: Trust, prefs: &Value) -> Hsla {
    let fallback = match trust {
        Trust::Untrusted => "#CCCCCC",
        Trust::Basic => "#1778FF",
        Trust::Known => "#2BCF5C",
        Trust::Trusted => "#FF7B42",
        Trust::Veteran => "#B18FFF",
        Trust::Vip => "#FF2626",
        Trust::Troll => "#782F2F",
    };
    prefs
        .pointer(&format!("/trustColor/{}", trust.key()))
        .and_then(Value::as_str)
        .and_then(hex)
        .or_else(|| hex(fallback))
        .unwrap_or_else(gpui::white)
}

// ------------------------------------------------------------ Status dot

/// What `presenceDotClassName` picks: the colour, and whether it is the
/// hollow ring of an active (website) user (`border-2 bg-background`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatusDot {
    pub color: Hsla,
    pub hollow: bool,
}

/// `presenceDotClassName`: the dot for a presence and status, or nothing
/// (online with no status).
pub fn status_dot(presence: &Presence, status: &str, p: &Palette) -> Option<StatusDot> {
    let color = |s: &str| match s {
        "join me" => p.get("status-joinme"),
        "ask me" => p.get("status-askme"),
        "busy" => p.get("status-busy"),
        "offline" => p.get("status-offline"),
        _ => p.get("status-online"),
    };
    let status = status_of(status);
    let dot = |color, hollow| Some(StatusDot { color, hollow });
    match presence.kind {
        Kind::Offline | Kind::PendingOffline => dot(p.get("status-offline"), false),
        Kind::Active => dot(color(status), true),
        Kind::Online if !status.is_empty() && status != "offline" => dot(color(status), false),
        Kind::Online => None,
    }
}

/// `UserStatusDot`'s two variants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DotVariant {
    /// In a `border-3 border-background bg-background` ring, laid over an
    /// avatar.
    #[default]
    Avatar,
    /// The bare dot, inline with text.
    Inline,
}

/// `UserStatusDot`: `size` is the whole element (for the avatar variant,
/// the ring included).
pub fn user_status_dot(dot: StatusDot, size: f32, variant: DotVariant, p: &Palette) -> Div {
    let fill = |el: Div| {
        if dot.hollow {
            el.border_2()
                .border_color(dot.color)
                .bg(p.get("background"))
        } else {
            el.bg(dot.color)
        }
    };
    match variant {
        DotVariant::Inline => fill(div().flex_none().size(px(size)).rounded_full()),
        DotVariant::Avatar => div()
            .flex_none()
            .size(px(size))
            .rounded_full()
            .bg(p.get("background"))
            .p(px(3.))
            .child(fill(div().size_full().rounded_full())),
    }
}

// ------------------------------------------------------------ Avatar

/// `UserAvatarSize`: `sm` 32px with an 8px dot, `lg` 40px with 9px.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AvatarSize {
    Sm,
    #[default]
    Lg,
}

impl AvatarSize {
    pub fn px(self) -> f32 {
        match self {
            Self::Sm => 32.,
            Self::Lg => 40.,
        }
    }
    fn dot(self) -> f32 {
        match self {
            Self::Sm => 8.,
            Self::Lg => 9.,
        }
    }
}

/// `UserStatusAvatar`: the round image (or a user icon) in a `bg-muted
/// border` frame, an optional decoration frame over it, and the status
/// dot centred at 85.36% in its 3px background ring.
#[derive(IntoElement)]
pub struct UserStatusAvatar {
    url: SharedString,
    size: f32,
    dot_size: f32,
    dot: Option<StatusDot>,
    frame: Option<AnyElement>,
}

impl UserStatusAvatar {
    pub fn new(url: impl Into<SharedString>, size: AvatarSize) -> Self {
        Self {
            url: url.into(),
            size: size.px(),
            dot_size: size.dot(),
            dot: None,
            frame: None,
        }
    }
    /// Any other pixel size (the dot follows `lg` from 40px up, else `sm`).
    pub fn sized(url: impl Into<SharedString>, size: f32) -> Self {
        let mut avatar = Self::new(url, AvatarSize::Lg);
        avatar.size = size;
        avatar.dot_size = if size >= 40. { 9. } else { 8. };
        avatar
    }
    pub fn dot(mut self, dot: Option<StatusDot>) -> Self {
        self.dot = dot;
        self
    }
    /// The decoration frame ([`super::decorations::ProfileAvatarFrame`]).
    pub fn frame(mut self, frame: impl IntoElement) -> Self {
        self.frame = Some(frame.into_any_element());
        self
    }
}

impl RenderOnce for UserStatusAvatar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let size = self.size;
        let outer = self.dot_size + 6.;
        let offset = size * 0.8536 - outer / 2.;
        let muted = p.get("muted-foreground");
        div()
            .relative()
            .flex_none()
            .size(px(size))
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .overflow_hidden()
                    .border_1()
                    .border_color(p.get("border"))
                    .bg(p.get("muted"))
                    .child(
                        RemoteImage::new(self.url)
                            .size_hint(size)
                            .rounded(size / 2.)
                            .fallback(icon("user", 16., muted)),
                    ),
            )
            .children(self.frame)
            .when_some(self.dot, |el, dot| {
                el.child(
                    user_status_dot(dot, outer, DotVariant::Avatar, &p)
                        .absolute()
                        .left(px(offset))
                        .top(px(offset)),
                )
            })
    }
}

// ------------------------------------------------------------ List item

/// `UserListItemText`: the `text-sm leading-5 font-medium` name (with
/// optional prefix and suffix, `gap-1`) over a `text-xs leading-4
/// text-content-secondary` subline, both truncated.
pub fn user_list_item_text(
    name: impl IntoElement,
    name_color: Option<Hsla>,
    prefix: Option<AnyElement>,
    suffix: Option<AnyElement>,
    subline: Option<AnyElement>,
    cx: &App,
) -> Div {
    let p = theme(cx).palette();
    let name_row = div()
        .text_size(px(text::SM))
        .line_height(px(20.))
        .font_weight(FontWeight::MEDIUM)
        .when_some(name_color, |el, c| el.text_color(c));
    let name_row = if prefix.is_some() || suffix.is_some() {
        name_row
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(4.))
            .children(prefix)
            .child(div().min_w_0().truncate().child(name))
            .children(suffix)
    } else {
        name_row.truncate().child(name)
    };
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .child(name_row)
        .when_some(subline, |el, sub| {
            el.child(
                div()
                    .truncate()
                    .text_size(px(text::XS))
                    .line_height(px(16.))
                    .text_color(p.get("content-secondary"))
                    .child(sub),
            )
        })
}

type OpenHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// `UserListItem`: a ghost button (`h-auto gap-2.5 px-2`, `py-1` small or
/// `py-1.5`) holding a [`UserStatusAvatar`] and [`user_list_item_text`],
/// inside a [`super::UserHoverCard`] when given a user id.
#[derive(IntoElement)]
pub struct UserListItem {
    id: ElementId,
    image_url: SharedString,
    dot: Option<StatusDot>,
    display_name: SharedString,
    name_color: Option<Hsla>,
    prefix: Option<AnyElement>,
    suffix: Option<AnyElement>,
    subline: Option<AnyElement>,
    size: AvatarSize,
    user_id: Option<SharedString>,
    hover_side: vrcx_0_native_kit::overlay::Side,
    hover_disabled: bool,
    disabled: bool,
    on_open: Option<OpenHandler>,
}

impl UserListItem {
    pub fn new(id: impl Into<ElementId>, display_name: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            image_url: SharedString::default(),
            dot: None,
            display_name: display_name.into(),
            name_color: None,
            prefix: None,
            suffix: None,
            subline: None,
            size: AvatarSize::Lg,
            user_id: None,
            hover_side: vrcx_0_native_kit::overlay::Side::Left,
            hover_disabled: false,
            disabled: false,
            on_open: None,
        }
    }
    pub fn image(mut self, url: impl Into<SharedString>) -> Self {
        self.image_url = url.into();
        self
    }
    pub fn dot(mut self, dot: Option<StatusDot>) -> Self {
        self.dot = dot;
        self
    }
    pub fn name_color(mut self, color: Hsla) -> Self {
        self.name_color = Some(color);
        self
    }
    pub fn prefix(mut self, el: impl IntoElement) -> Self {
        self.prefix = Some(el.into_any_element());
        self
    }
    pub fn suffix(mut self, el: impl IntoElement) -> Self {
        self.suffix = Some(el.into_any_element());
        self
    }
    pub fn subline(mut self, el: impl IntoElement) -> Self {
        self.subline = Some(el.into_any_element());
        self
    }
    pub fn size(mut self, size: AvatarSize) -> Self {
        self.size = size;
        self
    }
    /// The user the hover card shows; without it there is no hover card.
    pub fn user_id(mut self, id: impl Into<SharedString>) -> Self {
        self.user_id = Some(id.into());
        self
    }
    pub fn hover_side(mut self, side: vrcx_0_native_kit::overlay::Side) -> Self {
        self.hover_side = side;
        self
    }
    pub fn hover_disabled(mut self, disabled: bool) -> Self {
        self.hover_disabled = disabled;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn on_open(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for UserListItem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let hover_bg = p.get("accent");
        let disabled = self.disabled;
        let row = div()
            .id(self.id.clone())
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(10.))
            .px(px(8.))
            .py(px(if self.size == AvatarSize::Sm { 4. } else { 6. }))
            .rounded(radius_lg())
            .border_1()
            .border_color(gpui::transparent_black())
            .text_color(p.get("foreground"))
            .when(disabled, |el| el.opacity(0.5))
            .when(!disabled, |el| {
                el.cursor_pointer().hover(move |s| s.bg(hover_bg))
            })
            .when_some(self.on_open.filter(|_| !disabled), |el, f| {
                el.on_click(move |e, w, cx| f(e, w, cx))
            })
            .child(UserStatusAvatar::new(self.image_url, self.size).dot(self.dot))
            .child(user_list_item_text(
                self.display_name,
                self.name_color,
                self.prefix,
                self.suffix,
                self.subline,
                cx,
            ));
        match self.user_id.filter(|_| !self.hover_disabled && !disabled) {
            Some(user_id) => super::UserHoverCard::new((self.id, "hover"), user_id, row)
                .side(self.hover_side)
                .into_any_element(),
            None => row.into_any_element(),
        }
    }
}

// ------------------------------------------------------------ Affinity

/// `AffinityBadge`: a star (favorite) or heart (friend) chip, or just the
/// icon (`icon_only`, an empty `size-4` box for neither). `group_names`
/// (`useFavoriteFriendGroupNames`) goes in the favorite's tooltip.
pub fn affinity_badge(
    is_friend: bool,
    is_favorite: bool,
    icon_only: bool,
    group_names: Option<&str>,
    cx: &App,
) -> Option<AnyElement> {
    if !is_friend && !is_favorite {
        return icon_only.then(|| div().flex_none().size(px(16.)).into_any_element());
    }
    let p = theme(cx).palette();
    let label = t(
        if is_favorite {
            "common.affinity.favorite"
        } else {
            "common.affinity.friend"
        },
        cx,
    );
    // Tailwind's amber-300/400/500 and rose-300/500.
    let amber_300 = gpui::rgb(0xfcd34d).into();
    let amber_400 = gpui::rgb(0xfbbf24).into();
    let amber_500: Hsla = gpui::rgb(0xf59e0b).into();
    let rose_300 = gpui::rgb(0xfda4af).into();
    let rose_500: Hsla = gpui::rgb(0xf43f5e).into();
    let _ = p;
    let (name, filled) = if is_favorite {
        ("star", "star-filled")
    } else {
        ("heart", "heart-filled")
    };
    let el = if icon_only {
        let color = if is_favorite { amber_400 } else { rose_300 };
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(16.))
            .child(icon(name, 12., color))
    } else {
        let (fg, bg) = if is_favorite {
            (amber_300, amber_500.opacity(0.1))
        } else {
            (rose_300, rose_500.opacity(0.1))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .h(px(18.))
            .px(px(6.))
            .rounded(px(8.))
            .bg(bg)
            .text_color(fg)
            .text_size(px(11.2))
            .line_height(px(16.))
            .font_weight(FontWeight::MEDIUM)
            .child(icon(filled, 12., fg))
            .child(label.clone())
    };
    let title = group_names
        .filter(|n| is_favorite && !n.is_empty())
        .map(|names| format!("{label}: {names}"));
    Some(match title {
        Some(title) => {
            let id = SharedString::from(format!("affinity-{title}"));
            el.id(id)
                .tooltip(vrcx_0_native_kit::components::title_tip(title))
                .into_any_element()
        }
        None => el.into_any_element(),
    })
}

// ------------------------------------------------------------ Recently online

/// `RECENTLY_ONLINE_MS`.
pub const RECENTLY_ONLINE: Duration = Duration::from_millis(3000);

/// `useRecentlyOnline`: how much longer the user counts as just come
/// online, from the time of their latest live `Online` entry (ms since the
/// epoch). The caller redraws when it runs out.
pub fn recently_online(online_at_ms: Option<f64>, now_ms: f64) -> Option<Duration> {
    let at = online_at_ms?;
    let remaining = at + RECENTLY_ONLINE.as_millis() as f64 - now_ms;
    (remaining > 0.).then(|| Duration::from_millis(remaining as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_urls_resize_vrchat_files() {
        let e = "https://api.vrchat.cloud/api/1";
        assert_eq!(
            image_url(
                "https://api.vrchat.cloud/api/1/file/file_0a1b-2c/3/file",
                64,
                e
            ),
            "https://api.vrchat.cloud/api/1/image/file_0a1b-2c/3/64"
        );
        assert_eq!(image_url("https://x/y.png", 64, e), "https://x/y.png");
        assert_eq!(image_url("", 64, e), "");
    }

    #[test]
    fn recently_online_lasts_three_seconds() {
        assert_eq!(
            recently_online(Some(1000.), 2000.),
            Some(Duration::from_millis(2000))
        );
        assert_eq!(recently_online(Some(1000.), 4000.), None);
        assert_eq!(recently_online(None, 0.), None);
    }
}
