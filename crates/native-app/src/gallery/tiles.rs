//! The media tile and the virtual tile grid the gallery tabs are made of:
//! `MediaAssetTile.tsx` and `VirtualTileGridRows.tsx` with
//! `useVirtualTileGrid.ts`.
//!
//! `pub(crate)` so the Inventory page reuses them: [`MediaAssetTile`] is a
//! card of a fixed size (the grid hands each item its width and height),
//! [`TileGrid`] lays items out in rows of as many tiles as fit and builds
//! only the visible rows, [`measure_tile_grid`] and [`tile_height`] are the
//! geometry (`measureTileGrid`).
#![allow(dead_code)]

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    canvas, div, img, list, prelude::*, AnyElement, App, ElementId, FontWeight, ImageSource,
    ListAlignment, ListOffset, ListState, ObjectFit, SharedString, Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::images::{image_state_hinted, ImageState};
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuEntry, MenuItem};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{text, theme};
use vrcx_0_native_kit::tile::{tile_lock_overlay, TileShell};

/// `TILE_GRID_HORIZONTAL_INSET`: the grid's `p-1` and the viewport's `pr-1`.
pub const GRID_INSET: f32 = 12.;
/// `TILE_BORDER_HEIGHT`: the card's border, top and bottom.
const TILE_BORDER: f32 = 2.;
/// `CardContent`'s `min-h-20`.
pub const CONTENT_MIN_HEIGHT: f32 = 80.;

// ------------------------------------------------------------ Geometry

/// `measureTileGrid`: how many tiles fit a row and how tall each is, for a
/// grid `width` wide (the inset already taken off).
pub fn measure_tile_grid(
    width: f32,
    min_tile_width: f32,
    gap: f32,
    aspect_ratio: f32,
    extra_height: f32,
) -> (usize, f32) {
    let width = width.max(0.);
    let columns = (((width + gap) / (min_tile_width + gap)).floor() as usize).max(1);
    let tile_width = tile_width(width, columns, gap);
    let height =
        ((tile_width - TILE_BORDER).max(0.) / aspect_ratio + TILE_BORDER + extra_height).ceil();
    (columns, height)
}

/// One tile's width among `columns` with `gap` between them.
pub fn tile_width(width: f32, columns: usize, gap: f32) -> f32 {
    ((width.max(0.) - gap * (columns as f32 - 1.)) / columns as f32).max(0.)
}

/// `tileHeight` for a tile `width` wide (see [`measure_tile_grid`]).
pub fn tile_height(width: f32, aspect_ratio: f32, extra_height: f32) -> f32 {
    ((width - TILE_BORDER).max(0.) / aspect_ratio + TILE_BORDER + extra_height).ceil()
}

/// The rows `item_count` items make with `columns` to a row.
pub fn row_count(item_count: usize, columns: usize) -> usize {
    item_count.div_ceil(columns.max(1))
}

// ------------------------------------------------------------ Grid

/// What the grid lays out: `useVirtualTileGrid`'s inputs.
#[derive(Clone, Copy)]
pub struct GridSpec {
    pub min_tile_width: f32,
    pub gap: f32,
    pub aspect_ratio: f32,
    pub extra_height: f32,
}

/// A virtual grid's state: the list of rows and the width it measured.
#[derive(Clone)]
pub struct TileGrid {
    list: ListState,
    width: Rc<Cell<f32>>,
    /// The rows the list holds, and the geometry they were measured for.
    laid_out: Rc<Cell<(usize, usize, i32)>>,
    reset_key: Rc<std::cell::RefCell<String>>,
}

impl Default for TileGrid {
    fn default() -> Self {
        Self::new()
    }
}

impl TileGrid {
    pub fn new() -> Self {
        Self {
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            width: Rc::new(Cell::new(0.)),
            laid_out: Rc::new(Cell::new((0, 0, 0))),
            reset_key: Rc::default(),
        }
    }

