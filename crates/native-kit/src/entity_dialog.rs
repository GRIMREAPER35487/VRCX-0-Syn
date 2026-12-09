//! `components/dialogs/EntityDialogScaffold.tsx`: the pieces every entity
//! dialog (user, world, avatar, group, instance) is built from. The scaffold
//! and its two-column layout, the overview card, the underline tabs and
//! their panels, the "more actions" menu, the raw JSON tab, fact rows and
//! the info grid of label/value blocks.
//!
//! `EntityMemoTextarea` saves through the app and reports failures as a
//! toast, so it lives with the app's entity pieces, not here.

use crate::smooth_scroll::SmoothScroll;
use std::rc::Rc;

use crate::scale::px;
use gpui::{
    canvas, div, prelude::*, AnyElement, App, BoxShadow, ClipboardItem, Div, ElementId, FontWeight,
    Hsla, SharedString, Stateful, Window,
};
use serde_json::Value;

use crate::components::{
    icon, tab_stop, text_sm, text_xs, Activate, Button, ButtonSize, ButtonVariant, Expandable,
    Ring, Roving,
};
use crate::extras::MONO;
use crate::i18n::t;
use crate::images::RemoteImage;
use crate::overlay::{Align, DropdownMenu, MenuEntry, MenuItem, SubMenu, Tipped, Tooltip};
use crate::theme::{mix, radius_lg, radius_md, radius_xl, text, theme, Palette};

/// A tab list's `onValueChange`.
type TabChange = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;

/// `leading-snug` (1.375) at a font size.
fn snug(size: f32) -> gpui::Pixels {
    px(size * 1.375)
}

// ---------------------------------------------------------------- Layout

/// `EntityDialogScaffold`: `flex min-h-0 w-full min-w-0 flex-1 flex-col
/// gap-4`.
pub fn entity_dialog_scaffold() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .min_w_0()
        .gap(px(16.))
}

/// `EntityDialogTwoColumnLayout`: from an 880px window, a `rail` column
/// (`railWidth`, 20rem) beside the content, each scrolling on its own;
/// narrower, the rail sits on top, at most `railMaxHeight` (42vh) tall.
#[derive(IntoElement)]
pub struct EntityDialogTwoColumnLayout {
    id: ElementId,
    rail: AnyElement,
    content: AnyElement,
    rail_width: f32,
    rail_max_height: f32,
}

impl EntityDialogTwoColumnLayout {
    pub fn new(
        id: impl Into<ElementId>,
        rail: impl IntoElement,
        content: impl IntoElement,
    ) -> Self {
        Self {
            id: id.into(),
            rail: rail.into_any_element(),
            content: content.into_any_element(),
            rail_width: 320.,
            rail_max_height: 0.42,
        }
    }
    /// `railWidth` in pixels.
    pub fn rail_width(mut self, width: f32) -> Self {
        self.rail_width = width;
        self
    }
    /// `railMaxHeight` as a share of the window's height (`42vh` is 0.42).
    pub fn rail_max_height(mut self, share: f32) -> Self {
        self.rail_max_height = share;
        self
    }
}

impl RenderOnce for EntityDialogTwoColumnLayout {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let viewport = window.viewport_size();
        let wide = viewport.width >= px(880.);
        let rail = div()
            .id((self.id.clone(), "rail"))
            .min_h_0()
            .min_w_0()
            .p(px(1.))
            .smooth_scroll_y(window, cx)
            .child(self.rail);
        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(self.content);
        let root = div()
            .id(self.id)
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .gap(px(16.))
            .overflow_hidden();
        if wide {
            root.flex_row()
                .child(rail.w(px(self.rail_width)).flex_none())
                .child(content)
        } else {
            root.flex_col()
                .child(
                    rail.flex_none()
                        .max_h(viewport.height * self.rail_max_height),
                )
                .child(content)
        }
    }
}

// ---------------------------------------------------------------- Overview card

/// `EntityOverviewCard`: a small card (`size="sm"`: 12px padding and gaps)
/// with a `ring-stroke-subtle` edge and no shadow; `media` in its header,
/// the children below in a column.
#[derive(IntoElement, Default)]
pub struct EntityOverviewCard {
    media: Option<AnyElement>,
    children: Vec<AnyElement>,
}

impl EntityOverviewCard {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn media(mut self, media: impl IntoElement) -> Self {
        self.media = Some(media.into_any_element());
        self
    }
}

impl ParentElement for EntityOverviewCard {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for EntityOverviewCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette();
        text_sm(div())
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(12.))
            .py(px(12.))
            .rounded(radius_xl())
            .bg(p.get("card"))
            .text_color(p.get("card-foreground"))
            .shadow(vec![ring(p.get("stroke-subtle"))])
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .px(px(12.))
                    .children(self.media),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .px(px(12.))
                    .children(self.children),
            )
    }
}

/// `ring-1` in a colour: a 1px spread shadow, taking no layout space.
fn ring(color: Hsla) -> BoxShadow {
    BoxShadow {
        color,
        offset: gpui::point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(1.),
        inset: false,
    }
}

// ---------------------------------------------------------------- Tabs

