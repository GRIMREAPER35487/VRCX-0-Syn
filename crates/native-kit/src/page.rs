//! Page layout and toolbar pieces shared by every screen:
//! `src/components/layout/PageScaffold.tsx` and `ToolbarControls.tsx`.
//!
//! The slots (`page_toolbar`, `toolbar_views`, …) are plain divs to add
//! children to; the controls are elements. Menus and popovers take their
//! triggers from here ([`toolbar_filter_trigger`], [`toolbar_menu_trigger`],
//! [`search_scope_trigger`]) so that a page builds the content itself.

use std::rc::Rc;

use crate::scale::px;
use gpui::{
    div, prelude::*, AnyElement, App, ClickEvent, Context, Div, ElementId, Entity, FontWeight,
    Hsla, SharedString, Stateful, Window,
};
use gpui_component::input::{InputEvent, InputState};

use crate::components::{
    icon, spinner_sized, text_sm, text_xs, Button, ButtonSize, ButtonVariant, Expandable, Tabs,
    ToggleGroup, ToggleGroupVariant,
};
use crate::extras::Toggle;
use crate::i18n::{t, t_count};
use crate::input::{addon_icon, input_state, TextInput};
use crate::layout::{user_facing_error, Empty, EmptyVariant};
use crate::overlay::{Align, DropdownMenu, Tipped, Tooltip};
use crate::theme::{radius_lg, text, theme};

/// Tailwind's `sm` breakpoint (`min-width: 40rem`).
pub const SM: f32 = 640.;
/// Tailwind's `md` breakpoint (`min-width: 48rem`).
pub const MD: f32 = 768.;

/// Whether the window is at least `breakpoint` wide (`sm:` / `md:` classes
/// follow the viewport, not the element).
pub fn at_least(breakpoint: f32, window: &Window) -> bool {
    window.viewport_size().width >= px(breakpoint)
}

// ------------------------------------------------------------ PageScaffold

/// `PageScaffold`: `flex h-full min-h-0 min-w-0 flex-col overflow-hidden`,
/// `p-4` (`p-3` when `embedded`). Chain `.pb_0()` for `flushBottom`.
pub fn page_scaffold(embedded: bool) -> Div {
    div()
        .flex()
        .flex_col()
        .size_full()
        .min_h_0()
        .min_w_0()
        .overflow_hidden()
        .p(px(if embedded { 12. } else { 16. }))
}

/// `PageToolbar`: `flex shrink-0 flex-col gap-2` and the
/// `vrcx-0-page-toolbar` class's `margin-bottom: 0.5rem`.
pub fn page_toolbar() -> Div {
    div().flex().flex_col().flex_none().gap(px(8.)).mb(px(8.))
}

/// `PageHeader`: `flex flex-col gap-1 p-1.5`.
pub fn page_header() -> Div {
    div().flex().flex_col().gap(px(4.)).p(px(6.))
}

/// `PageTitle`: `text-base leading-5 font-medium text-foreground`.
pub fn page_title(title: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(px(text::BASE))
        .line_height(px(20.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme(cx).palette().get("foreground"))
        .child(title.into())
}

/// `PageDescription`: `text-content-secondary text-sm`.
pub fn page_description(description: impl Into<SharedString>, cx: &App) -> Div {
    text_sm(div())
        .text_color(theme(cx).palette().get("content-secondary"))
        .child(description.into())
}

/// `PageToolbarRow`: `flex min-w-0 flex-wrap items-center gap-2`.
pub fn page_toolbar_row() -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .min_w_0()
        .gap(px(8.))
}

/// `PageBackButton`: a ghost `sm` button, `h-8 gap-1.5 px-1.5 -ml-1`,
/// muted until hovered, an arrow-left icon and the label.
pub fn page_back_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let p = theme(cx).palette();
    div().flex().flex_none().ml(px(-4.)).min_w_0().child(
        Button::new(id, label)
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .geometry(32., 6., 6.)
            .icon("arrow-left")
            .text_color(p.get("muted-foreground"))
            .hover_text_color(p.get("foreground"))
            .on_click(on_click),
    )
}

