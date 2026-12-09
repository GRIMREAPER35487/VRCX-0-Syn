//! The navigation sidebar: `sidebar.tsx` as `AppSidebar` uses it
//! (`variant="sidebar" collapsible="icon"`), with the app's menu entries
//! (`AppNavMenuEntryItems.tsx`) and footer (`AppNavMenuSections.tsx`).
//! Gallery: `--page sidebar`, the web's `?page=sidebar`.

use crate::smooth_scroll::SmoothScroll;
use std::rc::Rc;

use crate::scale::px;
use gpui::{
    div, prelude::*, transparent_black, AnyElement, App, ClickEvent, ElementId, FontWeight, Hsla,
    SharedString, Window,
};

use crate::components::{dashed_border, icon, tab_stop, text_sm, Activate, Ring};
use crate::theme::{radius_md, theme, Palette};

type ClickHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// `--sidebar-width-icon` (3rem): the collapsed rail.
pub const SIDEBAR_WIDTH_ICON: f32 = 48.;
/// The app's default `navWidth`.
pub const SIDEBAR_WIDTH: f32 = 240.;

/// Idle text and icons: `text-sidebar-foreground/65` with the nav icons'
/// `opacity-65`.
fn idle(p: &Palette) -> Hsla {
    p.alpha("sidebar-foreground", 65.)
}

fn hot(p: &Palette) -> Hsla {
    p.get("sidebar-accent-foreground")
}

/// The 16px nav icon, with `NotifiedNavIcon`'s destructive dot.
fn nav_icon(
    name: &SharedString,
    notified: bool,
    group: &SharedString,
    active: bool,
    p: &Palette,
) -> AnyElement {
    let (rest, on) = (idle(p), hot(p));
    let svg = icon(name, 16., if active { on } else { rest })
        .group_hover(group.clone(), move |s| s.text_color(on));
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(16.))
        .child(svg)
        .when(notified, |el| {
            el.child(
                div()
                    .absolute()
                    .top(px(-2.))
                    .right(px(-2.))
                    .size(px(6.))
                    .rounded_full()
                    .bg(p.get("destructive")),
            )
        })
        .into_any_element()
}

// ---------------------------------------------------------------- Menu button

/// `SidebarMenuButton` (default size, `h-8 p-2 gap-2 rounded-md text-sm`)
/// carrying `navMenuLucideClassName`: an icon and label at 65%, full
/// `sidebar-accent-foreground` on a `sidebar-accent` fill when hovered or
/// active (`font-medium` too when active). Collapsed it is the 32px icon.
/// A folder adds the chevron (`ml-auto`, turned down when open).
#[derive(IntoElement)]
pub struct SidebarMenuButton {
    id: ElementId,
    icon: SharedString,
    label: SharedString,
    active: bool,
    notified: bool,
    collapsed: bool,
    folder: Option<bool>,
    dashed: bool,
    disabled: bool,
    action_slot: bool,
    on_click: Option<ClickHandler>,
}