/// `EntityDialogTabs`: underline tabs (`h-11`, `px-2.5 text-sm
/// font-medium`, muted until hovered or active, a 2px `bg-foreground` bar
/// under the active one) over a bottom border, the list scrolling sideways
/// when it overflows, and `actions` at its right end. The active tab's
/// panel ([`entity_dialog_tab_content`]) follows as a child.
///
/// The web keeps some panels mounted while hidden (`keptTabs`,
/// `forceMount`) to keep their state; here a panel's state lives in keyed
/// entities, so only the active panel is drawn.
#[derive(IntoElement)]
pub struct EntityDialogTabs {
    id: ElementId,
    tabs: Vec<(SharedString, AnyElement)>,
    selected: SharedString,
    actions: Option<AnyElement>,
    on_change: Option<TabChange>,
    children: Vec<AnyElement>,
}

impl EntityDialogTabs {
    pub fn new(id: impl Into<ElementId>, selected: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            tabs: Vec::new(),
            selected: selected.into(),
            actions: None,
            on_change: None,
            children: Vec::new(),
        }
    }
    /// A tab: its `value` and its label.
    pub fn tab(mut self, value: impl Into<SharedString>, label: impl IntoElement) -> Self {
        self.tabs.push((value.into(), label.into_any_element()));
        self
    }
    pub fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }
    pub fn on_change(mut self, f: impl Fn(&SharedString, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl ParentElement for EntityDialogTabs {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for EntityDialogTabs {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let (muted, fg, border) = (
            p.get("muted-foreground"),
            p.get("foreground"),
            p.get("border"),
        );
        let list_id = self.id.clone();
        let keys: Vec<ElementId> = (0..self.tabs.len())
            .map(|i| {
                ElementId::NamedChild(
                    std::sync::Arc::new(list_id.clone()),
                    format!("tab-{i}").into(),
                )
            })
            .collect();
        let selected_index = self
            .tabs
            .iter()
            .position(|(value, _)| *value == self.selected)
            .unwrap_or(0);
        let roving = Roving::new(&list_id, &keys, selected_index, window, cx);
        let mut list = div()
            .id((self.id.clone(), "list"))
            .relative()
            .flex()
            .items_center()
            .justify_start()
            .gap(px(2.))
            .h(px(44.))
            .min_h(px(44.))
            .overflow_x_scroll()
            .overflow_y_hidden();
        list = if self.actions.is_some() {
            list.flex_1().min_w_0()
        } else {
            list.w_full().border_b_1().border_color(border)
        };
        for (index, (value, label)) in self.tabs.into_iter().enumerate() {
            let active = value == self.selected;
            let mut tab = text_sm(div())
                .id(index)
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .h(px(44.))
                .px(px(10.))
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap()
                .cursor_pointer()
                .text_color(if active { fg } else { muted })
                .child(label);
            let mut activate: Option<Activate> = None;
            if active {
                // The indicator: `h-0.5 translate-y-px`, over the border.
                tab = tab.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(-1.))
                        .h(px(2.))
                        .bg(fg),
                );
            } else {
                tab = tab.hover(move |s| s.text_color(fg));
                if let Some(on_change) = self.on_change.clone() {
                    let select = on_change.clone();
                    let chosen = value.clone();
                    activate = Some(Rc::new(move |w, cx| select(&chosen, w, cx)));
                    tab = tab.on_click(move |_, w, cx| on_change(&value, w, cx));
                }
            }
            tab = tab_stop(
                tab,
                &keys[index],
                Ring::Inset(p.get("ring")),
                radius_md(),
                activate,
                window,
                cx,
            );
            list = list.child(roving.item(tab, index));
        }
        let head = match self.actions {
            Some(actions) => div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(8.))
                .border_b_1()
                .border_color(border)
                .child(list)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(4.))
                        .child(actions),
                )
                .into_any_element(),
            None => list.into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(head)
            .children(self.children)
    }
}

/// `EntityDialogTabContent`: the active tab's panel, `flex-1 overflow-auto
/// px-1 pt-4 pb-1`.
pub fn entity_dialog_tab_content(
    id: impl Into<ElementId>,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_1()
        .min_h_0()
        .smooth_scroll_y(window, cx)
        .px(px(4.))
        .pt(px(16.))
        .pb(px(4.))
}

// ---------------------------------------------------------------- Actions menu

/// The "more actions" trigger: an `icon-lg` (36px) outline button
/// (destructive when `dangerous`), a spinner while `busy`, and a `size-2`
/// primary dot at its top right for `indicator`.
#[derive(IntoElement)]
struct ActionTrigger {
    id: ElementId,
    busy: bool,
    dangerous: bool,
    indicator: bool,
    expanded: bool,
}

impl Expandable for ActionTrigger {
    fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
}

impl RenderOnce for ActionTrigger {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let primary = theme(cx).palette().get("primary");
        div()
            .relative()
            .flex_none()
            .child(
                Button::new(self.id, "")
                    .icon("more-horizontal")
                    .loading(self.busy)
                    .geometry(36., 0., 6.)
                    .size(ButtonSize::Icon)
                    .variant(if self.dangerous {
                        ButtonVariant::Destructive
                    } else {
                        ButtonVariant::Outline
                    })
                    .expanded(self.expanded),
            )
            .when(self.indicator, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(6.))
                        .right(px(6.))
                        .size(px(8.))
                        .rounded_full()
                        .bg(primary),
                )
            })
    }
}

/// `EntityActionDropdown`: the "More actions" button and its menu (aligned
/// to the button's right edge, `min-w-56`). Fill it with
/// [`entity_action_item`]s, [`MenuEntry::Separator`]s and
/// [`entity_action_sub`]s.
#[derive(IntoElement)]
pub struct EntityActionDropdown {
    id: ElementId,
    busy: bool,
    dangerous: bool,
    indicator: bool,
    default_open: bool,
    entries: Vec<MenuEntry>,
}