/// `PageBody`: `flex min-h-0 flex-1 flex-col gap-3 overflow-hidden`.
pub fn page_body() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(px(12.))
        .overflow_hidden()
}

/// `PageFooter`: `text-content-tertiary flex shrink-0 flex-col gap-3
/// tabular-nums`, a row with the ends apart from `md` up.
pub fn page_footer(window: &Window, cx: &App) -> Div {
    let el = div()
        .flex()
        .flex_none()
        .gap(px(12.))
        .font_features(crate::theme::text_features(&["tnum"]))
        .text_color(theme(cx).palette().get("content-tertiary"));
    if at_least(MD, window) {
        el.flex_row().items_center().justify_between()
    } else {
        el.flex_col()
    }
}

/// `EmptyState` (also imported as `AppEmptyState`): an [`Empty`] of the
/// given variant whose description goes through `userFacingErrorMessage`
/// (internal errors read `common.error.failed_to_load_data`).
pub fn empty_state(
    title: impl Into<SharedString>,
    description: Option<&str>,
    variant: EmptyVariant,
    cx: &App,
) -> Empty {
    let empty = Empty::new(title).variant(variant);
    match description {
        Some(text) => empty.description(user_facing_error(
            text,
            &t("common.error.failed_to_load_data", cx),
        )),
        None => empty,
    }
}

/// `LoadingState`: an [`empty_state`] with no title holding a spinner and
/// the label (`text-muted-foreground flex items-center gap-2`).
pub fn loading_state(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    variant: EmptyVariant,
    cx: &App,
) -> Empty {
    let muted = theme(cx).palette().get("muted-foreground");
    Empty::new("").variant(variant).child(
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_color(muted)
            .child(spinner_sized(id, 16., muted))
            .child(label.into()),
    )
}

// ------------------------------------------------------------ Toolbar slots

/// `ToolbarViews`: `flex flex-auto items-center gap-2` (tabs, segments,
/// search on the left).
pub fn toolbar_views() -> Div {
    div()
        .flex()
        .flex_auto()
        .items_center()
        .min_w_0()
        .gap(px(8.))
}

/// `ToolbarActions`: `flex shrink-0 items-center gap-2` (buttons on the
/// right).
pub fn toolbar_actions() -> Div {
    div().flex().flex_none().items_center().gap(px(8.))
}

/// `ToolbarStatus`: `text-content-tertiary text-xs`.
pub fn toolbar_status(status: impl Into<SharedString>, cx: &App) -> Div {
    text_xs(div())
        .text_color(theme(cx).palette().get("content-tertiary"))
        .child(status.into())
}

// ------------------------------------------------------------ Search

type Callback = Rc<dyn Fn(&mut Window, &mut App)>;
type PressedHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type PickHandler = Rc<dyn Fn(Vec<usize>, &mut Window, &mut App)>;

/// The field state for a [`ToolbarSearch`]: placeholder `placeholder`, or
/// `common.actions.search`.
pub fn toolbar_search_state(
    placeholder: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let placeholder = match placeholder {
        Some(text) => text.to_string(),
        None => t("common.actions.search", cx).to_string(),
    };
    input_state(&placeholder, "", window, cx)
}

/// Calls `commit` with the trimmed text on Enter and, unless
/// `commit_on_blur` is false, when the field loses focus (`ToolbarSearch`'s
/// `onCommit`). Keep the subscription in the view.
pub fn on_search_commit<V: 'static>(
    state: &Entity<InputState>,
    commit_on_blur: bool,
    window: &mut Window,
    cx: &mut Context<V>,
    commit: impl Fn(&mut V, String, &mut Window, &mut Context<V>) + 'static,
) -> gpui::Subscription {
    cx.subscribe_in(
        state,
        window,
        move |view, input, event: &InputEvent, window, cx| {
            let commit_now = match event {
                // An Enter that ends an IME composition is not a commit.
                InputEvent::PressEnter { .. } => !input.read(cx).is_composing(),
                InputEvent::Blur => commit_on_blur,
                _ => false,
            };
            if commit_now {
                let text = input.read(cx).value().trim().to_string();
                commit(view, text, window, cx);
            }
        },
    )
}

