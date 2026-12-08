//! The Search page's parts (`components/SearchResultParts.tsx`): the empty
//! and loading states, the media card (`SearchMediaCard`), the entity card
//! (`SearchEntityCard`), the hot world's hero, friends and user count, and
//! the floating pagination (`components/search/SearchPagination.tsx`).

use gpui::{
    black, div, linear_color_stop, linear_gradient, prelude::*, AnyElement, App, FontWeight, Hsla,
    SharedString, Window,
};
use vrcx_0_native_kit::components::{icon, kbd, Button, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::{hint_tooltip, Select, Tooltip};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, radius_sm, text, theme};
use vrcx_0_native_kit::tile::TileShell;

use super::Tab;

type Click = Box<dyn Fn(&mut Window, &mut App) + 'static>;

// ------------------------------------------------------------ States

/// `SearchEmptyState`: the icon and texts for `tab` (`kind`), a "no
/// results" panel once searched, and the link under it.
pub fn empty_state(
    tab: Tab,
    searched: bool,
    avatar_provider_configured: bool,
    on_clear: impl Fn(&mut Window, &mut App) + 'static,
    on_configure: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let kind = tab.key();
    let needs_provider = tab == Tab::Avatar && !avatar_provider_configured;
    let mut title_key = format!("empty_state.search_{kind}_title");
    let mut description_key = format!("empty_state.search_{kind}_description");
    if searched {
        title_key = "empty_state.search_no_results".into();
        description_key = "empty_state.search_try_another".into();
    } else if needs_provider {
        description_key = "empty_state.search_avatar_provider_description".into();
    }
    let icon_name = if searched {
        "search-x"
    } else {
        match tab {
            Tab::Avatar => "person-standing",
            Tab::Group => "users-round",
            Tab::World | Tab::Hot => "globe",
            Tab::User => "user",
        }
    };
    let empty = Empty::new(t(&title_key, cx))
        .icon(icon_name)
        .description(t(&description_key, cx))
        .variant(EmptyVariant::Panel);
    let empty = if searched {
        empty.child(
            Button::new("search-empty-clear", t("empty_state.clear_search", cx))
                .variant(ButtonVariant::Link)
                .on_click(move |_, window, cx| on_clear(window, cx)),
        )
    } else if needs_provider {
        empty.child(
            Button::new(
                "search-empty-configure",
                t("empty_state.set_up_avatar_search", cx),
            )
            .variant(ButtonVariant::Link)
            .on_click(move |_, window, cx| on_configure(window, cx)),
        )
    } else {
        empty
    };
    empty.into_any_element()
}

/// `SearchLoadingState`: a `LoadingState` panel with `common.loading`.
pub fn loading_state(cx: &App) -> AnyElement {
    vrcx_0_native_kit::page::loading_state(
        "search-loading",
        t("common.loading", cx),
        EmptyVariant::Panel,
        cx,
    )
    .into_any_element()
}

// ------------------------------------------------------------ Hot parts

/// `HotUserCount`: a dot and the count on `bg-black/80`.
pub fn hot_user_count(count: i64, cx: &App) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .rounded(radius_md())
        .bg(black().opacity(0.8))
        .px(px(8.))
        .py(px(4.))
        .text_size(px(text::SM))
        .line_height(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(gpui::white())
        .child(
            div()
                .size(px(8.))
                .rounded_full()
                .bg(theme(cx).palette().get("status-online")),
        )
        .child(group_digits(count))
}

/// `count.toLocaleString(i18n.language)`: digits in groups of three.
fn group_digits(count: i64) -> String {
    let digits = count.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if count < 0 {
        out.insert(0, '-');
    }
    out
}

/// A friend shown on a hot world: their name and avatar image URL.
pub struct HotFriend {
    pub name: String,
    pub image_url: String,
}

/// `HOT_FRIEND_AVATAR_LIMIT`.
const HOT_FRIEND_AVATAR_LIMIT: usize = 3;

