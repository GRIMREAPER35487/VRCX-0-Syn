//! Text fields on gpui-component's editor (typing, selection, IME,
//! clipboard). Its medium size already matches `input.tsx` / `textarea.tsx`
//! (`h-8`, `px-2.5`, `py-2`, `text-sm`, `rounded-lg border-input`), so only
//! VRCX-0's backgrounds are set here. Create the state once per field and keep
//! it in the view.

use std::cell::Cell;
use std::rc::Rc;

use crate::scale::px;
use gpui::{
    anchored, canvas, deferred, div, prelude::*, Action, AnyElement, App, Bounds, DispatchPhase,
    ElementId, Entity, EntityId, FocusHandle, Focusable, FontWeight, Hsla, KeyDownEvent,
    MouseDownEvent, Pixels, Point, ScrollEvent, SharedString, Size, Window,
};
use gpui_base::input::InputContextMenuCapabilities;
use gpui_component::input::{
    Copy, Cut, Input, InputState, Paste, SelectAll, Textarea, TextareaState,
};
use gpui_component::Sizable as _;

use crate::components::{icon, text_sm, Button, ButtonSize, ButtonVariant, Ring};
use crate::i18n::{on_locale_change, t};
use crate::overlay::ring_shadow_md;
use crate::theme::{radius_lg, radius_md, theme};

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

