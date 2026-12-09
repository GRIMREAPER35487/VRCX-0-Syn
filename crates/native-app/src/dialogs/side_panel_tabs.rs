//! `SidePanelCustomTabsDialog`
//! (`src/components/sidebar/side-panel/SidePanelCustomTabsDialog.tsx`): the
//! side panel's "Customize Sidebar Tabs" dialog. A draft of the tab layout:
//! each tab draggable (or moved from its menu), its icon and name editable,
//! shown or hidden, favourite-collection tabs choosing their source groups
//! from the favourite friend groups, custom tabs deletable. Save stores the
//! normalised draft (`saveSidebarTabLayout`); Reset restores the default
//! layout in the draft.
//!
//! It opens on the app's dialog stack ([`super::host`]) as a popover dialog.

use std::collections::HashMap;
use std::rc::Rc;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Window};
use gpui_component::input::InputState;
use vrcx_0_native_kit::components::{
    icon, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Checkbox, Switch,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::overlay::{
    Align, DropdownMenu, MenuEntry, MenuItem, Popover, Tipped, Tooltip,
};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::sortable::{
    array_move, Axis, DragHandle, SortableArea, SortableItem, SortableState, Strategy,
};
use vrcx_0_native_kit::theme::{radius_md, radius_xl, text, theme};

use crate::session::Session;
use crate::sidepanel_tabs::{
    self as tabs, glyph, normalize, TabItem, TabKind, WorldRooms, NAV_ICON_OPTIONS,
};

const DIALOG_ID: &str = "side-panel-custom-tabs";
/// `sm:max-w-2xl`.
const DIALOG_WIDTH: f32 = 672.;

/// A favourite friend group: its key and label (`FavoriteGroupItem`; local
/// groups have `local:` keys).
pub type Group = (String, String);

/// Runs with the normalised layout when Save is pressed.
pub type OnSave = Rc<dyn Fn(Vec<TabItem>, &mut App)>;

struct TabsDialog {
    draft: Vec<TabItem>,
    groups: Vec<Group>,
    /// The name field of each custom tab.
    names: HashMap<String, Entity<InputState>>,
    /// Which favourite tabs have their group list open.
    sources_open: HashMap<String, bool>,
    sortable: Entity<SortableState>,
    session: Entity<Session>,
    store: WorldRooms,
}

impl TabsDialog {
    /// The draft with the typed names folded in (the TSX edits them live).
    fn with_names(&self, cx: &App) -> Vec<TabItem> {
        self.draft
            .iter()
            .map(|item| {
                let mut item = item.clone();
                if let Some(input) = self.names.get(&item.id) {
                    let typed = input.read(cx).value().to_string();
                    match &mut item.kind {
                        TabKind::Favorites { name, .. } | TabKind::WorldRooms { name, .. } => {
                            *name = typed
                        }
                        _ => {}
                    }
                }
                item
            })
            .collect()
    }

    /// `updateItem`: folds the typed names in, applies `change` and
    /// normalises.
    fn update(&mut self, id: &str, change: impl FnOnce(&mut TabItem), cx: &mut Context<Self>) {
        let mut draft = self.with_names(cx);
        if let Some(item) = draft.iter_mut().find(|i| i.id == id) {
            change(item);
        }
        self.draft = normalize(&draft);
        cx.notify();
    }

    /// `moveItem`.
    fn move_item(&mut self, index: usize, delta: isize, cx: &mut Context<Self>) {
        let Some(target) = index.checked_add_signed(delta) else {
            return;
        };
        if index >= self.draft.len() || target >= self.draft.len() {
            return;
        }
        let mut draft = self.with_names(cx);
        array_move(&mut draft, index, target);
        self.draft = normalize(&draft);
        cx.notify();
    }

    /// `removeCustomTab`.
    fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut draft = self.with_names(cx);
        draft.retain(|i| i.id != id || matches!(i.kind, TabKind::Friends | TabKind::Groups));
        self.names.remove(id);
        self.draft = normalize(&draft);
        cx.notify();
    }

    /// `toggleCollectionSource`.
    fn toggle_source(&mut self, id: &str, key: &str, checked: bool, cx: &mut Context<Self>) {
        self.update(
            id,
            |item| {
                if let TabKind::Favorites { sources, .. } = &mut item.kind {
                    sources.retain(|k| k != key);
                    if checked {
                        sources.push(key.to_string());
                    }
                }
            },
            cx,
        );
    }

    /// `addFavoriteCollection`.
    fn add_collection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let label = t(
            "side_panel.settings.custom_tabs.favorite_collection_default",
            cx,
        );
        let mut draft = self.with_names(cx);
        let item = tabs::new_favorite_collection(&draft, &label);
        let id = item.id.clone();
        draft.push(item);
        self.draft = normalize(&draft);
        let state = input_state(
            &t("side_panel.settings.custom_tabs.tab_name", cx),
            &label,
            window,
            cx,
        );
        self.names.insert(id, state);
        cx.notify();
    }

    /// Reset: the default layout.
    fn reset(&mut self, cx: &mut Context<Self>) {
        self.draft = tabs::default_layout();
        self.names.clear();
        cx.notify();
    }
}

