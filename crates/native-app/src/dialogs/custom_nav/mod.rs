//! `CustomNavDialog` (`src/components/layout/CustomNavDialog.tsx`,
//! `custom-nav-dialog/*`, `NavIconPicker`): the Customize Navigation
//! dialog. The visible layout is a drag-sortable list of items and folders
//! (icon picker, hide, dashboard edit / delete, folder rename / ungroup /
//! "move into folder"), the hidden items sit in a second column. Confirm
//! stores the layout and hidden keys as `saveNavMenuModel` does; New
//! Dashboard and the dashboard actions apply immediately.
//!
//! The pure layout model is [`layout`]; the stored-layout rules live in
//! [`crate::nav`]. It opens on the app's dialog stack ([`super::host`]).

pub mod layout;

use std::collections::HashMap;
use std::rc::Rc;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{
    div, prelude::*, Animation, AnimationExt, AnyElement, App, Context, Entity, FontWeight,
    SharedString, Window,
};
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::{Align, Popover, Tipped};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::sortable::{
    DragHandle, Droppable, SortableArea, SortableItem, SortableState, Strategy,
};
use vrcx_0_native_kit::theme::{radius_lg, radius_md, radius_xl, text, theme};

use self::layout::{
    clean_layout, clone_layout, create_folder_id, create_folder_item, drag_end, folder_drop_id,
    folder_sortable_id, insert_key_into_layout, is_dashboard_key, item_sortable_id,
    move_item_to_folder, remove_key_from_layout, to_values, ungroup_folder, Folder, Layout,
    LayoutEntry, Placement,
};
use crate::entity::actions;
use crate::entity::modal::{self, Confirm, Prompt};
use crate::nav::{self, icon_key, is_tool_key, kebab, Definition, FOLDER_ICON_KEY, NAV_ICON_KEY};
use crate::session::Session;
use crate::sidepanel_tabs::NAV_ICON_OPTIONS;

const DIALOG_ID: &str = "custom-nav";
/// `sm:max-w-3xl`.
const DIALOG_WIDTH: f32 = 768.;
/// The hidden column: `15rem`.
const HIDDEN_COLUMN: f32 = 240.;
/// `JUST_MOVED_RESET_MS`: how long a moved row keeps its entrance class.
const JUST_MOVED_RESET_MS: u64 = 260;
/// `JUST_MOVED_CLASS`: `animate-in fade-in-0 slide-in-from-top-1
/// duration-[160ms] ease-[cubic-bezier(0.23,1,0.32,1)]`.
const JUST_MOVED_MS: u64 = 160;

/// The icon picker's change callback (`onValueChange`): the chosen
/// `lucide:Name` key.
type OnIcon = Rc<dyn Fn(String, &mut App)>;

struct CustomNavDialog {
    session: Entity<Session>,
    /// `definitions`: the built-ins and the dashboards.
    definitions: Vec<Definition>,
    /// `localLayout`.
    layout: Layout,
    /// `localHiddenKeys`, in the order they were hidden.
    hidden: Vec<String>,
    /// `hiddenPlacement`: where a hidden item goes back to.
    placement: HashMap<String, Placement>,
    /// `defaultLayout`, to Restore Default.
    default_layout: Vec<Value>,
    sortable: Entity<SortableState>,
    /// `justMovedKey`: the item that just changed column or folder.
    just_moved: String,
    /// Restarts the entrance animation and ignores stale reset timers.
    just_moved_epoch: u64,
}

/// `definitionLabel`.
fn definition_label(def: &Definition, cx: &App) -> SharedString {
    if def.custom_label {
        def.label.clone().into()
    } else {
        t(&def.label, cx)
    }
}

/// `customNavActionLabel`.
fn action_label(key: &str, value: &str, cx: &App) -> SharedString {
    t_with(
        &format!("nav_menu.custom_nav.dynamic.{key}"),
        &[("value", value.to_string())],
        cx,
    )
}

impl CustomNavDialog {
    fn definition(&self, key: &str) -> Option<&Definition> {
        self.definitions.iter().find(|d| d.key == key)
    }

    /// `definitionMap` rebuilt from the stored dashboards.
    fn refresh_definitions(&mut self, cx: &mut Context<Self>) {
        let raw = self.session.read(cx).dashboards_raw.clone();
        self.definitions = nav::all_definitions(&raw);
    }