/// State for an empty one-line field whose placeholder is the translation
/// of `placeholder_key`, also after the app's language changes.
pub fn localized_input_state(
    placeholder_key: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let placeholder = t(placeholder_key, cx);
    cx.new(|cx| {
        on_locale_change(window, cx, move |state: &mut InputState, window, cx| {
            let placeholder = t(placeholder_key, cx);
            state.set_placeholder(placeholder, window, cx);
        });
        InputState::new(window, cx).placeholder(placeholder)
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
    hover_fill: Option<Hsla>,
    compact: Option<(f32, f32, f32)>,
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
            hover_fill: None,
            compact: None,
        }
    }
    /// Background while the pointer is over the field and it is not focused
    /// (`vrcx-0-toolbar-control`: `hover:not(:focus-within)` takes
    /// `surface-interactive-hover`). Goes with [`fill`](Self::fill).
    pub fn hover_fill(mut self, background: Hsla) -> Self {
        self.hover_fill = Some(background);
        self
    }
    /// A smaller field restyled by its parent: `height`, text size and line
    /// height (the side panel's filter: `h-7 text-xs`, 28 / 13 / 18).
    pub fn compact(mut self, height: f32, text: f32, line: f32) -> Self {
        self.compact = Some((height, text, line));
        self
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

/// Key context on every text field's wrapper, so a focused field shows up in
/// `Window::context_stack` (TSX `isTextEntryTarget`).
pub const TEXT_ENTRY_CONTEXT: &str = "TextEntry";

impl RenderOnce for TextInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let slot = text_menu_slot(self.state.entity_id(), window, cx);
        // A disabled field is out of the Tab order, as on the web.
        let focus = self
            .state
            .read(cx)
            .focus_handle(cx)
            .tab_stop(!self.disabled);
        let hover_id = gpui::ElementId::NamedInteger(
            "text-input-hover".into(),
            self.state.entity_id().as_u64(),
        );
        let hovered = window.use_keyed_state(hover_id.clone(), cx, |_, _| false);
        let is_hovered = *hovered.read(cx);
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
            Some((bg, idle)) if !focused && !self.invalid => {
                let bg = match self.hover_fill {
                    Some(hover) if is_hovered && !self.disabled => hover,
                    _ => bg,
                };
                (bg, idle)
            }
            Some((bg, _)) => (bg, border),
            None => (field_bg(self.disabled, cx), border),
        };
        // A disabled input group is `opacity-50` as a whole and its input
        // `opacity-50` again. The editor already halves the frame (above),
        // the addons and the text; the text is halved once more here, to a
        // quarter. (Its placeholder stays at half: the editor takes that
        // colour from the theme on every render.)
        let group_dim = self.disabled && (self.prefix.is_some() || self.suffix.is_some());
        let menu_state = self.state.clone();
        let open_slot = slot.clone();
        let mut input = Input::new(&self.state)
            .context_menu(move |menu, window, cx| {
                let field = menu_state.read(cx);
                let (caps, empty) = (field.context_menu_capabilities(), field.value().is_empty());
                open_text_menu(&open_slot, caps, empty, window, cx);
                menu
            })
            .disabled(self.disabled)
            .focus_bordered(false)
            .w_full()
            .bg(bg)
            .border_color(border)
            .when_some(self.compact, |el, (h, size, line)| {
                el.h(px(h))
                    .text_size(px(size))
                    .line_height(px(line))
                    .rounded(radius_md())
            })
            .when(group_dim && !self.invalid, |el| {
                el.text_color(p.alpha("foreground", 50.))
            });
        // An invalid field's text takes the field's `text-destructive`.
        if self.invalid {
            let fg = p.get("destructive");
            input = input.text_color(if group_dim { fg.opacity(0.5) } else { fg });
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
        let track_hover = self.hover_fill.is_some();
        div()
            .key_context(TEXT_ENTRY_CONTEXT)
            .id(hover_id)
            .relative()
            .when(track_hover, |el| {
                el.on_hover(move |over, _, cx| {
                    hovered.update(cx, |v, cx| {
                        if *v != *over {
                            *v = *over;
                            cx.notify();
                        }
                    });
                })
            })
            .map(|el| match self.width {
                Some(w) => el.w(px(w)),
                None => el.w_full(),
            })
            .when_some(ring, |el, ring| el.child(ring.outline_around(radius_lg())))
            .child(input)
            .children(text_menu(&slot, &focus, window, cx))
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

/// State for [`quiet_text_area`]: one row to start (`rows={1}`), growing
/// with its text (`field-sizing-content`), filled with `value`.
pub fn quiet_textarea_state(
    placeholder: &str,
    value: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextareaState> {
    let placeholder = placeholder.to_string();
    let value = value.to_string();
    cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
            .auto_grow(1, 20)
    })
}

/// `EntityMemoTextarea`'s field: a textarea that reads as text until
/// pointed at (`border-transparent bg-transparent shadow-none`, `hover:bg-
/// (--state-hover-surface)`), `px-2 py-1 text-sm`, sticking out 8px each
/// side (`-mx-2 w-[calc(100%+1rem)]`) so its text lines up with a label
/// above it. Focused, it shows the field ring and border on no fill.
pub fn quiet_text_area(
    state: &Entity<TextareaState>,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let focus = state.read(cx).focus_handle(cx);
    let focused = focus.is_focused(window);
    let p = theme(cx).palette().clone();
    let hover = p.get("state-hover-surface");
    let slot = text_menu_slot(state.entity_id(), window, cx);
    let menu_state = state.clone();
    let open_slot = slot.clone();
    let menu = text_menu(&slot, &focus, window, cx);
    div()
        .key_context(TEXT_ENTRY_CONTEXT)
        .id(("quiet-text-area", state.entity_id().as_u64() as usize))
        .relative()
        .mx(px(-8.))
        .rounded(radius_lg())
        .when(!focused && !disabled, |el| el.hover(move |s| s.bg(hover)))
        .when(focused, |el| {
            el.child(Ring::standard(&p).outline_around(radius_lg()))
        })
        .when(disabled, |el| el.opacity(0.5))
        .children(menu)
        .child(
            Textarea::new(state)
                .context_menu(move |menu, window, cx| {
                    let field = menu_state.read(cx);
                    let (caps, empty) =
                        (field.context_menu_capabilities(), field.value().is_empty());
                    open_text_menu(&open_slot, caps, empty, window, cx);
                    menu
                })
                .disabled(disabled)
                // The small size pads the text 8px across and 2px down;
                // 2px more makes `py-1`.
                .with_size(gpui_component::Size::Small)
                .w_full()
                .min_h(px(0.))
                .py(px(2.))
                .text_size(px(crate::theme::text::SM))
                .bg(gpui::transparent_black())
                .border_color(if focused {
                    p.get("ring")
                } else {
                    gpui::transparent_black()
                }),
        )
}

/// `textarea.tsx`: `min-h-16`.
pub fn text_area(
    state: &Entity<TextareaState>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let focus = state.read(cx).focus_handle(cx);
    let (frame, focused) = ring_frame(&focus, None, window, cx);
    let slot = text_menu_slot(state.entity_id(), window, cx);
    let menu_state = state.clone();
    let open_slot = slot.clone();
    let menu = text_menu(&slot, &focus, window, cx);
    frame.key_context(TEXT_ENTRY_CONTEXT).children(menu).child(
        Textarea::new(state)
            .context_menu(move |menu, window, cx| {
                let field = menu_state.read(cx);
                let (caps, empty) = (field.context_menu_capabilities(), field.value().is_empty());
                open_text_menu(&open_slot, caps, empty, window, cx);
                menu
            })
            .w_full()
            .min_h(px(64.))
            .bg(field_bg(false, cx))
            .border_color(field_border(false, focused, cx)),
    )
}

// ------------------------------------------------------- Right-click menu

/// An open `text-input-context-menu.tsx` menu: where it opened, and what the
/// field allowed then.
#[derive(Clone, Copy)]
struct TextMenu {
    at: Point<Pixels>,
    caps: InputContextMenuCapabilities,
    empty: bool,
    viewport: Size<Pixels>,
}

type MenuSlot = Entity<Option<TextMenu>>;

fn text_menu_slot(field: EntityId, window: &mut Window, cx: &mut App) -> MenuSlot {
    window.use_keyed_state(
        ElementId::NamedInteger("text-menu".into(), field.as_u64()),
        cx,
        |_, _| None,
    )
}

fn close_text_menu(slot: &MenuSlot, cx: &mut App) {
    slot.update(cx, |menu, cx| {
        if menu.take().is_some() {
            cx.notify();
        }
    });
}

/// Opens the menu where the field was right-clicked. The field has already
/// taken focus and moved the caret there unless the click was inside the
/// selection, as the browser does.
fn open_text_menu(
    slot: &MenuSlot,
    caps: InputContextMenuCapabilities,
    empty: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let menu = TextMenu {
        at: window.mouse_position(),
        caps,
        empty,
        viewport: window.viewport_size(),
    };
    slot.update(cx, |slot, cx| {
        *slot = Some(menu);
        cx.notify();
    });
}

/// `text-input-context-menu.tsx`, the menu every `Input` and `Textarea` opens
/// on a right click: Cut, Copy, Paste, Select all, drawn on the page's own
/// palette (`bg-popover rounded-lg p-1 shadow-md ring-1 min-w-32`, rows
/// `rounded-md px-1.5 py-1 text-sm`, hovered `bg-accent`). Copy needs a
/// selection and a field that is not masked; Cut and Paste need an editable
/// field; Select all needs text. The field keeps focus (the menu prevents
/// its mousedown); any key, a press outside, a scroll, a resize, the window
/// losing focus or the field losing focus closes it, and Escape goes no
/// further.
fn text_menu(
    slot: &MenuSlot,
    focus: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let menu = (*slot.read(cx))?;
    if !focus.is_focused(window)
        || !window.is_window_active()
        || window.viewport_size() != menu.viewport
    {
        slot.update(cx, |menu, _| *menu = None);
        return None;
    }
    let p = theme(cx).palette().clone();
    let caps = menu.caps;
    let copyable = caps.is_copyable();
    let editable = caps.is_editable();
    let items: [(&str, bool, Box<dyn Action>); 4] = [
        ("common.actions.cut", editable && copyable, Box::new(Cut)),
        ("common.actions.copy", copyable, Box::new(Copy)),
        ("common.actions.paste", editable, Box::new(Paste)),
        (
            "common.actions.select_all",
            !menu.empty,
            Box::new(SelectAll),
        ),
    ];
    let rows = items
        .into_iter()
        .enumerate()
        .map(|(i, (key, enabled, action))| {
            let slot = slot.clone();
            let focus = focus.clone();
            text_sm(div())
                .id(("text-menu-item", i))
                .flex()
                .w_full()
                .items_center()
                .px(px(6.))
                .py(px(4.))
                .rounded(radius_md())
                .child(t(key, cx))
                .map(|el| {
                    if enabled {
                        let hover_bg = p.get("accent");
                        let hover_fg = p.get("accent-foreground");
                        el.hover(move |s| s.bg(hover_bg).text_color(hover_fg))
                            .on_click(move |_, window, cx| {
                                close_text_menu(&slot, cx);
                                focus.focus(window, cx);
                                window.dispatch_action(action.boxed_clone(), cx);
                            })
                    } else {
                        el.opacity(0.5)
                    }
                })
        });
    let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let watch = {
        let set = bounds.clone();
        let slot = slot.clone();
        canvas(
            move |b, _, _| set.set(b),
            move |_, _, window, _| {
                let on_key = slot.clone();
                window.on_key_event(move |event: &KeyDownEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    close_text_menu(&on_key, cx);
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                    }
                });
                let on_press = slot.clone();
                let inside = bounds.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && !inside.get().contains(&event.position) {
                        close_text_menu(&on_press, cx);
                    }
                });
                let on_scroll = slot;
                window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        close_text_menu(&on_scroll, cx);
                    }
                });
            },
        )
        .absolute()
        .size_full()
    };
    let surface = div()
        .id("text-menu")
        .occlude()
        .relative()
        .flex()
        .flex_col()
        .min_w(px(128.))
        .p(px(4.))
        .rounded(radius_lg())
        .bg(p.get("popover"))
        .text_color(p.get("popover-foreground"))
        .shadow(ring_shadow_md(&p, true))
        // The menu keeps the field's focus: a press on it moves nothing.
        .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
            window.prevent_default()
        })
        .child(watch)
        .children(rows);
    Some(
        deferred(
            anchored()
                .position(menu.at)
                .snap_to_window_with_margin(px(8.))
                .child(surface),
        )
        .with_priority(1)
        .into_any_element(),
    )
}

