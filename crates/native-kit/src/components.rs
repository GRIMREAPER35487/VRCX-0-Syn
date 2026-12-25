//! The shadcn components VRCX-0 uses most, drawn to match `src/ui/shadcn`.
//! Each one notes the classes it translates; sizes are Tailwind's (1 unit =
//! 4px) at the app's breakpoint (`sm:` applies).

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::scale::px;
use gpui::{
    div, percentage, point, prelude::*, svg, Animation, AnyElement, App, BoxShadow, ClickEvent,
    Div, ElementId, FocusHandle, FontWeight, Hsla, KeyDownEvent, MouseButton, Pixels, SharedString,
    Stateful, Styled, Transformation, Window,
};

use crate::theme::{radius_lg, radius_md, radius_sm, radius_xl, text, theme, Palette};

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type ToggleHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

fn transparent() -> Hsla {
    gpui::transparent_black()
}

/// Lucide icon from `assets/icons`, coloured like `currentColor`.
/// `person-standing` follows the app's global
/// `.lucide-person-standing { stroke-width: .1rem; transform: scale(1.45) }`
/// (the stroke is in its SVG): drawn 1.45x larger about its centre, still
/// taking `size` in layout.
pub fn icon(name: &str, size: f32, color: Hsla) -> gpui::Svg {
    let el = svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .flex_none()
        .text_color(color);
    if name == "person-standing" {
        let grown = size * 1.45;
        let overhang = px((size - grown) / 2.);
        el.size(px(grown)).m(overhang)
    } else {
        el.size(px(size))
    }
}

pub(crate) fn corners<E: Styled>(mut el: E, tl: Pixels, tr: Pixels, br: Pixels, bl: Pixels) -> E {
    let style = el.style();
    style.corner_radii.top_left = Some(tl.into());
    style.corner_radii.top_right = Some(tr.into());
    style.corner_radii.bottom_right = Some(br.into());
    style.corner_radii.bottom_left = Some(bl.into());
    el
}

pub(crate) fn text_xs<E: Styled>(el: E) -> E {
    el.text_size(px(text::XS)).line_height(px(text::XS_LINE))
}

pub(crate) fn text_sm<E: Styled>(el: E) -> E {
    el.text_size(px(text::SM)).line_height(px(text::SM_LINE))
}

/// `tracking-widest` (`letter-spacing: 0.1em`) for 13px text.
pub(crate) const TRACKING_WIDEST_XS: f32 = 1.3;

/// Text with CSS `letter-spacing`, which GPUI lacks: one box per
/// character, each followed by `spacing`. A character Geist lacks is set in
/// the font Chrome falls back to on Windows ([`fallback_family`]).
pub(crate) fn tracked(text: &str, spacing: f32) -> Div {
    div().flex().flex_none().children(text.chars().map(|c| {
        let el = div()
            .mr(px(spacing))
            .child(SharedString::from(c.to_string()));
        match fallback_family(c) {
            Some(family) => el.font_family(family),
            None => el,
        }
    }))
}

/// The font Chrome draws `c` in when Geist has no glyph for it (measured
/// in the web app on Windows 11): `⌘` comes from Cambria Math. GPUI's own
/// fallback picks Segoe UI Symbol, which is a quarter narrower.
pub fn fallback_family(c: char) -> Option<&'static str> {
    match c {
        '\u{2318}' => Some("Cambria Math"),
        _ => None,
    }
}

/// How a control shows keyboard focus (`focus-visible:`).
pub enum Ring {
    /// `border-ring ring-3 ring-ring/50`: buttons, switches, fields.
    Outer { border: Hsla, ring: Hsla },
    /// `ring-2 ring-inset ring-ring`: tabs and toggles.
    Inset(Hsla),
}

impl Ring {
    pub fn standard(p: &Palette) -> Self {
        Ring::Outer {
            border: p.get("ring"),
            ring: p.get("ring/50"),
        }
    }

    /// The ring as an absolutely placed outline over a control with a 1px
    /// border and corner radius `radius`. (A box shadow would also paint
    /// under the control, which shows through transparent ones.)
    pub fn outline(&self, radius: Pixels) -> gpui::Div {
        match self {
            Ring::Outer { ring, .. } => Self::frame(*ring, 3., 4., radius + px(3.)),
            Ring::Inset(color) => Self::frame(*color, 2., 1., radius),
        }
    }

    /// The same ring for a parent without a border of its own: a frame
    /// wrapped around a bordered control (text fields).
    pub fn outline_around(&self, radius: Pixels) -> gpui::Div {
        match self {
            Ring::Outer { ring, .. } => Self::frame(*ring, 3., 3., radius + px(3.)),
            Ring::Inset(color) => Self::frame(*color, 2., 0., radius),
        }
    }

    /// `offset` is how far the frame reaches outside the parent's padding box.
    fn frame(color: Hsla, width: f32, offset: f32, radius: Pixels) -> gpui::Div {
        div()
            .absolute()
            .top(px(-offset))
            .left(px(-offset))
            .right(px(-offset))
            .bottom(px(-offset))
            .rounded(radius)
            .border(px(width))
            .border_color(color)
    }
}

pub type Activate = Rc<dyn Fn(&mut Window, &mut App)>;

/// The focus handle kept for `key`, a Tab stop when first made.
pub(crate) fn focus_for(key: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state(
            ElementId::NamedChild(Arc::new(key.clone()), "focus".into()),
            cx,
            |_, cx| cx.focus_handle().tab_stop(true),
        )
        .read(cx)
        .clone()
}

/// Base UI's composite focus (tabs list, toggle group): the group is one Tab
/// stop, the item focused last (else `fallback`, the selected one). Arrow
/// keys move focus between items and loop, Home and End jump to the ends.
/// Moving does not select; Enter or Space does (`activateOnFocus={false}`).
pub(crate) struct Roving {
    handles: Rc<Vec<FocusHandle>>,
    last: gpui::Entity<Option<usize>>,
}

impl Roving {
    /// `keys` are the items' focus keys, as later given to [`tab_stop`].
    pub(crate) fn new(
        group: &ElementId,
        keys: &[ElementId],
        fallback: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let handles: Vec<FocusHandle> = keys.iter().map(|k| focus_for(k, window, cx)).collect();
        let last = window.use_keyed_state(
            ElementId::NamedChild(Arc::new(group.clone()), "roving".into()),
            cx,
            |_, _| None::<usize>,
        );
        let stop = handles
            .iter()
            .position(|h| h.is_focused(window))
            .or(*last.read(cx))
            .unwrap_or(fallback)
            .min(handles.len().saturating_sub(1));
        for (i, h) in handles.iter().enumerate() {
            let _ = h.clone().tab_stop(i == stop);
        }
        Self {
            handles: Rc::new(handles),
            last,
        }
    }

    /// Arrow-key handling for item `index`.
    pub(crate) fn item(&self, el: Stateful<Div>, index: usize) -> Stateful<Div> {
        let (handles, last) = (self.handles.clone(), self.last.clone());
        let clicked = self.last.clone();
        el.on_mouse_down(MouseButton::Left, move |_, _, cx| {
            clicked.update(cx, |l, _| *l = Some(index));
        })
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            let n = handles.len();
            let to = match event.keystroke.key.as_str() {
                "right" | "down" => (index + 1) % n,
                "left" | "up" => (index + n - 1) % n,
                "home" => 0,
                "end" => n - 1,
                _ => return,
            };
            last.update(cx, |l, _| *l = Some(to));
            handles[to].focus(window, cx);
            cx.stop_propagation();
        })
    }
}