/// `ToolbarSearch`: a `w-40 sm:w-64` search field on the toolbar surface
/// (`vrcx-0-toolbar-control`), a search icon, and a clear button once it
/// has text, then `trailing` (scope and date-range triggers). The clear
/// button empties the field and calls [`on_clear`](Self::on_clear), or
/// without one raises `InputEvent::Change` (setting the text alone does
/// not).
#[derive(IntoElement)]
pub struct ToolbarSearch {
    id: ElementId,
    state: Entity<InputState>,
    disabled: bool,
    width: Option<f32>,
    trailing: Vec<AnyElement>,
    on_clear: Option<Callback>,
}

impl ToolbarSearch {
    pub fn new(id: impl Into<ElementId>, state: &Entity<InputState>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            disabled: false,
            width: None,
            trailing: Vec::new(),
            on_clear: None,
        }
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// A width other than `w-40 sm:w-64` (a page's `className`).
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// Controls after the clear button (`trailing`).
    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing.push(element.into_any_element());
        self
    }
    pub fn on_clear(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_clear = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for ToolbarSearch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette();
        let width = self
            .width
            .unwrap_or(if at_least(SM, window) { 256. } else { 160. });
        let has_value = !self.state.read(cx).value().is_empty();
        let mut field = TextInput::new(&self.state)
            .width(width)
            .disabled(self.disabled)
            .fill(p.get("surface-interactive"), gpui::transparent_black())
            .hover_fill(p.get("surface-interactive-hover"))
            .prefix(addon_icon("search", cx));
        if has_value || !self.trailing.is_empty() {
            let state = self.state.clone();
            let on_clear = self.on_clear.clone();
            let clear = has_value.then(|| {
                Button::new((self.id.clone(), "clear"), "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconXs)
                    .icon("x")
                    .title(t("common.actions.clear", cx))
                    .disabled(self.disabled)
                    .on_click(move |_, window, cx| {
                        state.update(cx, |s, cx| {
                            s.set_value("", window, cx);
                            if on_clear.is_none() {
                                cx.emit(InputEvent::Change);
                            }
                        });
                        if let Some(f) = &on_clear {
                            f(window, cx);
                        }
                    })
            });
            field = field.suffix(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .children(clear)
                    .children(self.trailing),
            );
        }
        div().id(self.id).flex_none().child(field)
    }
}

/// `toolbarSearchScopeTrigger`: an `icon-xs` button inside the search field,
/// `secondary` while the scope is narrowed, with a tooltip. Hand it to the
/// popover or menu that picks the scope.
pub fn search_scope_trigger(
    id: impl Into<ElementId>,
    icon_name: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
) -> Tipped<Button> {
    let id = id.into();
    Tipped::new(
        (id.clone(), "tip"),
        Button::new(id, "")
            .variant(if active {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Ghost
            })
            .size(ButtonSize::IconXs)
            .icon(icon_name),
        label,
    )
}

/// `toolbarSearchDateRangeTrigger`: [`search_scope_trigger`] with the
/// calendar-range icon.
pub fn search_date_range_trigger(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
) -> Tipped<Button> {
    search_scope_trigger(id, "calendar-range", label, active)
}

// ------------------------------------------------------------ Views

/// One `ToolbarSegmentOption`: label, optional icon and count, and
/// `dimmed` (half opacity until hovered or active, tabs only).
#[derive(Clone, Default)]
pub struct SegmentOption {
    pub label: SharedString,
    pub icon: Option<SharedString>,
    pub count: Option<usize>,
    pub dimmed: bool,
}