    /// `updateEntryIcon`.
    fn update_entry_icon(
        &mut self,
        index: usize,
        icon: &str,
        fallback: &str,
        cx: &mut Context<Self>,
    ) {
        let icon = icon_key(icon, fallback);
        match self.layout.get_mut(index) {
            Some(LayoutEntry::Item { icon: slot, .. }) => *slot = icon,
            Some(LayoutEntry::Folder(folder)) => folder.icon = icon,
            None => return,
        }
        cx.notify();
    }

    /// `updateFolderChildIcon`.
    fn update_folder_child_icon(
        &mut self,
        folder: usize,
        item: usize,
        icon: &str,
        fallback: &str,
        cx: &mut Context<Self>,
    ) {
        let icon = icon_key(icon, fallback);
        if let Some(LayoutEntry::Folder(folder)) = self.layout.get_mut(folder) {
            if let Some(slot) = folder.items.get_mut(item) {
                *slot = create_folder_item(&slot.key.clone(), &icon);
                cx.notify();
            }
        }
    }

    /// `setJustMovedKey(key)` and its `JUST_MOVED_RESET_MS` reset timer.
    fn mark_moved(&mut self, key: &str, cx: &mut Context<Self>) {
        self.just_moved = key.to_string();
        self.just_moved_epoch += 1;
        let epoch = self.just_moved_epoch;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(JUST_MOVED_RESET_MS))
                .await;
            let _ = this.update(cx, |d, cx| {
                if d.just_moved_epoch == epoch {
                    d.just_moved.clear();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `JUST_MOVED_CLASS` on `el` while `key` is the just-moved item: a
    /// 160ms fade in sliding down from 4px above.
    fn entrance(&self, key: &str, el: impl IntoElement + Styled + 'static) -> AnyElement {
        if self.just_moved != key {
            return el.into_any_element();
        }
        el.with_animation(
            SharedString::from(format!("cn-moved-{key}-{}", self.just_moved_epoch)),
            Animation::new(std::time::Duration::from_millis(JUST_MOVED_MS)),
            |el, delta| {
                // `cubic-bezier(0.23, 1, 0.32, 1)`: a quint-like ease-out.
                let eased = 1. - (1. - delta).powi(5);
                el.relative().top(px(-4. * (1. - eased))).opacity(eased)
            },
        )
        .into_any_element()
    }

    /// `hideItem`.
    fn hide_item(&mut self, key: &str, cx: &mut Context<Self>) {
        let (next, _, placement) = remove_key_from_layout(&self.layout, key);
        self.layout = next;
        if let Some(placement) = placement {
            self.placement.insert(key.to_string(), placement);
        }
        if !is_tool_key(key) && !self.hidden.iter().any(|k| k == key) {
            self.hidden.push(key.to_string());
        }
        self.mark_moved(key, cx);
        cx.notify();
    }

    /// `showItem`.
    fn show_item(&mut self, key: &str, cx: &mut Context<Self>) {
        let placement = self.placement.remove(key);
        self.hidden.retain(|k| k != key);
        self.layout = insert_key_into_layout(&self.layout, key, placement.as_ref());
        self.mark_moved(key, cx);
        cx.notify();
    }

    /// `moveItemToFolder`.
    fn move_to_folder(&mut self, key: &str, folder_id: &str, cx: &mut Context<Self>) {
        if let Some(next) = move_item_to_folder(&self.layout, key, folder_id) {
            self.layout = next;
            self.mark_moved(key, cx);
            cx.notify();
        }
    }

    /// `ungroupFolder`.
    fn ungroup(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(next) = ungroup_folder(&self.layout, index) {
            self.layout = next;
            cx.notify();
        }
    }

    /// `addFolder`: asks for the name, then appends the folder.
    fn add_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let options = Prompt {
            title: t("nav_menu.custom_nav.new_folder", cx).to_string(),
            input_value: String::new(),
            confirm_text: t("common.actions.confirm", cx).to_string(),
            cancel_text: t("nav_menu.custom_nav.cancel", cx).to_string(),
            ..Default::default()
        };
        modal::prompt_required(
            options,
            "",
            move |value, _, cx| {
                let Some(name) = value
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty())
                else {
                    return;
                };
                this.update(cx, |d, cx| {
                    d.layout.push(LayoutEntry::Folder(Folder {
                        id: create_folder_id(),
                        name,
                        name_key: None,
                        icon: icon_key(FOLDER_ICON_KEY, ""),
                        items: Vec::new(),
                    }));
                    cx.notify();
                });
            },
            window,
            cx,
        );
    }

    /// `editFolder`: renames the folder (it no longer follows a name key).
    fn edit_folder(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(LayoutEntry::Folder(folder)) = self.layout.get(index) else {
            return;
        };
        let id = folder.id.clone();
        let this = cx.entity();
        let options = Prompt {
            title: t("nav_menu.custom_nav.edit_folder", cx).to_string(),
            input_value: folder.name.clone(),
            confirm_text: t("common.actions.confirm", cx).to_string(),
            cancel_text: t("nav_menu.custom_nav.cancel", cx).to_string(),
            ..Default::default()
        };
        modal::prompt_required(
            options,
            "",
            move |value, _, cx| {
                let Some(name) = value
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty())
                else {
                    return;
                };
                this.update(cx, |d, cx| {
                    // The TSX renames by index; the folder's id is the same
                    // unless the layout changed meanwhile.
                    if let Some(folder) = layout::find_folder_mut(&mut d.layout, &id) {
                        folder.name = name;
                        folder.name_key = None;
                        cx.notify();
                    }
                });
            },
            window,
            cx,
        );
    }