/// Makes `el` a Tab stop (Tab and Shift+Tab come from the root view) that
/// shows `ring` when focused from the keyboard, and runs `activate` on Enter
/// or Space. `key` names its focus state; it must be unique among siblings.
pub(crate) fn tab_stop(
    el: Stateful<Div>,
    key: &ElementId,
    ring: Ring,
    radius: Pixels,
    activate: Option<Activate>,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let focus = focus_for(key, window, cx);
    tab_stop_with(el, focus, ring, radius, activate, window)
}

/// [`tab_stop`] with a focus handle the caller keeps (a virtual list's
/// row, so its arrow keys can find it).
pub fn tab_stop_with(
    el: Stateful<Div>,
    focus: FocusHandle,
    ring: Ring,
    radius: Pixels,
    activate: Option<Activate>,
    window: &mut Window,
) -> Stateful<Div> {
    let visible = focus.is_focused(window) && window.last_input_was_keyboard();
    let mut el = el.track_focus(&focus);
    if visible {
        if let Ring::Outer { border, .. } = ring {
            el = el.border_color(border);
        }
        el = el.child(ring.outline(radius));
    }
    match activate {
        // GPUI also clicks a focused element when Enter or Space comes up.
        // That would run the action twice (a switch flips back), so the
        // key down, which runs it here, claims the key first: in the capture
        // phase, before GPUI's own listener.
        Some(activate) => el
            .capture_key_down(move |event: &KeyDownEvent, window, _| {
                if is_activation_key(event) && focus.is_focused(window) {
                    window.prevent_default();
                }
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if is_activation_key(event) {
                    activate(window, cx);
                    cx.stop_propagation();
                }
            }),
        None => el,
    }
}

fn is_activation_key(event: &KeyDownEvent) -> bool {
    matches!(event.keystroke.key.as_str(), "enter" | "space")
}

/// `shadow-sm/5`.
fn shadow_sm_5() -> Vec<BoxShadow> {
    let black = |a: f32| Hsla {
        h: 0.,
        s: 0.,
        l: 0.,
        a,
    };
    vec![
        BoxShadow {
            color: black(0.05),
            offset: point(px(0.), px(1.)),
            blur_radius: crate::theme::css_blur(3.),
            spread_radius: px(0.),
            inset: false,
        },
        BoxShadow {
            color: black(0.05),
            offset: point(px(0.), px(1.)),
            blur_radius: crate::theme::css_blur(2.),
            spread_radius: px(-1.),
            inset: false,
        },
    ]
}

// ---------------------------------------------------------------- Button

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    #[default]
    Default,
    Outline,
    Secondary,
    Ghost,
    Destructive,
    Link,
    /// `outline` + `vrcx-0-toolbar-control`: toolbar buttons and filter
    /// triggers on `surface-interactive`, no visible border.
    Toolbar,
    /// `secondary` + `vrcx-0-toolbar-control-active`: a toolbar button that
    /// is on (`ToolbarIconButton active`), on `state-selected-surface`.
    ToolbarActive,
    /// `ghost` + `vrcx-0-quiet-control`: quiet toolbar icons
    /// (`control-quiet-*`), `control-quiet-active-surface` while its menu is
    /// open.
    Quiet,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonSize {
    Xs,
    Sm,
    #[default]
    Default,
    Lg,
    /// `InputGroupButton size="icon-xs"`: `size-6 p-0`,
    /// `rounded-[calc(var(--radius)-3px)]`.
    IconXs,
    /// `button.tsx`'s `icon-xs`: `size-6 rounded-[min(var(--radius-md),10px)]`.
    IconXsMd,
    /// `icon-sm`: `size-7 rounded-[min(var(--radius-md),12px)]`.
    IconSm,
    /// `icon`: `size-8`.
    Icon,
}

/// `button.tsx`: `rounded-lg border border-transparent text-sm font-medium`,
/// sizes `h-6/7/8/9`, hover per variant, `disabled:opacity-50`.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    variant: ButtonVariant,
    size: ButtonSize,
    disabled: bool,
    expanded: bool,
    icon: Option<SharedString>,
    icon_end: Option<SharedString>,
    icon_size: Option<f32>,
    fg: Option<Hsla>,
    hover_fg: Option<Hsla>,
    geometry: Option<(f32, f32, f32)>,
    loading: bool,
    truncate: bool,
    title: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

/// A trigger that shows when its menu or popover is open (`aria-expanded`).
pub trait Expandable: IntoElement + 'static {
    fn expanded(self, expanded: bool) -> Self;
}

impl Expandable for Button {
    fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            variant: ButtonVariant::Default,
            size: ButtonSize::Default,
            disabled: false,
            expanded: false,
            icon: None,
            icon_end: None,
            icon_size: None,
            fg: None,
            hover_fg: None,
            geometry: None,
            loading: false,
            truncate: false,
            title: None,
            on_click: None,
        }
    }
    /// Text and icon colour on hover (`hover:text-foreground`).
    pub fn hover_text_color(mut self, color: Hsla) -> Self {
        self.hover_fg = Some(color);
        self
    }
    /// Height, horizontal padding and gap in place of the size's
    /// (`PageBackButton`: `size="sm"` with `h-8 px-1.5 gap-1.5`).
    pub fn geometry(mut self, height: f32, padding_x: f32, gap: f32) -> Self {
        self.geometry = Some((height, padding_x, gap));
        self
    }
    /// Lets the button shrink to its parent, a long label ending in `…`.
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }
    /// A spinner in place of the icon, and disabled (`ToolbarIconButton
    /// loading`).
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }
    /// The `title` attribute: a tip by the pointer after it rests on the
    /// button ([`title_tip`]).
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }
    /// A `size-4` icon before the label (or alone, with an empty label).
    /// The icon's size where the web gives it a `size-*` class; otherwise
    /// 16px, 12px for `icon-xs` (`[&_svg]:size-3`).
    pub fn icon_size(mut self, size: f32) -> Self {
        self.icon_size = Some(size);
        self
    }
    /// A `size-4` icon after the label (`data-icon="inline-end"`, the
    /// trigger's chevron), with the right padding 2px narrower
    /// (`has-data-[icon=inline-end]:pr-2`).
    pub fn icon_end(mut self, name: impl Into<SharedString>) -> Self {
        self.icon_end = Some(name.into());
        self
    }
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self {
        self.icon = Some(name.into());
        self
    }
    /// Text and icon colour instead of the variant's (inherited colour on the
    /// web, e.g. `text-muted-foreground` inside an input group).
    pub fn text_color(mut self, color: Hsla) -> Self {
        self.fg = Some(color);
        self
    }
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }
    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

const BUTTON_GROUP: &str = "kit-button";

fn button_icon(name: &str, size: f32, color: Hsla, hover: Option<Hsla>) -> gpui::Svg {
    let svg = icon(name, size, color).flex_none();
    match hover {
        Some(c) => svg.group_hover(BUTTON_GROUP, move |s| s.text_color(c)),
        None => svg,
    }
}

struct ButtonLook {
    bg: Hsla,
    fg: Hsla,
    border: Hsla,
    hover_bg: Hsla,
    hover_underline: bool,
    hover_fg: Option<Hsla>,
    /// Surface and text while the trigger's popup is open, when they differ
    /// from the hover surface.
    open: Option<(Hsla, Hsla)>,
}

