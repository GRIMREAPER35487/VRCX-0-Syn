//! Smaller kit pieces: toggle (`toggle.tsx`), breadcrumb (`breadcrumb.tsx`),
//! item (`item.tsx`) and the one-time code input (`input-otp.tsx`).
//! Gallery: `--page misc|otp`, the web's `?page=misc|otp`.

use std::rc::Rc;
use std::time::Duration;

use crate::scale::px;
use gpui::{
    div, prelude::*, Animation, AnimationExt, AnyElement, App, ClickEvent, Context, Div, ElementId,
    Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton, SharedString, Window,
};

use crate::components::{corners, icon, tab_stop, text_sm, text_xs, Activate, Ring};
use crate::data_table::cubic_bezier;
use crate::theme::{radius_lg, text, theme};

type ToggleHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

// ---------------------------------------------------------------- Toggle

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToggleSize {
    /// `sm`: `h-7 min-w-7 px-[5px]` (at the `sm:` breakpoint).
    Sm,
    /// `h-8 min-w-8 px-[7px]`.
    #[default]
    Default,
}

const TOGGLE_GROUP: &str = "kit-toggle";

/// `toggle.tsx`, default variant: a transparent button that takes
/// `bg-input/64` (dark `bg-input`) while pressed, `bg-accent` on hover.
/// `muted` is the activity chips' `text-muted-foreground
/// data-pressed:text-foreground`.
#[derive(IntoElement)]
pub struct Toggle {
    id: ElementId,
    label: SharedString,
    pressed: bool,
    size: ToggleSize,
    muted: bool,
    icon: Option<SharedString>,
    toolbar: bool,
    on_change: Option<ToggleHandler>,
}

impl Toggle {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            pressed: false,
            size: ToggleSize::Default,
            muted: false,
            icon: None,
            toolbar: false,
            on_change: None,
        }
    }
    /// A `size-4` icon before the label (`opacity-80`, `-mx-0.5`, `gap-2`).
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self {
        self.icon = Some(name.into());
        self
    }
    /// `ToolbarToggle`: muted text that turns `text-foreground` on hover and
    /// while pressed, `px-2.5`, pressed on `state-pressed-surface`.
    pub fn toolbar(mut self) -> Self {
        self.toolbar = true;
        self.muted = true;
        self
    }
    pub fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = pressed;
        self
    }
    pub fn size(mut self, size: ToggleSize) -> Self {
        self.size = size;
        self
    }
    /// Muted text until pressed.
    pub fn muted(mut self) -> Self {
        self.muted = true;
        self
    }
    pub fn on_change(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Toggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let p = t.palette().clone();
        let dark = t.is_dark();
        let (h, pad) = match self.size {
            ToggleSize::Sm => (28., 5.),
            ToggleSize::Default => (32., if self.toolbar { 9. } else { 7. }),
        };
        let pressed_bg = if self.toolbar {
            p.get("state-pressed-surface")
        } else if dark {
            p.get("input")
        } else {
            p.alpha("input", 64.)
        };
        let hover_bg = if dark {
            p.alpha("input", 64.)
        } else {
            p.get("accent")
        };
        let fg = if self.muted && !self.pressed {
            p.get("muted-foreground")
        } else {
            p.get("foreground")
        };
        let key = self.id.clone();
        let pressed = self.pressed;
        let activate: Option<Activate> = self
            .on_change
            .clone()
            .map(|f| -> Activate { Rc::new(move |w, cx| f(!pressed, w, cx)) });
        let mut el = text_sm(div())
            .id(self.id)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(h))
            .min_w(px(h))
            .px(px(pad))
            .rounded(radius_lg())
            .border_1()
            .border_color(gpui::transparent_black())
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .text_color(fg)
            .cursor_pointer()
            .when(pressed, |el| el.bg(pressed_bg))
            .when(!pressed, |el| {
                // One `hover` call: a second would replace the first.
                let hover_fg = self.toolbar.then(|| p.get("foreground"));
                el.group(TOGGLE_GROUP).hover(move |s| {
                    let s = s.bg(hover_bg);
                    match hover_fg {
                        Some(fg) => s.text_color(fg),
                        None => s,
                    }
                })
            })
            .gap(px(8.))
            .when_some(self.icon, |el, name| {
                let hover = p.get("foreground");
                let toolbar = self.toolbar && !pressed;
                el.child(
                    icon(&name, 16., fg)
                        .mx(px(-2.))
                        .opacity(0.8)
                        .when(toolbar, |svg| {
                            svg.group_hover(TOGGLE_GROUP, move |s| s.text_color(hover))
                        }),
                )
            })
            .when(!self.label.is_empty(), |el| el.child(self.label));
        if let Some(f) = self.on_change {
            el = el.on_click(move |_: &ClickEvent, w, cx| f(!pressed, w, cx));
        }
        tab_stop(
            el,
            &key,
            Ring::Inset(p.get("ring")),
            radius_lg(),
            activate,
            window,
            cx,
        )
    }
}