    /// `addDashboard`: creates the dashboard now (it applies immediately) and
    /// appends it to the layout. Returns its id.
    fn add_dashboard(&mut self, cx: &mut Context<Self>) -> String {
        let name = t("dashboard.default_name", cx).to_string();
        let raw = self.session.read(cx).dashboards_raw.clone();
        let (id, json) = nav::add_dashboard(&raw, &name);
        self.session.update(cx, |s, cx| {
            s.set_nav_config_or(
                None,
                Some(json),
                "component.custom_nav.toast.failed_to_create_dashboard",
                cx,
            )
        });
        self.refresh_definitions(cx);
        self.layout.push(LayoutEntry::Item {
            key: format!("dashboard-{id}"),
            icon: String::new(),
        });
        cx.notify();
        id
    }

    /// `editDashboard`: the name prompt, then `updateDashboard`.
    fn edit_dashboard(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = nav::dashboard_id(key).map(String::from) else {
            return;
        };
        let Some(def) = self.definition(key) else {
            return;
        };
        let name = def.label.clone();
        let icon = icon_key(&def.icon, "lucide:LayoutDashboard");
        let this = cx.entity();
        let options = Prompt {
            title: t("nav_menu.custom_nav.edit_dashboard", cx).to_string(),
            description: id.clone(),
            input_value: name,
            confirm_text: t("common.actions.confirm", cx).to_string(),
            cancel_text: t("nav_menu.custom_nav.cancel", cx).to_string(),
        };
        modal::prompt_required(
            options,
            "",
            move |value, _, cx| {
                let Some(name) = value
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty())
                else {
                    return;
                };
                this.update(cx, |d, cx| {
                    let raw = d.session.read(cx).dashboards_raw.clone();
                    match nav::update_dashboard(&raw, &id, &name, &icon) {
                        Some(json) => {
                            d.session.update(cx, |s, cx| {
                                s.set_nav_config_or(
                                    None,
                                    Some(json),
                                    "component.custom_nav.toast.failed_to_update_dashboard",
                                    cx,
                                )
                            });
                            d.refresh_definitions(cx);
                            let title = t("message.update_success", cx);
                            actions::toast(ToastKind::Success, title, cx);
                            cx.notify();
                        }
                        None => {
                            let title =
                                t("component.custom_nav.toast.failed_to_update_dashboard", cx);
                            actions::toast(ToastKind::Error, title, cx);
                        }
                    }
                });
            },
            window,
            cx,
        );
    }

    /// `removeDashboard`: confirms, deletes the dashboard now and drops its
    /// entry from the layout.
    fn delete_dashboard(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = nav::dashboard_id(key).map(String::from) else {
            return;
        };
        let key = key.to_string();
        let this = cx.entity();
        let options = Confirm {
            title: t("dashboard.confirmations.delete_title", cx).to_string(),
            description: format!(
                "{} {}",
                t("dashboard.confirmations.delete_description", cx),
                t("nav_menu.custom_nav.applies_immediately", cx)
            ),
            destructive: true,
            ..Default::default()
        };
        modal::confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                this.update(cx, |d, cx| {
                    let raw = d.session.read(cx).dashboards_raw.clone();
                    let json = nav::remove_dashboard(&raw, &id);
                    d.session.update(cx, |s, cx| {
                        s.set_nav_config_or(
                            None,
                            Some(json),
                            "component.custom_nav.toast.failed_to_delete_dashboard",
                            cx,
                        )
                    });
                    d.refresh_definitions(cx);
                    d.layout = remove_key_from_layout(&d.layout, &key).0;
                    cx.notify();
                });
            },
            window,
            cx,
        );
    }

    /// `resetLayout`: confirms, then the default layout with nothing hidden.
    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let restore = t("nav_menu.custom_nav.restore_default", cx).to_string();
        let options = Confirm {
            title: restore.clone(),
            description: t("nav_menu.custom_nav.restore_default_description", cx).to_string(),
            destructive: true,
            confirm_text: restore,
            cancel_text: t("nav_menu.custom_nav.cancel", cx).to_string(),
        };
        modal::confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                this.update(cx, |d, cx| {
                    d.layout = clone_layout(&d.default_layout);
                    d.hidden = Vec::new();
                    d.placement = layout::build_hidden_placement_map(&d.default_layout, &[]);
                    cx.notify();
                });
            },
            window,
            cx,
        );
    }

    /// `saveNavMenuModel`: stores the cleaned layout and the hidden keys, and
    /// rebuilds the menu. A failed write toasts `failure_key`
    /// (`handleCustomNavSave` / `handleDashboardCreatedFromCustomNav`).
    fn save(&mut self, failure_key: &'static str, cx: &mut Context<Self>) {
        let layout = to_values(&clean_layout(&self.layout));
        let raw = self.session.read(cx).dashboards_raw.clone();
        let json = nav::save_model(&layout, &self.hidden, &raw, |k| t(k, cx).to_string());
        self.session.update(cx, |s, cx| {
            s.set_nav_config_or(Some(json), None, failure_key, cx)
        });
    }
}