impl EntityActionDropdown {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            busy: false,
            dangerous: false,
            indicator: false,
            default_open: false,
            entries: Vec::new(),
        }
    }
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }
    pub fn dangerous(mut self, dangerous: bool) -> Self {
        self.dangerous = dangerous;
        self
    }
    pub fn indicator(mut self, indicator: bool) -> Self {
        self.indicator = indicator;
        self
    }
    pub fn entry(mut self, entry: impl Into<MenuEntry>) -> Self {
        self.entries.push(entry.into());
        self
    }
    pub fn entries(mut self, entries: impl IntoIterator<Item = impl Into<MenuEntry>>) -> Self {
        self.entries.extend(entries.into_iter().map(Into::into));
        self
    }
}

impl RenderOnce for EntityActionDropdown {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let trigger = ActionTrigger {
            id: (self.id.clone(), "trigger").into(),
            busy: self.busy,
            dangerous: self.dangerous,
            indicator: self.indicator,
            expanded: false,
        };
        DropdownMenu::new(
            self.id.clone(),
            Tipped::new(
                (self.id, "tip"),
                trigger,
                t("common.actions.more_actions", cx),
            )
            .intent(),
        )
        .align(Align::End)
        .width(224.)
        .default_open(self.default_open)
        .entries(self.entries)
    }
}

/// `EntityActionItem`: a menu row (`icon`, `destructive`, `disabled`, and
/// `shortcut` as [`MenuItem::trailing_icon`] / [`MenuItem::trailing_text`]).
pub fn entity_action_item(label: impl Into<SharedString>) -> MenuItem {
    MenuItem::new(label)
}

/// `EntityActionSub`: a row opening a submenu (`min-w-56`).
pub fn entity_action_sub(
    label: impl Into<SharedString>,
    entries: impl IntoIterator<Item = impl Into<MenuEntry>>,
) -> SubMenu {
    SubMenu::new(label, entries).width(224.)
}

// ---------------------------------------------------------------- Raw JSON

/// VRCX `textToHex`: UTF-16 code units in upper-case hex, space-separated.
pub fn text_to_hex(text: &str) -> String {
    text.encode_utf16()
        .map(|unit| format!("{unit:X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// VRCX `formatJsonVars`: the entity's fields without `$` keys, sorted, with
/// `_hexDisplayName` (users, or anything with a `user.displayName`) or
/// `_hexName` (anything else with a `name`) first.
pub fn format_json_vars(value: &Value) -> Vec<(String, Value)> {
    let Some(map) = value.as_object() else {
        return Vec::new();
    };
    let mut fields: Vec<(String, Value)> = map
        .iter()
        .filter(|(key, _)| !key.starts_with('$'))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    fields.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    let display = |v: &Value| match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    let first = if let Some(name) = map
        .get("displayName")
        .filter(|_| fields.iter().any(|(k, _)| k == "displayName"))
    {
        Some(("_hexDisplayName", text_to_hex(&display(name))))
    } else if let Some(name) = map
        .get("user")
        .and_then(|u| u.get("displayName"))
        .filter(|n| truthy(n))
    {
        Some(("_hexDisplayName", text_to_hex(&display(name))))
    } else {
        map.get("name")
            .filter(|_| fields.iter().any(|(k, _)| k == "name"))
            .map(|name| ("_hexName", text_to_hex(&display(name))))
    };
    if let Some((key, hex)) = first {
        // `{ [key]: hex, ...sorted }`: the key comes first, but a field
        // already named so keeps its own value.
        let value = match fields.iter().position(|(k, _)| k == key) {
            Some(i) => fields.remove(i).1,
            None => Value::String(hex),
        };
        fields.insert(0, (key.to_string(), value));
    }
    fields
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0. && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// `JSON.stringify(fields, null, 2)` for an object given as ordered fields.
pub fn pretty_fields(fields: &[(String, Value)]) -> String {
    if fields.is_empty() {
        return "{}".into();
    }
    let body: Vec<String> = fields
        .iter()
        .map(|(key, value)| {
            let value = serde_json::to_string_pretty(value)
                .unwrap_or_default()
                .replace('\n', "\n  ");
            format!(
                "  {}: {value}",
                serde_json::to_string(key).unwrap_or_default()
            )
        })
        .collect();
    format!("{{\n{}\n}}", body.join(",\n"))
}

/// `EntityRawJson`: a "Copy" button over the entity's JSON
/// ([`format_json_vars`]) as a collapsible tree (nested values start
/// collapsed; a key or its arrow toggles it), and the file analysis below
/// it when there is one. Copying takes both, as pretty JSON.
///
/// Nested objects keep the API's key order, as on the web (`serde_json`'s
/// `preserve_order` is on: GPUI enables it).
#[derive(IntoElement)]
pub struct EntityRawJson {
    id: ElementId,
    value: Value,
    file_analysis: Option<Value>,
}

impl EntityRawJson {
    pub fn new(id: impl Into<ElementId>, value: Value) -> Self {
        Self {
            id: id.into(),
            value,
            file_analysis: None,
        }
    }
    pub fn file_analysis(mut self, analysis: Option<Value>) -> Self {
        self.file_analysis = analysis.filter(|a| a.as_object().is_some_and(|o| !o.is_empty()));
        self
    }
}

impl RenderOnce for EntityRawJson {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (tree_scroll, tree_glide) =
            crate::smooth_scroll::smooth_parts((self.id.clone(), "tree-scroll"), window, cx);
        let p = theme(cx).palette().clone();
        let fields = format_json_vars(&self.value);
        let mut copy_text = pretty_fields(&fields);
        if let Some(analysis) = &self.file_analysis {
            copy_text.push_str("\n\n");
            copy_text.push_str(&serde_json::to_string_pretty(analysis).unwrap_or_default());
        }
        let max_h = window.viewport_size().height * 0.55;
        let analysis_fields: Option<Vec<(String, Value)>> = self.file_analysis.as_ref().map(|a| {
            a.as_object()
                .map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                .unwrap_or_default()
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div().flex().justify_end().child(
                    Button::new((self.id.clone(), "copy"), t("common.actions.copy", cx))
                        .icon("copy")
                        .icon_size(14.)
                        .size(ButtonSize::Sm)
                        .variant(ButtonVariant::Outline)
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()))
                        }),
                ),
            )
            .child(
                text_xs(div())
                    .id((self.id.clone(), "tree"))
                    .max_h(max_h)
                    .overflow_scroll()
                    .track_scroll(&tree_scroll)
                    .child(tree_glide)
                    .rounded(radius_md())
                    .border_1()
                    .border_color(p.get("border"))
                    .bg(p.alpha("muted", 20.))
                    .p(px(12.))
                    .child(JsonView::new((self.id.clone(), "entity"), fields))
                    .when_some(analysis_fields, |el, fields| {
                        el.child(
                            div()
                                .mt(px(12.))
                                .child(JsonView::new((self.id, "analysis"), fields)),
                        )
                    }),
            )
    }
}