// ---------------------------------------------------------------- Breadcrumb

type CrumbHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// `breadcrumb.tsx` as the dialog host uses it: muted `text-sm` links split
/// by 14px chevrons (`gap-1.5`), the last crumb the current page
/// (`text-foreground`). Links turn `text-foreground` on hover.
#[derive(IntoElement)]
pub struct Breadcrumb {
    id: ElementId,
    crumbs: Vec<SharedString>,
    on_select: Option<CrumbHandler>,
}

impl Breadcrumb {
    pub fn new(
        id: impl Into<ElementId>,
        crumbs: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> Self {
        Self {
            id: id.into(),
            crumbs: crumbs.into_iter().map(Into::into).collect(),
            on_select: None,
        }
    }
    /// A link was clicked: its index (never the last crumb's).
    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Breadcrumb {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let fg = p.get("foreground");
        let last = self.crumbs.len().saturating_sub(1);
        let mut list = text_sm(div())
            .id(self.id)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .min_w(px(0.))
            .text_color(muted);
        for (index, crumb) in self.crumbs.into_iter().enumerate() {
            if index == last {
                list = list.child(div().text_color(fg).child(crumb));
                break;
            }
            let on_select = self.on_select.clone();
            list = list
                .child(
                    div()
                        .id(("crumb", index))
                        .cursor_pointer()
                        .hover(move |s| s.text_color(fg))
                        .when_some(on_select, |el, f| {
                            el.on_click(move |_, w, cx| f(index, w, cx))
                        })
                        .child(crumb),
                )
                .child(icon("chevron-right", 14., muted));
        }
        list
    }
}

// ---------------------------------------------------------------- Item

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ItemVariant {
    #[default]
    Default,
    Outline,
    Muted,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ItemSize {
    #[default]
    Default,
    Sm,
    Xs,
}

/// `item.tsx`: a row with media, a title and description, actions on the
/// right, and footers that wrap onto their own lines below.
#[derive(IntoElement)]
pub struct Item {
    variant: ItemVariant,
    size: ItemSize,
    media: Option<SharedString>,
    title: Option<SharedString>,
    description: Option<SharedString>,
    actions: Vec<AnyElement>,
    footers: Vec<AnyElement>,
}

impl Default for Item {
    fn default() -> Self {
        Self::new()
    }
}

impl Item {
    pub fn new() -> Self {
        Self {
            variant: ItemVariant::Default,
            size: ItemSize::Default,
            media: None,
            title: None,
            description: None,
            actions: Vec::new(),
            footers: Vec::new(),
        }
    }
    pub fn variant(mut self, variant: ItemVariant) -> Self {
        self.variant = variant;
        self
    }
    pub fn size(mut self, size: ItemSize) -> Self {
        self.size = size;
        self
    }
    /// `ItemMedia variant="icon"`: a 16px icon.
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self {
        self.media = Some(name.into());
        self
    }
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }
    /// `ItemActions` (`gap-2`).
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }
    /// `ItemFooter`: a full-width row below.
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footers.push(footer.into_any_element());
        self
    }
}