// ------------------------------------------------------------ SecretInput

/// State for a [`SecretInput`]: a one-line field that starts masked.
pub fn secret_input_state(
    placeholder: &str,
    value: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let placeholder = placeholder.to_string();
    let value = value.to_string();
    cx.new(|cx| {
        InputState::new(window, cx)
            .masked(true)
            .placeholder(placeholder)
            .default_value(value)
    })
}

/// `secret-input.tsx`: an input group whose text is masked until the eye
/// button (`InputGroupButton size="icon-xs"`, ghost, inheriting the addon's
/// `text-muted-foreground`) shows it; the button is labelled and titled
/// `common.actions.show_secret` / `hide_secret`. A masked field keeps its
/// value out of the clipboard (no Copy or Cut in its menu).
#[derive(IntoElement)]
pub struct SecretInput {
    id: ElementId,
    state: Entity<InputState>,
    width: Option<f32>,
    disabled: bool,
}

impl SecretInput {
    /// `state` from [`secret_input_state`].
    pub fn new(id: impl Into<ElementId>, state: &Entity<InputState>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            width: None,
            disabled: false,
        }
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for SecretInput {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let revealed = !self.state.read(cx).context_menu_capabilities().is_masked();
        let label = t(
            if revealed {
                "common.actions.hide_secret"
            } else {
                "common.actions.show_secret"
            },
            cx,
        );
        let state = self.state.clone();
        let toggle = Button::new(self.id, "")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconXs)
            .icon(if revealed { "eye-off" } else { "eye" })
            .text_color(theme(cx).palette().get("muted-foreground"))
            .title(label)
            .disabled(self.disabled)
            .on_click(move |_, window, cx| {
                state.update(cx, |state, cx| state.set_masked(revealed, window, cx));
            });
        let input = TextInput::new(&self.state)
            .disabled(self.disabled)
            .suffix(toggle);
        match self.width {
            Some(w) => input.width(w),
            None => input,
        }
    }
}