/// `react-json-view-lite`'s `JsonView` with `collapseAllNested`,
/// `clickToExpandNode`, quoted keys and `JSON.stringify`ed strings, in the
/// `entity-json-view` styles: monospace, `line-height: 1.55`, rows at least
/// 1.35rem, children indented 1.25rem, `▾`/`▸` arrows 1rem wide.
#[derive(IntoElement)]
pub struct JsonView {
    id: ElementId,
    root: Vec<(String, Value)>,
}

impl JsonView {
    /// The root object, as ordered fields.
    pub fn new(id: impl Into<ElementId>, root: Vec<(String, Value)>) -> Self {
        Self {
            id: id.into(),
            root,
        }
    }
}

/// Toggled nodes, by path: a node is open when its level is 0, flipped for
/// each toggle.
#[derive(Default)]
struct JsonViewState {
    toggled: std::collections::HashSet<String>,
}

struct JsonLook {
    fg: Hsla,
    muted: Hsla,
    string: Hsla,
    number: Hsla,
    boolean: Hsla,
}

impl JsonLook {
    fn new(p: &Palette) -> Self {
        let fg = p.get("foreground");
        Self {
            fg,
            muted: p.get("muted-foreground"),
            string: mix(fg, 72., p.get("status-online")),
            number: mix(fg, 68., p.get("platform-pc")),
            boolean: mix(fg, 72., p.get("status-askme")),
        }
    }
}

/// `JSON.stringify` of a number: integral floats without a fraction.
fn js_number(n: &serde_json::Number) -> String {
    if n.is_f64() {
        let f = n.as_f64().unwrap_or_default();
        if f.fract() == 0. && f.abs() < 1e21 {
            return format!("{f:.0}");
        }
    }
    n.to_string()
}

impl RenderOnce for JsonView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| JsonViewState::default());
        let look = Rc::new(JsonLook::new(theme(cx).palette()));
        let toggled = state.read(cx).toggled.clone();
        let ctx = JsonCtx {
            state,
            look: look.clone(),
            toggled,
        };
        let data: Vec<(Option<String>, Value)> =
            self.root.into_iter().map(|(k, v)| (Some(k), v)).collect();
        div()
            .id(self.id)
            .flex()
            .flex_col()
            .flex_none()
            .font_family(MONO)
            .line_height(px(text::XS * 1.55))
            .text_color(look.fg)
            .child(ctx.expandable("$".into(), None, data, ('{', '}'), true, 0))
    }
}

struct JsonCtx {
    state: gpui::Entity<JsonViewState>,
    look: Rc<JsonLook>,
    toggled: std::collections::HashSet<String>,
}

impl JsonCtx {
    fn row(&self) -> Div {
        div().min_h(px(21.6)).whitespace_nowrap()
    }

    fn punct(&self, text: impl Into<SharedString>) -> Div {
        div().text_color(self.look.muted).child(text.into())
    }