/// `HotWorldFriends`: up to three avatars overlapping (`-space-x-1.5`) and a
/// `+N` for the rest.
pub fn hot_world_friends(id: &str, friends: &[HotFriend], cx: &App) -> Option<AnyElement> {
    if friends.is_empty() {
        return None;
    }
    let p = theme(cx).palette();
    let size = 24.;
    let shown = friends.len().min(HOT_FRIEND_AVATAR_LIMIT);
    let ring = |el: gpui::Div, first: bool| {
        el.flex_none()
            .size(px(size))
            .rounded_full()
            .border_2()
            .border_color(p.get("background"))
            .overflow_hidden()
            .when(!first, |el| el.ml(px(-6.)))
    };
    let mut row = div().flex().items_center();
    for (i, friend) in friends.iter().take(shown).enumerate() {
        let image = RemoteImage::new(friend.image_url.clone())
            .size_hint(size)
            .rounded(size / 2.)
            .fallback(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("user", 12., p.get("muted-foreground"))),
            );
        let avatar = ring(div().bg(p.get("muted")), i == 0).child(image);
        row = row.child(hint_tooltip(
            format!("{id}-friend-{i}"),
            avatar,
            friend.name.clone(),
        ));
    }
    if friends.len() > shown {
        let hidden: Vec<&str> = friends[shown..].iter().map(|f| f.name.as_str()).collect();
        let count = ring(div().bg(p.get("muted")), false)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(text::XS))
            .text_color(p.get("muted-foreground"))
            .child(format!("+{}", hidden.len()));
        row = row.child(hint_tooltip(
            format!("{id}-friend-more"),
            count,
            hidden.join(", "),
        ));
    }
    Some(row.into_any_element())
}

/// `HotWorldSubtitle`: the author and the instance count, then the friends
/// who visited in seven days.
pub fn hot_world_subtitle(
    id: &str,
    author: &str,
    instance_count: usize,
    recent_friend_count: i64,
    cx: &App,
) -> AnyElement {
    let rooms = t_with(
        "view.search.hot.rooms",
        &[("count", instance_count.to_string())],
        cx,
    );
    let left = [author.to_string(), rooms.to_string()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} ");
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(8.))
        .child(div().flex_1().min_w_0().truncate().child(left))
        .when(recent_friend_count > 0, |el| {
            let long = vrcx_0_native_kit::i18n::t_count(
                "view.search.hot.friends_visited",
                recent_friend_count,
                &[("count", recent_friend_count.to_string())],
                cx,
            );
            let short = vrcx_0_native_kit::i18n::t_count(
                "view.search.hot.friends_visited_short",
                recent_friend_count,
                &[("count", recent_friend_count.to_string())],
                cx,
            );
            el.child(hint_tooltip(
                format!("{id}-visited"),
                div()
                    .flex_none()
                    .max_w(px(180.))
                    .truncate()
                    .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                    .child(short),
                long,
            ))
        })
        .into_any_element()
}

// ------------------------------------------------------------ Cards

/// `SearchMediaCard`'s props.
pub struct MediaCard {
    pub image_url: String,
    pub title: String,
    pub subtitle: AnyElement,
    pub user_count: i64,
    pub overlay: Option<AnyElement>,
    pub fallback_icon: &'static str,
}

/// A centred muted icon for a missing image (`fallback`).
fn image_fallback(name: &str, size: f32, cx: &App) -> gpui::Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(icon(
            name,
            size,
            theme(cx).palette().get("muted-foreground"),
        ))
}

