//! Text fields on gpui-component's editor (typing, selection, IME,
//! clipboard). Its medium size already matches `input.tsx` / `textarea.tsx`
//! (`h-8`, `px-2.5`, `py-2`, `text-sm`, `rounded-lg border-input`), so only
//! VRCX-0's backgrounds are set here. Create the state once per field and keep
//! it in the view.

use gpui::{
    div, prelude::*, px, AnyElement, App, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    SharedString, Window,
};
use gpui_component::input::{Input, InputState, Textarea, TextareaState};

use crate::components::{icon, Ring};
use crate::theme::{radius_lg, theme};

/// State for a one-line field.
pub fn input_state(
    placeholder: &str,
    value: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let placeholder = placeholder.to_string();
    let value = value.to_string();
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    })
}

/// State for a multi-line field.
pub fn textarea_state(
    placeholder: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextareaState> {
    let placeholder = placeholder.to_string();
    cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder(placeholder)
            .auto_grow(2, 8)
    })
}

/// `bg-transparent`, dark `bg-input/30`; disabled `bg-input/50` (dark `/80`).
/// A disabled field is also `opacity-50` as a whole: the editor dims its
/// text, so the background and border are halved here.
fn field_bg(disabled: bool, cx: &App) -> Hsla {
    let t = theme(cx);
    let p = t.palette();
    let mut bg = match (disabled, t.is_dark()) {
        (true, true) => p.get("input/80"),
        (true, false) => p.get("input/50"),
        (false, true) => p.get("input/30"),
        (false, false) => gpui::transparent_black(),
    };
    if disabled {
        bg.a *= 0.5;
    }
    bg
}

fn field_border(disabled: bool, focused: bool, cx: &App) -> Hsla {
    let p = theme(cx).palette();
    if focused {
        p.get("ring")
    } else {
        p.alpha("input", if disabled { 50. } else { 100. })
    }
}

/// The ring a text field shows while it has focus. A text field matches
/// `:focus-visible` on any focus, mouse included, so this is not
/// keyboard-only like the buttons' ring.
fn ring_frame(
    focus: &FocusHandle,
    width: Option<f32>,
    window: &Window,
    cx: &App,
) -> (gpui::Div, bool) {
    let focused = focus.is_focused(window);
    let frame = div()
        .relative()
        .when(focused, |el| {
            el.child(Ring::standard(theme(cx).palette()).outline_around(radius_lg()))
        })
        .map(|el| match width {
            Some(w) => el.w(px(w)),
            None => el.w_full(),
        });
    (frame, focused)
}

/// `input.tsx`, and `input-group.tsx` when given a prefix or suffix
/// (`InputGroupAddon` inline-start / inline-end).
#[derive(IntoElement)]
pub struct TextInput {
    state: Entity<InputState>,
    width: Option<f32>,
    disabled: bool,
    invalid: bool,
    prefix: Option<AnyElement>,
    suffix: Option<AnyElement>,
    fill: Option<(Hsla, Hsla)>,
}

impl TextInput {
    pub fn new(state: &Entity<InputState>) -> Self {
        Self {
            state: state.clone(),
            width: None,
            disabled: false,
            invalid: false,
            prefix: None,
            suffix: None,
            fill: None,
        }
    }
    /// Background and border instead of the field's own (an `InputGroup`
    /// restyled by its parent, e.g. the command list's `bg-input/30
    /// border-input/30`).
    pub fn fill(mut self, background: Hsla, border: Hsla) -> Self {
        self.fill = Some((background, border));
        self
    }
    /// Fixed width; full width when not set.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// `aria-invalid`: destructive border and ring, shown without focus too.
    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }
    /// Addon before the text: an icon ([`addon_icon`]) or [`addon_text`].
    pub fn prefix(mut self, prefix: impl IntoElement) -> Self {
        self.prefix = Some(prefix.into_any_element());
        self
    }
    /// Addon after the text, usually an `InputGroupButton`
    /// (`Button` with `ButtonSize::IconXs`).
    pub fn suffix(mut self, suffix: impl IntoElement) -> Self {
        self.suffix = Some(suffix.into_any_element());
        self
    }
}

impl RenderOnce for TextInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // A disabled field is out of the Tab order, as on the web.
        let focus = self
            .state
            .read(cx)
            .focus_handle(cx)
            .tab_stop(!self.disabled);
        let t = theme(cx);
        let p = t.palette();
        let dark = t.is_dark();
        let focused = focus.is_focused(window);
        // aria-invalid:border-destructive ring-3 ring-destructive/20,
        // dark: border-destructive/50 ring-destructive/40
        let (border, ring) = if self.invalid {
            let ring = p.alpha("destructive", if dark { 40. } else { 20. });
            (
                p.alpha("destructive", if dark { 50. } else { 100. }),
                Some(Ring::Outer { border: ring, ring }),
            )
        } else if focused {
            (p.get("ring"), Some(Ring::standard(p)))
        } else {
            (field_border(self.disabled, false, cx), None)
        };
        let (bg, border) = match self.fill {
            Some((bg, idle)) if !focused && !self.invalid => (bg, idle),
            Some((bg, _)) => (bg, border),
            None => (field_bg(self.disabled, cx), border),
        };
        let mut input = Input::new(&self.state)
            .disabled(self.disabled)
            .focus_bordered(false)
            .w_full()
            .bg(bg)
            .border_color(border);
        // An invalid field's text takes the field's `text-destructive`.
        if self.invalid {
            input = input.text_color(p.get("destructive"));
        }
        // Addon `pl-2`, then the control's `pl-1.5` (the editor's 6px gap).
        if let Some(prefix) = self.prefix {
            input = input.prefix(prefix).pl(px(8.));
        }
        // The editor keeps `pr-2.5` with a suffix; the addon's `pr-2` and
        // the button's `-mr-[0.3rem]` leave the button 3.2px from the border.
        if let Some(suffix) = self.suffix {
            input = input.suffix(div().mr(px(-6.8)).child(suffix));
        }
        div()
            .relative()
            .map(|el| match self.width {
                Some(w) => el.w(px(w)),
                None => el.w_full(),
            })
            .when_some(ring, |el, ring| el.child(ring.outline_around(radius_lg())))
            .child(input)
    }
}

/// `InputGroupAddon` holding an icon: `text-muted-foreground`, `size-4`.
pub fn addon_icon(name: &str, cx: &App) -> gpui::Svg {
    icon(name, 16., theme(cx).palette().get("muted-foreground"))
}

/// `InputGroupText`: `text-sm font-medium text-muted-foreground`.
pub fn addon_text(text: impl Into<SharedString>, cx: &App) -> gpui::Div {
    div()
        .text_size(px(crate::theme::text::SM))
        .line_height(px(crate::theme::text::SM_LINE))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme(cx).palette().get("muted-foreground"))
        .child(text.into())
}

/// `input.tsx`.
pub fn text_input(
    state: &Entity<InputState>,
    width: Option<f32>,
    disabled: bool,
    _window: &Window,
    _cx: &App,
) -> TextInput {
    let input = TextInput::new(state).disabled(disabled);
    match width {
        Some(w) => input.width(w),
        None => input,
    }
}

/// `textarea.tsx`: `min-h-16`.
pub fn text_area(state: &Entity<TextareaState>, window: &Window, cx: &App) -> impl IntoElement {
    let (frame, focused) = ring_frame(&state.read(cx).focus_handle(cx), None, window, cx);
    frame.child(
        Textarea::new(state)
            .w_full()
            .min_h(px(64.))
            .bg(field_bg(false, cx))
            .border_color(field_border(false, focused, cx)),
    )
}