fn tab_label(item: &TabItem, cx: &App) -> String {
    item.label(cx)
}

/// `tabActionLabel`.
fn action_label(key: &str, value: &str, cx: &App) -> SharedString {
    t_with(
        &format!("side_panel.settings.custom_tabs.dynamic.{key}"),
        &[("value", value.to_string())],
        cx,
    )
}

impl Render for TabsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let muted = p.get("muted-foreground");
        let last = self.draft.len().saturating_sub(1);
        let max_h = (css(window.viewport_size().height) * 0.85 - 190.).max(160.);
        let ids: Vec<SharedString> = self.draft.iter().map(|i| i.id.clone().into()).collect();
        let draft = self.draft.clone();

        let rows: Vec<AnyElement> = draft
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let label = tab_label(item, cx);
                let custom = !matches!(item.kind, TabKind::Friends | TabKind::Groups);
                let is_friends = item.is_friends();
                let id = item.id.clone();
                let selected = match &item.kind {
                    TabKind::Favorites { sources, .. } => sources
                        .iter()
                        .filter(|k| self.groups.iter().any(|(g, _)| g == *k))
                        .count(),
                    _ => 0,
                };

                // The drag handle.
                let grip = DragHandle::new(
                    &self.sortable,
                    SharedString::from(id.clone()),
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.))
                        .rounded(radius_md())
                        .cursor_grab()
                        .child(icon("grip-vertical", 16., muted)),
                )
                .label(action_label("drag_value", &label, cx));

                // The icon: the world's cover, or the icon picker.
                let lead: AnyElement = match &item.kind {
                    TabKind::WorldRooms { world_id, .. } => {
                        self.store.cover(world_id, 28., &self.session, cx)
                    }
                    _ => {
                        let current = tabs::normalize_icon(&item.icon, item.fallback_icon());
                        let (pick, pick_id) = (this.clone(), id.clone());
                        let trigger = Tipped::new(
                            SharedString::from(format!("tab-icon-tip-{id}")),
                            Button::new(SharedString::from(format!("tab-icon-{id}")), "")
                                .variant(ButtonVariant::Outline)
                                .size(ButtonSize::Sm)
                                .icon(glyph(&current)),
                            action_label("icon_for_value", &label, cx),
                        );
                        Popover::new(SharedString::from(format!("tab-icon-pop-{id}")), trigger)
                            .width(220.)
                            .align(Align::Start)
                            .flush()
                            .content(move |close, window, cx| {
                                let p = theme(cx).palette().clone();
                                div()
                                    .id("tab-icon-options")
                                    .flex()
                                    .flex_col()
                                    .max_h(px(280.))
                                    .smooth_scroll_y(window, cx)
                                    .p(px(4.))
                                    .children(NAV_ICON_OPTIONS.iter().map(|(key, name)| {
                                        let (pick, pick_id, close) =
                                            (pick.clone(), pick_id.clone(), close.clone());
                                        let hover = p.get("state-hover-surface");
                                        let fg = p.get("foreground");
                                        div()
                                            .id(SharedString::from(format!("tab-icon-opt-{key}")))
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .px(px(8.))
                                            .py(px(6.))
                                            .rounded(radius_md())
                                            .cursor_pointer()
                                            .text_size(px(text::SM))
                                            .hover(move |s| s.bg(hover))
                                            .child(icon(&glyph(key), 16., fg))
                                            .child(div().truncate().child(*name))
                                            .on_click(move |_, window, cx| {
                                                let key = key.to_string();
                                                pick.update(cx, |d, cx| {
                                                    d.update(&pick_id, |i| i.icon = key, cx)
                                                });
                                                close(window, cx);
                                            })
                                    }))
                            })
                            .into_any_element()
                    }
                };

                // The name: an input for custom tabs, a label for built-ins.
                let name: AnyElement = if custom {
                    match self.names.get(&id) {
                        Some(state) => div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(TextInput::new(state).compact(32., 14., 20.))
                            .into_any_element(),
                        None => div().flex_1().child(label.clone()).into_any_element(),
                    }
                } else {
                    div()
                        .flex()
                        .flex_1()
                        .min_w(px(0.))
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(text::SM))
                                .font_weight(FontWeight::MEDIUM)
                                .child(label.clone()),
                        )
                        .child(
                            Badge::new(t("side_panel.settings.custom_tabs.system_badge", cx))
                                .variant(BadgeVariant::Secondary),
                        )
                        .into_any_element()
                };

                // Visibility.
                let visible: AnyElement = if is_friends {
                    Tooltip::new(
                        SharedString::from(format!("tab-always-{id}")),
                        Switch::new(SharedString::from(format!("tab-visible-{id}")), true)
                            .disabled(true),
                        t("side_panel.settings.custom_tabs.always_visible", cx),
                    )
                    .into_any_element()
                } else {
                    let (vis, vis_id) = (this.clone(), id.clone());
                    Switch::new(
                        SharedString::from(format!("tab-visible-{id}")),
                        item.visible,
                    )
                    .on_change(move |checked, _, cx| {
                        vis.update(cx, |d, cx| d.update(&vis_id, |i| i.visible = checked, cx));
                    })
                    .into_any_element()
                };

                // The row menu.
                let menu = {
                    let (up, down, del) = (this.clone(), this.clone(), this.clone());
                    let del_id = id.clone();
                    let mut entries: Vec<MenuEntry> = vec![
                        MenuItem::new(t("side_panel.settings.custom_tabs.move_up", cx))
                            .icon("arrow-up")
                            .disabled(index == 0)
                            .on_select(move |_, cx| {
                                up.update(cx, |d, cx| d.move_item(index, -1, cx))
                            })
                            .into(),
                        MenuItem::new(t("side_panel.settings.custom_tabs.move_down", cx))
                            .icon("arrow-down")
                            .disabled(index == last)
                            .on_select(move |_, cx| {
                                down.update(cx, |d, cx| d.move_item(index, 1, cx))
                            })
                            .into(),
                    ];
                    if custom {
                        entries.push(MenuEntry::Separator);
                        entries.push(
                            MenuItem::new(t("side_panel.settings.custom_tabs.delete_tab", cx))
                                .icon("trash-2")
                                .destructive()
                                .on_select(move |_, cx| {
                                    del.update(cx, |d, cx| d.remove(&del_id, cx))
                                })
                                .into(),
                        );
                    }
                    DropdownMenu::new(
                        SharedString::from(format!("tab-menu-{id}")),
                        Tipped::new(
                            SharedString::from(format!("tab-menu-tip-{id}")),
                            Button::new(SharedString::from(format!("tab-menu-btn-{id}")), "")
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::IconSm)
                                .icon("more-vertical"),
                            label.clone(),
                        ),
                    )
                    .align(Align::End)
                    .entries(entries)
                };

                let header = div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w(px(0.))
                    .p(px(8.))
                    .child(grip)
                    .child(lead)
                    .child(name)
                    .when(matches!(item.kind, TabKind::WorldRooms { .. }), |el| {
                        el.child(
                            Badge::new(t("side_panel.settings.custom_tabs.world_badge", cx))
                                .variant(BadgeVariant::Secondary),
                        )
                    })
                    .child(visible)
                    .child(menu);

                // The favourite groups the tab collects.
                let sources: Option<AnyElement> = match &item.kind {
                    TabKind::Favorites { sources, .. } => {
                        let open = self.sources_open.get(&id).copied().unwrap_or(selected == 0);
                        let (toggle, toggle_id) = (this.clone(), id.clone());
                        let summary = div()
                            .id(SharedString::from(format!("tab-sources-{id}")))
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(6.))
                            .py(px(4.))
                            .rounded(radius_md())
                            .cursor_pointer()
                            .hover({
                                let hover = p.get("state-hover-surface");
                                move |s| s.bg(hover)
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .min_w(px(0.))
                                    .text_size(px(text::XS))
                                    .text_color(muted)
                                    .child(icon("folder-heart", 16., muted))
                                    .child(div().truncate().child(t(
                                        "side_panel.settings.custom_tabs.favorite_groups_summary",
                                        cx,
                                    )))
                                    .child(Badge::new(selected.to_string()).variant(
                                        if selected > 0 {
                                            BadgeVariant::Secondary
                                        } else {
                                            BadgeVariant::Outline
                                        },
                                    )),
                            )
                            .child(icon(
                                if open { "chevron-up" } else { "chevron-down" },
                                16.,
                                muted,
                            ))
                            .on_click(move |_, _, cx| {
                                toggle.update(cx, |d, cx| {
                                    let now = d
                                        .sources_open
                                        .get(&toggle_id)
                                        .copied()
                                        .unwrap_or_else(|| {
                                            d.draft.iter().find(|i| i.id == toggle_id).is_some_and(
                                                |i| match &i.kind {
                                                    TabKind::Favorites { sources, .. } => {
                                                        sources
                                                            .iter()
                                                            .filter(|k| {
                                                                d.groups
                                                                    .iter()
                                                                    .any(|(g, _)| g == *k)
                                                            })
                                                            .count()
                                                            == 0
                                                    }
                                                    _ => false,
                                                },
                                            )
                                        });
                                    d.sources_open.insert(toggle_id.clone(), !now);
                                    cx.notify();
                                });
                            });
                        let list = open.then(|| self.source_list(&id, sources, &this, window, cx));
                        Some(
                            div()
                                .border_t_1()
                                .border_color(p.get("border"))
                                .px(px(8.))
                                .py(px(4.))
                                .child(summary)
                                .children(list)
                                .into_any_element(),
                        )
                    }
                    _ => None,
                };

                let row = div()
                    .flex()
                    .flex_col()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if custom {
                        p.get("border")
                    } else {
                        gpui::transparent_black()
                    })
                    .bg(if custom {
                        p.get("card")
                    } else {
                        p.alpha("muted", 30.)
                    })
                    .child(header)
                    .children(sources);
                SortableItem::new(&self.sortable, SharedString::from(id), row).into_any_element()
            })
            .collect();

        let add = {
            let add_this = this.clone();
            Button::new(
                "tab-add-favorite",
                t("side_panel.settings.custom_tabs.add_favorite_tab", cx),
            )
            .variant(ButtonVariant::Outline)
            .icon("plus")
            .on_click(move |_, window, cx| {
                add_this.update(cx, |d, cx| d.add_collection(window, cx))
            })
        };

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .line_height(px(text::BASE))
                            .font_weight(FontWeight::MEDIUM)
                            .child(t("side_panel.settings.custom_tabs.title", cx)),
                    )
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .text_color(muted)
                            .child(t("side_panel.settings.custom_tabs.subtitle", cx)),
                    ),
            )
            .child(
                div()
                    .id("custom-tabs-body")
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .max_h(px(max_h))
                    .smooth_scroll_y(window, cx)
                    .py(px(8.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(text::SM))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(t("side_panel.settings.custom_tabs.tab_layout", cx)),
                            )
                            .child(
                                div()
                                    .text_size(px(text::XS))
                                    .text_color(muted)
                                    .child(t("side_panel.settings.custom_tabs.layout_hint", cx)),
                            ),
                    )
                    .child(
                        SortableArea::new(&self.sortable, ids)
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .children(rows),
                    )
                    .child(add),
            )
    }
}

