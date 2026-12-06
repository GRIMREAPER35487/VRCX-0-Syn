//! Floating UI: tooltip, popover, hover card, dropdown and context menus,
//! select, dialog and alert dialog. Behaviour (positioning, dismissal, focus,
//! Escape) comes from `gpui-base`, the Base UI of GPUI, like the web app's
//! components come from Base UI; the look follows `src/ui/shadcn`.
//!
//! Not drawn: backdrop blur (`backdrop-blur-*`) and the open/close
//! animations.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    anchored, canvas, deferred, div, point, prelude::*, px, Anchor, AnyElement, App, BoxShadow,
    ElementId, FocusHandle, FontWeight, Hsla, KeyDownEvent, MouseButton, PathBuilder, Pixels,
    Point, SharedString, Window,
};
use gpui_base::{Popover as BasePopover, Popup};

pub use gpui_base::DialogHandle;

use crate::components::{icon, text_sm, text_xs, tracked, Expandable, TRACKING_WIDEST_XS};
use crate::theme::{radius_lg, radius_md, radius_xl, text, theme, Palette};

type Action = Rc<dyn Fn(&mut Window, &mut App)>;
type BuildFn = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;
type ChangeFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;

fn black(a: f32) -> Hsla {
    Hsla {
        h: 0.,
        s: 0.,
        l: 0.,
        a,
    }
}

/// `ring-1 ring-foreground/10` (a ring takes no layout space, so it is a
/// spread shadow here, not a border) plus `shadow-md`.
pub(crate) fn ring_shadow_md(p: &Palette, shadow: bool) -> Vec<BoxShadow> {
    let mut shadows = Vec::new();
    if shadow {
        shadows.push(BoxShadow {
            color: black(0.1),
            offset: point(px(0.), px(4.)),
            blur_radius: px(6.),
            spread_radius: px(-1.),
            inset: false,
        });
        shadows.push(BoxShadow {
            color: black(0.1),
            offset: point(px(0.), px(2.)),
            blur_radius: px(4.),
            spread_radius: px(-2.),
            inset: false,
        });
    }
    shadows.push(BoxShadow {
        color: p.alpha("foreground", 10.),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(1.),
        inset: false,
    });
    shadows
}

// ---------------------------------------------------------------- Tooltip

/// `tooltip.tsx`: `bg-foreground text-background rounded-md px-3 py-1.5
/// text-xs`, above the trigger (`side=top`, 4px) with a 10px arrow. Shown
/// while the trigger is hovered (the app's provider has no delay).
#[derive(IntoElement)]
pub struct Tooltip {
    id: ElementId,
    trigger: AnyElement,
    text: SharedString,
    open: Option<bool>,
}

impl Tooltip {
    pub fn new(
        id: impl Into<ElementId>,
        trigger: impl IntoElement,
        text: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            trigger: trigger.into_any_element(),
            text: text.into(),
            open: None,
        }
    }
    /// Hold it open (or closed), whatever the pointer does.
    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }
}

impl RenderOnce for Tooltip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let hovered = window.use_keyed_state((self.id.clone(), "hover"), cx, |_, _| false);
        let open = self.open.unwrap_or(*hovered.read(cx));
        let p = theme(cx).palette().clone();
        let bg = p.get("foreground");
        let arrow = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let mut path = PathBuilder::fill();
                path.move_to(bounds.origin);
                path.line_to(point(bounds.right(), bounds.top()));
                path.line_to(point(bounds.center().x, bounds.bottom()));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, bg);
                }
            },
        )
        .absolute()
        .bottom(px(-5.))
        .left_1_2()
        .ml(px(-5.))
        .w(px(10.))
        .h(px(5.));
        let surface = text_xs(
            div()
                .relative()
                .flex()
                .items_center()
                .px(px(12.))
                .py(px(6.))
                .rounded(radius_md())
                .bg(bg)
                .text_color(p.get("background"))
                .whitespace_nowrap(),
        )
        .child(self.text)
        .child(arrow);
        Popup::new(self.id, self.trigger)
            .anchor(Anchor::BottomCenter)
            .offset(px(4.))
            .on_hover(move |is_hovered, _, cx| {
                hovered.update(cx, |h, cx| {
                    *h = *is_hovered;
                    cx.notify();
                });
            })
            .when(open, |popup| popup.content(surface))
    }
}