    fn label(&self, field: &Option<String>) -> Option<Div> {
        field.as_ref().map(|f| {
            div()
                .mr(px(6.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(self.look.fg)
                .child(format!("{}:", serde_json::to_string(f).unwrap_or_default()))
        })
    }

    fn node(
        &self,
        path: String,
        field: Option<String>,
        value: Value,
        last: bool,
        level: usize,
    ) -> AnyElement {
        match value {
            Value::Array(items) => {
                let data = items.into_iter().map(|v| (None, v)).collect();
                self.expandable(path, field, data, ('[', ']'), last, level)
            }
            Value::Object(map) => {
                let data = map.into_iter().map(|(k, v)| (Some(k), v)).collect();
                self.expandable(path, field, data, ('{', '}'), last, level)
            }
            primitive => {
                let (text, color) = match &primitive {
                    Value::Null => ("null".to_string(), self.look.muted),
                    Value::String(s) => (
                        serde_json::to_string(s).unwrap_or_default(),
                        self.look.string,
                    ),
                    Value::Bool(b) => (b.to_string(), self.look.boolean),
                    Value::Number(n) => (js_number(n), self.look.number),
                    _ => unreachable!(),
                };
                self.row()
                    .flex()
                    .children(self.label(&field))
                    .child(div().text_color(color).child(text))
                    .when(!last, |el| el.child(self.punct(",")))
                    .into_any_element()
            }
        }
    }

    fn expandable(
        &self,
        path: String,
        field: Option<String>,
        data: Vec<(Option<String>, Value)>,
        (open, close): (char, char),
        last: bool,
        level: usize,
    ) -> AnyElement {
        if data.is_empty() {
            return self
                .row()
                .flex()
                .children(self.label(&field))
                .child(self.punct(format!("{open}{close}")))
                .when(!last, |el| el.child(self.punct(",")))
                .into_any_element();
        }
        let expanded = (level < 1) != self.toggled.contains(&path);
        let toggle = {
            let state = self.state.clone();
            let path = path.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                state.update(cx, |s, cx| {
                    if !s.toggled.remove(&path) {
                        s.toggled.insert(path.clone());
                    }
                    cx.notify();
                });
            }
        };
        let (fg, muted) = (self.look.fg, self.look.muted);
        let id = SharedString::from(path.clone());
        let arrow = div()
            .id(ElementId::NamedChild(
                std::sync::Arc::new(id.clone().into()),
                "arrow".into(),
            ))
            .w(px(16.))
            .flex_none()
            .text_color(muted)
            .cursor_pointer()
            .hover(move |s| s.text_color(fg))
            .on_click(toggle.clone())
            .child(if expanded { "\u{25BE}" } else { "\u{25B8}" });
        let label = self.label(&field).map(|l| {
            l.id(ElementId::NamedChild(
                std::sync::Arc::new(id.clone().into()),
                "label".into(),
            ))
            .cursor_pointer()
            .on_click(toggle.clone())
        });
        let mut first = div()
            .flex()
            .child(arrow)
            .children(label)
            .child(self.punct(open.to_string()));
        if !expanded {
            first = first
                .child(
                    div()
                        .id(ElementId::NamedChild(
                            std::sync::Arc::new(id.clone().into()),
                            "more".into(),
                        ))
                        .mx(px(4.))
                        .text_color(muted)
                        .cursor_pointer()
                        .on_click(toggle)
                        .child("..."),
                )
                .child(self.punct(close.to_string()))
                .when(!last, |el| el.child(self.punct(",")));
            return self.row().child(first).into_any_element();
        }
        let n = data.len();
        let children: Vec<AnyElement> = data
            .into_iter()
            .enumerate()
            .map(|(i, (key, value))| {
                let child_path = match &key {
                    Some(k) => format!("{path}.{k}"),
                    None => format!("{path}[{i}]"),
                };
                self.node(child_path, key, value, i + 1 == n, level + 1)
            })
            .collect();
        self.row()
            .flex()
            .flex_col()
            .child(first)
            .child(div().flex().flex_col().pl(px(20.)).children(children))
            .child(
                div()
                    .flex()
                    .child(self.punct(close.to_string()))
                    .when(!last, |el| el.child(self.punct(","))),
            )
            .into_any_element()
    }
}

// ---------------------------------------------------------------- Facts

/// `EntityBlank`: muted `text-sm`, `—` unless given text.
pub fn entity_blank(text: Option<SharedString>, cx: &App) -> Div {
    text_sm(div())
        .text_color(theme(cx).palette().get("muted-foreground"))
        .child(text.unwrap_or_else(|| "\u{2014}".into()))
}

/// `EntityFactList`: a column of [`EntityFactRow`]s in `text-xs
/// text-content-secondary`.
pub fn entity_fact_list(cx: &App) -> Div {
    text_xs(div())
        .flex()
        .flex_col()
        .min_w_0()
        .text_color(theme(cx).palette().get("content-secondary"))
}

/// `EntityFactRow`: a label on the left and its value on the right (`—`
/// when empty), or the children in its place; `min-h-6`.
#[derive(IntoElement)]
pub struct EntityFactRow {
    label: AnyElement,
    value: Option<SharedString>,
    children: Vec<AnyElement>,
}

impl EntityFactRow {
    pub fn new(label: impl IntoElement) -> Self {
        Self {
            label: label.into_any_element(),
            value: None,
            children: Vec::new(),
        }
    }
    pub fn value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = Some(value.into()).filter(|v: &SharedString| !v.is_empty());
        self
    }
}

impl ParentElement for EntityFactRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for EntityFactRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let secondary = theme(cx).palette().get("content-secondary");
        let right = if self.children.is_empty() {
            div()
                .min_w_0()
                .truncate()
                .text_right()
                .text_color(secondary)
                .child(self.value.unwrap_or_else(|| "\u{2014}".into()))
                .into_any_element()
        } else {
            div()
                .flex()
                .min_w_0()
                .children(self.children)
                .into_any_element()
        };
        div()
            .flex()
            .min_h(px(24.))
            .min_w_0()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(secondary)
                    .child(self.label),
            )
            .child(right)
    }
}