fn button_look(variant: ButtonVariant, p: &Palette, dark: bool) -> ButtonLook {
    let fg = p.get("foreground");
    match variant {
        ButtonVariant::Default => ButtonLook {
            bg: p.get("primary"),
            fg: p.get("primary-foreground"),
            border: transparent(),
            hover_bg: p.get("primary/80"),
            hover_underline: false,
            hover_fg: None,
            open: None,
        },
        // border-border bg-background hover:bg-muted
        // dark:border-input dark:bg-input/30 dark:hover:bg-input/50
        ButtonVariant::Outline if dark => ButtonLook {
            bg: p.get("input/30"),
            fg,
            border: p.get("input"),
            hover_bg: p.get("input/50"),
            hover_underline: false,
            hover_fg: None,
            open: None,
        },
        ButtonVariant::Outline => ButtonLook {
            bg: p.get("background"),
            fg,
            border: p.get("border"),
            hover_bg: p.get("muted"),
            hover_underline: false,
            hover_fg: None,
            open: None,
        },
        ButtonVariant::Secondary => ButtonLook {
            bg: p.get("secondary"),
            fg: p.get("secondary-foreground"),
            border: transparent(),
            hover_bg: p.get("secondary-hover"),
            hover_underline: false,
            hover_fg: None,
            open: None,
        },
        ButtonVariant::Ghost => ButtonLook {
            bg: transparent(),
            fg,
            border: transparent(),
            hover_bg: p.get("state-hover-surface"),
            hover_underline: false,
            hover_fg: None,
            open: None,
        },
        // bg-destructive/10 hover:bg-destructive/20, dark: /20 and /30
        ButtonVariant::Destructive => ButtonLook {
            bg: p.get(if dark {
                "destructive/20"
            } else {
                "destructive/10"
            }),
            fg: p.get("destructive"),
            border: transparent(),
            hover_bg: p.get(if dark {
                "destructive/30"
            } else {
                "destructive/20"
            }),
            hover_underline: false,
            hover_fg: None,
            open: None,
        },
        ButtonVariant::Link => ButtonLook {
            bg: transparent(),
            fg: p.get("primary"),
            border: transparent(),
            hover_bg: transparent(),
            hover_underline: true,
            hover_fg: None,
            open: None,
        },
        ButtonVariant::Toolbar => ButtonLook {
            bg: p.get("surface-interactive"),
            fg: p.get("content-primary"),
            border: transparent(),
            hover_bg: p.get("surface-interactive-hover"),
            hover_underline: false,
            hover_fg: None,
            open: None,
        },
        ButtonVariant::ToolbarActive => ButtonLook {
            bg: p.get("state-selected-surface"),
            fg: p.get("content-primary"),
            border: transparent(),
            hover_bg: p.get("state-selected-hover-surface"),
            hover_underline: false,
            hover_fg: None,
            open: None,
        },
        ButtonVariant::Quiet => ButtonLook {
            bg: transparent(),
            fg: p.get("control-quiet-foreground"),
            border: transparent(),
            hover_bg: p.get("control-quiet-hover-surface"),
            hover_underline: false,
            hover_fg: Some(p.get("control-quiet-hover-foreground")),
            open: Some((
                p.get("control-quiet-active-surface"),
                p.get("content-primary"),
            )),
        },
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let p = t.palette();
        let mut look = button_look(self.variant, p, t.is_dark());
        if let Some(fg) = self.fg {
            look.fg = fg;
        }
        if let Some(fg) = self.hover_fg {
            look.hover_fg = Some(fg);
        }
        let disabled = self.disabled || self.loading;
        // Icons carry their own colour, so a hover text colour reaches them
        // through the button's group.
        let icon_hover = look.hover_fg.filter(|_| !self.expanded && !disabled);
        let (open_bg, open_fg) = look.open.unwrap_or((look.hover_bg, look.fg));
        let fg = if self.expanded { open_fg } else { look.fg };
        let ring = if self.variant == ButtonVariant::Destructive {
            Ring::Outer {
                border: p.alpha("destructive", 40.),
                ring: p.alpha("destructive", if t.is_dark() { 40. } else { 20. }),
            }
        } else {
            Ring::standard(p)
        };
        let key = self.id.clone();
        // (height, padding x, gap, radius, font size)
        let (h, pad, gap, radius, size) = match self.size {
            ButtonSize::Xs => (24., 8., 4., radius_md(), text::XS),
            ButtonSize::Sm => (28., 10., 4., radius_md(), 12.8),
            ButtonSize::Default => (32., 10., 6., radius_lg(), text::SM),
            ButtonSize::Lg => (36., 10., 6., radius_lg(), text::SM),
            ButtonSize::IconXs => (24., 0., 4., radius_lg() - px(3.), text::SM),
            ButtonSize::IconXsMd => (24., 0., 4., radius_md(), text::SM),
            ButtonSize::IconSm => (28., 0., 4., radius_md(), text::SM),
            ButtonSize::Icon => (32., 0., 6., radius_lg(), text::SM),
        };
        let (h, pad, gap) = self.geometry.unwrap_or((h, pad, gap));
        let mut el = div()
            .id(self.id)
            .group(BUTTON_GROUP)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(h))
            .px(px(pad))
            .gap(px(gap))
            .rounded(radius)
            .border_1()
            .border_color(look.border)
            // `aria-expanded` takes the hover colour (`bg-muted`, ghost's
            // pressed surface) while the trigger's popup is open.
            .bg(if self.expanded { open_bg } else { look.bg })
            .text_color(fg)
            .text_size(px(size))
            .line_height(px(if size < text::SM {
                text::XS_LINE
            } else {
                text::SM_LINE
            }))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .when(
                matches!(
                    self.size,
                    ButtonSize::IconXs
                        | ButtonSize::IconXsMd
                        | ButtonSize::IconSm
                        | ButtonSize::Icon
                ),
                |el| el.w(px(h)),
            )
            .when_some(self.icon, |el, name| {
                let default = if self.size == ButtonSize::IconXsMd {
                    12.
                } else {
                    16.
                };
                let size = self.icon_size.unwrap_or(default);
                if self.loading {
                    el.child(spinner_sized((key.clone(), "spinner"), size, fg))
                } else {
                    el.child(button_icon(&name, size, fg, icon_hover))
                }
            })
            .when(!self.label.is_empty(), |el| {
                if self.truncate {
                    el.min_w_0()
                        .max_w_full()
                        .flex_shrink(1.)
                        .child(div().min_w_0().truncate().child(self.label))
                } else {
                    el.child(self.label)
                }
            })
            .when_some(self.icon_end, |el, name| {
                el.pr(px((pad - 2.).max(0.)))
                    .child(button_icon(&name, 16., fg, icon_hover))
            })
            .when_some(self.title, |el, title| el.tooltip(title_tip(title)));
        if disabled {
            // Still the button's click, not the row's or card's behind it.
            el = el.opacity(0.5).on_click(|_, _, cx| cx.stop_propagation());
        } else {
            let hover_bg = look.hover_bg;
            let underline = look.hover_underline;
            let hover_fg = look.hover_fg.filter(|_| !self.expanded);
            el = el.cursor_pointer().hover(move |s| {
                let s = if underline { s.underline() } else { s };
                let s = match hover_fg {
                    Some(c) => s.text_color(c),
                    None => s,
                };
                if hover_bg.a > 0. {
                    s.bg(hover_bg)
                } else {
                    s
                }
            });
            let activate = self
                .on_click
                .clone()
                .map(|f| -> Activate { Rc::new(move |w, cx| f(&ClickEvent::default(), w, cx)) });
            if let Some(on_click) = self.on_click {
                // A button inside a clickable card or row is its own click.
                el = el.on_click(move |e, w, cx| {
                    cx.stop_propagation();
                    on_click(e, w, cx)
                });
            }
            el = tab_stop(el, &key, ring, radius, activate, window, cx);
        }
        el
    }
}

// ---------------------------------------------------------------- Badge

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BadgeVariant {
    #[default]
    Default,
    Secondary,
    Destructive,
    Outline,
}