/// A `ghost` `icon-sm` button with a tooltip (`IconAction`).
fn icon_action(
    id: SharedString,
    label: SharedString,
    glyph: &str,
    destructive: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let mut button = Button::new(id.clone(), "")
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::IconSm)
        .icon(glyph.to_string())
        .on_click(move |_, window, cx| on_click(window, cx));
    if destructive {
        button = button.text_color(theme(cx).palette().get("destructive"));
    }
    Tipped::new(SharedString::from(format!("{id}-tip")), button, label).into_any_element()
}

/// `NavIconPicker`: the current icon as a ghost button, a grid of the
/// picker's icons in its popover.
fn icon_picker(
    id: SharedString,
    value: &str,
    fallback: &str,
    label: SharedString,
    on_change: OnIcon,
) -> AnyElement {
    let current = icon_key(value, fallback);
    let current_name = current
        .strip_prefix("lucide:")
        .unwrap_or("Circle")
        .to_string();
    let trigger = Tipped::new(
        SharedString::from(format!("{id}-tip")),
        Button::new(SharedString::from(format!("{id}-btn")), "")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconSm)
            .icon(kebab(&current_name)),
        label,
    );
    Popover::new(SharedString::from(format!("{id}-pop")), trigger)
        .width(268.)
        .align(Align::Start)
        .flush()
        .content(move |close, _, cx| {
            let primary = theme(cx).palette().get("primary");
            div()
                .flex()
                .flex_wrap()
                .gap(px(4.))
                .p(px(8.))
                .children(NAV_ICON_OPTIONS.iter().map(|(name, option_label)| {
                    let selected = *name == current_name;
                    let (on_change, close) = (on_change.clone(), close.clone());
                    let key = format!("lucide:{name}");
                    let mut button =
                        Button::new(SharedString::from(format!("{id}-opt-{name}")), "")
                            .variant(if selected {
                                ButtonVariant::Secondary
                            } else {
                                ButtonVariant::Ghost
                            })
                            .size(ButtonSize::IconSm)
                            .icon(kebab(name))
                            .on_click(move |_, window, cx| {
                                on_change(key.clone(), cx);
                                close(window, cx);
                            });
                    if selected {
                        button = button.text_color(primary);
                    }
                    Tipped::new(
                        SharedString::from(format!("{id}-opt-tip-{name}")),
                        button,
                        *option_label,
                    )
                    .intent()
                }))
        })
        .into_any_element()
}

/// One `ColumnShell`: an uppercase title with its count over a scrolling
/// body.
fn column(
    id: &'static str,
    title: SharedString,
    count: usize,
    max_h: f32,
    body: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Div {
    let muted = theme(cx).palette().get("muted-foreground");
    div()
        .flex()
        .flex_col()
        .min_h(px(0.))
        .gap(px(8.))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(8.))
                .px(px(4.))
                .child(
                    div()
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title.to_uppercase()),
                )
                .child(
                    div()
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .text_color(muted)
                        .child(count.to_string()),
                ),
        )
        .child(
            div()
                .id(id)
                .min_h(px(0.))
                .max_h(px(max_h))
                .smooth_scroll_y(window, cx)
                .pr(px(4.))
                .child(body),
        )
}