// ---------------------------------------------------------------- Popover and hover card

/// The shared frame of `popover.tsx` / `hover-card.tsx`: `bg-popover
/// text-popover-foreground rounded-lg p-2.5 text-sm shadow-md ring-1`.
fn card_surface(width: f32, gap: f32, cx: &App) -> gpui::Div {
    surface(Some(width), 10., gap, cx)
}

/// The popover card: `rounded-lg bg-popover shadow-md ring-1`, `width`
/// (`None`: `w-auto`) and `padding`.
fn surface(width: Option<f32>, padding: f32, gap: f32, cx: &App) -> gpui::Div {
    let p = theme(cx).palette();
    text_sm(
        div()
            .flex()
            .flex_col()
            .gap(px(gap))
            .when_some(width, |el, w| el.w(px(w)))
            .p(px(padding))
            .rounded(radius_lg())
            .bg(p.get("popover"))
            .text_color(p.get("popover-foreground"))
            .shadow(ring_shadow_md(p, true)),
    )
}

/// `PopoverHeader` with `PopoverTitle` and `PopoverDescription`.
pub fn popover_header(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    cx: &App,
) -> gpui::Div {
    let p = theme(cx).palette();
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().font_weight(FontWeight::MEDIUM).child(title.into()))
        .child(
            div()
                .text_color(p.get("muted-foreground"))
                .child(description.into()),
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

type ContentFn = Box<dyn FnOnce(Action, &mut Window, &mut App) -> AnyElement>;
type TriggerFn = Box<dyn FnOnce(bool) -> AnyElement>;

fn trigger_fn<T: Expandable>(trigger: T) -> TriggerFn {
    Box::new(move |open| trigger.expanded(open).into_any_element())
}

/// `popover.tsx`: opens below the trigger on click (4px, `w-72`), closes on
/// a press outside or Escape. The content builder gets a `close` action.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    trigger: TriggerFn,
    content: Option<ContentFn>,
    width: Option<f32>,
    padding: f32,
    align: Align,
    default_open: bool,
}

impl Popover {
    pub fn new(id: impl Into<ElementId>, trigger: impl Expandable) -> Self {
        Self {
            id: id.into(),
            trigger: trigger_fn(trigger),
            content: None,
            width: Some(288.),
            padding: 10.,
            align: Align::Center,
            default_open: false,
        }
    }
    pub fn content<E: IntoElement>(
        mut self,
        build: impl FnOnce(Action, &mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.content = Some(Box::new(move |close, w, cx| {
            build(close, w, cx).into_any_element()
        }));
        self
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// `w-auto`: as wide as the content.
    pub fn fit(mut self) -> Self {
        self.width = None;
        self
    }
    /// `p-0`.
    pub fn flush(mut self) -> Self {
        self.padding = 0.;
        self
    }
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let trigger = self.trigger;
        let content = self.content;
        let width = self.width;
        let padding = self.padding;
        // Base UI's `initialFocus`: the first control inside takes focus
        // when the popover opens. Shown last frame or not tells an opening
        // apart from an open popover drawn again. Focus starts from a
        // guard at the top of the popup (Base UI has focus guards too):
        // the popup's own handle is not in the Tab order.
        let key = |name: &'static str| {
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), name.into())
        };
        let track = window
            .use_keyed_state(key("open-focus"), cx, |_, _| {
                Rc::new((Cell::new(false), Cell::new(false)))
            })
            .read(cx)
            .clone();
        let guard = window
            .use_keyed_state(key("focus-guard"), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        if !track.0.get() {
            track.1.set(false);
        }
        track.0.set(false);
        BasePopover::new(self.id)
            .anchor(match self.align {
                Align::Start => Anchor::TopLeft,
                Align::Center => Anchor::TopCenter,
                Align::End => Anchor::TopRight,
            })
            .offset(px(4.))
            .default_open(self.default_open)
            .trigger_with(move |open, _, _| trigger(open))
            .content(move |_, window, cx| {
                track.0.set(true);
                if !track.1.replace(true) {
                    let guard = guard.clone();
                    // Two frames on: the guard must be in the rendered
                    // frame's Tab order for `focus_next` to start from it.
                    window.on_next_frame(move |window, _| {
                        window.on_next_frame(move |window, cx| {
                            guard.focus(window, cx);
                            window.focus_next(cx);
                        });
                    });
                }
                let state = cx.entity();
                let close: Action = Rc::new(move |window, cx| {
                    state.update(cx, |s, cx| s.dismiss(window, cx));
                });
                let body = content.map(|build| build(close, window, cx));
                surface(width, padding, 10., cx)
                    .child(div().absolute().size_0().track_focus(&guard))
                    .children(body)
            })
    }
}