impl TabsDialog {
    /// `FavoriteSourceChecklist`: the remote and local favourite groups as
    /// checkboxes.
    fn source_list(
        &self,
        id: &str,
        selected: &[String],
        this: &Entity<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        if self.groups.is_empty() {
            return div()
                .px(px(8.))
                .py(px(8.))
                .text_size(px(text::XS))
                .text_color(muted)
                .text_center()
                .child(t("side_panel.settings.custom_tabs.no_favorite_groups", cx))
                .into_any_element();
        }
        let (smooth_scroll, smooth_glide) =
            vrcx_0_native_kit::smooth_scroll::smooth_parts("sources-list", window, cx);
        let section = |title_key: &str, local: bool| -> Option<AnyElement> {
            let groups: Vec<&Group> = self
                .groups
                .iter()
                .filter(|(key, _)| key.starts_with("local:") == local)
                .collect();
            if groups.is_empty() {
                return None;
            }
            let rows = groups.into_iter().map(|(key, label)| {
                let (check, text_this, k1, k2, id1, id2) = (
                    this.clone(),
                    this.clone(),
                    key.clone(),
                    key.clone(),
                    id.to_string(),
                    id.to_string(),
                );
                let checked = selected.contains(key);
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(6.))
                    .py(px(4.))
                    .rounded(radius_md())
                    .text_size(px(text::XS))
                    .hover({
                        let hover = p.get("state-hover-surface");
                        move |s| s.bg(hover)
                    })
                    .child(
                        Checkbox::new(SharedString::from(format!("{id}-{key}")), checked)
                            .on_change(move |c, _, cx| {
                                check.update(cx, |d, cx| d.toggle_source(&id1, &k1, c, cx));
                            }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("{id}-{key}-label")))
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .cursor_pointer()
                            .child(label.clone())
                            .on_click(move |_, _, cx| {
                                text_this.update(cx, |d, cx| {
                                    let now = d.draft.iter().any(|i| {
                                        i.id == id2
                                            && matches!(&i.kind, TabKind::Favorites { sources, .. } if sources.contains(&k2))
                                    });
                                    d.toggle_source(&id2, &k2, !now, cx)
                                });
                            }),
                    )
            });
            Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .px(px(6.))
                            .pt(px(4.))
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted)
                            .child(t(title_key, cx).to_uppercase()),
                    )
                    .children(rows)
                    .into_any_element(),
            )
        };
        div()
            .id(SharedString::from(format!("{id}-sources-list")))
            .flex()
            .flex_col()
            .gap(px(8.))
            .mt(px(4.))
            .max_h(px(208.))
            .overflow_y_scroll()
            .track_scroll(&smooth_scroll)
            .child(smooth_glide)
            .rounded(radius_md())
            .bg(p.alpha("muted", 30.))
            .p(px(4.))
            .children(section(
                "side_panel.settings.custom_tabs.remote_groups",
                false,
            ))
            .children(section(
                "side_panel.settings.custom_tabs.local_groups",
                true,
            ))
            .into_any_element()
    }
}