impl CustomNavDialog {
    /// `DragHandleButton`.
    fn grip(&self, sortable_id: &str, label: SharedString, cx: &App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let hover = p.get("muted");
        DragHandle::new(
            &self.sortable,
            SharedString::from(sortable_id.to_string()),
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(28.))
                .flex_none()
                .rounded(radius_md())
                .cursor_grab()
                .hover(move |s| s.bg(hover))
                .child(icon("grip-vertical", 16., p.get("muted-foreground"))),
        )
        .label(label)
        .into_any_element()
    }

    /// `NavDefinitionRow`.
    fn item_row(
        &self,
        key: &str,
        def: &Definition,
        entry_icon: &str,
        indent: bool,
        on_icon: OnIcon,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let label = definition_label(def, cx);
        let sortable_id = item_sortable_id(key);
        let dragging = self.sortable.read(cx).is_dragging(&sortable_id);
        let value = if entry_icon.is_empty() {
            def.icon.as_str()
        } else {
            entry_icon
        };
        let mut row = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(4.))
            .py(px(4.))
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .text_size(px(text::SM))
            .when(dragging, |el| el.opacity(0.5))
            .when(indent, |el| el.ml(px(24.)))
            .child(self.grip(&sortable_id, action_label("drag_value", &label, cx), cx))
            .child(icon_picker(
                SharedString::from(format!("cn-icon-{key}")),
                value,
                &def.icon,
                action_label("icon_for_value", &label, cx),
                on_icon,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .px(px(4.))
                    .child(label.clone()),
            );
        if is_dashboard_key(key) {
            let (edit, delete) = (this.clone(), this.clone());
            let (edit_key, delete_key) = (key.to_string(), key.to_string());
            row = row
                .child(icon_action(
                    SharedString::from(format!("cn-edit-{key}")),
                    action_label("edit_value", &label, cx),
                    "pencil",
                    false,
                    move |window, cx| {
                        let key = edit_key.clone();
                        edit.update(cx, |d, cx| d.edit_dashboard(&key, window, cx));
                    },
                    cx,
                ))
                .child(icon_action(
                    SharedString::from(format!("cn-delete-{key}")),
                    action_label("delete_value", &label, cx),
                    "trash-2",
                    true,
                    move |window, cx| {
                        let key = delete_key.clone();
                        delete.update(cx, |d, cx| d.delete_dashboard(&key, window, cx));
                    },
                    cx,
                ));
        }
        let (hide, hide_key) = (this, key.to_string());
        let tool = is_tool_key(key);
        row = row.child(icon_action(
            SharedString::from(format!("cn-hide-{key}")),
            if tool {
                t("nav_menu.custom_nav.unpin_from_nav", cx)
            } else {
                action_label("hide_value", &label, cx)
            },
            if tool { "trash-2" } else { "eye-off" },
            tool,
            move |_, cx| {
                let key = hide_key.clone();
                hide.update(cx, |d, cx| d.hide_item(&key, cx));
            },
            cx,
        ));
        let row = self.entrance(key, row);
        SortableItem::new(&self.sortable, SharedString::from(sortable_id), row).into_any_element()
    }

    /// `FolderAddItemsButton`: the top-level items to move into the folder.
    fn add_items_button(&self, folder: &Folder, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let label = t("nav_menu.custom_nav.move_into_folder", cx);
        let candidates: Vec<(String, SharedString, String)> = self
            .layout
            .iter()
            .filter_map(|entry| {
                let LayoutEntry::Item { key, icon } = entry else {
                    return None;
                };
                let def = self.definition(key)?;
                let value = if icon.is_empty() { &def.icon } else { icon };
                let glyph = kebab(
                    icon_key(value, NAV_ICON_KEY)
                        .strip_prefix("lucide:")
                        .unwrap_or("Circle"),
                );
                Some((key.clone(), definition_label(def, cx), glyph))
            })
            .collect();
        let id = folder.id.clone();
        let trigger = Tipped::new(
            SharedString::from(format!("cn-add-tip-{id}")),
            Button::new(SharedString::from(format!("cn-add-{id}")), "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("list-plus")
                .disabled(candidates.is_empty()),
            label,
        );
        Popover::new(SharedString::from(format!("cn-add-pop-{id}")), trigger)
            .width(256.)
            .align(Align::End)
            .flush()
            .content(move |close, window, cx| {
                let p = theme(cx).palette().clone();
                div()
                    .id("cn-add-list")
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .max_h(px(288.))
                    .smooth_scroll_y(window, cx)
                    .p(px(4.))
                    .children(candidates.into_iter().map(|(key, label, glyph)| {
                        let (this, folder, close, pick) =
                            (this.clone(), id.clone(), close.clone(), key.clone());
                        let hover = p.get("muted");
                        div()
                            .id(SharedString::from(format!("cn-add-opt-{key}")))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(8.))
                            .py(px(6.))
                            .rounded(radius_lg())
                            .cursor_pointer()
                            .text_size(px(text::SM))
                            .hover(move |s| s.bg(hover))
                            .child(icon(&glyph, 16., p.get("foreground")))
                            .child(div().flex_1().min_w(px(0.)).truncate().child(label))
                            .on_click(move |_, window, cx| {
                                this.update(cx, |d, cx| d.move_to_folder(&pick, &folder, cx));
                                close(window, cx);
                            })
                    }))
            })
            .into_any_element()
    }

    /// `FolderHeaderRow`.
    fn folder_row(&self, index: usize, folder: &Folder, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let sortable_id = folder_sortable_id(&folder.id);
        let dragging = self.sortable.read(cx).is_dragging(&sortable_id);
        let name = folder.name.clone();
        let count = t_with(
            "nav_menu.custom_nav.folder_item_count",
            &[("count", folder.items.len().to_string())],
            cx,
        );
        let on_icon: OnIcon = {
            let this = this.clone();
            Rc::new(move |icon: String, cx: &mut App| {
                this.update(cx, |d, cx| {
                    d.update_entry_icon(index, &icon, FOLDER_ICON_KEY, cx)
                });
            })
        };
        let (rename, ungroup) = (this.clone(), this);
        let row = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(4.))
            .py(px(4.))
            .rounded(radius_md())
            .bg(p.alpha("muted", 40.))
            .text_size(px(text::SM))
            .font_weight(FontWeight::MEDIUM)
            .when(dragging, |el| el.opacity(0.5))
            .child(self.grip(&sortable_id, action_label("drag_value", &name, cx), cx))
            .child(icon_picker(
                SharedString::from(format!("cn-icon-{}", folder.id)),
                &folder.icon,
                FOLDER_ICON_KEY,
                action_label("icon_for_value", &name, cx),
                on_icon,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .px(px(4.))
                    .child(name.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(text::XS))
                    .text_color(p.get("muted-foreground"))
                    .child(count),
            )
            .child(self.add_items_button(folder, cx))
            .child(icon_action(
                SharedString::from(format!("cn-rename-{}", folder.id)),
                action_label("rename_value", &name, cx),
                "pencil",
                false,
                move |window, cx| {
                    rename.update(cx, |d, cx| d.edit_folder(index, window, cx));
                },
                cx,
            ))
            .child(icon_action(
                SharedString::from(format!("cn-ungroup-{}", folder.id)),
                t("nav_menu.custom_nav.ungroup_folder", cx),
                "ungroup",
                false,
                move |_, cx| {
                    ungroup.update(cx, |d, cx| d.ungroup(index, cx));
                },
                cx,
            ));
        SortableItem::new(&self.sortable, SharedString::from(sortable_id), row).into_any_element()
    }

    /// `FolderDropZone`.
    fn drop_zone(&self, folder_id: &str, cx: &App) -> AnyElement {
        let p = theme(cx).palette().clone();
        Droppable::new(
            &self.sortable,
            SharedString::from(folder_drop_id(folder_id)),
            div()
                .ml(px(24.))
                .px(px(8.))
                .py(px(6.))
                .rounded(radius_md())
                .border_1()
                .border_dashed()
                .border_color(p.get("border"))
                .text_size(px(text::XS))
                .text_color(p.get("muted-foreground"))
                .child(t("nav_menu.custom_nav.folder_drop_here", cx)),
        )
        .into_any_element()
    }

    /// The visible column's rows, in layout order.
    fn visible_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let mut rows = Vec::new();
        for (index, entry) in self.layout.iter().enumerate() {
            match entry {
                LayoutEntry::Folder(folder) => {
                    let mut children: Vec<AnyElement> = Vec::new();
                    for (child_index, item) in folder.items.iter().enumerate() {
                        let Some(def) = self.definition(&item.key) else {
                            continue;
                        };
                        let fallback = def.icon.clone();
                        let on_icon: OnIcon = {
                            let this = this.clone();
                            Rc::new(move |icon: String, cx: &mut App| {
                                this.update(cx, |d, cx| {
                                    d.update_folder_child_icon(
                                        index,
                                        child_index,
                                        &icon,
                                        &fallback,
                                        cx,
                                    )
                                });
                            })
                        };
                        children.push(self.item_row(&item.key, def, &item.icon, true, on_icon, cx));
                    }
                    let body = if folder.items.is_empty() {
                        self.drop_zone(&folder.id, cx)
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .children(children)
                            .into_any_element()
                    };
                    rows.push(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .p(px(8.))
                            .rounded(radius_lg())
                            .border_1()
                            .border_color(p.get("border"))
                            .child(self.folder_row(index, folder, cx))
                            .child(body)
                            .into_any_element(),
                    );
                }
                LayoutEntry::Item { key, icon } => {
                    let Some(def) = self.definition(key) else {
                        continue;
                    };
                    let fallback = def.icon.clone();
                    let on_icon: OnIcon = {
                        let this = this.clone();
                        Rc::new(move |icon: String, cx: &mut App| {
                            this.update(cx, |d, cx| {
                                d.update_entry_icon(index, &icon, &fallback, cx)
                            });
                        })
                    };
                    rows.push(self.item_row(key, def, icon, false, on_icon, cx));
                }
            }
        }
        rows
    }

    /// The hidden column's buttons (`hiddenItems`).
    fn hidden_rows(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let items: Vec<(String, SharedString)> = self
            .definitions
            .iter()
            .filter(|d| self.hidden.contains(&d.key) && !is_tool_key(&d.key))
            .map(|d| (d.key.clone(), definition_label(d, cx)))
            .collect();
        if items.is_empty() {
            return div()
                .px(px(8.))
                .py(px(12.))
                .rounded(radius_md())
                .border_1()
                .border_dashed()
                .border_color(p.get("border"))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .text_color(p.get("muted-foreground"))
                .text_center()
                .child(t("nav_menu.custom_nav.hidden_empty", cx))
                .into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .children(items.into_iter().map(|(key, label)| {
                let (this, show) = (this.clone(), key.clone());
                let hover = p.get("muted");
                let row = div()
                    .id(SharedString::from(format!("cn-show-{key}")))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(radius_lg())
                    .cursor_pointer()
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .hover(move |s| s.bg(hover))
                    .child(icon("eye", 16., p.get("muted-foreground")))
                    .child(div().flex_1().min_w(px(0.)).truncate().child(label.clone()))
                    .on_click(move |_, _, cx| {
                        this.update(cx, |d, cx| d.show_item(&show, cx));
                    });
                self.entrance(&key, row)
            }))
            .into_any_element()
    }
}