impl SidebarMenuButton {
    pub fn new(
        id: impl Into<ElementId>,
        icon: impl Into<SharedString>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon: icon.into(),
            label: label.into(),
            active: false,
            notified: false,
            collapsed: false,
            folder: None,
            dashed: false,
            disabled: false,
            action_slot: false,
            on_click: None,
        }
    }
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }
    pub fn notified(mut self, notified: bool) -> Self {
        self.notified = notified;
        self
    }
    /// `pr-8` (`group-has-data-[sidebar=menu-action]/menu-item:pr-8`): the
    /// right 32px belong to an action or shortcut hint laid over the row,
    /// so a long label truncates before it. Ignored while collapsed.
    pub fn action_slot(mut self, slot: bool) -> Self {
        self.action_slot = slot;
        self
    }
    /// `border border-dashed`: the header's New Dashboard button.
    pub fn dashed(mut self, dashed: bool) -> Self {
        self.dashed = dashed;
        self
    }
    /// `disabled:pointer-events-none disabled:opacity-50`.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed = collapsed;
        self
    }
    /// A folder row; `open` turns its chevron down.
    pub fn folder(mut self, open: bool) -> Self {
        self.folder = Some(open);
        self
    }
    pub fn on_click(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for SidebarMenuButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let group: SharedString = format!("sidebar-btn-{:?}", self.id).into();
        let (rest, on, fill) = (idle(&p), hot(&p), p.get("sidebar-accent"));
        let active = self.active;
        let key = self.id.clone();
        let (collapsed, label) = (self.collapsed, self.label.clone());
        let mut el = text_sm(div())
            .id(self.id)
            .group(group.clone())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(32.))
            .p(px(8.))
            .rounded(radius_md())
            .overflow_hidden()
            .whitespace_nowrap()
            .text_color(if active { on } else { rest })
            .when(active, |el| el.bg(fill).font_weight(FontWeight::MEDIUM))
            .when(!self.disabled, |el| {
                el.cursor_pointer()
                    .hover(move |s| s.bg(fill).text_color(on))
            })
            .when(self.action_slot && !self.collapsed, |el| el.pr(px(32.)))
            .when(self.collapsed, |el| el.w(px(32.)))
            .when(!self.collapsed, |el| el.w_full())
            .when(self.dashed, |el| {
                el.border_1().border_color(transparent_black())
            })
            .child(nav_icon(&self.icon, self.notified, &group, active, &p));
        if !self.collapsed {
            el = el.child(div().flex_1().min_w_0().truncate().child(self.label));
            if let Some(open) = self.folder {
                let name = if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                };
                el = el.child(
                    icon(name, 16., if active { on } else { rest })
                        .group_hover(group, move |s| s.text_color(on)),
                );
            }
        }
        if self.dashed {
            // The global `* { border-color: var(--border) }`.
            el = el.child(dashed_border(
                1.,
                p.get("border"),
                crate::scale::css(radius_md()),
                1.,
            ));
        }
        if self.disabled {
            return el.opacity(0.5).into_any_element();
        }
        let activate: Option<Activate> = self.on_click.clone();
        if let Some(f) = self.on_click {
            el = el.on_click(move |_: &ClickEvent, w, cx| f(w, cx));
        }
        let button = tab_stop(
            el,
            &key,
            Ring::Inset(p.get("sidebar-ring")),
            radius_md(),
            activate,
            window,
            cx,
        );
        // `tooltip` shows the label beside a collapsed rail.
        if collapsed {
            crate::overlay::Tooltip::new(SharedString::from(format!("{key:?}-tip")), button, label)
                .side(crate::overlay::Side::Right)
                .into_any_element()
        } else {
            button.into_any_element()
        }
    }
}

// ---------------------------------------------------------------- Sub menu

/// `SidebarMenuSubButton` (`h-7 px-2 gap-2 rounded-md text-sm`, muted to
/// 65%): a folder's child row. Active it takes the `sidebar-accent` fill
/// without the weight change.
#[derive(IntoElement)]
pub struct SidebarMenuSubButton {
    id: ElementId,
    icon: SharedString,
    label: SharedString,
    active: bool,
    notified: bool,
    action_slot: bool,
    on_click: Option<ClickHandler>,
}

impl SidebarMenuSubButton {
    pub fn new(
        id: impl Into<ElementId>,
        icon: impl Into<SharedString>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon: icon.into(),
            label: label.into(),
            active: false,
            notified: false,
            action_slot: false,
            on_click: None,
        }
    }
    /// `pr-8`: room for the row's action or shortcut hint.
    pub fn action_slot(mut self, slot: bool) -> Self {
        self.action_slot = slot;
        self
    }
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }
    pub fn notified(mut self, notified: bool) -> Self {
        self.notified = notified;
        self
    }
    pub fn on_click(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for SidebarMenuSubButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let group: SharedString = format!("sidebar-sub-{:?}", self.id).into();
        let (rest, on, fill) = (idle(&p), hot(&p), p.get("sidebar-accent"));
        let active = self.active;
        let key = self.id.clone();
        let mut el = text_sm(div())
            .id(self.id)
            .group(group.clone())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(28.))
            .px(px(8.))
            .when(self.action_slot, |el| el.pr(px(32.)))
            .w_full()
            .min_w_0()
            .rounded(radius_md())
            .overflow_hidden()
            .whitespace_nowrap()
            .cursor_pointer()
            .text_color(if active { on } else { rest })
            .when(active, |el| el.bg(fill))
            .hover(move |s| s.bg(fill).text_color(on))
            .child(nav_icon(&self.icon, self.notified, &group, active, &p))
            .child(div().flex_1().min_w_0().truncate().child(self.label));
        let activate: Option<Activate> = self.on_click.clone();
        if let Some(f) = self.on_click {
            el = el.on_click(move |_: &ClickEvent, w, cx| f(w, cx));
        }
        tab_stop(
            el,
            &key,
            Ring::Inset(p.get("sidebar-ring")),
            radius_md(),
            activate,
            window,
            cx,
        )
    }
}

