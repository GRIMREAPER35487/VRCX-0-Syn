//! Users as every list shows them: `UserStatusDot`, `UserStatusAvatar`,
//! `UserListItem` / `UserListItemText`, `AffinityBadge`, trust colours,
//! image URLs and `useRecentlyOnline`.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{
    canvas, div, point, prelude::*, AnyElement, App, Bounds, ClickEvent, Div, ElementId,
    FontWeight, Hsla, PathBuilder, Pixels, SharedString, Window,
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

/// The fields that can hold a person's picture: `iconUrl`, then the older
/// ones in the order the web's `userImage` read them.
const ICON_KEYS: [&str; 7] = [
    "iconUrl",
    "userIcon",
    "profilePicOverrideThumbnail",
    "profilePicOverride",
    "thumbnailUrl",
    "currentAvatarThumbnailImageUrl",
    "currentAvatarImageUrl",
];

/// A person's picture from a user record, `""` without one.
pub fn person_icon(record: &Value) -> &str {
    ICON_KEYS
        .iter()
        .filter_map(|k| record.get(*k).and_then(Value::as_str))
        .map(str::trim)
        .find(|url| !url.is_empty())
        .unwrap_or("")
}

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
/// the ring included). With the accessible indicators on, join me, ask me
/// and busy have their own shapes.
pub fn user_status_dot(dot: StatusDot, size: f32, variant: DotVariant, p: &Palette) -> Div {
    let background = p.get("background");
    let shape = ACCESSIBLE_STATUS
        .load(Ordering::Relaxed)
        .then(|| dot_shape(dot.color, p))
        .flatten();
    let fill = |el: Div| match shape {
        Some(shape) => el.child(shaped_dot(shape, dot, background)),
        None if dot.hollow => el
            .rounded_full()
            .border_2()
            .border_color(dot.color)
            .bg(background),
        None => el.rounded_full().bg(dot.color),
    };
    match variant {
        DotVariant::Inline => fill(div().flex_none().size(px(size))),
        DotVariant::Avatar => div()
            .flex_none()
            .size(px(size))
            .rounded_full()
            .bg(background)
            .p(px(3.))
            .child(fill(div().size_full())),
    }
}

// ------------------------------------------------------------ Shapes

/// The web's `accessible-status-indicators` class on the document root.
static ACCESSIBLE_STATUS: AtomicBool = AtomicBool::new(false);

/// Follows the `accessibleStatusIndicators` preference; every window is
/// redrawn when it changes.
pub fn set_accessible_status(on: bool, cx: &mut App) {
    if ACCESSIBLE_STATUS.swap(on, Ordering::Relaxed) != on {
        cx.refresh_windows();
    }
}

/// The statuses the web masks (`assets/masks/*.svg`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DotShape {
    JoinMe,
    AskMe,
    Busy,
}

/// The shape of a dot, told by its status colour.
fn dot_shape(color: Hsla, p: &Palette) -> Option<DotShape> {
    [
        ("status-joinme", DotShape::JoinMe),
        ("status-askme", DotShape::AskMe),
        ("status-busy", DotShape::Busy),
    ]
    .into_iter()
    .find(|(token, _)| p.get(token) == color)
    .map(|(_, shape)| shape)
}

/// The dot cut to `shape`; a hollow one keeps its 2px ring.
fn shaped_dot(shape: DotShape, dot: StatusDot, background: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            if let Some(path) = shape_path(shape, bounds) {
                window.paint_path(path, dot.color);
            }
            if dot.hollow {
                let inset = px(2.);
                let inner = Bounds {
                    origin: point(bounds.origin.x + inset, bounds.origin.y + inset),
                    size: gpui::size(
                        bounds.size.width - inset * 2.,
                        bounds.size.height - inset * 2.,
                    ),
                };
                window
                    .paint_quad(gpui::fill(inner, background).corner_radii(inner.size.width / 2.));
            }
        },
    )
    .size_full()
}