/// `badge.tsx`: `h-5 rounded-4xl border px-2 py-0.5 text-xs font-medium`.
#[derive(IntoElement)]
pub struct Badge {
    label: SharedString,
    variant: BadgeVariant,
    icon_start: Option<SharedString>,
    icon_end: Option<SharedString>,
}

impl Badge {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            variant: BadgeVariant::Default,
            icon_start: None,
            icon_end: None,
        }
    }
    /// A leading icon (`data-icon="inline-start"`: `pl-1.5`, `size-3`,
    /// `gap-1`).
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self {
        self.icon_start = Some(name.into());
        self
    }
    /// A trailing icon (`data-icon="inline-end"`: `pr-1.5`).
    pub fn icon_end(mut self, name: impl Into<SharedString>) -> Self {
        self.icon_end = Some(name.into());
        self
    }
    pub fn variant(mut self, variant: BadgeVariant) -> Self {
        self.variant = variant;
        self
    }
}

impl RenderOnce for Badge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let p = t.palette();
        let (bg, fg, border) = match self.variant {
            BadgeVariant::Default => (p.get("primary"), p.get("primary-foreground"), transparent()),
            BadgeVariant::Secondary => (
                p.get("secondary"),
                p.get("secondary-foreground"),
                transparent(),
            ),
            BadgeVariant::Destructive => (
                p.get(if t.is_dark() {
                    "destructive/20"
                } else {
                    "destructive/10"
                }),
                p.get("destructive"),
                transparent(),
            ),
            BadgeVariant::Outline => (transparent(), p.get("foreground"), p.get("border")),
        };
        let pad_left = if self.icon_start.is_some() { 6. } else { 8. };
        let pad_right = if self.icon_end.is_some() { 6. } else { 8. };
        let start = self.icon_start.as_ref().map(|name| icon(name, 12., fg));
        let end = self.icon_end.as_ref().map(|name| icon(name, 12., fg));
        text_xs(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .gap(px(4.))
                .h(px(20.))
                .pl(px(pad_left))
                .pr(px(pad_right))
                .rounded(super::theme::radius_4xl())
                .border_1()
                .border_color(border)
                .bg(bg)
                .text_color(fg)
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap(),
        )
        .children(start)
        .child(self.label)
        .children(end)
    }
}

// ---------------------------------------------------------------- Switch

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwitchSize {
    Sm,
    #[default]
    Default,
}

/// `switch.tsx`: 32x18.4 (sm 24x14) pill, `data-checked:bg-primary`,
/// `data-unchecked:bg-input` (dark `/80`), thumb `size-4` (sm `size-3`).
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    checked: bool,
    disabled: bool,
    size: SwitchSize,
    on_change: Option<ToggleHandler>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self {
            id: id.into(),
            checked,
            disabled: false,
            size: SwitchSize::Default,
            on_change: None,
        }
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn size(mut self, size: SwitchSize) -> Self {
        self.size = size;
        self
    }
    pub fn on_change(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = self.id.clone();
        let t = theme(cx);
        let p = t.palette();
        let dark = t.is_dark();
        let (w, h, thumb) = match self.size {
            SwitchSize::Default => (32., 18.4, 16.),
            SwitchSize::Sm => (24., 14., 12.),
        };
        let track = if self.checked {
            p.get("primary")
        } else if dark {
            p.get("input/80")
        } else {
            p.get("input")
        };
        let thumb_color = match (dark, self.checked) {
            (true, true) => p.get("primary-foreground"),
            (true, false) => p.get("foreground"),
            _ => p.get("background"),
        };
        let mut el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .w(px(w))
            .h(px(h))
            .rounded_full()
            .border_1()
            .border_color(transparent())
            .bg(track)
            .child(
                div()
                    .size(px(thumb))
                    .rounded_full()
                    .bg(thumb_color)
                    .ml(px(if self.checked { thumb - 2. } else { 0. })),
            );
        if self.disabled {
            el = el.opacity(0.5);
        } else if let Some(on_change) = self.on_change {
            let checked = self.checked;
            let toggle = on_change.clone();
            el = el.cursor_pointer().on_click(move |_, w, cx| {
                cx.stop_propagation();
                on_change(!checked, w, cx)
            });
            let ring = Ring::standard(theme(cx).palette());
            el = tab_stop(
                el,
                &key,
                ring,
                px(h / 2.),
                Some(Rc::new(move |w, cx| toggle(!checked, w, cx))),
                window,
                cx,
            );
        }
        el
    }
}

// ---------------------------------------------------------------- Checkbox

/// `checkbox.tsx`: `size-4 rounded-[4px] border border-input`
/// (dark `bg-input/30`), checked `bg-primary` with a 14px check.
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    checked: bool,
    disabled: bool,
    on_change: Option<ToggleHandler>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self {
            id: id.into(),
            checked,
            disabled: false,
            on_change: None,
        }
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn on_change(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = self.id.clone();
        let t = theme(cx);
        let p = t.palette();
        let (bg, border) = if self.checked {
            (p.get("primary"), p.get("primary"))
        } else if t.is_dark() {
            (p.get("input/30"), p.get("input"))
        } else {
            (transparent(), p.get("input"))
        };
        let mut el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(16.))
            .rounded(px(4.))
            .border_1()
            .border_color(border)
            .bg(bg)
            .when(self.checked, |el| {
                el.child(icon("check", 14., p.get("primary-foreground")))
            });
        // No dimming when disabled: base-ui renders a span, so the web's
        // `disabled:opacity-50` never applies.
        if !self.disabled {
            if let Some(on_change) = self.on_change {
                let checked = self.checked;
                let toggle = on_change.clone();
                el = el.cursor_pointer().on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    on_change(!checked, w, cx)
                });
                let ring = Ring::standard(theme(cx).palette());
                el = tab_stop(
                    el,
                    &key,
                    ring,
                    px(4.),
                    Some(Rc::new(move |w, cx| toggle(!checked, w, cx))),
                    window,
                    cx,
                );
            }
        }
        el
    }
}

// ---------------------------------------------------------------- Tabs

/// `tabs.tsx` (default variant): list `rounded-lg bg-(--state-pressed-surface)
/// p-0.5`, tabs `h-7.5 rounded-md text-sm font-medium`, the active one on
/// `bg-background` (dark `bg-input`) with `shadow-sm/5`.
#[derive(IntoElement)]
pub struct Tabs {
    id: ElementId,
    items: Vec<SharedString>,
    icons: Vec<SharedString>,
    counts: Vec<Option<usize>>,
    dimmed: Vec<bool>,
    selected: usize,
    on_select: Option<SelectHandler>,
}