/// `hover-card.tsx`: `w-64`, below the trigger (4px, nudged 4px along). Opens
/// after hovering 600ms, closes 300ms after leaving (Base UI's defaults).
#[derive(IntoElement)]
pub struct HoverCard {
    id: ElementId,
    trigger: AnyElement,
    content: Option<BuildFn>,
    open: bool,
}

impl HoverCard {
    pub fn new(id: impl Into<ElementId>, trigger: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            trigger: trigger.into_any_element(),
            content: None,
            open: false,
        }
    }
    pub fn content<E: IntoElement>(
        mut self,
        build: impl Fn(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.content = Some(Box::new(move |w, cx| build(w, cx).into_any_element()));
        self
    }
    /// Hold it open, for screenshots.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
}

impl RenderOnce for HoverCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let content = self.content;
        let frame = move |window: &mut Window, cx: &mut App| {
            div()
                .pl(px(4.))
                .child(card_surface(256., 0., cx).children(content.as_ref().map(|c| c(window, cx))))
        };
        if self.open {
            let surface = frame(window, cx);
            return Popup::new(self.id, self.trigger)
                .anchor(Anchor::TopLeft)
                .offset(px(4.))
                .content(surface)
                .into_any_element();
        }
        gpui_base::HoverCard::new(self.id)
            .anchor(Anchor::TopLeft)
            .open_delay(std::time::Duration::from_millis(600))
            .close_delay(std::time::Duration::from_millis(300))
            .trigger(self.trigger)
            .content(move |_, window, cx| frame(window, cx).id("hover-card"))
            .into_any_element()
    }
}

// ---------------------------------------------------------------- Menus

/// One row of a dropdown or context menu.
pub enum MenuEntry {
    /// `DropdownMenuLabel`.
    Label(SharedString),
    Item(MenuItem),
    /// `DropdownMenuSeparator`.
    Separator,
}

/// `DropdownMenuItem` / `DropdownMenuCheckboxItem`.
pub struct MenuItem {
    label: SharedString,
    shortcut: Option<SharedString>,
    checked: Option<bool>,
    destructive: bool,
    disabled: bool,
    inset: bool,
    keep_open: bool,
    on_select: Option<Action>,
}

impl MenuItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            shortcut: None,
            checked: None,
            destructive: false,
            disabled: false,
            inset: false,
            keep_open: false,
            on_select: None,
        }
    }
    pub fn shortcut(mut self, keys: impl Into<SharedString>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }
    /// A checkbox item: room for the check on the right, drawn when `checked`.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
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
    /// `inset`: lined up with the text of checkbox rows (`pl-7`).
    pub fn inset(mut self) -> Self {
        self.inset = true;
        self
    }
    /// Choosing it leaves the menu open (`closeOnClick={false}`).
    pub fn keep_open(mut self) -> Self {
        self.keep_open = true;
        self
    }
}

impl From<MenuItem> for MenuEntry {
    fn from(item: MenuItem) -> Self {
        MenuEntry::Item(item)
    }
}

#[derive(Default)]
struct MenuState {
    highlighted: Option<usize>,
}

fn selectable(entries: &[MenuEntry], index: usize) -> bool {
    matches!(entries.get(index), Some(MenuEntry::Item(item)) if !item.disabled)
}

fn step(entries: &[MenuEntry], from: Option<usize>, down: bool) -> Option<usize> {
    let n = entries.len();
    if n == 0 {
        return None;
    }
    let mut i = match (from, down) {
        (None, true) => n - 1,
        (None, false) => 0,
        (Some(i), _) => i,
    };
    for _ in 0..n {
        i = if down { (i + 1) % n } else { (i + n - 1) % n };
        if selectable(entries, i) {
            return Some(i);
        }
    }
    from
}