/// `SearchMediaCard`: a 4:3 image with the user count bottom left and the
/// overlay bottom right, then the name and a subtitle. `width` is the
/// column's width.
pub fn media_card(
    id: String,
    width: f32,
    card: MediaCard,
    on_click: Click,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette();
    let image_h = (width * 0.75).round();
    let image = if card.image_url.is_empty() {
        image_fallback(card.fallback_icon, 32., cx).into_any_element()
    } else {
        RemoteImage::new(card.image_url)
            .size_hint(width.max(image_h))
            .fallback(image_fallback(card.fallback_icon, 32., cx))
            .into_any_element()
    };
    let tile =
        TileShell::new(id.clone(), false, cx)
            .flex()
            .flex_col()
            .on_activate(move |window, cx| on_click(window, cx))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w_full()
                    .h(px(image_h))
                    .overflow_hidden()
                    .bg(p.get("muted"))
                    .child(image)
                    .when(card.user_count > 0, |el| {
                        el.child(
                            div()
                                .absolute()
                                .left(px(8.))
                                .bottom(px(8.))
                                .child(hot_user_count(card.user_count, cx)),
                        )
                    })
                    .children(card.overlay.map(|overlay| {
                        div().absolute().right(px(8.)).bottom(px(8.)).child(overlay)
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(px(2.))
                    .px(px(12.))
                    .py(px(10.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(text::SM))
                            .line_height(px(text::SM_LINE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(SharedString::from(card.title)),
                    )
                    .child(
                        div()
                            .min_h(px(16.))
                            .min_w_0()
                            .text_size(px(text::XS))
                            .line_height(px(16.))
                            .text_color(p.get("muted-foreground"))
                            .child(card.subtitle),
                    ),
            );
    div()
        .w(px(width))
        .h(px(image_h + 20. + 2. + 16. + 2.))
        .flex_none()
        .child(tile)
        .into_any_element()
}

/// `HotWorldHero`'s props.
pub struct Hero {
    pub image_url: String,
    pub title: String,
    pub subtitle: AnyElement,
    pub description: String,
    pub friends: Option<AnyElement>,
    pub user_count: i64,
}

/// `HotWorldHero`: a 21:9 image (at most `max-h-80`) with the name,
/// subtitle and description over a gradient and the friends and user count
/// at the right.
pub fn hero(id: &str, width: f32, hero: Hero, on_click: Click, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let height = (width * 9. / 21.).min(320.).round();
    let image = if hero.image_url.is_empty() {
        image_fallback("globe", 40., cx).into_any_element()
    } else {
        RemoteImage::new(hero.image_url)
            .size_hint(width.max(height))
            .fallback(image_fallback("globe", 40., cx))
            .into_any_element()
    };
    let white = |alpha: f32| -> Hsla { gpui::white().opacity(alpha) };
    let tile = TileShell::new(id.to_string(), false, cx)
        .on_activate(move |window, cx| on_click(window, cx))
        .child(
            div()
                .absolute()
                .inset_0()
                .bg(p.get("muted"))
                .overflow_hidden()
                .child(image),
        )
        .child(
            // `from-black/85 via-black/45 to-transparent`, up from the bottom.
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .flex()
                .items_end()
                .gap(px(16.))
                .p(px(16.))
                .pt(px(64.))
                .text_color(gpui::white())
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .child(div().flex_1().bg(linear_gradient(
                            0.,
                            linear_color_stop(black().opacity(0.45), 0.),
                            linear_color_stop(black().opacity(0.), 1.),
                        )))
                        .child(div().flex_1().bg(linear_gradient(
                            0.,
                            linear_color_stop(black().opacity(0.85), 0.),
                            linear_color_stop(black().opacity(0.45), 1.),
                        ))),
                )
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(4.))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(20.))
                                .line_height(px(28.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(SharedString::from(hero.title)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(text::SM))
                                .line_height(px(text::SM_LINE))
                                .text_color(white(0.75))
                                .child(hero.subtitle),
                        )
                        .when(!hero.description.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_size(px(text::XS))
                                    .line_height(px(16.))
                                    .text_color(white(0.7))
                                    .line_clamp(2)
                                    .child(SharedString::from(hero.description)),
                            )
                        }),
                )
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .items_end()
                        .gap(px(8.))
                        .children(hero.friends)
                        .child(hot_user_count(hero.user_count, cx)),
                ),
        );
    div()
        .w_full()
        .h(px(height))
        .flex_none()
        .child(tile)
        .into_any_element()
}

/// A `TruncatedBadge`: an outline badge `max-w-36` with the text clipped
/// and a tooltip holding all of it.
pub fn truncated_badge(
    id: String,
    label: String,
    tooltip: Option<String>,
    fixed: bool,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette();
    let badge = div()
        .flex()
        .items_center()
        .h(px(20.))
        .min_w_0()
        .when(!fixed, |el| el.max_w(px(144.)))
        .flex_none()
        .rounded(radius_sm())
        .border_1()
        .border_color(p.get("border"))
        .px(px(6.))
        .text_size(px(text::XS))
        .font_weight(FontWeight::MEDIUM)
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(SharedString::from(label.clone())),
        );
    Tooltip::new(id, badge, tooltip.unwrap_or(label)).into_any_element()
}

/// `SearchEntityCard`'s props.
pub struct EntityCard {
    pub image_url: String,
    /// A circle (user) or a `rounded-lg` square (group).
    pub round: bool,
    pub fallback_icon: &'static str,
    pub title: String,
    pub title_meta: Option<AnyElement>,
    pub meta: Vec<AnyElement>,
    pub description: String,
}

/// `SearchEntityCard`: a 56px picture beside the name, the badges and two
/// lines of description.
pub fn entity_card(id: String, card: EntityCard, on_click: Click, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let radius = if card.round { 28. } else { 10. };
    let picture = div()
        .flex_none()
        .size(px(56.))
        .rounded(px(radius))
        .overflow_hidden()
        .bg(p.get("muted"))
        .child(if card.image_url.is_empty() {
            image_fallback(card.fallback_icon, 20., cx).into_any_element()
        } else {
            RemoteImage::new(card.image_url)
                .size_hint(56.)
                .rounded(radius)
                .fallback(image_fallback(card.fallback_icon, 20., cx))
                .into_any_element()
        });
    let tile = TileShell::new(id, false, cx)
        .flex()
        .items_start()
        .gap(px(12.))
        .p(px(12.))
        .on_activate(move |window, cx| on_click(window, cx))
        .child(picture)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(8.))
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(text::SM))
                                .line_height(px(text::SM_LINE))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(SharedString::from(card.title)),
                        )
                        .children(card.title_meta),
                )
                .when(!card.meta.is_empty(), |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .min_w_0()
                            .items_center()
                            .gap(px(4.))
                            .overflow_hidden()
                            .children(card.meta),
                    )
                })
                .when(!card.description.is_empty(), |el| {
                    el.child(
                        div()
                            .min_w_0()
                            .text_size(px(text::XS))
                            .line_height(px(16.))
                            .text_color(p.get("muted-foreground"))
                            .line_clamp(2)
                            .child(SharedString::from(card.description)),
                    )
                }),
        );
    div().size_full().min_w_0().child(tile).into_any_element()
}