impl Tabs {
    pub fn new(
        id: impl Into<ElementId>,
        items: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> Self {
        Self {
            id: id.into(),
            items: items.into_iter().map(Into::into).collect(),
            icons: Vec::new(),
            counts: Vec::new(),
            dimmed: Vec::new(),
            selected: 0,
            on_select: None,
        }
    }
    /// An icon before each label (`data-icon="inline-start"`); an empty
    /// name skips it (`ToolbarTabs`).
    pub fn icons(mut self, icons: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        self.icons = icons.into_iter().map(Into::into).collect();
        self
    }
    /// A count after each label (`text-[11px] text-content-tertiary
    /// tabular-nums`).
    pub fn counts(mut self, counts: impl IntoIterator<Item = Option<usize>>) -> Self {
        self.counts = counts.into_iter().collect();
        self
    }
    /// Tabs at half opacity unless active or hovered (`option.dimmed`:
    /// `not-data-active:not-hover:opacity-50`).
    pub fn dimmed(mut self, dimmed: impl IntoIterator<Item = bool>) -> Self {
        self.dimmed = dimmed.into_iter().collect();
        self
    }
    pub fn selected(mut self, index: usize) -> Self {
        self.selected = index;
        self
    }
    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Tabs {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let list_id = self.id.clone();
        let t = theme(cx);
        let p = t.palette().clone();
        let active_bg = p.get(if t.is_dark() { "input" } else { "background" });
        let hover_fg = p.get("muted-foreground");
        let keys: Vec<ElementId> = (0..self.items.len())
            .map(|i| ElementId::NamedChild(Arc::new(list_id.clone()), format!("tab-{i}").into()))
            .collect();
        let roving = Roving::new(&list_id, &keys, self.selected, window, cx);
        let mut list = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded(radius_lg())
            .bg(p.get("state-pressed-surface"))
            .text_color(p.get("muted-foreground/72"));
        for (index, label) in self.items.into_iter().enumerate() {
            let active = index == self.selected;
            let mut tab = text_sm(
                div()
                    .id(index)
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(30.))
                    .px(px(9.))
                    .rounded(radius_md())
                    .border_1()
                    .border_color(transparent())
                    .font_weight(FontWeight::MEDIUM)
                    .whitespace_nowrap()
                    .cursor_pointer(),
            )
            .when_some(
                self.icons.get(index).cloned().filter(|n| !n.is_empty()),
                |el, name| {
                    let color = if active {
                        p.get("foreground")
                    } else {
                        p.get("muted-foreground/72")
                    };
                    el.gap(px(6.)).child(icon(&name, 16., color))
                },
            )
            .child(label)
            .when_some(self.counts.get(index).copied().flatten(), |el, n| {
                el.gap(px(6.)).child(
                    div()
                        .text_size(px(11.))
                        .line_height(px(11.))
                        .font_features(crate::theme::text_features(&["tnum"]))
                        .text_color(p.get("content-tertiary"))
                        .child(n.to_string()),
                )
            });
            let dimmed = !active && self.dimmed.get(index).copied().unwrap_or(false);
            let mut activate: Option<Activate> = None;
            if active {
                tab = tab
                    .bg(active_bg)
                    .text_color(p.get("foreground"))
                    .shadow(shadow_sm_5());
            } else {
                // One `hover` call: a second would replace the first.
                tab = tab.when(dimmed, |el| el.opacity(0.5)).hover(move |s| {
                    let s = s.text_color(hover_fg);
                    if dimmed {
                        s.opacity(1.)
                    } else {
                        s
                    }
                });
                if let Some(on_select) = self.on_select.clone() {
                    let select = on_select.clone();
                    activate = Some(Rc::new(move |w, cx| select(index, w, cx)));
                    tab = tab.on_click(move |_, w, cx| on_select(index, w, cx));
                }
            }
            let ring = Ring::Inset(p.get("ring"));
            tab = tab_stop(tab, &keys[index], ring, radius_md(), activate, window, cx);
            tab = roving.item(tab, index);
            list = list.child(tab);
        }
        list
    }
}

// ---------------------------------------------------------------- ToggleGroup

/// `toggleVariants`' `variant`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToggleGroupVariant {
    /// Joined items with a border (`ToolbarSegmented`).
    #[default]
    Outline,
    /// Separate borderless chips `gap-0.5` apart (`ToolbarFilterChips`).
    Default,
}

/// `toggle-group.tsx` + `toggle.tsx`. Outline: joined `h-8` items,
/// `border-input bg-background` (dark `bg-input/32`), pressed `bg-input/64`
/// (dark `bg-input`), hover `bg-accent` (dark `bg-input/64`). Default:
/// borderless chips, pressed `bg-input/64`, hover `bg-accent`.
#[derive(IntoElement)]
pub struct ToggleGroup {
    id: ElementId,
    items: Vec<SharedString>,
    icons: Vec<SharedString>,
    counts: Vec<Option<usize>>,
    disabled: Vec<bool>,
    selected: Vec<usize>,
    variant: ToggleGroupVariant,
    separators: bool,
    icon_only: bool,
    wrap: bool,
    on_select: Option<SelectHandler>,
}

impl ToggleGroup {
    pub fn new(
        id: impl Into<ElementId>,
        items: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> Self {
        Self {
            id: id.into(),
            items: items.into_iter().map(Into::into).collect(),
            icons: Vec::new(),
            counts: Vec::new(),
            disabled: Vec::new(),
            selected: Vec::new(),
            variant: ToggleGroupVariant::Outline,
            separators: false,
            icon_only: false,
            wrap: false,
            on_select: None,
        }
    }
    /// Items that do not fit the parent's width go on to the next line
    /// instead of running past its edge.
    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }
    /// A `size-4` icon before each item's label (`data-icon="inline-start"`);
    /// items with an empty label show the icon alone. An empty name skips
    /// the icon for that item.
    pub fn icons(mut self, icons: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        self.icons = icons.into_iter().map(Into::into).collect();
        self
    }
    /// A count after each label (`text-[11px] font-medium tabular-nums
    /// text-content-tertiary`), `None` for none.
    pub fn counts(mut self, counts: impl IntoIterator<Item = Option<usize>>) -> Self {
        self.counts = counts.into_iter().collect();
        self
    }
    /// Per-item `disabled` (`opacity-64`, not clickable).
    pub fn disabled_items(mut self, disabled: impl IntoIterator<Item = bool>) -> Self {
        self.disabled = disabled.into_iter().collect();
        self
    }
    /// The one pressed item.
    pub fn selected(mut self, index: Option<usize>) -> Self {
        self.selected = index.into_iter().collect();
        self
    }
    /// Several pressed items (`multiple`).
    pub fn selected_many(mut self, indices: impl IntoIterator<Item = usize>) -> Self {
        self.selected = indices.into_iter().collect();
        self
    }
    pub fn variant(mut self, variant: ToggleGroupVariant) -> Self {
        self.variant = variant;
        self
    }
    /// A 1px `ToggleGroupSeparator` (`bg-input`) between items.
    pub fn separators(mut self) -> Self {
        self.separators = true;
        self
    }
    /// Icons only, each label shown as the item's tooltip
    /// (`ToolbarSegmented iconOnly`).
    pub fn icon_only(mut self) -> Self {
        self.icon_only = true;
        self
    }
    /// Called with the clicked item's index; for `selected_many` the caller
    /// toggles it.
    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for ToggleGroup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let group_id = self.id.clone();
        let t = theme(cx);
        let p = t.palette().clone();
        let dark = t.is_dark();
        let outline = self.variant == ToggleGroupVariant::Outline;
        let (bg, pressed, hover) = match (outline, dark) {
            (true, true) => (p.alpha("input", 32.), p.get("input"), p.alpha("input", 64.)),
            (true, false) => (p.get("background"), p.alpha("input", 64.), p.get("accent")),
            (false, _) => (transparent(), p.alpha("input", 64.), p.get("accent")),
        };
        let last = self.items.len().saturating_sub(1);
        let keys: Vec<ElementId> = (0..self.items.len())
            .map(|i| ElementId::NamedChild(Arc::new(group_id.clone()), format!("item-{i}").into()))
            .collect();
        let focus_index = self.selected.first().copied().unwrap_or(0);
        let roving = Roving::new(&group_id, &keys, focus_index, window, cx);
        let mut group = div()
            .id(self.id)
            .flex()
            .map(|el| {
                if self.wrap {
                    el.min_w_0().max_w_full().flex_wrap().gap_y(px(4.))
                } else {
                    el.flex_none()
                }
            })
            .when(!outline, |el| el.gap_x(px(2.)));
        for (index, label) in self.items.into_iter().enumerate() {
            let first = index == 0;
            let end = index == last;
            let is_pressed = self.selected.contains(&index);
            let is_disabled = self.disabled.get(index).copied().unwrap_or(false);
            let r = radius_lg();
            let zero = px(0.);
            let (tl, tr, br, bl) = if outline {
                (
                    if first { r } else { zero },
                    if end { r } else { zero },
                    if end { r } else { zero },
                    if first { r } else { zero },
                )
            } else {
                (r, r, r, r)
            };
            let icon_name = self.icons.get(index).cloned().filter(|n| !n.is_empty());
            let show_label = !label.is_empty() && !self.icon_only;
            let mut item = corners(
                text_sm(
                    div()
                        .id(index)
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(8.))
                        .h(px(32.))
                        .min_w(px(32.))
                        .px(px(7.))
                        .when(outline, |el| {
                            el.border_t_1()
                                .border_b_1()
                                .when(first, |el| el.border_l_1())
                                .when(end, |el| el.border_r_1())
                                .border_color(p.get("input"))
                        })
                        .when(!outline, |el| el.border_1().border_color(transparent()))
                        .text_color(p.get("foreground"))
                        .font_weight(FontWeight::MEDIUM)
                        .whitespace_nowrap(),
                ),
                tl,
                tr,
                br,
                bl,
            )
            .when_some(icon_name, |el, name| {
                // `[&_svg:not([class*='opacity-'])]:opacity-80`, `-mx-0.5`
                el.child(
                    icon(&name, 16., p.get("foreground"))
                        .mx(px(-2.))
                        .opacity(0.8),
                )
            })
            .when(show_label, |el| el.child(label.clone()))
            .when_some(self.counts.get(index).copied().flatten(), |el, n| {
                el.child(
                    div()
                        .text_size(px(11.))
                        .line_height(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .font_features(crate::theme::text_features(&["tnum"]))
                        .text_color(p.get("content-tertiary"))
                        .child(n.to_string()),
                )
            });
            if is_pressed {
                item = item.bg(pressed);
            } else {
                item = item.bg(bg);
                if !is_disabled {
                    item = item.hover(move |s| s.bg(hover));
                }
            }
            let mut activate: Option<Activate> = None;
            if is_disabled {
                item = item.opacity(0.64);
            } else {
                item = item.cursor_pointer();
                if let Some(on_select) = self.on_select.clone() {
                    let select = on_select.clone();
                    activate = Some(Rc::new(move |w, cx| select(index, w, cx)));
                    item = item.on_click(move |_, w, cx| on_select(index, w, cx));
                }
            }
            let ring = Ring::Inset(p.get("ring"));
            let item_radius = if !outline || first || end { r } else { zero };
            item = tab_stop(item, &keys[index], ring, item_radius, activate, window, cx);
            item = roving.item(item, index);
            if self.separators && index > 0 {
                group = group.child(
                    div()
                        .w(px(1.))
                        .flex_none()
                        .self_stretch()
                        .bg(p.get("input"))
                        .when(dark, |el| {
                            el.child(div().size_full().bg(p.alpha("input", 32.)))
                        }),
                );
            }
            if self.icon_only && !label.is_empty() {
                group = group.child(crate::overlay::Tooltip::new(
                    (group_id.clone(), format!("tip-{index}")),
                    item,
                    label,
                ));
            } else {
                group = group.child(item);
            }
        }
        group
    }
}