/// The list inside every VRCX-0 menu (`dropdown-menu.tsx`, `context-menu.tsx`,
/// `select.tsx`): always on the dark palette, `bg-popover/70` (drawn opaque:
/// there is no backdrop blur), `rounded-lg p-1 shadow-md ring-1`, rows `px-1.5
/// py-1 text-sm rounded-md`, highlighted `bg-foreground/10`. Arrow keys move,
/// Enter/Space choose, Escape closes.
/// Sizing of a menu list: its padding, width, and the row highlighted when
/// it opens.
struct MenuLayout {
    padding: f32,
    width: Pixels,
    initial: Option<usize>,
    /// The title bar's menubar rows (`AppMenuBar`): `min-h-7 text-xs` items,
    /// `text-[11px] uppercase px-2 py-1.5` group labels, monospace shortcuts,
    /// and `alignOffset={-4}`.
    compact: bool,
}

fn menu_surface(
    id: ElementId,
    layout: MenuLayout,
    entries: Rc<Vec<MenuEntry>>,
    focus: FocusHandle,
    close: Action,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Stateful<gpui::Div> {
    let MenuLayout {
        padding,
        width,
        initial,
        compact,
    } = layout;
    let state = window.use_keyed_state((id.clone(), "menu"), cx, move |_, _| MenuState {
        highlighted: initial,
    });
    let highlighted = state.read(cx).highlighted;
    let p = theme(cx).dark_palette().clone();

    let rows: Vec<AnyElement> = entries
        .iter()
        .enumerate()
        .map(|(i, entry)| match entry {
            MenuEntry::Label(label) if compact => div()
                .px(px(8.))
                .py(px(6.))
                .text_size(px(11.))
                .line_height(px(16.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("muted-foreground"))
                .child(SharedString::from(label.to_uppercase()))
                .into_any_element(),
            MenuEntry::Label(label) => text_xs(div().px(px(6.)).py(px(4.)))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("muted-foreground"))
                .child(label.clone())
                .into_any_element(),
            MenuEntry::Separator => div()
                .mx(px(-4.))
                .my(px(4.))
                .h(px(1.))
                .bg(p.alpha("foreground", 5.))
                .into_any_element(),
            MenuEntry::Item(item) => {
                let fg = if item.destructive {
                    p.get("destructive")
                } else {
                    p.get("popover-foreground")
                };
                let hover_state = state.clone();
                let entries = entries.clone();
                let close = close.clone();
                let row = div();
                let row = if compact {
                    text_xs(row).min_h(px(28.))
                } else {
                    text_sm(row)
                };
                (row.id(("item", i))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(if item.inset { 28. } else { 6. }))
                    .pr(px(if item.checked.is_some() { 32. } else { 6. }))
                    .py(px(4.))
                    .rounded(radius_md())
                    .text_color(fg)
                    .when(highlighted == Some(i) && !item.disabled, |el| {
                        el.bg(p.alpha("foreground", 10.))
                    })
                    .when(item.disabled, |el| el.opacity(0.5)))
                .child(div().flex_1().child(item.label.clone()))
                .when_some(item.shortcut.clone(), |el, keys| {
                    el.child(if compact {
                        text_xs(div())
                            .ml_auto()
                            .font_family(crate::extras::MONO)
                            .text_color(p.get("muted-foreground"))
                            .child(keys)
                    } else {
                        text_xs(tracked(&keys, TRACKING_WIDEST_XS))
                            .ml_auto()
                            .text_color(p.get("muted-foreground"))
                    })
                })
                .when(item.checked == Some(true), |el| {
                    el.child(
                        div()
                            .absolute()
                            .right(px(8.))
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .child(icon("check", 16., fg)),
                    )
                })
                .when(!item.disabled, |el| {
                    el.on_hover(move |hovered, _, cx| {
                        if *hovered {
                            hover_state.update(cx, |s, cx| {
                                s.highlighted = Some(i);
                                cx.notify();
                            });
                        }
                    })
                    .on_click(move |_, window, cx| {
                        if let Some(MenuEntry::Item(item)) = entries.get(i) {
                            if let Some(on_select) = &item.on_select {
                                on_select(window, cx);
                            }
                            if item.keep_open {
                                return;
                            }
                        }
                        close(window, cx);
                    })
                })
                .into_any_element()
            }
        })
        .collect();

    let key_state = state.clone();
    let leave_state = state;
    div()
        .id(id)
        .track_focus(&focus)
        .flex()
        .flex_col()
        .w(width)
        .min_w(px(128.))
        .when(compact, |el| el.relative().left(px(-4.)))
        .p(px(padding))
        .rounded(radius_lg())
        .bg(p.get("popover"))
        .text_color(p.get("popover-foreground"))
        .shadow(ring_shadow_md(&p, true))
        .on_hover(move |hovered, _, cx| {
            if !*hovered {
                leave_state.update(cx, |s, cx| {
                    s.highlighted = None;
                    cx.notify();
                });
            }
        })
        .on_key_down({
            let entries = entries.clone();
            move |event: &KeyDownEvent, window, cx| {
                let current = key_state.read(cx).highlighted;
                match event.keystroke.key.as_str() {
                    "down" | "up" => {
                        let next = step(&entries, current, event.keystroke.key == "down");
                        key_state.update(cx, |s, cx| {
                            s.highlighted = next;
                            cx.notify();
                        });
                    }
                    "enter" | "space" => {
                        if let Some(i) = current.filter(|&i| selectable(&entries, i)) {
                            if let Some(MenuEntry::Item(item)) = entries.get(i) {
                                if let Some(on_select) = &item.on_select {
                                    on_select(window, cx);
                                }
                                if item.keep_open {
                                    return;
                                }
                            }
                            close(window, cx);
                        }
                    }
                    "escape" => close(window, cx),
                    // Kept by the menu (`role="menu"` blocks page keys).
                    "left" | "right" => {}
                    _ => return,
                }
                cx.stop_propagation();
            }
        })
        .children(rows)
}