/// `EntityFactValue`: a fact's value, right-aligned and truncated (11px
/// monospace unless `mono(false)`), its full text as a `title`, and small
/// actions after it.
#[derive(IntoElement)]
pub struct EntityFactValue {
    id: ElementId,
    display: SharedString,
    title: Option<SharedString>,
    mono: bool,
    children: Vec<AnyElement>,
}

impl EntityFactValue {
    pub fn new(id: impl Into<ElementId>, display: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            display: display.into(),
            title: None,
            mono: true,
            children: Vec::new(),
        }
    }
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }
    pub fn mono(mut self, mono: bool) -> Self {
        self.mono = mono;
        self
    }
}

impl ParentElement for EntityFactValue {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for EntityFactValue {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let secondary = theme(cx).palette().get("content-secondary");
        div()
            .flex()
            .min_w_0()
            .items_center()
            .justify_end()
            .gap(px(4.))
            .mr(px(-4.))
            .child(
                div()
                    .id(self.id)
                    .min_w_0()
                    .truncate()
                    .text_color(secondary)
                    .when(self.mono, |el| el.font_family(MONO).text_size(px(11.)))
                    .when_some(self.title, |el, title| {
                        el.tooltip(crate::components::title_tip(title))
                    })
                    .child(self.display),
            )
            .children(self.children)
    }
}

/// `EntityFactAction`: a ghost `icon-xs` button with its label as a
/// tooltip.
pub fn entity_fact_action(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon_name: &str,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let id = id.into();
    let label = label.into();
    Tooltip::new(
        (id.clone(), "tip"),
        Button::new(id, "")
            .icon(SharedString::from(icon_name.to_string()))
            .size(ButtonSize::IconXsMd)
            .variant(ButtonVariant::Ghost)
            .on_click(move |_, w, cx| on_click(w, cx)),
        label,
    )
}

/// A link's host without `www.` (`linkHost`), or the link itself when it
/// does not parse.
pub fn link_host(link: &str) -> String {
    match url::Url::parse(link) {
        Ok(url) => {
            let host = url.host_str().unwrap_or_default();
            let host = match url.port() {
                Some(port) => format!("{host}:{port}"),
                None => host.to_string(),
            };
            host.strip_prefix("www.")
                .map(str::to_string)
                .unwrap_or(host)
        }
        Err(_) => link.to_string(),
    }
}

/// A link's path and query, `/` alone dropped, cut to 14 characters and
/// `…` past 18 (`linkPath`).
pub fn link_path(link: &str) -> String {
    let Ok(url) = url::Url::parse(link) else {
        return String::new();
    };
    let mut path = url.path().to_string();
    if let Some(query) = url.query().filter(|q| !q.is_empty()) {
        path.push('?');
        path.push_str(query);
    }
    if path == "/" {
        path.clear();
    }
    let units: Vec<u16> = path.encode_utf16().collect();
    if units.len() > 18 {
        format!("{}\u{2026}", String::from_utf16_lossy(&units[..14]))
    } else {
        path
    }
}

/// `BioLinkFavicon`'s source: DuckDuckGo's icon for the link's host
/// (`twitter.com` as `x.com`), or none when the link does not parse.
pub fn favicon_url(link: &str) -> Option<String> {
    let host = favicon_host(link)?;
    (!host.is_empty()).then(|| format!("https://icons.duckduckgo.com/ip2/{host}.ico"))
}

/// `faviconHost` with `FAVICON_HOST_ALIASES` applied.
fn favicon_host(link: &str) -> Option<String> {
    let host = url::Url::parse(link).ok().map(|url| {
        let host = url.host_str().unwrap_or_default().to_string();
        let host = match url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host,
        };
        host.strip_prefix("www.")
            .map(str::to_string)
            .unwrap_or(host)
    })?;
    Some(match host.as_str() {
        "twitter.com" | "mobile.twitter.com" => "x.com".to_string(),
        _ => host,
    })
}

/// `MONOCHROME_FAVICON_HOSTS`: favicons the web turns white in dark mode
/// (`dark:opacity-85 dark:brightness-0 dark:invert`).
pub fn monochrome_favicon(link: &str) -> bool {
    favicon_host(link).as_deref() == Some("github.com")
}

/// `EntityLinkFactRow`: a bio link as a fact: its favicon (an external-link
/// icon until it loads or when it fails) and host, then its shortened path
/// with "Open link" and "Copy" actions.
/// GitHub's favicon is white in dark mode, as on the web.
pub fn entity_link_fact_row(
    id: impl Into<ElementId>,
    link: &str,
    on_open: impl Fn(&str, &mut Window, &mut App) + 'static,
    on_copy: impl Fn(&str, &mut Window, &mut App) + 'static,
    cx: &App,
) -> EntityFactRow {
    let id: ElementId = id.into();
    let muted = theme(cx).palette().get("content-secondary");
    let fallback = icon("external-link", 14., muted);
    let white = theme(cx).is_dark() && monochrome_favicon(link);
    let favicon = div()
        .size(px(14.))
        .flex_none()
        .when(white, |el| el.opacity(0.85))
        .child(match favicon_url(link) {
            Some(src) => RemoteImage::new(src)
                .silhouette(white)
                .fallback(fallback)
                .into_any_element(),
            None => fallback.into_any_element(),
        });
    let label = div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .child(favicon)
        .child(div().truncate().child(link_host(link)));
    let (open_link, copy_link) = (link.to_string(), link.to_string());
    EntityFactRow::new(label).child(
        EntityFactValue::new((id.clone(), "value"), link_path(link))
            .title(link.to_string())
            .child(entity_fact_action(
                (id.clone(), "open"),
                t("common.actions.open_link", cx),
                "external-link",
                move |w, cx| on_open(&open_link, w, cx),
            ))
            .child(entity_fact_action(
                (id, "copy"),
                t("common.actions.copy", cx),
                "copy",
                move |w, cx| on_copy(&copy_link, w, cx),
            )),
    )
}