// ---------------------------------------------------------------- Small pieces

/// `progress.tsx`: track `h-1 rounded-full bg-muted`, indicator `bg-primary`.
pub fn progress(value: f32, width: f32, cx: &App) -> impl IntoElement {
    let p = theme(cx).palette();
    div()
        .w(px(width))
        .h(px(4.))
        .rounded_full()
        .overflow_hidden()
        .bg(p.get("muted"))
        .child(
            div()
                .h_full()
                .w(px(width * value.clamp(0., 100.) / 100.))
                .bg(p.get("primary")),
        )
}

/// `spinner.tsx`: `Loader2Icon size-4 animate-spin` (1s linear).
pub fn spinner(id: impl Into<ElementId>, cx: &App) -> impl IntoElement {
    spinner_sized(id, 16., theme(cx).palette().get("foreground"))
}

/// Redraws a second for a looping animation (a spinner turning): each
/// frame of a loop re-renders the whole window, so a spinner left on screen
/// must not run at the display's refresh rate.
pub const LOOP_FPS: f32 = 30.;
/// Redraws a second for a slow fade loop (skeleton pulse, a blinking dot).
pub const SLOW_LOOP_FPS: f32 = 12.;

/// [`spinner`] at another size (`size-3`, `size-5`) or colour (it takes
/// `currentColor` on the web: muted inside muted text).
pub fn spinner_sized(id: impl Into<ElementId>, size: f32, color: Hsla) -> impl IntoElement {
    crate::idle::looping(
        icon("loader-circle", size, color),
        id,
        Animation::new(Duration::from_secs(1))
            .repeat()
            .with_max_fps(LOOP_FPS),
        |svg, delta| svg.with_transformation(Transformation::rotate(percentage(delta))),
    )
}

/// `skeleton.tsx`: `bg-muted rounded-md animate-pulse` (2s, opacity 1 to .5).
pub fn skeleton(
    id: impl Into<ElementId>,
    w: f32,
    h: f32,
    round: bool,
    cx: &App,
) -> impl IntoElement {
    let el = div().w(px(w)).h(px(h));
    let el = if round {
        el.rounded_full()
    } else {
        el.rounded(radius_md())
    };
    skeleton_box(id, el, cx)
}

/// A skeleton of any size and shape: `el` sized and rounded by the caller
/// (`h-3.5 w-3/5`, `size-10 rounded-[10px]`), on `bg-muted`, pulsing.
pub fn skeleton_box(id: impl Into<ElementId>, el: Div, cx: &App) -> impl IntoElement {
    crate::idle::looping(
        el.bg(theme(cx).palette().get("muted")),
        id,
        Animation::new(Duration::from_secs(2))
            .repeat()
            .with_max_fps(SLOW_LOOP_FPS),
        |el, delta| {
            // cubic-bezier(.4,0,.6,1) 0%,100% opacity 1; 50% opacity .5
            let wave = (delta * std::f32::consts::TAU).cos() * 0.25 + 0.75;
            el.opacity(wave)
        },
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AvatarSize {
    Sm,
    #[default]
    Default,
    Lg,
}

/// `avatar.tsx` with `AvatarFallback`: `size-8` (sm 6, lg 10) circle,
/// `bg-muted text-muted-foreground text-sm`, 1px `border-border` ring.
pub fn avatar_fallback(
    initials: impl Into<SharedString>,
    size: AvatarSize,
    cx: &App,
) -> impl IntoElement {
    let p = theme(cx).palette();
    let (d, small) = match size {
        AvatarSize::Sm => (24., true),
        AvatarSize::Default => (32., false),
        AvatarSize::Lg => (40., false),
    };
    let el = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(d))
        .rounded_full()
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("muted"))
        .text_color(p.get("muted-foreground"));
    if small { text_xs(el) } else { text_sm(el) }.child(initials.into())
}

/// `AvatarGroup`: avatars in a row, each overlapping the one before by
/// `overlap` (`-space-x-2`, 8px; the app also uses 4 and 6) and ringed in
/// the background colour (`*:ring-2 ring-background`). Later avatars draw
/// over earlier ones. The web's `hover:z-10` lifting a hovered avatar has
/// no equivalent: GPUI has no z-index between siblings.
#[derive(IntoElement)]
pub struct AvatarGroup {
    overlap: f32,
    items: Vec<AnyElement>,
}