/// `GroupCard`'s member badge: a secondary badge with the users icon.
pub fn member_badge(count: i64, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .h(px(20.))
        .rounded(radius_sm())
        .bg(p.get("secondary"))
        .px(px(6.))
        .text_size(px(text::XS))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.get("secondary-foreground"))
        .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
        .child(icon("users", 12., p.get("secondary-foreground")))
        .child(count.to_string())
        .into_any_element()
}

/// `GroupCard`'s code badge: an outline monospace badge.
pub fn code_badge(id: String, code: String, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let badge = div()
        .flex()
        .items_center()
        .h(px(20.))
        .max_w_full()
        .min_w_0()
        .rounded(radius_sm())
        .border_1()
        .border_color(p.get("border"))
        .px(px(6.))
        .text_size(px(text::XS))
        .font_family("Consolas")
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(SharedString::from(code.clone())),
        );
    Tooltip::new(id, badge, code).into_any_element()
}

/// A trust level's label (`user.$trustLevel`).
pub fn trust_label(label: String, color: Hsla) -> AnyElement {
    div()
        .flex_none()
        .text_size(px(text::XS))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .child(SharedString::from(label))
        .into_any_element()
}

// ------------------------------------------------------------ Pagination

/// What the floating pagination shows (`SearchPaginationState`).
pub struct Pager {
    pub page: usize,
    pub prev_disabled: bool,
    pub next_disabled: bool,
    pub page_size: usize,
    pub page_sizes: Vec<usize>,
}

type PagerClick = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

/// One of the pagination's ghost pills: the arrow, the label and the key.
fn pager_button(
    id: &'static str,
    label: SharedString,
    next: bool,
    disabled: bool,
    on_click: PagerClick,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette();
    let fg = p.get("foreground");
    let arrow = icon(if next { "arrow-right" } else { "arrow-left" }, 16., fg);
    let key = kbd(if next { "\u{2192}" } else { "\u{2190}" }, cx);
    let hover = p.get("accent");
    let mut el = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(28.))
        .px(px(10.))
        .rounded_full()
        .text_size(px(12.8))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg);
    if next {
        el = el.child(label).child(key).child(arrow);
    } else {
        el = el.child(arrow).child(label).child(key);
    }
    if disabled {
        el.opacity(0.5).into_any_element()
    } else {
        el.cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(move |_, window, cx| on_click(window, cx))
            .into_any_element()
    }
}

/// `SearchPagination`: a pill at the bottom of the panel with Previous,
/// the page number, the page size select and Next.
pub fn pagination(
    pager: &Pager,
    on_prev: PagerClick,
    on_next: PagerClick,
    on_size: impl Fn(usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette();
    let selected = pager
        .page_sizes
        .iter()
        .position(|n| *n == pager.page_size)
        .unwrap_or(0);
    let sizes = pager.page_sizes.clone();
    let select = Select::new(
        "search-page-size",
        sizes.iter().map(|n| SharedString::from(n.to_string())),
        selected,
        72.,
    )
    .small()
    .on_change(move |i, window, cx| on_size(sizes[i], window, cx));
    let pill = div()
        .flex()
        .items_center()
        .max_w_full()
        .gap(px(4.))
        .rounded_full()
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("popover"))
        .text_color(p.get("popover-foreground"))
        .px(px(6.))
        .py(px(4.))
        .text_size(px(text::SM))
        .shadow_lg()
        .child(pager_button(
            "search-page-prev",
            t("table.pagination.previous", cx),
            false,
            pager.prev_disabled,
            on_prev,
            cx,
        ))
        .child(
            div()
                .flex_none()
                .px(px(8.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("muted-foreground"))
                .whitespace_nowrap()
                .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                .child(t_with(
                    "table.pagination.page_number",
                    &[("page", pager.page.to_string())],
                    cx,
                )),
        )
        .child(select)
        .child(pager_button(
            "search-page-next",
            t("table.pagination.next", cx),
            true,
            pager.next_disabled,
            on_next,
            cx,
        ));
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(12.))
        .flex()
        .justify_center()
        .px(px(8.))
        .child(pill)
        .into_any_element()
}