// ---------------------------------------------------------------- Info grid

/// `EntityInfoSections`: sections 24px apart.
pub fn entity_info_sections() -> Div {
    div().flex().flex_col().min_w_0().gap(px(24.))
}

/// `EntityInfoSection`: a `text-sm font-semibold` title over an info grid.
pub fn entity_info_section(title: impl IntoElement, grid: EntityInfoGrid, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(10.))
        .child(
            text_sm(div())
                .px(px(8.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme(cx).palette().get("foreground"))
                .child(title),
        )
        .child(grid)
}

/// How many grid columns an item takes (`col-span-2`, `col-span-full`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridSpan {
    #[default]
    One,
    Two,
    Full,
}

/// `EntityInfoGrid`: `grid-cols-[repeat(auto-fill,minmax(13rem,1fr))]
/// gap-x-6 gap-y-1 px-2`: as many 208px-or-wider columns as fit.
#[derive(IntoElement)]
pub struct EntityInfoGrid {
    id: ElementId,
    items: Vec<(GridSpan, AnyElement)>,
}

impl EntityInfoGrid {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            items: Vec::new(),
        }
    }
    pub fn block(mut self, block: EntityInfoBlock) -> Self {
        let span = block.span;
        self.items.push((span, block.into_any_element()));
        self
    }
    pub fn item(mut self, span: GridSpan, item: impl IntoElement) -> Self {
        self.items.push((span, item.into_any_element()));
        self
    }
}

/// Columns of at least `min` with `gap` between them in `width`.
pub fn auto_fill_columns(width: f32, min: f32, gap: f32) -> u16 {
    (((width + gap) / (min + gap)).floor() as u16).max(1)
}