impl AvatarGroup {
    pub fn new() -> Self {
        Self {
            overlap: 8.,
            items: Vec::new(),
        }
    }
    /// The `-space-x-*` overlap in px.
    pub fn overlap(mut self, px: f32) -> Self {
        self.overlap = px;
        self
    }
}

impl Default for AvatarGroup {
    fn default() -> Self {
        Self::new()
    }
}

impl ParentElement for AvatarGroup {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.items.extend(elements);
    }
}

impl RenderOnce for AvatarGroup {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ring = theme(cx).palette().get("background");
        let overlap = self.overlap;
        div()
            .flex()
            .flex_none()
            .items_center()
            .children(self.items.into_iter().enumerate().map(move |(i, item)| {
                div()
                    .relative()
                    .flex_none()
                    .rounded_full()
                    .when(i > 0, |el| el.ml(px(-overlap)))
                    // `ring-2`: outside the avatar, so it takes no room.
                    .child(
                        div()
                            .absolute()
                            .top(px(-2.))
                            .left(px(-2.))
                            .right(px(-2.))
                            .bottom(px(-2.))
                            .rounded_full()
                            .bg(ring),
                    )
                    .child(div().relative().child(item))
            }))
    }
}

/// `AvatarGroupCount`: the `+N` bubble ending a group, `size-8` (sm 6,
/// lg 10) `rounded-full bg-muted text-muted-foreground text-sm`.
pub fn avatar_group_count(text: impl Into<SharedString>, size: AvatarSize, cx: &App) -> gpui::Div {
    let p = theme(cx).palette();
    let d = match size {
        AvatarSize::Sm => 24.,
        AvatarSize::Default => 32.,
        AvatarSize::Lg => 40.,
    };
    text_sm(div())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(d))
        .rounded_full()
        .bg(p.get("muted"))
        .text_color(p.get("muted-foreground"))
        .child(text.into())
}

/// `kbd.tsx`: `h-5 min-w-5 rounded-sm px-1 bg-muted text-xs font-medium`.
pub fn kbd(label: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let p = theme(cx).palette();
    text_xs(
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(20.))
            .min_w(px(20.))
            .px(px(4.))
            .rounded(radius_sm())
            .bg(p.get("muted"))
            .text_color(p.get("muted-foreground"))
            .font_weight(FontWeight::MEDIUM),
    )
    .child(label.into())
}

/// `separator.tsx`: `h-px w-full bg-border`.
pub fn separator(cx: &App) -> impl IntoElement {
    div()
        .h(px(1.))
        .w_full()
        .flex_none()
        .bg(theme(cx).palette().get("border"))
}

/// `card.tsx` with header (title, description) and content: `rounded-xl
/// py-4 gap-4 ring-1 ring-foreground/10 bg-card text-sm`.
pub fn card(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    content: impl IntoElement,
    cx: &App,
) -> impl IntoElement {
    let p = theme(cx).palette();
    text_sm(
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(16.))
            .py(px(16.))
            .rounded(radius_xl())
            .border_1()
            .border_color(p.get("foreground/10"))
            .bg(p.get("card"))
            .text_color(p.get("card-foreground")),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(16.))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .line_height(px(22.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title.into()),
            )
            .child(text_sm(div().text_color(p.get("muted-foreground"))).child(description.into())),
    )
    .child(div().px(px(16.)).child(content))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlertVariant {
    #[default]
    Default,
    Destructive,
}

/// `alert.tsx`: `rounded-lg border px-2.5 py-2 text-sm bg-card gap-0.5`,
/// title `font-medium`, description `text-muted-foreground` (destructive:
/// `text-destructive`, description `/90`).
pub fn alert(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    variant: AlertVariant,
    cx: &App,
) -> impl IntoElement {
    let p = theme(cx).palette();
    let (fg, description_fg) = match variant {
        AlertVariant::Default => (p.get("card-foreground"), p.get("muted-foreground")),
        AlertVariant::Destructive => (p.get("destructive"), p.get("destructive/90")),
    };
    text_sm(
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(2.))
            .px(px(10.))
            .py(px(8.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("card"))
            .text_color(fg),
    )
    .child(div().font_weight(FontWeight::MEDIUM).child(title.into()))
    .child(div().text_color(description_fg).child(description.into()))
}

/// `select.tsx` trigger (closed): `h-8 (sm h-7) rounded-lg border-input
/// pl-2.5 pr-2 gap-1.5 text-sm`, dark `bg-input/30 hover:bg-input/50`,
/// chevron `size-4 text-muted-foreground`.
#[derive(IntoElement)]
pub struct SelectTrigger {
    id: ElementId,
    value: SharedString,
    width: f32,
    small: bool,
    fg: Option<Hsla>,
    disabled: bool,
    on_click: Option<ClickHandler>,
    leading_icon: Option<SharedString>,
}

impl SelectTrigger {
    pub fn new(id: impl Into<ElementId>, value: impl Into<SharedString>, width: f32) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            width,
            small: false,
            fg: None,
            disabled: false,
            on_click: None,
            leading_icon: None,
        }
    }
    /// `disabled:cursor-not-allowed disabled:opacity-50`: half opacity, the
    /// not-allowed cursor, no hover fill, no click and not a Tab stop.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
    /// The value's colour (default `foreground`).
    pub fn text_color(mut self, color: Hsla) -> Self {
        self.fg = Some(color);
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl SelectTrigger {
    /// An icon before the value (`<SelectTrigger><Icon data-icon="inline-start" />`).
    pub fn leading_icon(mut self, name: impl Into<SharedString>) -> Self {
        self.leading_icon = Some(name.into());
        self
    }
}

impl RenderOnce for SelectTrigger {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = self.id.clone();
        let t = theme(cx);
        let p = t.palette();
        let dark = t.is_dark();
        let hover = p.get("input/50");
        let radius = if self.small { radius_md() } else { radius_lg() };
        let mut el = text_sm(
            div()
                .id(self.id)
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .gap(px(6.))
                .w(px(self.width))
                .h(px(if self.small { 28. } else { 32. }))
                .pl(px(10.))
                .pr(px(8.))
                .rounded(radius)
                .border_1()
                .border_color(p.get("input"))
                .when(dark, |el| el.bg(p.get("input/30")))
                .text_color(self.fg.unwrap_or(p.get("foreground")))
                .whitespace_nowrap()
                .cursor_pointer(),
        )
        .children(
            self.leading_icon
                .map(|name| icon(&name, 16., p.get("muted-foreground")).flex_none()),
        )
        .child(div().flex_1().min_w_0().truncate().child(self.value))
        .child(icon("chevron-down", 16., p.get("muted-foreground")));
        if self.disabled {
            // A disabled button takes no pointer or keyboard input.
            return el.opacity(0.5).cursor_not_allowed();
        }
        if dark {
            el = el.hover(move |s| s.bg(hover));
        }
        if let Some(on_click) = self.on_click {
            el = el.on_click(move |e, w, cx| on_click(e, w, cx));
        }
        // A combobox keeps ←/→ (they do not turn a table's pages).
        el = el.on_key_down(|e: &KeyDownEvent, _, cx| {
            if matches!(e.keystroke.key.as_str(), "left" | "right") {
                cx.stop_propagation();
            }
        });
        // Opened from the keyboard by the select around it (Enter, Space).
        let ring = Ring::standard(theme(cx).palette());
        tab_stop(el, &key, ring, radius, None, window, cx)
    }
}

// ---------------------------------------------------------------- Title tip

/// What the browser shows for a `title` attribute: on Windows, the system
/// tooltip under the pointer after it rests half a second (GPUI's tooltip
/// delay), `Segoe UI` 12px on a light box. The OS draws it on the web, so
/// it follows the Windows 11 tooltip rather than the page's theme.
pub struct TitleTip(SharedString);