fn menu_focus(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone()
}

/// `dropdown-menu.tsx`: a menu below the trigger (`align=start`, 4px).
#[derive(IntoElement)]
pub struct DropdownMenu {
    id: ElementId,
    trigger: TriggerFn,
    entries: Vec<MenuEntry>,
    width: f32,
    default_open: bool,
    menubar: bool,
}

impl DropdownMenu {
    pub fn new(id: impl Into<ElementId>, trigger: impl Expandable) -> Self {
        Self {
            id: id.into(),
            trigger: trigger_fn(trigger),
            entries: Vec::new(),
            width: 128.,
            default_open: false,
            menubar: false,
        }
    }
    pub fn entry(mut self, entry: impl Into<MenuEntry>) -> Self {
        self.entries.push(entry.into());
        self
    }
    pub fn label(self, label: impl Into<SharedString>) -> Self {
        self.entry(MenuEntry::Label(label.into()))
    }
    pub fn separator(self) -> Self {
        self.entry(MenuEntry::Separator)
    }
    /// `w-*` on the content; the default is the shadcn minimum, `min-w-32`.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }
    /// `menubar.tsx` as the title bar uses it (`AppMenuBar`): 8px below a
    /// [`MenubarTrigger`] and 4px left of it, compact rows `min-w-48`.
    pub fn menubar(mut self) -> Self {
        self.menubar = true;
        self.width = self.width.max(200.);
        self
    }
}

impl RenderOnce for DropdownMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = menu_focus(&self.id, window, cx);
        let entries = Rc::new(self.entries);
        let trigger = self.trigger;
        let width = px(self.width);
        let id = self.id.clone();
        let compact = self.menubar;
        BasePopover::new(self.id)
            .anchor(Anchor::TopLeft)
            .offset(px(if compact { 8. } else { 4. }))
            .default_open(self.default_open)
            .track_focus(&focus)
            .trigger_with(move |open, _, _| trigger(open))
            .content(move |_, window, cx| {
                let state = cx.entity();
                let close: Action = Rc::new(move |window, cx| {
                    state.update(cx, |s, cx| s.dismiss(window, cx));
                });
                menu_surface(
                    id,
                    MenuLayout {
                        padding: 4.,
                        width,
                        initial: None,
                        compact,
                    },
                    entries,
                    focus,
                    close,
                    window,
                    cx,
                )
            })
    }
}