impl RenderOnce for EntityInfoGrid {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let width = window.use_keyed_state((self.id.clone(), "width"), cx, |_, _| 0f32);
        let columns = auto_fill_columns(*width.read(cx), 208., 24.);
        let measure = canvas(
            move |bounds, _, cx| {
                let w = crate::scale::css(bounds.size.width);
                if (w - *width.read(cx)).abs() > 0.5 {
                    width.update(cx, |v, cx| {
                        *v = w;
                        cx.notify();
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        div()
            .id(self.id)
            .relative()
            .min_w_0()
            .px(px(8.))
            .child(
                div()
                    .grid()
                    .grid_cols(columns)
                    .items_start()
                    .gap_x(px(24.))
                    .gap_y(px(4.))
                    .children(self.items.into_iter().map(|(span, item)| {
                        let cell = div().min_w_0();
                        match span {
                            GridSpan::One => cell,
                            GridSpan::Two => cell.col_span(2.min(columns)),
                            GridSpan::Full => cell.col_span_full(),
                        }
                        .child(item)
                    })),
            )
            .child(
                div()
                    .absolute()
                    .left(px(8.))
                    .right(px(8.))
                    .top_0()
                    .bottom_0()
                    .child(measure),
            )
    }
}

/// `EntityInfoBlock`: a small muted label over its value (`—` when empty),
/// a `hint` after it, or the children in its place. With `on_click` it is
/// a button: hover and press surfaces, and a chevron that brightens and
/// nudges right on hover.
#[derive(IntoElement)]
pub struct EntityInfoBlock {
    id: ElementId,
    label: AnyElement,
    value: Option<AnyElement>,
    hint: Option<AnyElement>,
    mono: bool,
    span: GridSpan,
    on_click: Option<Activate>,
    children: Vec<AnyElement>,
}

impl EntityInfoBlock {
    pub fn new(id: impl Into<ElementId>, label: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            label: label.into_any_element(),
            value: None,
            hint: None,
            mono: false,
            span: GridSpan::One,
            on_click: None,
            children: Vec::new(),
        }
    }
    /// The value; empty text shows `—`.
    pub fn value(mut self, value: impl Into<SharedString>) -> Self {
        let value: SharedString = value.into();
        if !value.is_empty() {
            self.value = Some(value.into_any_element());
        }
        self
    }
    /// A value drawn by the caller (`value` as a node).
    pub fn value_element(mut self, value: impl IntoElement) -> Self {
        self.value = Some(value.into_any_element());
        self
    }
    pub fn hint(mut self, hint: impl IntoElement) -> Self {
        self.hint = Some(hint.into_any_element());
        self
    }
    pub fn mono(mut self, mono: bool) -> Self {
        self.mono = mono;
        self
    }
    /// `full`: every column.
    pub fn full(mut self) -> Self {
        self.span = GridSpan::Full;
        self
    }
    /// `wide`: two columns.
    pub fn wide(mut self) -> Self {
        self.span = GridSpan::Two;
        self
    }
    pub fn on_click(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl ParentElement for EntityInfoBlock {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for EntityInfoBlock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let group: SharedString = format!("info-item-{:?}", self.id).into();
        let body = if self.children.is_empty() {
            let has_hint = self.hint.is_some();
            let value = div()
                .text_color(p.get("content-secondary"))
                .text_size(px(text::SM))
                .line_height(snug(text::SM))
                .map(|el| {
                    if has_hint {
                        el.flex_none()
                    } else {
                        el.min_w_0().truncate()
                    }
                })
                .when(self.mono, |el| {
                    el.font_family(MONO)
                        .text_size(px(text::XS))
                        .font_weight(FontWeight::NORMAL)
                })
                .child(self.value.unwrap_or_else(|| "\u{2014}".into_any_element()));
            div()
                .flex()
                .min_w_0()
                .items_baseline()
                .gap(px(6.))
                .child(value)
                .when_some(self.hint, |el, hint| {
                    el.child(
                        text_xs(div())
                            .min_w_0()
                            .truncate()
                            .text_color(p.get("content-tertiary"))
                            .child(hint),
                    )
                })
                .into_any_element()
        } else {
            div().children(self.children).into_any_element()
        };
        let mut el = text_sm(div())
            .id(self.id.clone())
            .group(group.clone())
            .flex()
            .min_w_0()
            .items_start()
            .mx(px(-8.))
            .px(px(8.))
            .py(px(6.))
            .rounded(radius_lg())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(text::XS))
                            .line_height(snug(text::XS))
                            .text_color(p.get("content-tertiary"))
                            .child(self.label),
                    )
                    .child(body),
            );
        if let Some(on_click) = self.on_click {
            let hover = p.get("state-hover-surface");
            let pressed = p.get("state-pressed-surface");
            let muted = p.get("muted-foreground");
            el = el
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .active(move |s| s.bg(pressed))
                .child(
                    div()
                        .relative()
                        .flex_none()
                        .mt(px(2.))
                        .ml(px(8.))
                        .opacity(0.4)
                        .group_hover(group, |s| s.opacity(0.8).left(px(2.)))
                        .child(icon("chevron-right", 14., muted)),
                );
            let activate: Activate = {
                let on_click = on_click.clone();
                Rc::new(move |w, cx| on_click(w, cx))
            };
            el = el.on_click(move |_, w, cx| on_click(w, cx));
            el = tab_stop(
                el,
                &self.id,
                Ring::standard(&p),
                radius_lg(),
                Some(activate),
                window,
                cx,
            );
        }
        el
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nested_objects_keep_the_source_key_order() {
        let v: Value = serde_json::from_str(r#"{"a":{"zeta":1,"alpha":2,"mid":3}}"#).unwrap();
        let keys: Vec<&str> = v["a"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["zeta", "alpha", "mid"]);
    }

    #[test]
    fn json_vars_drop_dollar_keys_sort_and_lead_with_the_hex_name() {
        let user = json!({ "displayName": "Ab", "$online": true, "id": "usr_1", "bio": "" });
        let keys: Vec<String> = format_json_vars(&user)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(keys, ["_hexDisplayName", "bio", "displayName", "id"]);
        assert_eq!(format_json_vars(&user)[0].1, json!("41 62"));

        let world = json!({ "name": "W", "id": "wrld_1" });
        assert_eq!(
            format_json_vars(&world)[0],
            ("_hexName".into(), json!("57"))
        );

        let favorite = json!({ "user": { "displayName": "Z" }, "id": "f" });
        assert_eq!(format_json_vars(&favorite)[0].0, "_hexDisplayName");
    }

    #[test]
    fn hex_is_utf16_code_units() {
        assert_eq!(text_to_hex("é😀"), "E9 D83D DE00");
    }

    #[test]
    fn pretty_fields_match_json_stringify() {
        let fields = vec![
            ("a".to_string(), json!(1)),
            ("b".to_string(), json!({ "c": [1, 2] })),
        ];
        assert_eq!(
            pretty_fields(&fields),
            "{\n  \"a\": 1,\n  \"b\": {\n    \"c\": [\n      1,\n      2\n    ]\n  }\n}"
        );
        assert_eq!(pretty_fields(&[]), "{}");
    }

    #[test]
    fn links_show_host_and_a_short_path() {
        assert_eq!(link_host("https://www.twitter.com/name"), "twitter.com");
        assert_eq!(link_host("not a url"), "not a url");
        assert_eq!(link_path("https://a.com/"), "");
        assert_eq!(link_path("https://a.com/abc?x=1"), "/abc?x=1");
        assert_eq!(
            link_path("https://a.com/a-very-long-path-name"),
            "/a-very-long-p\u{2026}"
        );
        assert_eq!(
            favicon_url("https://twitter.com/x").as_deref(),
            Some("https://icons.duckduckgo.com/ip2/x.com.ico")
        );
        assert_eq!(favicon_url("nope"), None);
        assert!(monochrome_favicon("https://www.github.com/vrcx-team"));
        assert!(!monochrome_favicon("https://gitlab.com/x"));
    }

    #[test]
    fn grid_fits_as_many_min_width_columns_as_it_can() {
        assert_eq!(auto_fill_columns(0., 208., 24.), 1);
        assert_eq!(auto_fill_columns(440., 208., 24.), 2);
        assert_eq!(auto_fill_columns(439., 208., 24.), 1);
        assert_eq!(auto_fill_columns(672., 208., 24.), 3);
    }

    #[test]
    fn json_numbers_print_as_javascript_does() {
        assert_eq!(js_number(&serde_json::Number::from_f64(5.0).unwrap()), "5");
        assert_eq!(
            js_number(&serde_json::Number::from_f64(0.5).unwrap()),
            "0.5"
        );
        assert_eq!(js_number(&serde_json::Number::from(7)), "7");
    }
}