impl SegmentOption {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            ..Self::default()
        }
    }
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self {
        self.icon = Some(name.into());
        self
    }
    pub fn count(mut self, count: usize) -> Self {
        self.count = Some(count);
        self
    }
    pub fn dimmed(mut self, dimmed: bool) -> Self {
        self.dimmed = dimmed;
        self
    }
}

/// `ToolbarTabs`: the kit's [`Tabs`] with each option's icon, count and
/// dimming.
pub fn toolbar_tabs(
    id: impl Into<ElementId>,
    options: &[SegmentOption],
    selected: usize,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Tabs {
    Tabs::new(id, options.iter().map(|o| o.label.clone()))
        .icons(options.iter().map(|o| o.icon.clone().unwrap_or_default()))
        .counts(options.iter().map(|o| o.count))
        .dimmed(options.iter().map(|o| o.dimmed))
        .selected(selected)
        .on_select(on_select)
}

/// `ToolbarSegmented`: an outline [`ToggleGroup`] with separators, one item
/// always selected; `icon_only` shows each label as a tooltip instead.
pub fn toolbar_segmented(
    id: impl Into<ElementId>,
    options: &[SegmentOption],
    selected: Option<usize>,
    icon_only: bool,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> ToggleGroup {
    let group = ToggleGroup::new(id, options.iter().map(|o| o.label.clone()))
        .variant(ToggleGroupVariant::Outline)
        .separators()
        .icons(options.iter().map(|o| o.icon.clone().unwrap_or_default()))
        .counts(options.iter().map(|o| o.count))
        .selected(selected)
        .on_select(on_select);
    if icon_only {
        group.icon_only()
    } else {
        group
    }
}

/// `ToolbarFilterChips`' leading chip (`leading`): an icon-only chip drawn
/// filled (`fill-current`), shown while pressed; clicking it turns it off.
pub struct LeadingChip {
    pub label: SharedString,
    /// A filled drawing, e.g. `star-filled`.
    pub icon: SharedString,
    pub pressed: bool,
    pub disabled: bool,
    pub on_pressed_change: PressedHandler,
}

/// `ToolbarFilterChips`: the active filters as pressed chips (a `default`
/// toggle group, `gap-0.5`, scrolling sideways). Clicking a chip drops it;
/// `on_change` gets the indices left, and an empty list when every option
/// would be left (all selected means no filter). Nothing is drawn when no
/// chip is pressed.
#[derive(IntoElement)]
pub struct ToolbarFilterChips {
    id: ElementId,
    options: Vec<SharedString>,
    value: Vec<usize>,
    leading: Option<LeadingChip>,
    on_change: Option<PickHandler>,
}

impl ToolbarFilterChips {
    pub fn new(
        id: impl Into<ElementId>,
        options: impl IntoIterator<Item = impl Into<SharedString>>,
        value: impl IntoIterator<Item = usize>,
    ) -> Self {
        Self {
            id: id.into(),
            options: options.into_iter().map(Into::into).collect(),
            value: value.into_iter().collect(),
            leading: None,
            on_change: None,
        }
    }
    pub fn leading(mut self, chip: LeadingChip) -> Self {
        self.leading = Some(chip);
        self
    }
    pub fn on_change(mut self, f: impl Fn(Vec<usize>, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

/// Chip look of `toggle.tsx` default variant, pressed: `h-8 min-w-8
/// px-[7px] rounded-lg bg-input/64` (dark `bg-input`).
fn chip(id: ElementId, cx: &App) -> Stateful<Div> {
    let t = theme(cx);
    let p = t.palette();
    let bg = if t.is_dark() {
        p.get("input")
    } else {
        p.alpha("input", 64.)
    };
    text_sm(div())
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .h(px(32.))
        .min_w(px(32.))
        .px(px(7.))
        .rounded(radius_lg())
        .border_1()
        .border_color(gpui::transparent_black())
        .bg(bg)
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .text_color(p.get("foreground"))
        .cursor_pointer()
}

impl RenderOnce for ToolbarFilterChips {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let leading_pressed = self.leading.as_ref().is_some_and(|l| l.pressed);
        let visible: Vec<usize> = (0..self.options.len())
            .filter(|i| self.value.contains(i))
            .collect();
        if !leading_pressed && visible.is_empty() {
            return div().into_any_element();
        }
        let fg = theme(cx).palette().get("foreground");
        let total = self.options.len();
        let mut row = div()
            .id(self.id.clone())
            .flex()
            .flex_none()
            .max_w_full()
            .overflow_x_scroll()
            .items_center()
            .gap(px(2.));
        if let Some(leading) = self.leading.filter(|l| l.pressed) {
            let change = leading.on_pressed_change.clone();
            let el = chip((self.id.clone(), "leading").into(), cx)
                .child(icon(&leading.icon, 16., fg).mx(px(-2.)).opacity(0.8))
                .when(leading.disabled, |el| el.opacity(0.64).cursor_default())
                .when(!leading.disabled, |el| {
                    el.on_click(move |_, window, cx| change(false, window, cx))
                });
            row = row.child(Tooltip::new(
                (self.id.clone(), "leading-tip"),
                el,
                leading.label,
            ));
        }
        let value = Rc::new(self.value.clone());
        for i in visible {
            let on_change = self.on_change.clone();
            let value = value.clone();
            row = row.child(
                chip(
                    ElementId::NamedChild(
                        std::sync::Arc::new(self.id.clone()),
                        format!("chip-{i}").into(),
                    ),
                    cx,
                )
                .child(self.options[i].clone())
                .when_some(on_change, |el, f| {
                    el.on_click(move |_, window, cx| {
                        let next: Vec<usize> = value.iter().copied().filter(|&v| v != i).collect();
                        f(collapse_all(next, total), window, cx);
                    })
                }),
            );
        }
        row.into_any_element()
    }
}

/// `ToolbarFilterChips` and the filter menus: picking every option is the
/// same as no filter.
pub fn collapse_all(picked: Vec<usize>, total: usize) -> Vec<usize> {
    if total > 0 && picked.len() == total {
        Vec::new()
    } else {
        picked
    }
}

// ------------------------------------------------------------ Actions

/// `ToolbarToggle`: an icon and label [`Toggle`], muted until hovered or
/// pressed, pressed on `state-pressed-surface`.
pub fn toolbar_toggle(
    id: impl Into<ElementId>,
    icon_name: impl Into<SharedString>,
    label: impl Into<SharedString>,
    pressed: bool,
    on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Toggle {
    Toggle::new(id, label)
        .icon(icon_name)
        .toolbar()
        .pressed(pressed)
        .on_change(on_change)
}

/// `ToolbarIconButton`: an `icon` button with a tooltip, quiet
/// (`vrcx-0-quiet-control`) or, when `active`, on the selected surface; a
/// spinner and disabled while `loading`.
pub fn toolbar_icon_button(
    id: impl Into<ElementId>,
    icon_name: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
    disabled: bool,
    loading: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Tooltip {
    let id = id.into();
    Tooltip::new(
        (id.clone(), "tip"),
        Button::new(id, "")
            .variant(if active {
                ButtonVariant::ToolbarActive
            } else {
                ButtonVariant::Quiet
            })
            .size(ButtonSize::Icon)
            .icon(icon_name)
            .loading(loading)
            .disabled(disabled)
            .on_click(on_click),
        label,
    )
}

/// `ToolbarRefreshButton`: [`toolbar_icon_button`] with refresh-cw and
/// `common.actions.refresh`.
pub fn toolbar_refresh_button(
    id: impl Into<ElementId>,
    loading: bool,
    disabled: bool,
    on_refresh: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Tooltip {
    toolbar_icon_button(
        id,
        "refresh-cw",
        t("common.actions.refresh", cx),
        false,
        disabled,
        loading,
        move |_, window, cx| on_refresh(window, cx),
    )
}

// ------------------------------------------------------------ Menus

/// The quiet icon trigger of `ToolbarMenu`, with its tooltip.
pub fn toolbar_menu_trigger(
    id: impl Into<ElementId>,
    icon_name: impl Into<SharedString>,
    label: impl Into<SharedString>,
) -> Tipped<Button> {
    let id = id.into();
    Tipped::new(
        (id.clone(), "tip"),
        Button::new(id, "")
            .variant(ButtonVariant::Quiet)
            .size(ButtonSize::Icon)
            .icon(icon_name),
        label,
    )
}

/// `ToolbarViewMenu`: settings-2 trigger (`common.actions.view_options`), a
/// `w-72 max-h-96` menu at the trigger's end. Add entries to it.
pub fn toolbar_view_menu(id: impl Into<ElementId>, cx: &App) -> DropdownMenu {
    let id = id.into();
    DropdownMenu::new(
        id.clone(),
        toolbar_menu_trigger(
            (id, "trigger"),
            "settings-2",
            t("common.actions.view_options", cx),
        ),
    )
    .align(Align::End)
    .width(288.)
    .max_height(384.)
}

/// `ToolbarOverflowMenu`: ellipsis trigger (`accessibility.more`), a `w-56
/// max-h-96` menu at the trigger's end.
pub fn toolbar_overflow_menu(id: impl Into<ElementId>, cx: &App) -> DropdownMenu {
    let id = id.into();
    DropdownMenu::new(
        id.clone(),
        toolbar_menu_trigger((id, "trigger"), "ellipsis", t("accessibility.more", cx)),
    )
    .align(Align::End)
    .width(224.)
    .max_height(384.)
}

/// `toolbarFilterTrigger`: an outline toolbar button `min-w-40 max-w-56`,
/// list-filter icon, the label truncated, a chevron; icons in
/// `content-tertiary`.
#[derive(IntoElement)]
pub struct FilterTrigger {
    id: ElementId,
    label: SharedString,
    expanded: bool,
}

impl FilterTrigger {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            expanded: false,
        }
    }
}

impl Expandable for FilterTrigger {
    fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
}

impl RenderOnce for FilterTrigger {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette();
        let tertiary = p.get("content-tertiary");
        let bg = p.get("surface-interactive");
        let hover: Hsla = p.get("surface-interactive-hover");
        text_sm(div())
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .h(px(32.))
            .min_w(px(160.))
            .max_w(px(224.))
            .px(px(8.))
            .rounded(radius_lg())
            .border_1()
            .border_color(gpui::transparent_black())
            .bg(if self.expanded { hover } else { bg })
            .hover(move |s| s.bg(hover))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.get("content-primary"))
            .cursor_pointer()
            .child(icon("list-filter", 16., tertiary))
            .child(div().flex_1().min_w_0().truncate().child(self.label))
            .child(icon("chevron-down", 16., tertiary))
    }
}

/// `ToolbarFilterMenu`: a [`FilterTrigger`] reading `common.filter.label`
/// (`label_count` with the number of active filters) over a `w-64 max-h-96`
/// menu at the trigger's start.
pub fn toolbar_filter_menu(
    id: impl Into<ElementId>,
    active_count: usize,
    cx: &App,
) -> DropdownMenu {
    let id = id.into();
    let label = if active_count > 0 {
        t_count(
            "common.filter.label_count",
            active_count as i64,
            &[("count", active_count.to_string())],
            cx,
        )
    } else {
        t("common.filter.label", cx)
    };
    DropdownMenu::new(id.clone(), FilterTrigger::new((id, "trigger"), label))
        .align(Align::Start)
        .width(256.)
        .max_height(384.)
}

#[cfg(test)]
mod tests {
    use super::collapse_all;

    #[test]
    fn all_options_picked_means_no_filter() {
        assert_eq!(collapse_all(vec![0, 1, 2], 3), Vec::<usize>::new());
        assert_eq!(collapse_all(vec![0, 2], 3), vec![0, 2]);
        assert_eq!(collapse_all(vec![], 0), Vec::<usize>::new());
    }
}