impl Render for CustomNavDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        // `max-h-[85vh]` less the header and footer.
        let max_h = (css(window.viewport_size().height) * 0.85 - 190.).max(160.);
        let ids: Vec<SharedString> = layout::build_visible_nodes(&self.layout)
            .into_iter()
            .map(|node| node.sortable_id.into())
            .collect();
        let visible_count: usize = self
            .layout
            .iter()
            .map(|entry| match entry {
                LayoutEntry::Folder(folder) => folder.items.len(),
                LayoutEntry::Item { .. } => 1,
            })
            .sum();
        let rows = self.visible_rows(cx);
        let hidden = self.hidden_rows(cx);
        let hidden_count = self
            .definitions
            .iter()
            .filter(|d| self.hidden.contains(&d.key) && !is_tool_key(&d.key))
            .count();
        let visible = column(
            "cn-visible",
            t("nav_menu.custom_nav.visible_items", cx),
            visible_count,
            max_h,
            SortableArea::new(&self.sortable, ids)
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(rows),
            window,
            cx,
        );
        let hidden = column(
            "cn-hidden",
            t("nav_menu.custom_nav.hidden_items", cx),
            hidden_count,
            max_h,
            hidden,
            window,
            cx,
        );
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .line_height(px(text::BASE))
                            .font_weight(FontWeight::MEDIUM)
                            .child(t("nav_menu.custom_nav.dialog_title", cx)),
                    )
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .text_color(p.get("muted-foreground"))
                            .child(t("nav_menu.custom_nav.dialog_description", cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .min_h(px(0.))
                    .child(visible.flex_1().min_w(px(0.)))
                    .child(hidden.w(px(HIDDEN_COLUMN)).flex_none()),
            )
    }
}