impl Render for TitleTip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        // Below the pointer's arrow, as the system places it.
        div().pt(px(19.)).pl(px(1.)).child(
            div()
                .px(px(7.))
                .py(px(3.))
                .rounded(px(4.))
                .border_1()
                .border_color(gpui::rgb(0xd9d9d9))
                .bg(gpui::rgb(0xf9f9f9))
                .text_color(gpui::rgb(0x1a1a1a))
                .font_family("Segoe UI")
                .text_size(px(12.))
                .line_height(px(16.))
                .max_w(px(480.))
                .shadow(vec![gpui::BoxShadow {
                    color: gpui::hsla(0., 0., 0., 0.12),
                    offset: gpui::point(px(0.), px(2.)),
                    blur_radius: crate::theme::css_blur(4.),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .child(self.0.clone()),
        )
    }
}

/// A `title` attribute for any element with an id: `.tooltip(title_tip(..))`.
pub fn title_tip(
    title: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    let title = title.into();
    move |_, cx| cx.new(|_| TitleTip(title.clone())).into()
}

/// `border-dashed` / `outline-dashed` as Chrome draws them (GPUI's own dashed
/// border is a fixed 2:1 pattern): dashes 3x the width with gaps near 2x
/// (2x and 1x from 3px up), the gap stretched so the dashes fit
/// (`SelectBestDashGap`). A square box dashes each side from corner to
/// corner; a rounded one dashes its centre line all round, starting where
/// the top edge leaves the top-left corner.
///
/// Put it last in a `relative` element. It covers the element's padding box
/// grown by `outset`: the border width for `border border-dashed` (give the
/// element a transparent border of that width to keep its layout), or
/// `width + outline-offset` for an outline. `radius` is the drawn box's
/// outer radius.
pub fn dashed_border(width: f32, color: Hsla, radius: f32, outset: f32) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| paint_dashed(bounds, width, color, radius, window),
    )
    .absolute()
    .top(px(-outset))
    .left(px(-outset))
    .right(px(-outset))
    .bottom(px(-outset))
}

/// Chromium's `StrokeData::SelectBestDashGap`.
fn best_dash_gap(length: f32, dash: f32, gap: f32, closed: bool) -> f32 {
    let available = if closed { length } else { length + gap };
    let min_dashes = (available / (dash + gap)).floor();
    let max_dashes = min_dashes + 1.;
    let gaps = |n: f32| if closed { n } else { n - 1. };
    let min_gap = if gaps(min_dashes) > 0. {
        (length - min_dashes * dash) / gaps(min_dashes)
    } else {
        f32::INFINITY
    };
    let max_gap = (length - max_dashes * dash) / gaps(max_dashes);
    if max_gap <= 0. || (min_gap - gap).abs() < (max_gap - gap).abs() {
        min_gap
    } else {
        max_gap
    }
}

fn paint_dashed(
    b: gpui::Bounds<Pixels>,
    width: f32,
    color: Hsla,
    radius: f32,
    window: &mut Window,
) {
    // Measured in scaled pixels; the geometry below is CSS pixels drawn
    // through the scaled `px`.
    let (x0, y0) = (crate::scale::css(b.origin.x), crate::scale::css(b.origin.y));
    let (w, h) = (
        crate::scale::css(b.size.width),
        crate::scale::css(b.size.height),
    );
    if width <= 0. || w <= 0. || h <= 0. {
        return;
    }
    let (dash, gap) = if width >= 3. {
        (2. * width, width)
    } else {
        (3. * width, 2. * width)
    };
    let p = |x: f32, y: f32| point(px(x), px(y));
    let stroke = |path: gpui::PathBuilder, length: f32, closed: bool, window: &mut Window| {
        let path = if length > 2. * dash {
            let gap = best_dash_gap(length, dash, gap, closed);
            path.dash_array(&[px(dash), px(gap)])
        } else {
            path
        };
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    };
    let half = width / 2.;
    let radius = radius.min(w / 2.).min(h / 2.);
    if radius <= half {
        // Square corners: one open path per side, corner to corner.
        let sides = [
            (p(x0, y0 + half), p(x0 + w, y0 + half), w),
            (p(x0 + w - half, y0), p(x0 + w - half, y0 + h), h),
            (p(x0 + w, y0 + h - half), p(x0, y0 + h - half), w),
            (p(x0 + half, y0 + h), p(x0 + half, y0), h),
        ];
        for (from, to, length) in sides {
            let mut path = gpui::PathBuilder::stroke(px(width));
            path.move_to(from);
            path.line_to(to);
            stroke(path, length, false, window);
        }
        return;
    }
    // The centre line: a rounded rect inset by half the width.
    let (l, t, r, bt) = (x0 + half, y0 + half, x0 + w - half, y0 + h - half);
    let rc = radius - half;
    let k = rc * 0.552_284_8;
    let mut path = gpui::PathBuilder::stroke(px(width));
    path.move_to(p(l + rc, t));
    path.line_to(p(r - rc, t));
    path.cubic_bezier_to(p(r, t + rc), p(r - rc + k, t), p(r, t + rc - k));
    path.line_to(p(r, bt - rc));
    path.cubic_bezier_to(p(r - rc, bt), p(r, bt - rc + k), p(r - rc + k, bt));
    path.line_to(p(l + rc, bt));
    path.cubic_bezier_to(p(l, bt - rc), p(l + rc - k, bt), p(l, bt - rc + k));
    path.line_to(p(l, t + rc));
    path.cubic_bezier_to(p(l + rc, t), p(l, t + rc - k), p(l + rc - k, t));
    path.close();
    let perimeter =
        2. * (r - l - 2. * rc) + 2. * (bt - t - 2. * rc) + 2. * std::f32::consts::PI * rc;
    stroke(path, perimeter, true, window);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{KeyUpEvent, Keystroke, TestAppContext};

    /// A tab stop that is also clickable, as the kit's buttons are.
    struct Probe {
        focus: FocusHandle,
        runs: Rc<std::cell::Cell<u32>>,
    }

    impl gpui::Render for Probe {
        fn render(&mut self, window: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let (click, key) = (self.runs.clone(), self.runs.clone());
            let el = div()
                .id("probe")
                .size(gpui::px(20.))
                .on_click(move |_, _, _| click.set(click.get() + 1));
            let activate: Activate = Rc::new(move |_, _| key.set(key.get() + 1));
            tab_stop_with(
                el,
                self.focus.clone(),
                Ring::Inset(gpui::black()),
                gpui::px(0.),
                Some(activate),
                window,
            )
        }
    }

    #[gpui::test]
    fn enter_and_space_run_the_action_once(cx: &mut TestAppContext) {
        let runs = Rc::new(std::cell::Cell::new(0));
        let focus = cx.update(|cx| cx.focus_handle());
        let (probe_runs, probe_focus) = (runs.clone(), focus.clone());
        let (_, cx) = cx.add_window_view(move |_, _| Probe {
            focus: probe_focus,
            runs: probe_runs,
        });
        let draw = |window: &mut Window, cx: &mut App| {
            window.refresh();
            window.draw(cx).clear(cx);
        };
        cx.update(|window, cx| focus.focus(window, cx));
        for (n, key) in [(1, "enter"), (2, "space")] {
            cx.update(draw);
            cx.simulate_keystrokes(key);
            cx.update(draw);
            cx.simulate_event(KeyUpEvent {
                keystroke: Keystroke::parse(key).expect("a key"),
            });
            assert_eq!(runs.get(), n, "{key}");
        }
    }
}