/// `SidebarMenuSub`: the open folder's list, indented under its icon
/// (`mx-3.5 translate-x-px`) behind a `border-l border-sidebar-border`
/// (`px-2.5 py-0.5 gap-1`; the buttons' `-translate-x-px` is folded in).
pub fn sidebar_menu_sub(children: impl IntoIterator<Item = AnyElement>, cx: &App) -> gpui::Div {
    let p = theme(cx).palette();
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .ml(px(15.))
        .mr(px(13.))
        .min_w_0()
        .border_l_1()
        .border_color(p.get("sidebar-border"))
        .pl(px(9.))
        .pr(px(11.))
        .py(px(2.))
        .children(children)
}

/// `SidebarMenuItem` for a folder: its button with the open sub-list
/// directly under it (the menu's `gap-1` falls between items, not here).
pub fn sidebar_folder(button: SidebarMenuButton, sub: Option<gpui::Div>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .child(button)
        .children(sub)
        .into_any_element()
}

/// `SidebarMenu`: menu items `gap-1`.
pub fn sidebar_menu(children: impl IntoIterator<Item = AnyElement>) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(px(4.))
        .children(children)
}

// ---------------------------------------------------------------- Sidebar

/// The sidebar column: `vrcx-0-sidebar-surface` with a (transparent)
/// `border-r`, the scrolling content (`pt-2` over a `p-2` group) and the
/// footer (`px-2 py-3`). `width` is the expanded `--sidebar-width`;
/// collapsed it is the 48px icon rail.
#[derive(IntoElement)]
pub struct Sidebar {
    id: ElementId,
    width: f32,
    collapsed: bool,
    header: Vec<AnyElement>,
    content: Vec<AnyElement>,
    footer: Vec<AnyElement>,
    backdrop: Option<AnyElement>,
}

impl Sidebar {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            width: SIDEBAR_WIDTH,
            collapsed: false,
            header: Vec::new(),
            content: Vec::new(),
            footer: Vec::new(),
            backdrop: None,
        }
    }
    /// A layer drawn under the content, over the surface's own fill (the
    /// app's frosted backdrop: `backdrop-filter` on `.vrcx-0-sidebar-surface`).
    /// It is placed `absolute` over the whole column.
    pub fn backdrop(mut self, layer: Option<AnyElement>) -> Self {
        self.backdrop = layer;
        self
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    pub fn collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed = collapsed;
        self
    }
    /// Menu items for the `SidebarHeader` (`px-2 py-2`) over the content.
    pub fn header(mut self, items: impl IntoIterator<Item = AnyElement>) -> Self {
        self.header.extend(items);
        self
    }
    /// Menu items for the content's `SidebarMenu`.
    pub fn content(mut self, items: impl IntoIterator<Item = AnyElement>) -> Self {
        self.content.extend(items);
        self
    }
    /// Menu items for the footer's `SidebarMenu`.
    pub fn footer(mut self, items: impl IntoIterator<Item = AnyElement>) -> Self {
        self.footer.extend(items);
        self
    }
}

impl RenderOnce for Sidebar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette();
        let width = if self.collapsed {
            SIDEBAR_WIDTH_ICON
        } else {
            self.width
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .h_full()
            .w(px(width))
            .relative()
            .bg(p.get("vrcx-0-sidebar-surface"))
            .children(self.backdrop)
            .border_r_1()
            .border_color(gpui::transparent_black())
            .when(!self.header.is_empty(), |el| {
                el.child(div().p(px(8.)).child(sidebar_menu(self.header)))
            })
            .child(
                div()
                    .id(self.id)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .pt(px(8.))
                    .when(self.collapsed, |el| el.overflow_hidden())
                    .when(!self.collapsed, |el| el.smooth_scroll_y(window, cx))
                    .child(div().p(px(8.)).child(sidebar_menu(self.content))),
            )
            .child(
                div()
                    .px(px(8.))
                    .py(px(12.))
                    .child(sidebar_menu(self.footer)),
            )
    }
}