impl RenderOnce for Item {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let (gap, px_, py_) = match self.size {
            ItemSize::Default | ItemSize::Sm => (10., 12., 10.),
            ItemSize::Xs => (8., 10., 8.),
        };
        let has_description = self.description.is_some();
        let fg = p.get("foreground");
        let media = self.media.map(|name| {
            // `translate-y-0.5 self-start` beside a description.
            div()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .when(has_description, |el| el.self_start().mt(px(2.)))
                .child(icon(&name, 16., fg))
        });
        let xs = self.size == ItemSize::Xs;
        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .gap(px(if xs { 0. } else { 4. }))
            .children(self.title.map(|title| {
                // `text-sm leading-snug font-medium line-clamp-1`.
                div()
                    .text_size(px(text::SM))
                    .line_height(px(text::SM * 1.375))
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .child(title)
            }))
            .children(self.description.map(|d| {
                // `text-sm leading-normal`, muted.
                let size = if xs { text::XS } else { text::SM };
                div()
                    .text_size(px(size))
                    .line_height(px(size * 1.5))
                    .text_color(p.get("muted-foreground"))
                    .child(d)
            }));
        let actions = (!self.actions.is_empty()).then(|| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .children(self.actions)
        });
        let row = div()
            .flex()
            .items_center()
            .gap(px(gap))
            .children(media)
            .child(content)
            .children(actions);
        let border = match self.variant {
            ItemVariant::Outline => p.get("border"),
            _ => gpui::transparent_black(),
        };
        text_sm(div())
            .flex()
            .flex_col()
            .w_full()
            .gap(px(gap))
            .px(px(px_))
            .py(px(py_))
            .rounded(radius_lg())
            .border_1()
            .border_color(border)
            .when(self.variant == ItemVariant::Muted, |el| {
                el.bg(p.alpha("muted", 50.))
            })
            .child(row)
            .children(self.footers.into_iter().map(|f| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(f)
            }))
    }
}

/// The approval card's field list (`dl`, `grid-cols-[auto_minmax(0,1fr)]
/// gap-x-3 gap-y-1 text-xs`): muted names, monospace values. Values are
/// expected to fit on one line; a wrapped value would leave its name
/// out of line with it.
pub fn field_list(fields: &[(SharedString, SharedString)], cx: &App) -> Div {
    let p = theme(cx).palette();
    let column = || div().flex().flex_col().gap(px(4.));
    // 13px text sits 1px low in GPUI.
    text_xs(div())
        .relative()
        .top(px(-1.))
        .flex()
        .w_full()
        .gap(px(12.))
        .child(
            column()
                .flex_none()
                .text_color(p.get("muted-foreground"))
                .children(fields.iter().map(|(name, _)| div().child(name.clone()))),
        )
        .child(
            column()
                .flex_1()
                .min_w(px(0.))
                .font_family(MONO)
                .children(fields.iter().map(|(_, value)| div().child(value.clone()))),
        )
}

/// `font-mono` (`ui-monospace`, Consolas on Windows).
pub const MONO: &str = "Consolas";

// ---------------------------------------------------------------- InputOtp

/// Which characters a code accepts (`REGEXP_ONLY_DIGITS`,
/// `REGEXP_ONLY_DIGITS_AND_CHARS`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OtpPattern {
    #[default]
    Digits,
    DigitsAndChars,
}

impl OtpPattern {
    fn accepts(self, c: char) -> bool {
        match self {
            OtpPattern::Digits => c.is_ascii_digit(),
            OtpPattern::DigitsAndChars => c.is_ascii_alphanumeric(),
        }
    }
}

type OtpHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// The value of an [`InputOtp`]. Type, paste (Ctrl+V) and Backspace edit it
/// from the end, as `input-otp` does with its caret kept at the end.
pub struct OtpState {
    value: String,
    length: usize,
    pattern: OtpPattern,
    focus: FocusHandle,
    on_change: Option<OtpHandler>,
    on_complete: Option<OtpHandler>,
}

impl OtpState {
    pub fn new(length: usize, pattern: OtpPattern, cx: &mut Context<Self>) -> Self {
        Self {
            value: String::new(),
            length,
            pattern,
            focus: cx.focus_handle().tab_stop(true),
            on_change: None,
            on_complete: None,
        }
    }
    pub fn value(&self) -> &str {
        &self.value
    }
    pub fn set_value(&mut self, value: &str) {
        self.value = self.accepted(value);
    }
    /// The leading characters of `text` the pattern accepts, up to the length.
    fn accepted(&self, text: &str) -> String {
        text.chars()
            .filter(|&c| self.pattern.accepts(c))
            .take(self.length)
            .collect()
    }
    pub fn on_change(&mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) {
        self.on_change = Some(Rc::new(f));
    }
    /// All slots filled.
    pub fn on_complete(&mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) {
        self.on_complete = Some(Rc::new(f));
    }

    fn edit(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        if value == self.value {
            return;
        }
        self.value = value;
        cx.notify();
        let v = self.value.clone();
        if let Some(f) = self.on_change.clone() {
            f(&v, window, cx);
        }
        if v.chars().count() == self.length {
            if let Some(f) = self.on_complete.clone() {
                f(&v, window, cx);
            }
        }
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let k = &e.keystroke;
        let mut value = self.value.clone();
        if k.key == "backspace" {
            value.pop();
        } else if k.modifiers.control && k.key == "v" {
            let pasted = cx
                .read_from_clipboard()
                .and_then(|c| c.text())
                .unwrap_or_default();
            value = self.accepted(pasted.trim());
        } else if let Some(c) = k
            .key_char
            .as_deref()
            .and_then(|s| s.chars().next())
            .filter(|_| !k.modifiers.control && !k.modifiers.alt)
        {
            if !self.pattern.accepts(c) || value.chars().count() >= self.length {
                return false;
            }
            value.push(c);
        } else {
            return false;
        }
        self.edit(value, window, cx);
        true
    }
}

impl Focusable for OtpState {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// `input-otp.tsx`: joined `size-8` slots (`border-y border-r`, the first
/// `border-l rounded-l-lg`, the last `rounded-r-lg`) in groups split by a
/// minus. The slot the next character goes to is `data-active` while the
/// field is focused: `border-ring ring-3 ring-ring/50`, with a blinking
/// caret while empty.
#[derive(IntoElement)]
pub struct InputOtp {
    id: ElementId,
    state: Entity<OtpState>,
    groups: Vec<usize>,
    masked: bool,
    large: bool,
}

impl InputOtp {
    pub fn new(id: impl Into<ElementId>, state: &Entity<OtpState>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            groups: Vec::new(),
            masked: false,
            large: false,
        }
    }
    /// Slots per group, a separator between groups (default: one group).
    pub fn groups(mut self, groups: impl Into<Vec<usize>>) -> Self {
        self.groups = groups.into();
        self
    }
    /// Draws `•` for each character (the lock code).
    pub fn masked(mut self) -> Self {
        self.masked = true;
        self
    }
    /// `size-10 text-base` slots (the lock code).
    pub fn large(mut self) -> Self {
        self.large = true;
        self
    }
}