/// `MenubarTrigger` in the title bar: `h-full` (32px) `px-3` (`px-2` for the later
/// menus, [`MenubarTrigger::narrow`]) `text-xs font-medium`, muted until
/// hovered or open, and `bg-muted` while its menu is open.
#[derive(IntoElement)]
pub struct MenubarTrigger {
    id: ElementId,
    label: SharedString,
    narrow: bool,
    expanded: bool,
}

impl MenubarTrigger {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            narrow: false,
            expanded: false,
        }
    }
    pub fn narrow(mut self) -> Self {
        self.narrow = true;
        self
    }
}

impl Expandable for MenubarTrigger {
    fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
}

impl RenderOnce for MenubarTrigger {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette();
        let fg = p.get("foreground");
        text_xs(div())
            .id(self.id)
            .flex()
            .items_center()
            // `h-full` of the 32px title bar (`h-8`).
            .h(px(32.))
            .px(px(if self.narrow { 8. } else { 12. }))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .text_color(if self.expanded {
                fg
            } else {
                p.get("muted-foreground")
            })
            .when(self.expanded, |el| el.bg(p.get("muted")))
            .hover(move |s| s.text_color(fg))
            // 13px text sits 1px low in GPUI.
            .child(div().relative().top(px(-1.)).child(self.label))
    }
}

/// `Menubar` (`flex gap-0.5`, the title bar's own: no border, `h-full`).
pub fn menubar(menus: impl IntoIterator<Item = AnyElement>) -> gpui::Div {
    div()
        .flex()
        .h_full()
        .items_center()
        .gap(px(2.))
        .children(menus)
}

/// `context-menu.tsx`: the same menu, opened by a right click at the pointer.
#[derive(IntoElement)]
pub struct ContextMenu {
    id: ElementId,
    child: AnyElement,
    entries: Vec<MenuEntry>,
    width: f32,
}

impl ContextMenu {
    pub fn new(id: impl Into<ElementId>, child: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            child: child.into_any_element(),
            entries: Vec::new(),
            width: 144.,
        }
    }
    pub fn entry(mut self, entry: impl Into<MenuEntry>) -> Self {
        self.entries.push(entry.into());
        self
    }
    pub fn label(self, label: impl Into<SharedString>) -> Self {
        self.entry(MenuEntry::Label(label.into()))
    }
    pub fn separator(self) -> Self {
        self.entry(MenuEntry::Separator)
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
}

impl RenderOnce for ContextMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = menu_focus(&self.id, window, cx);
        let at = window.use_keyed_state((self.id.clone(), "at"), cx, |_, _| None::<Point<Pixels>>);
        let position = *at.read(cx);
        let open_at = at.clone();
        let open_focus = focus.clone();
        let mut root = div().id(self.id.clone()).child(self.child).on_mouse_down(
            MouseButton::Right,
            move |event, window, cx| {
                open_at.update(cx, |p, cx| {
                    *p = Some(event.position);
                    cx.notify();
                });
                open_focus.focus(window, cx);
                cx.stop_propagation();
            },
        );
        if let Some(position) = position {
            let close_at = at.clone();
            let close: Action = Rc::new(move |_, cx| {
                close_at.update(cx, |p, cx| {
                    *p = None;
                    cx.notify();
                });
            });
            let outside = close.clone();
            let menu = menu_surface(
                (self.id, "list").into(),
                MenuLayout {
                    padding: 4.,
                    width: px(self.width),
                    initial: None,
                    compact: false,
                },
                Rc::new(self.entries),
                focus,
                close,
                window,
                cx,
            )
            .occlude()
            .on_mouse_down_out(move |_, window, cx| outside(window, cx));
            root = root.child(
                deferred(
                    anchored()
                        .position(position)
                        .snap_to_window_with_margin(px(8.))
                        .child(menu),
                )
                .with_priority(1),
            );
        }
        root
    }
}

// ---------------------------------------------------------------- Select

/// `select.tsx`: the trigger, and its list laid over it so the chosen row
/// sits on the trigger (`alignItemWithTrigger`), as wide as the trigger
/// (`min-w-36`), on the menu look.
#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    options: Vec<SharedString>,
    selected: usize,
    width: f32,
    small: bool,
    fg: Option<Hsla>,
    default_open: bool,
    on_change: Option<ChangeFn>,
}