    /// `resetScrollTop`.
    pub fn scroll_to_top(&self) {
        self.list.scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: px(0.),
        });
    }

    /// The grid, filling its parent: rows of tiles in a scroll area with a
    /// scrollbar and eased wheel scrolling. `render_item` draws one item
    /// at the width and height it is given. A change of `reset_key` scrolls
    /// back to the top.
    #[allow(clippy::too_many_arguments)]
    pub fn render<T: 'static>(
        &self,
        id: &'static str,
        items: Rc<Vec<T>>,
        spec: GridSpec,
        reset_key: &str,
        render_item: impl Fn(&T, f32, f32, &mut Window, &mut App) -> AnyElement + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let view = window.current_view();
        let measured = self.width.clone();
        let measure = canvas(
            move |bounds, _, cx| {
                let width = css(bounds.size.width);
                if (measured.get() - width).abs() > 0.5 {
                    measured.set(width);
                    cx.notify(view);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();

        let width = (self.width.get() - GRID_INSET).max(0.);
        let (columns, height) = measure_tile_grid(
            width,
            spec.min_tile_width,
            spec.gap,
            spec.aspect_ratio,
            spec.extra_height,
        );
        let col_width = tile_width(width, columns, spec.gap);
        let rows = row_count(items.len(), columns);
        let geometry = (columns, height as i32, col_width.round() as i32);
        let previous = self.laid_out.get();
        if (previous.1, previous.2) != (geometry.0, geometry.1) || previous.0 > rows + 4096 {
            // The tiles changed size: measure the rows again.
            self.list.reset(rows);
        } else if previous.0 != rows {
            // Rows came or went: keep the ones above where they are.
            self.list.splice(
                previous.0.min(rows)..previous.0,
                rows - previous.0.min(rows),
            );
        }
        self.laid_out.set((rows, geometry.0, geometry.1));
        if *self.reset_key.borrow() != reset_key {
            *self.reset_key.borrow_mut() = reset_key.to_string();
            self.scroll_to_top();
        }

        let gap = spec.gap;
        let render_item = Rc::new(render_item);
        let rows_list = list(self.list.clone(), move |ix, window, cx| {
            let start = ix * columns;
            let end = (start + columns).min(items.len());
            let mut row = div()
                .flex()
                .items_start()
                .w_full()
                .h(px(height))
                .gap(px(gap));
            for item in &items[start..end] {
                row = row.child(
                    div()
                        .flex_none()
                        .w(px(col_width))
                        .h(px(height))
                        .child(render_item(item, col_width, height, window, cx)),
                );
            }
            // `height + gap` between rows, none after the last.
            div()
                .w_full()
                .when(ix + 1 < rows, |el| el.pb(px(gap)))
                .child(row)
                .into_any_element()
        })
        .size_full();

        let thumb = theme(cx).palette().get("border");
        let bar = Scrollbar::new(&self.list)
            .axis(ScrollbarAxis::Vertical)
            .id(SharedString::from(format!("{id}-bar")))
            .mode(ScrollbarMode::Always)
            .viewport_from_layout()
            .styles(move |s| {
                let t = move |t: gpui_component::scroll::ScrollbarThumbStyle| {
                    t.bg(thumb).width(px(7.)).inset(px(1.)).radius(px(3.5))
                };
                s.track(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                    .track_hover(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                    .track_active(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                    .thumb(t)
                    .thumb_hover(t)
                    .thumb_active(t)
            });
        div()
            .id(id)
            .relative()
            .size_full()
            .overflow_hidden()
            .child(measure)
            // `pr-1` on the viewport, `p-1` on the rows.
            .child(
                div()
                    .size_full()
                    .pr(px(4.))
                    .child(div().size_full().p(px(4.)).child(rows_list)),
            )
            .child(div().absolute().inset_0().child(bar))
            .child(smooth_wheel(
                SharedString::from(format!("{id}-smooth")),
                ScrollTarget::List(self.list.clone()),
                window,
                cx,
            ))
            .into_any_element()
    }
}

// ------------------------------------------------------------ Tile

/// `MediaAssetBadge`.
#[derive(Clone)]
pub struct MediaBadge {
    pub label: SharedString,
    /// An icon in place of the label (the label is then its accessible name).
    pub icon: Option<&'static str>,
    /// The icon's colour, `text-amber-400` for the favourite star.
    pub icon_color: Option<gpui::Hsla>,
}

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

/// `MediaAssetAction`: a row of the tile's menu or its primary button.
#[derive(Clone)]
pub struct MediaAction {
    pub key: SharedString,
    pub label: SharedString,
    pub icon: Option<&'static str>,
    pub destructive: bool,
    pub disabled: bool,
    pub on_select: Option<Handler>,
}

impl MediaAction {
    pub fn new(key: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            icon: None,
            destructive: false,
            disabled: false,
            on_select: None,
        }
    }
    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn on_select(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

/// `imageFit`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    #[default]
    Cover,
    Contain,
}

/// Draws the media itself (`renderMedia`), at the media box's size.
pub type MediaRenderer = Box<dyn FnOnce(f32, f32, &mut Window, &mut App) -> AnyElement>;

type ToggleHandler = Rc<dyn Fn(bool, bool, &mut Window, &mut App)>;

/// `MediaAssetTile`: a card with a picture, an optional title, subtitle,
/// meta lines and primary button under it, a `...` menu at the top right
/// and, when selectable, a checkbox at the top left (shown on hover or
/// while anything is selected). Its width and height come from the grid.
#[derive(IntoElement)]
pub struct MediaAssetTile {
    id: ElementId,
    width: f32,
    height: f32,
    title: SharedString,
    subtitle: SharedString,
    meta: Vec<(SharedString, SharedString)>,
    badges: Vec<MediaBadge>,
    image_url: SharedString,
    fit: Fit,
    is_current: bool,
    locked: bool,
    current_label: SharedString,
    menu_label: SharedString,
    placeholder: &'static str,
    render_media: Option<MediaRenderer>,
    on_preview: Option<Handler>,
    on_media_click: Option<Handler>,
    media_hover_label: SharedString,
    primary_action: Option<MediaAction>,
    menu_actions: Vec<MediaAction>,
    hide_content: bool,
    selectable: bool,
    selected: bool,
    selection_active: bool,
    on_toggle_select: Option<ToggleHandler>,
}

impl MediaAssetTile {
    pub fn new(id: impl Into<ElementId>, width: f32, height: f32) -> Self {
        Self {
            id: id.into(),
            width,
            height,
            title: SharedString::default(),
            subtitle: SharedString::default(),
            meta: Vec::new(),
            badges: Vec::new(),
            image_url: SharedString::default(),
            fit: Fit::Cover,
            is_current: false,
            locked: false,
            current_label: SharedString::default(),
            menu_label: SharedString::default(),
            placeholder: "image",
            render_media: None,
            on_preview: None,
            on_media_click: None,
            media_hover_label: SharedString::default(),
            primary_action: None,
            menu_actions: Vec::new(),
            hide_content: false,
            selectable: false,
            selected: false,
            selection_active: false,
            on_toggle_select: None,
        }
    }
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = title.into();
        self
    }
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = subtitle.into();
        self
    }
    /// A meta line: its text and its `title` (tooltip).
    pub fn meta(mut self, label: impl Into<SharedString>, title: impl Into<SharedString>) -> Self {
        self.meta.push((label.into(), title.into()));
        self
    }
    pub fn badges(mut self, badges: impl IntoIterator<Item = MediaBadge>) -> Self {
        self.badges.extend(badges);
        self
    }
    pub fn image_url(mut self, url: impl Into<SharedString>) -> Self {
        self.image_url = url.into();
        self
    }
    pub fn fit(mut self, fit: Fit) -> Self {
        self.fit = fit;
        self
    }
    pub fn current(mut self, current: bool, label: impl Into<SharedString>) -> Self {
        self.is_current = current;
        self.current_label = label.into();
        self
    }
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }
    pub fn menu_label(mut self, label: impl Into<SharedString>) -> Self {
        self.menu_label = label.into();
        self
    }
    /// `placeholderIcon`: shown without an image or when it fails.
    pub fn placeholder(mut self, icon: &'static str) -> Self {
        self.placeholder = icon;
        self
    }
    pub fn render_media(mut self, render: MediaRenderer) -> Self {
        self.render_media = Some(render);
        self
    }
    pub fn on_preview(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_preview = Some(Rc::new(f));
        self
    }
    pub fn on_media_click(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_media_click = Some(Rc::new(f));
        self
    }
    pub fn media_hover_label(mut self, label: impl Into<SharedString>) -> Self {
        self.media_hover_label = label.into();
        self
    }
    pub fn primary_action(mut self, action: Option<MediaAction>) -> Self {
        self.primary_action = action;
        self
    }
    pub fn menu_actions(mut self, actions: impl IntoIterator<Item = Option<MediaAction>>) -> Self {
        self.menu_actions.extend(actions.into_iter().flatten());
        self
    }
    pub fn hide_content(mut self) -> Self {
        self.hide_content = true;
        self
    }
    /// `selectable` with its state; `on_toggle(checked, shift)`.
    pub fn selectable(
        mut self,
        selected: bool,
        selection_active: bool,
        on_toggle: impl Fn(bool, bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.selectable = true;
        self.selected = selected;
        self.selection_active = selection_active;
        self.on_toggle_select = Some(Rc::new(on_toggle));
        self
    }
}

/// The picture: the image fitted into the media box, the placeholder icon
/// while there is none or it fails; a locked one is greyed (`grayscale-
/// [0.6]`) by laying a grey copy at 60% over the colour one.
#[allow(clippy::too_many_arguments)]
fn picture(
    url: &SharedString,
    fit: Fit,
    locked: bool,
    width: f32,
    height: f32,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    let placeholder = move || {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(icon(placeholder, 32., muted))
            .into_any_element()
    };
    if url.is_empty() {
        return placeholder();
    }
    match image_state_hinted(url, Some(width.max(height)), window, cx) {
        ImageState::Ready(image, opacity) => {
            let object = || match fit {
                Fit::Cover => ObjectFit::Cover,
                Fit::Contain => ObjectFit::Contain,
            };
            let colour = img(ImageSource::Render(image.clone()))
                .size_full()
                .object_fit(object());
            let grey = locked.then(|| {
                div().absolute().inset_0().opacity(0.6).child(
                    img(ImageSource::Render(image.clone()))
                        .size_full()
                        .object_fit(object())
                        .grayscale(true),
                )
            });
            div()
                .relative()
                .size_full()
                .opacity(opacity)
                .child(colour)
                .children(grey)
                .into_any_element()
        }
        ImageState::Loading => div().size_full().into_any_element(),
        ImageState::Failed => placeholder(),
    }
}

impl RenderOnce for MediaAssetTile {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tile = self;
        let p = theme(cx).palette().clone();
        let group: SharedString = format!("media-tile-{}", tile.id_text()).into();
        let media_height = if tile.hide_content {
            (tile.height - TILE_BORDER).max(0.)
        } else {
            ((tile.width - TILE_BORDER) / 1.).min(tile.height)
        };
        let media_height = if tile.hide_content {
            media_height
        } else {
            // The media box keeps the aspect the grid measured: whatever the
            // content below does not take.
            (tile.height - TILE_BORDER - CONTENT_MIN_HEIGHT).max(0.)
        };
        let is_selection_active = tile.selectable && tile.selection_active;
        let media_click: Option<Handler> = tile.on_media_click.clone().or(tile.on_preview.clone());
        let clickable =
            is_selection_active || tile.render_media.is_some() || !tile.image_url.is_empty();

        // The media button.
        let inner = match tile.render_media {
            Some(render) => render(tile.width - TILE_BORDER, media_height, window, cx),
            None => picture(
                &tile.image_url,
                tile.fit,
                tile.locked,
                tile.width,
                media_height,
                tile.placeholder,
                window,
                cx,
            ),
        };
        let selected = tile.selected;
        let on_toggle = tile.on_toggle_select.clone();
        let mut media = div()
            .id((tile.id.clone(), "media"))
            .relative()
            .w_full()
            .h(px(media_height))
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .bg(p.alpha("muted", 30.))
            .text_color(p.get("muted-foreground"))
            .child(inner)
            .when(tile.locked, |el| el.child(tile_lock_overlay()));
        if clickable {
            media = media.cursor_pointer().on_click({
                let toggle = on_toggle.clone();
                move |event, window, cx| {
                    if is_selection_active {
                        if let Some(toggle) = &toggle {
                            toggle(!selected, event.modifiers().shift, window, cx);
                        }
                    } else if let Some(click) = &media_click {
                        click(window, cx);
                    }
                }
            });
        }

        // The content under the media.
        let content = (!tile.hide_content).then(|| {
            let mut body = div().flex().flex_col().flex_1().min_w_0();
            if !tile.title.trim().is_empty() {
                body = body.child(
                    div()
                        .truncate()
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .child(tile.title.trim().to_string()),
                );
            }
            if !tile.subtitle.trim().is_empty() {
                body = body.child(
                    div()
                        .truncate()
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .child(tile.subtitle.trim().to_string()),
                );
            }
            for (label, _) in &tile.meta {
                body = body.child(
                    div()
                        .truncate()
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .child(label.clone()),
                );
            }
            let primary = tile
                .primary_action
                .clone()
                .filter(|action| !action.label.is_empty())
                .map(|action| {
                    let handler = action.on_select.clone();
                    Button::new((tile.id.clone(), "primary"), action.label.clone())
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .disabled(action.disabled)
                        .when_some(action.icon, |b, name| b.icon(name))
                        .on_click(move |_, window, cx| {
                            if let Some(handler) = &handler {
                                handler(window, cx);
                            }
                        })
                });
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .p(px(10.))
                .min_h(px(CONTENT_MIN_HEIGHT))
                .child(body)
                .children(primary)
        });

        let shell = TileShell::new(tile.id.clone(), tile.is_current || tile.selected, cx)
            .flex()
            .flex_col()
            .child(media)
            .children(content);

        // The checkbox, shown on hover or while anything is selected.
        let checkbox = tile.selectable.then(|| {
            let toggle = on_toggle.clone();
            let visible = tile.selected || is_selection_active;
            div()
                .absolute()
                .top(px(8.))
                .left(px(8.))
                .opacity(if visible { 1. } else { 0. })
                .group_hover(group.clone(), |s| s.opacity(1.))
                .child(
                    Checkbox::new((tile.id.clone(), "select"), tile.selected).on_change(
                        move |checked, window, cx| {
                            if let Some(toggle) = &toggle {
                                toggle(checked, window.modifiers().shift, window, cx);
                            }
                        },
                    ),
                )
        });

        // The current check and the badges, shifted right of the checkbox
        // when it shows.
        let shifted = tile.selectable && (tile.selected || is_selection_active);
        let left = if shifted { 36. } else { 8. };
        let mut stack = div()
            .absolute()
            .top(px(8.))
            .left(px(left))
            .flex()
            .flex_wrap()
            .gap(px(4.));
        if tile.selectable && !shifted {
            stack = stack.group_hover(group.clone(), |s| s.left(px(36.)));
        }
        if tile.is_current && !tile.current_label.is_empty() {
            stack = stack.child(
                div()
                    .flex()
                    .size(px(20.))
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(p.get("primary"))
                    .child(icon("check", 12., p.get("primary-foreground"))),
            );
        }
        for badge in &tile.badges {
            let chip = div()
                .flex()
                .h(px(20.))
                .items_center()
                .gap(px(4.))
                .px(px(6.))
                .rounded_full()
                .bg(p.alpha("background", 80.))
                .border_1()
                .border_color(p.get("border"))
                .text_size(px(text::XS))
                .font_weight(FontWeight::MEDIUM);
            stack = stack.child(match badge.icon {
                Some(name) => chip.child(icon(
                    name,
                    12.,
                    badge.icon_color.unwrap_or_else(|| p.get("foreground")),
                )),
                None => chip.child(badge.label.clone()),
            });
        }

        // The hover label over the picture.
        let hover_label = (!tile.media_hover_label.is_empty()).then(|| {
            div()
                .absolute()
                .top(px(8.))
                .left(px(if tile.selectable { 36. } else { 8. }))
                .max_w(px((tile.width - 48.).max(0.)))
                .px(px(6.))
                .py(px(2.))
                .rounded(px(4.))
                .bg(p.alpha("background", 85.))
                .text_size(px(text::XS))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("foreground"))
                .opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
                .child(tile.media_hover_label.clone())
        });

        // The `...` menu.
        let menu = (!tile.menu_actions.is_empty()).then(|| {
            let entries: Vec<MenuEntry> = tile
                .menu_actions
                .iter()
                .map(|action| {
                    let handler = action.on_select.clone();
                    let mut item = MenuItem::new(action.label.clone())
                        .disabled(action.disabled)
                        .on_select(move |window, cx| {
                            if let Some(handler) = &handler {
                                handler(window, cx);
                            }
                        });
                    if let Some(name) = action.icon {
                        item = item.icon(name);
                    }
                    if action.destructive {
                        item = item.destructive();
                    }
                    item.into()
                })
                .collect();
            div().absolute().top(px(8.)).right(px(8.)).child(
                DropdownMenu::new(
                    (tile.id.clone(), "menu"),
                    Button::new((tile.id.clone(), "more"), "")
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::IconSm)
                        .title(tile.menu_label.clone())
                        .icon("ellipsis"),
                )
                .align(Align::End)
                // `w-44`.
                .width(176.)
                .entries(entries),
            )
        });

        div()
            .id((tile.id.clone(), "wrap"))
            .group(group)
            .relative()
            .w(px(tile.width))
            .h(px(tile.height))
            .child(shell)
            .children(checkbox)
            .child(stack)
            .children(hover_label)
            .children(menu)
    }
}