impl RenderOnce for InputOtp {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let dark = t.is_dark();
        let p = t.palette().clone();
        let s = self.state.read(cx);
        let length = s.length;
        let chars: Vec<char> = s.value.chars().collect();
        let focus = s.focus.clone();
        let focused = focus.is_focused(window);
        let active = focused.then(|| chars.len().min(length.saturating_sub(1)));
        let groups = if self.groups.is_empty() {
            vec![length]
        } else {
            self.groups
        };
        let size = if self.large { 40. } else { 32. };
        let r = radius_lg();
        let zero = px(0.);
        let mut row = div().flex().items_center();
        let mut index = 0;
        for (g, count) in groups.iter().enumerate() {
            if g > 0 {
                row = row.child(div().flex().items_center().child(icon(
                    "minus",
                    16.,
                    p.get("foreground"),
                )));
            }
            let mut group = div().flex().items_center();
            for k in 0..*count {
                let first = k == 0;
                let last = k + 1 == *count;
                let is_active = active == Some(index);
                let ch = chars.get(index).map(|&c| {
                    if self.masked {
                        SharedString::from("•")
                    } else {
                        SharedString::from(c.to_string())
                    }
                });
                let caret = (is_active && ch.is_none()).then(|| {
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .w(px(1.))
                                .h(px(16.))
                                .bg(p.get("foreground"))
                                .with_animation(
                                    "otp-caret",
                                    Animation::new(Duration::from_millis(1250))
                                        .repeat()
                                        .with_max_fps(crate::components::SLOW_LOOP_FPS),
                                    |el, t| el.opacity(caret_opacity(t)),
                                ),
                        )
                });
                let ring = is_active.then(|| {
                    corners(
                        div()
                            .absolute()
                            .top(px(-4.))
                            .left(px(-4.))
                            .right(px(-4.))
                            .bottom(px(-4.))
                            .border(px(3.))
                            .border_color(p.get("ring/50")),
                        if first { r + px(3.) } else { px(3.) },
                        if last { r + px(3.) } else { px(3.) },
                        if last { r + px(3.) } else { px(3.) },
                        if first { r + px(3.) } else { px(3.) },
                    )
                });
                let slot = corners(
                    div()
                        .relative()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(size))
                        .text_size(px(if self.large { text::BASE } else { text::SM }))
                        .line_height(px(if self.large {
                            text::BASE_LINE
                        } else {
                            text::SM_LINE
                        }))
                        .border_t_1()
                        .border_b_1()
                        .border_r_1()
                        .when(first, |el| el.border_l_1())
                        .border_color(if is_active {
                            p.get("ring")
                        } else {
                            p.get("input")
                        })
                        .when(dark, |el| el.bg(p.alpha("input", 30.))),
                    if first { r } else { zero },
                    if last { r } else { zero },
                    if last { r } else { zero },
                    if first { r } else { zero },
                )
                .children(ch)
                .children(caret)
                .children(ring);
                group = group.child(slot);
                index += 1;
            }
            row = row.child(group);
        }
        let state = self.state.clone();
        let click = focus.clone();
        div()
            .id(self.id)
            .flex()
            .track_focus(&focus)
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                click.focus(window, cx);
            })
            .on_key_down(move |e: &KeyDownEvent, window, cx| {
                if state.update(cx, |s, cx| s.key(e, window, cx)) {
                    cx.stop_propagation();
                }
            })
            .child(row)
    }
}

/// `animate-caret-blink` (1.25s, ease-out): keyframes 0%, 70%, 100% at
/// opacity 1 and 20%, 50% at 0.
fn caret_opacity(t: f32) -> f32 {
    const EASE_OUT: (f32, f32, f32, f32) = (0., 0., 0.58, 1.);
    match t {
        t if t < 0.2 => 1. - cubic_bezier(EASE_OUT, t / 0.2),
        t if t < 0.5 => 0.,
        t if t < 0.7 => cubic_bezier(EASE_OUT, (t - 0.5) / 0.2),
        _ => 1.,
    }
}

/// Focuses `state`'s field (`autoFocus`).
pub fn focus_otp(state: &Entity<OtpState>, window: &mut Window, cx: &mut App) {
    let focus = state.read(cx).focus.clone();
    focus.focus(window, cx);
}