/// `DialogFooter`: Reset to the left, Cancel (outline) and Save.
fn footer(state: &Entity<TabsDialog>, on_save: &OnSave, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let (reset_state, save_state) = (state.clone(), state.clone());
    let on_save = on_save.clone();
    div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
        .child(
            div().mr_auto().child(
                Button::new("tabs-reset", t("common.actions.reset", cx))
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, _, cx| reset_state.update(cx, |d, cx| d.reset(cx))),
            ),
        )
        .child(
            Button::new("tabs-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .on_click(|_, window, cx| super::host::close(DIALOG_ID, window, cx)),
        )
        .child(
            Button::new("tabs-save", t("common.actions.save", cx))
                .size(ButtonSize::Sm)
                .on_click(move |_, window, cx| {
                    let layout = {
                        let d = save_state.read(cx);
                        normalize(&d.with_names(cx))
                    };
                    on_save(layout, cx);
                    super::host::close(DIALOG_ID, window, cx);
                }),
        )
        .into_any_element()
}

/// Opens the dialog on `layout` with the favourite friend `groups`
/// (`setCustomTabsDialogOpen(true)`); Save runs `on_save` with the layout.
pub fn open(
    layout: Vec<TabItem>,
    groups: Vec<Group>,
    session: Entity<Session>,
    store: WorldRooms,
    on_save: OnSave,
    window: &mut Window,
    cx: &mut App,
) {
    let draft = normalize(&layout);
    let mut names = HashMap::new();
    for item in &draft {
        let name = match &item.kind {
            TabKind::Favorites { name, .. } | TabKind::WorldRooms { name, .. } => name.clone(),
            _ => continue,
        };
        let placeholder = t("side_panel.settings.custom_tabs.tab_name", cx);
        names.insert(
            item.id.clone(),
            input_state(&placeholder, &name, window, cx),
        );
    }
    let state = cx.new(|cx| {
        let this = cx.entity().downgrade();
        let sortable = cx.new(|_| {
            SortableState::new(Strategy::VerticalList)
                .axis(Axis::Vertical)
                .distance(6.)
                .on_drag_end(move |end, _, cx| {
                    let _ = this.update(cx, |d: &mut TabsDialog, cx| {
                        let ids: Vec<SharedString> =
                            d.draft.iter().map(|i| i.id.clone().into()).collect();
                        if let Some((from, to)) = end.moved(&ids) {
                            let mut draft = d.with_names(cx);
                            array_move(&mut draft, from, to);
                            d.draft = normalize(&draft);
                            cx.notify();
                        }
                    });
                })
        });
        TabsDialog {
            draft,
            groups,
            names,
            sources_open: HashMap::new(),
            sortable,
            session,
            store,
        }
    });
    let footer_state = state.clone();
    super::host::open(
        DIALOG_ID,
        state,
        super::host::DialogSpec::popover(|viewport| {
            DIALOG_WIDTH.min(f32::from(viewport.width) - 32.)
        })
        .footer(move |_, cx| footer(&footer_state, &on_save, cx)),
        window,
        cx,
    );
}