impl Select {
    pub fn new(
        id: impl Into<ElementId>,
        options: impl IntoIterator<Item = impl Into<SharedString>>,
        selected: usize,
        width: f32,
    ) -> Self {
        Self {
            id: id.into(),
            options: options.into_iter().map(Into::into).collect(),
            selected,
            width,
            small: false,
            fg: None,
            default_open: false,
            on_change: None,
        }
    }
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
    /// The trigger's text colour (default `foreground`).
    pub fn text_color(mut self, color: Hsla) -> Self {
        self.fg = Some(color);
        self
    }
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }
    pub fn on_change(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

const SELECT_ROW: f32 = 28.;

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = menu_focus(&self.id, window, cx);
        let value = self.options.get(self.selected).cloned().unwrap_or_default();
        let mut trigger =
            crate::components::SelectTrigger::new((self.id.clone(), "trigger"), value, self.width);
        if self.small {
            trigger = trigger.small();
        }
        if let Some(fg) = self.fg {
            trigger = trigger.text_color(fg);
        }
        let trigger_h = if self.small { 28. } else { 32. };
        let entries: Vec<MenuEntry> = self
            .options
            .iter()
            .enumerate()
            .map(|(i, option)| {
                let on_change = self.on_change.clone();
                MenuItem::new(option.clone())
                    .checked(i == self.selected)
                    .on_select(move |window, cx| {
                        if let Some(f) = &on_change {
                            f(i, window, cx);
                        }
                    })
                    .into()
            })
            .collect();
        let entries = Rc::new(entries);
        let selected = self.selected;
        let width = px(self.width.max(144.));
        let id = self.id.clone();
        // Lift the list so the chosen row is centred on the trigger.
        let lift = trigger_h - (trigger_h - SELECT_ROW) / 2. + selected as f32 * SELECT_ROW;
        BasePopover::new(self.id)
            .anchor(Anchor::TopLeft)
            .offset(px(-lift))
            .default_open(self.default_open)
            .track_focus(&focus)
            .trigger_with(move |_, _, _| trigger.into_any_element())
            .content(move |_, window, cx| {
                let state = cx.entity();
                let close: Action = Rc::new(move |window, cx| {
                    state.update(cx, |s, cx| s.dismiss(window, cx));
                });
                // The row's text lines up with the trigger's: trigger border
                // and `pl-2.5` against the row's `pl-1.5`.
                menu_surface(
                    id,
                    MenuLayout {
                        padding: 0.,
                        width,
                        initial: Some(selected),
                        compact: false,
                    },
                    entries,
                    focus,
                    close,
                    window,
                    cx,
                )
                .ml(px(5.))
            })
    }
}

// ---------------------------------------------------------------- Dialog

/// The `ghost` `icon-sm` close button in the dialog's corner.
/// Base UI's `initialFocus`: when the dialog `key` opens, focus moves to
/// its first Tab stop (its ring shows only after keyboard input).
pub(crate) fn focus_first_on_open(
    key: &'static str,
    handle: &DialogHandle,
    focus: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    let was_open = window.use_keyed_state(
        ElementId::NamedChild(std::sync::Arc::new(key.into()), "was-open".into()),
        cx,
        |_, _| false,
    );
    let open = handle.is_open();
    if *was_open.read(cx) == open {
        return;
    }
    was_open.update(cx, |w, _| *w = open);
    if open {
        let focus = focus.clone();
        window.on_next_frame(move |window, cx| {
            focus.focus(window, cx);
            window.focus_next(cx);
        });
    }
}

fn close_button(handle: DialogHandle, cx: &App) -> impl IntoElement {
    let t = theme(cx);
    let p = t.palette();
    let hover = if t.is_dark() {
        p.alpha("muted", 50.)
    } else {
        p.get("muted")
    };
    div()
        .id("dialog-close")
        .absolute()
        .top(px(8.))
        .right(px(8.))
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius_md())
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(icon("x", 16., p.get("foreground")))
        .on_click(move |_, window, cx| handle.close(window, cx))
}