/// The circle of a dot less the mask's cut, in the masks' 512px square.
fn shape_path(shape: DotShape, bounds: Bounds<Pixels>) -> Option<gpui::Path> {
    let at = |x: f32, y: f32| {
        point(
            bounds.origin.x + bounds.size.width * (x / 512.),
            bounds.origin.y + bounds.size.height * (y / 512.),
        )
    };
    let mut path = PathBuilder::fill();
    // Each curve: two controls, then the end.
    let mut outline = |start: (f32, f32), curves: &[[f32; 6]]| {
        path.move_to(at(start.0, start.1));
        for c in curves {
            path.cubic_bezier_to(at(c[4], c[5]), at(c[0], c[1]), at(c[2], c[3]));
        }
        path.close();
    };
    const CIRCLE: [[f32; 6]; 4] = [
        [512., 397.4, 397.4, 512., 256., 512.],
        [114.6, 512., 0., 397.4, 0., 256.],
        [0., 114.6, 114.6, 0., 256., 0.],
        [397.4, 0., 512., 114.6, 512., 256.],
    ];
    match shape {
        // A circle with a rounded triangle cut out of it (even-odd fill).
        DotShape::JoinMe => {
            outline((512., 256.), &CIRCLE);
            outline(
                (84., 291.),
                &[
                    [131., 231., 177., 171., 224., 112.],
                    [240., 92., 272., 92., 288., 108.],
                    [334., 169., 380., 231., 426., 292.],
                    [446., 317., 425., 350., 386., 350.],
                    [297., 350., 208., 350., 119., 350.],
                    [80., 350., 64., 316., 84., 291.],
                ],
            );
        }
        // A circle with the lower left bitten out.
        DotShape::AskMe => outline(
            (0., 239.),
            &[
                [6., 105., 119., 0., 256., 0.],
                [397.4, 0., 512., 114.6, 512., 256.],
                [512., 390., 408., 503., 277., 511.],
                [317.5, 409.8, 313.9, 313.6, 257.6, 257.3],
                [200.8, 200.5, 103.3, 197.3, 0., 239.],
            ],
        ),
        // A circle with a bar cut out of it.
        DotShape::Busy => {
            outline((512., 256.), &CIRCLE);
            outline(
                (456., 272.),
                &[
                    [456., 294., 438., 313., 416., 313.],
                    [309., 313., 203., 313., 96., 313.],
                    [74., 313., 56., 294., 56., 272.],
                    [56., 261., 56., 251., 56., 240.],
                    [56., 218., 74., 199., 96., 199.],
                    [203., 199., 309., 199., 416., 199.],
                    [438., 199., 456., 218., 456., 240.],
                ],
            );
        }
    }
    path.build().ok()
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
    let label = t(
        if is_favorite {
            "common.affinity.favorite"
        } else {
            "common.affinity.friend"
        },
        cx,
    );
    // Tailwind's amber-300/400/500 and rose-300/500.
    let (name, filled) = if is_favorite {
        ("star", "star-filled")
    } else {
        ("heart", "heart-filled")
    };
    let el = if icon_only {
        let color: Hsla = gpui::rgb(if is_favorite { 0xfbbf24 } else { 0xfda4af }).into();
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(16.))
            .child(icon(name, 12., color))
    } else {
        let (fg, bg): (Hsla, Hsla) = if is_favorite {
            (gpui::rgb(0xfcd34d).into(), gpui::rgb(0xf59e0b).into())
        } else {
            (gpui::rgb(0xfda4af).into(), gpui::rgb(0xf43f5e).into())
        };
        let bg = bg.opacity(0.1);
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
    fn a_person_icon_is_the_icon_url_before_the_older_fields() {
        use serde_json::json;
        let avatar = json!({ "currentAvatarThumbnailImageUrl": "c", "iconUrl": "i" });
        assert_eq!(person_icon(&avatar), "i");
        let old = json!({ "iconUrl": "", "profilePicOverride": "p", "userIcon": "u" });
        assert_eq!(person_icon(&old), "u");
        assert_eq!(person_icon(&json!({ "currentAvatarImageUrl": "a" })), "a");
        assert_eq!(person_icon(&json!({})), "");
    }

    #[test]
    fn accessible_shapes_build_at_dot_sizes() {
        for size in [8., 15.] {
            let bounds = Bounds {
                origin: point(gpui::px(0.), gpui::px(0.)),
                size: gpui::size(gpui::px(size), gpui::px(size)),
            };
            for shape in [DotShape::JoinMe, DotShape::AskMe, DotShape::Busy] {
                assert!(shape_path(shape, bounds).is_some());
            }
        }
    }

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