/// `CustomNavDialogFooter`: New Folder and New Dashboard to the left;
/// Restore Default, Cancel and Confirm to the right.
fn footer(state: &Entity<CustomNavDialog>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let (folder, dashboard, reset, save) =
        (state.clone(), state.clone(), state.clone(), state.clone());
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .child(
                    Button::new("cn-new-folder", t("nav_menu.custom_nav.new_folder", cx))
                        .variant(ButtonVariant::Outline)
                        .icon("folder-plus")
                        .on_click(move |_, window, cx| {
                            folder.update(cx, |d, cx| d.add_folder(window, cx));
                        }),
                )
                .child(
                    Button::new("cn-new-dashboard", t("dashboard.new_dashboard", cx))
                        .variant(ButtonVariant::Outline)
                        .icon("plus")
                        .on_click(move |_, window, cx| {
                            // `onDashboardCreated`: save the layout, close,
                            // open the new dashboard in the editor.
                            let id = dashboard.update(cx, |d, cx| {
                                let id = d.add_dashboard(cx);
                                d.save(
                                    "component.app_nav_menu.toast.failed_to_save_dashboard_navigation",
                                    cx,
                                );
                                id
                            });
                            super::host::close(DIALOG_ID, window, cx);
                            crate::dashboard::request_edit(&id, cx);
                            actions::navigate(format!("dashboard-{id}"), window, cx);
                        }),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    Button::new("cn-reset", t("nav_menu.custom_nav.restore_default", cx))
                        .variant(ButtonVariant::Ghost)
                        .text_color(p.get("muted-foreground"))
                        .icon("rotate-ccw")
                        .on_click(move |_, window, cx| {
                            reset.update(cx, |d, cx| d.reset(window, cx));
                        }),
                )
                .child(div().w(px(1.)).h(px(20.)).bg(p.get("border")))
                .child(
                    Button::new("cn-cancel", t("nav_menu.custom_nav.cancel", cx))
                        .variant(ButtonVariant::Secondary)
                        .on_click(|_, window, cx| super::host::close(DIALOG_ID, window, cx)),
                )
                .child(
                    Button::new("cn-save", t("common.actions.confirm", cx)).on_click(
                        move |_, window, cx| {
                            save.update(cx, |d, cx| {
                                d.save(
                                    "component.app_nav_menu.toast.failed_to_save_custom_navigation",
                                    cx,
                                )
                            });
                            let title = t("message.update_success", cx);
                            actions::toast(ToastKind::Success, title, cx);
                            super::host::close(DIALOG_ID, window, cx);
                        },
                    ),
                ),
        )
        .into_any_element()
}