/// `dialog.tsx` / `alert-dialog.tsx` content: `bg-popover rounded-xl p-4
/// gap-4 text-sm ring-1 sm:max-w-sm`, 1rem below the window's centre, on a
/// `bg-black/40` backdrop (the app's overlay). Closes on Escape and a press
/// on the backdrop.
#[derive(IntoElement)]
pub struct Dialog {
    handle: DialogHandle,
    title: SharedString,
    description: Option<SharedString>,
    body: Option<AnyElement>,
    footer: Vec<AnyElement>,
    alert: bool,
}

impl Dialog {
    pub fn new(handle: &DialogHandle, title: impl Into<SharedString>) -> Self {
        Self {
            handle: handle.clone(),
            title: title.into(),
            description: None,
            body: None,
            footer: Vec::new(),
            alert: false,
        }
    }
    /// An alert dialog: no close button, and only the footer closes it.
    pub fn alert(handle: &DialogHandle, title: impl Into<SharedString>) -> Self {
        Self {
            alert: true,
            ..Self::new(handle, title)
        }
    }
    pub fn description(mut self, text: impl Into<SharedString>) -> Self {
        self.description = Some(text.into());
        self
    }
    pub fn body(mut self, body: impl IntoElement) -> Self {
        self.body = Some(body.into_any_element());
        self
    }
    /// Footer buttons, in reading order (they sit on the right).
    pub fn footer(mut self, button: impl IntoElement) -> Self {
        self.footer.push(button.into_any_element());
        self
    }
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state("kit-dialog-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        focus_first_on_open("kit-dialog", &self.handle, &focus, window, cx);
        let p = theme(cx).palette().clone();
        let radius = radius_xl();
        let header = div()
            .flex()
            .flex_col()
            .gap(px(if self.alert { 6. } else { 8. }))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .line_height(px(if self.alert {
                        text::BASE_LINE
                    } else {
                        text::BASE
                    }))
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.title),
            )
            .when_some(self.description, |el, text| {
                el.child(div().text_color(p.get("muted-foreground")).child(text))
            });
        let footer = (!self.footer.is_empty()).then(|| {
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .mx(px(-16.))
                .mb(px(-16.))
                .p(px(16.))
                .border_t_1()
                .border_color(p.get("border"))
                .bg(p.alpha("muted", 50.))
                .rounded_b(radius)
                .children(self.footer)
        });
        let surface = text_sm(
            div()
                .id("dialog-popup")
                .occlude()
                .relative()
                .flex()
                .flex_col()
                .gap(px(16.))
                .w(px(384.))
                .p(px(16.))
                .rounded(radius)
                .bg(p.get("popover"))
                .text_color(p.get("popover-foreground"))
                .shadow(ring_shadow_md(&p, false)),
        )
        .child(header)
        .children(self.body)
        .children(footer)
        .when(!self.alert, |el| {
            el.child(close_button(self.handle.clone(), cx))
        });

        gpui_base::Dialog::new(cx)
            .handle(self.handle)
            .focus_handle(focus)
            .close_on_backdrop_press(!self.alert)
            .backdrop(div().size_full().bg(black(0.4)))
            .popup(surface)
            .pt(px(32.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu() -> Vec<MenuEntry> {
        vec![
            MenuEntry::Label("Friend".into()),
            MenuItem::new("View profile").into(),
            MenuItem::new("Join").disabled(true).into(),
            MenuEntry::Separator,
            MenuItem::new("Unfriend").into(),
        ]
    }

    #[test]
    fn arrow_keys_skip_labels_separators_and_disabled_rows() {
        let entries = menu();
        assert_eq!(step(&entries, None, true), Some(1));
        assert_eq!(step(&entries, Some(1), true), Some(4));
        assert_eq!(step(&entries, Some(4), true), Some(1), "wraps to the top");
        assert_eq!(step(&entries, None, false), Some(4));
        assert_eq!(
            step(&entries, Some(1), false),
            Some(4),
            "wraps to the bottom"
        );
    }

    #[test]
    fn a_menu_with_nothing_to_choose_keeps_no_highlight() {
        let entries = vec![MenuEntry::Label("Empty".into()), MenuEntry::Separator];
        assert_eq!(step(&entries, None, true), None);
        assert_eq!(step(&[], None, true), None);
    }
}