impl MediaAssetTile {
    fn id_text(&self) -> String {
        format!("{:?}", self.id)
    }
}

/// `shortAssetId`: ids over 18 characters as the first ten, an ellipsis
/// and the last six.
pub fn short_asset_id(value: &str) -> String {
    let text = value.trim();
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= 18 {
        return text.to_string();
    }
    let head: String = chars[..10].iter().collect();
    let tail: String = chars[chars.len() - 6..].iter().collect();
    format!("{head}...{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_fit_the_minimum_tile_width() {
        // 3 tiles of 200 with 12 gaps need 624; 623 only fits 2.
        assert_eq!(measure_tile_grid(624., 200., 12., 1., 0.).0, 3);
        assert_eq!(measure_tile_grid(623., 200., 12., 1., 0.).0, 2);
        // Always at least one column, even with no width yet.
        assert_eq!(measure_tile_grid(0., 200., 12., 1., 0.).0, 1);
        assert_eq!(measure_tile_grid(-50., 200., 12., 1., 0.).0, 1);
    }

    #[test]
    fn tile_height_follows_the_aspect_ratio_and_border() {
        // Width 200 is 198 inside the border: 4:3 gives 148.5, plus 2.
        assert_eq!(tile_height(200., 4. / 3., 0.), 151.);
        assert_eq!(tile_height(200., 1., 0.), 200.);
        assert_eq!(tile_height(200., 1., 80.), 280.);
        // Never below the border and the extra.
        assert_eq!(tile_height(0., 1., 0.), 2.);
        let (columns, height) = measure_tile_grid(624., 200., 12., 1., 0.);
        assert_eq!(columns, 3);
        // (624 - 24) / 3 = 200 wide.
        assert_eq!(height, 200.);
    }

    #[test]
    fn tiles_share_the_width_less_the_gaps() {
        assert_eq!(tile_width(624., 3, 12.), 200.);
        assert_eq!(tile_width(100., 1, 12.), 100.);
        assert_eq!(tile_width(10., 4, 12.), 0.);
    }

    #[test]
    fn rows_round_up() {
        assert_eq!(row_count(0, 3), 0);
        assert_eq!(row_count(3, 3), 1);
        assert_eq!(row_count(4, 3), 2);
        assert_eq!(row_count(5, 0), 5);
    }

    #[test]
    fn long_ids_are_shortened() {
        assert_eq!(short_asset_id("  file_1  "), "file_1");
        assert_eq!(short_asset_id("123456789012345678"), "123456789012345678");
        assert_eq!(short_asset_id("1234567890123456789"), "1234567890...456789");
        assert_eq!(short_asset_id(""), "");
    }
}