/// Opens the dialog on the session's stored layout (`setCustomNavDialogOpen
/// (true)`).
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let (stored_layout, stored_dashboards) = {
        let s = session.read(cx);
        (s.nav_layout_raw.clone(), s.dashboards_raw.clone())
    };
    let model = nav::load_model(&stored_layout, &stored_dashboards, |k| t(k, cx).to_string());
    let hidden: Vec<String> = model
        .hidden_keys
        .iter()
        .filter(|k| !is_tool_key(k))
        .cloned()
        .collect();
    let placement = layout::build_hidden_placement_map(&model.default_layout, &model.hidden_keys);
    let layout = clone_layout(&model.layout);
    let session = session.clone();
    let state = cx.new(|cx| {
        let this = cx.entity().downgrade();
        let sortable = cx.new(|_| {
            SortableState::new(Strategy::VerticalList)
                .distance(6.)
                .on_drag_end(move |end, _, cx| {
                    if end.canceled {
                        return;
                    }
                    let over = end.over.as_ref().map(|o| o.to_string());
                    let _ = this.update(cx, |d: &mut CustomNavDialog, cx| {
                        if let Some(next) = drag_end(&d.layout, &end.active, over.as_deref()) {
                            d.layout = next;
                            cx.notify();
                        }
                    });
                })
        });
        CustomNavDialog {
            session,
            definitions: model.definitions,
            layout,
            hidden,
            placement,
            default_layout: model.default_layout,
            sortable,
            just_moved: String::new(),
            just_moved_epoch: 0,
        }
    });
    let footer_state = state.clone();
    super::host::open(
        DIALOG_ID,
        state,
        super::host::DialogSpec::popover(|viewport| {
            DIALOG_WIDTH.min(f32::from(viewport.width) - 32.)
        })
        .footer(move |_, cx| footer(&footer_state, cx)),
        window,
        cx,
    );
}
