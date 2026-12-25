//! `AppNavMenu` / `AppSidebar`: the nav sidebar with its item context
//! menus, dashboard actions, notification dots, collapsed folder dropdowns,
//! the Ctrl+1..9 shortcuts and the drag-to-resize edge.

use std::collections::HashSet;

use gpui::ElementId;
use vrcx_0_native_kit::components::Expandable;
use vrcx_0_native_kit::overlay::{ContextMenu, MenuEntry, SubMenu, Tipped};
use vrcx_0_native_kit::panels::{ToastKind, ToastOptions};

use super::*;
use crate::entity::modal::{self, Confirm};
use crate::nav::{self, dashboard_id, is_tool_key};
use crate::session::normalize_nav_width;

/// `NAV_SHORTCUT_POSITION_LIMIT`.
const SHORTCUT_LIMIT: usize = 9;
/// Tools whose action is a routed page (`ToolAction` `type: 'route'`).
const ROUTE_TOOLS: &[&str] = &[
    "tool-screenshot-metadata",
    "tool-gallery",
    "tool-inventory",
    "tool-vrchat-log",
    "tool-chatbox",
    "tool-group-moderation",
    "tool-my-groups",
];

/// The stored `navWidth`, the default before the config loads.
fn nav_width(s: &Session) -> f32 {
    if s.nav_width >= 64. {
        s.nav_width
    } else {
        240.
    }
}

/// `navToggleLabelKey`: pin / unpin while peeking is on, else expand /
/// collapse.
fn toggle_label_key(sidebar_open: bool, pin_toggle: bool) -> &'static str {
    match (pin_toggle, sidebar_open) {
        (true, true) => "nav_tooltip.unpin_nav",
        (true, false) => "nav_tooltip.pin_nav",
        (false, true) => "nav_tooltip.collapse_nav",
        (false, false) => "nav_tooltip.expand_nav",
    }
}

/// `getNavShortcutEntries`: the first nine entries, folders flattened.
fn shortcut_entries(items: &[MenuItem]) -> Vec<&Entry> {
    items
        .iter()
        .flat_map(|item| match item {
            MenuItem::Entry(entry) => std::slice::from_ref(entry).iter(),
            MenuItem::Folder { children, .. } => children.iter(),
        })
        .take(SHORTCUT_LIMIT)
        .collect()
}

/// `row` with a shortcut hint badge laid over its right end.
fn with_badge(
    row: impl IntoElement,
    top: f32,
    keys: impl Into<SharedString>,
    cx: &App,
) -> AnyElement {
    div()
        .relative()
        .w_full()
        .child(row)
        .child(
            div()
                .absolute()
                .top(px(top))
                .right(px(4.))
                .child(crate::dialogs::shortcuts::shortcut_key(keys, cx)),
        )
        .into_any_element()
}

/// Whether a row reserves the right-end action slot (`(isDashboardEntry ||
/// isToolEntry) && 'pr-8'`, `showShortcut && 'pr-8'`).
fn has_action_slot(key: &str, hint: Option<usize>) -> bool {
    dashboard_id(key).is_some() || is_tool_key(key) || hint.is_some()
}

/// The `…` trigger of a dashboard or tool row (`SidebarMenuAction`
/// `showOnHover`, `size-5`).
#[derive(IntoElement)]
struct MoreTrigger {
    id: ElementId,
    open: bool,
    /// Set while the dropdown is open (the peek stays open over a menu).
    menu_open: std::rc::Rc<std::cell::Cell<bool>>,
}

impl Expandable for MoreTrigger {
    fn expanded(mut self, expanded: bool) -> Self {
        self.open = expanded;
        if expanded {
            self.menu_open.set(true);
        }
        self
    }
}

impl RenderOnce for MoreTrigger {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let (fg, fill) = (p.get("sidebar-foreground"), p.get("sidebar-accent"));
        div()
            .id(self.id)
            .flex()
            .items_center()
            .justify_center()
            .size(px(20.))
            .rounded(radius_md())
            .cursor_pointer()
            .when(self.open, |el| el.bg(fill))
            .hover(move |s| s.bg(fill))
            .child(icon("more-horizontal", 16., fg))
    }
}

/// A collapsed folder's button as a dropdown trigger.
#[derive(IntoElement)]
struct FolderTrigger(SidebarMenuButton);

impl Expandable for FolderTrigger {
    fn expanded(self, _: bool) -> Self {
        self
    }
}

impl RenderOnce for FolderTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.0
    }
}

/// Everything a row needs to build its actions.
struct RowCx {
    shell: Entity<Shell>,
    /// `navPeekOnHover` while the nav is not open (`sidebarOpen ? null :
    /// <ContextMenuCheckboxItem>`).
    peek: Option<bool>,
    /// Set by every nav menu built this frame (`[role="menu"]`).
    menu_open: std::rc::Rc<std::cell::Cell<bool>>,
}

impl RowCx {
    /// Runs `f` on the shell.
    fn act(
        &self,
        f: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let shell = self.shell.clone();
        move |window, cx| shell.update(cx, |shell, cx| f(shell, window, cx))
    }

    fn select(&self, key: &str) -> impl Fn(&mut Window, &mut App) + 'static {
        let key = key.to_string();
        self.act(move |shell, _, cx| shell.select_entry(&key, cx))
    }

    /// The dashboard / tool rows of `NavItemContextMenu` and
    /// `DashboardEntryAction` (`DropdownMenuGroup`s, with icons).
    fn entry_actions(&self, key: &str, icons: bool, cx: &App) -> Vec<MenuEntry> {
        let mut out = Vec::new();
        if dashboard_id(key).is_some() {
            let edit = key.to_string();
            let delete = key.to_string();
            let mut edit_item = Item::new(t("nav_menu.edit_dashboard", cx))
                .on_select(self.act(move |shell, _, cx| shell.edit_dashboard(&edit, cx)));
            let mut delete_item = Item::new(t("nav_menu.delete_dashboard", cx))
                .destructive()
                .on_select(
                    self.act(move |shell, window, cx| shell.delete_dashboard(&delete, window, cx)),
                );
            if icons {
                edit_item = edit_item.icon("pencil");
                delete_item = delete_item.icon("trash-2");
            }
            out.push(edit_item.into());
            out.push(delete_item.into());
        }
        if is_tool_key(key) {
            let unpin = key.to_string();
            let mut item = Item::new(t("nav_menu.custom_nav.unpin_from_nav", cx))
                .on_select(self.act(move |shell, _, cx| shell.unpin_tool(&unpin, cx)));
            if icons {
                item = item.icon("pin-off");
            }
            out.push(item.into());
        }
        out
    }

    /// `NavItemContextMenu`'s content: mark all read, New Dashboard (the
    /// list area only), the entry's dashboard / tool actions, Customize
    /// Navigation.
    fn context_entries(
        &self,
        key: Option<&str>,
        create: bool,
        has_notifications: bool,
        marking: bool,
        cx: &App,
    ) -> Vec<MenuEntry> {
        // Built only while the menu is open.
        self.menu_open.set(true);
        let mut out = Vec::new();
        if has_notifications {
            out.push(
                Item::new(t("nav_menu.mark_all_read", cx))
                    .disabled(marking)
                    .on_select(self.act(|shell, _, cx| shell.mark_all_notifications_read(cx)))
                    .into(),
            );
            out.push(MenuEntry::Separator);
        }
        if create {
            out.push(
                Item::new(t("dashboard.new_dashboard", cx))
                    .on_select(self.act(|shell, _, cx| shell.create_dashboard(cx)))
                    .into(),
            );
        }
        if let Some(key) = key {
            let actions = self.entry_actions(key, false, cx);
            if !actions.is_empty() {
                out.extend(actions);
                out.push(MenuEntry::Separator);
            }
        }
        out.push(
            Item::new(t("nav_menu.custom_nav.header", cx))
                .on_select(self.act(|shell, window, cx| shell.open_custom_nav(window, cx)))
                .into(),
        );
        if let Some(on) = self.peek {
            out.push(
                Item::new(t("nav_menu.peek_on_hover", cx))
                    .checked(on)
                    .keep_open()
                    .on_select(self.act(move |shell, _, cx| shell.set_nav_peek_on_hover(!on, cx)))
                    .into(),
            );
        }
        out
    }
}

/// What the column keeps of its width while the nav peeks.
pub(super) fn rail() -> AnyElement {
    div()
        .flex_none()
        .h_full()
        .w(px(vrcx_0_native_kit::sidebar::SIDEBAR_WIDTH_ICON))
        .into_any_element()
}

impl Shell {
    /// The nav column, or while it peeks (`useNavHoverPeek`) the full nav
    /// laid over the content, with [`rail`] in the column's place.
    pub(super) fn nav(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // Set again by the menus open in this draw.
        self.nav_peek.menu_open.set(false);
        let frost =
            crate::themes::frost_layer(crate::themes::surface::SIDEBAR, gpui::px(0.), window, cx);
        let peek_available = self.nav_peek_available(cx);
        let peeking = self.nav_peeking(cx);
        let hit_area = peek_available.then(|| self.nav_peek_hit_area(cx));
        let menu_open = self.nav_peek.menu_open.clone();
        let p = theme(cx).palette().clone();
        let s = self.session.read(cx);
        // `sidebarOpen`, and `navVisuallyOpen` (open or peeking).
        let sidebar_open = !s.nav_collapsed;
        let collapsed = s.nav_collapsed && !peeking;
        let pin_toggle = s.pref_bool("navPeekOnHover", true);
        let show_create = s.pref_bool("showNewDashboardButton", true);
        let items = s.nav.clone();
        let width = nav_width(s);
        // `notifiedKeys`: the shell's notified menus, the bell's unseen
        // notifications on Notification.
        let mut notified: HashSet<String> = s.notified_menus.iter().cloned().collect();
        if self.unseen > 0 {
            notified.insert("notification".into());
        }
        if crate::inventory::model::has_unseen_bundles() {
            notified.insert("inventory".into());
        }
        let has_notifications = !notified.is_empty();
        let marking = self.marking_all;
        let row = std::rc::Rc::new(RowCx {
            shell: cx.entity(),
            peek: (!sidebar_open).then_some(pin_toggle),
            menu_open: menu_open.clone(),
        });
        let route = self.route.clone();
        // The hold-Mod hints, shown on the expanded nav's rows.
        let hints = self.hints_visible && !collapsed;
        let positions: std::collections::HashMap<String, usize> = shortcut_entries(&items)
            .iter()
            .enumerate()
            .map(|(n, entry)| (entry.key.clone(), n + 1))
            .collect();

        // One row's context menu (`NavItemContextMenu entry`), its rows
        // built when it opens (`DeferredContextMenu`).
        let with_menu = {
            let row = row.clone();
            move |id: ElementId, key: String, child: AnyElement| {
                let row = row.clone();
                ContextMenu::deferred(id, child, move |_, cx| {
                    row.context_entries(Some(&key), false, has_notifications, marking, cx)
                })
                .width(224.)
                .into_any_element()
            }
        };
        // `DashboardEntryAction`: the hover `…` button of a dashboard or
        // tool row, laid over the row's right end.
        let with_action = {
            let row = row.clone();
            move |i: usize,
                  key: &str,
                  compact: bool,
                  button: AnyElement,
                  hint: Option<usize>,
                  cx: &App| {
                // `ShortcutKeyboardHint` takes the place of the `...` action.
                if let Some(position) = hint {
                    let top = if compact { 4. } else { 6. };
                    return with_badge(button, top, position.to_string(), cx);
                }
                if dashboard_id(key).is_none() && !is_tool_key(key) {
                    return button;
                }
                let group: SharedString = format!("nav-row-{i}-{compact}").into();
                let trigger = Tipped::new(
                    ("nav-more-tip", i),
                    MoreTrigger {
                        id: ("nav-more", i).into(),
                        open: false,
                        menu_open: row.menu_open.clone(),
                    },
                    t("accessibility.more", cx),
                );
                let menu = DropdownMenu::new(("nav-more-menu", i), trigger)
                    .entries(row.entry_actions(key, true, cx))
                    .width(192.);
                div()
                    .relative()
                    .w_full()
                    .group(group.clone())
                    .child(button)
                    .child(
                        div()
                            .absolute()
                            .top(px(if compact { 4. } else { 6. }))
                            .right(px(4.))
                            .opacity(0.)
                            .group_hover(group, |s| s.opacity(1.))
                            .child(menu),
                    )
                    .into_any_element()
            }
        };

        let mut content: Vec<AnyElement> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            match item {
                MenuItem::Entry(entry) => {
                    let hint = hints.then(|| positions.get(&entry.key).copied()).flatten();
                    // `(isDashboardEntry || isToolEntry) && 'pr-8'`, `showShortcut && 'pr-8'`.
                    let slot = has_action_slot(&entry.key, hint);
                    let button =
                        SidebarMenuButton::new(("nav", i), entry.icon.clone(), label(entry, cx))
                            .active(route.as_ref() == entry.key)
                            .notified(notified.contains(&entry.key))
                            .collapsed(collapsed)
                            .action_slot(slot)
                            .on_click(row.select(&entry.key))
                            .into_any_element();
                    let button = if collapsed {
                        button
                    } else {
                        with_action(i, &entry.key, false, button, hint, cx)
                    };
                    content.push(with_menu(("nav-menu", i).into(), entry.key.clone(), button));
                }
                MenuItem::Folder {
                    id,
                    icon,
                    title,
                    children,
                } => {
                    let owns = children.iter().any(|c| route.as_ref() == c.key);
                    let open = self.folders.get(id).copied().unwrap_or(owns);
                    let folder_notified = children.iter().any(|c| notified.contains(&c.key));
                    let button =
                        SidebarMenuButton::new(("nav-folder", i), icon.clone(), title.clone())
                            .active(owns)
                            .notified(folder_notified)
                            .collapsed(collapsed);
                    if collapsed {
                        // `CollapsedFolderDropdownEntry`: the folder's
                        // entries in a dropdown.
                        let entries: Vec<MenuEntry> = children
                            .iter()
                            .map(|child| {
                                let text = label(child, cx);
                                let actions = row.entry_actions(&child.key, true, cx);
                                let select = Item::new(text.clone())
                                    .icon(child.icon.clone())
                                    .on_select(row.select(&child.key));
                                if actions.is_empty() {
                                    return select.into();
                                }
                                let mut sub = vec![MenuEntry::from(select), MenuEntry::Separator];
                                sub.extend(actions);
                                SubMenu::new(text, sub)
                                    .icon(child.icon.clone())
                                    .width(192.)
                                    .into()
                            })
                            .collect();
                        let menu = DropdownMenu::new(("nav-folder-menu", i), FolderTrigger(button))
                            .entries(entries)
                            .width(224.);
                        let menu = div().child(menu).into_any_element();
                        // The folder's own context menu (`NavItemContextMenu`
                        // on the folder).
                        let row = row.clone();
                        content.push(
                            ContextMenu::deferred(("nav-menu", i), menu, move |_, cx| {
                                row.context_entries(None, false, has_notifications, marking, cx)
                            })
                            .width(224.)
                            .into_any_element(),
                        );
                        continue;
                    }
                    let e = row.shell.clone();
                    let folder_id = id.clone();
                    let button = button.folder(open).on_click(move |_, cx| {
                        let folder_id = folder_id.clone();
                        e.update(cx, |shell, cx| {
                            shell.folders.insert(folder_id, !open);
                            cx.notify();
                        })
                    });
                    let sub = open.then(|| {
                        let subs = children.iter().enumerate().map(|(j, child)| {
                            let ix = i * 100 + j;
                            let hint = hints.then(|| positions.get(&child.key).copied()).flatten();
                            let slot = has_action_slot(&child.key, hint);
                            let sub_button = SidebarMenuSubButton::new(
                                ("nav-sub", ix),
                                child.icon.clone(),
                                label(child, cx),
                            )
                            .active(route.as_ref() == child.key)
                            .notified(notified.contains(&child.key))
                            .action_slot(slot)
                            .on_click(row.select(&child.key))
                            .into_any_element();
                            let sub_button =
                                with_action(ix, &child.key, true, sub_button, hint, cx);
                            with_menu(("nav-sub-menu", ix).into(), child.key.clone(), sub_button)
                        });
                        sidebar_menu_sub(subs, cx)
                    });
                    let range = (hints && !open)
                        .then(|| {
                            let mut nums: Vec<usize> = children
                                .iter()
                                .filter_map(|c| positions.get(&c.key).copied())
                                .collect();
                            nums.sort_unstable();
                            let (first, last) = (nums.first().copied()?, nums.last().copied()?);
                            Some(if first == last {
                                first.to_string()
                            } else {
                                format!("{first}\u{2013}{last}")
                            })
                        })
                        .flatten();
                    let folder = sidebar_folder(button, sub);
                    let folder = match range {
                        Some(range) => with_badge(folder, 6., range, cx),
                        None => folder.into_any_element(),
                    };
                    let r = row.clone();
                    content.push(
                        ContextMenu::deferred(("nav-menu", i), folder, move |_, cx| {
                            r.context_entries(None, false, has_notifications, marking, cx)
                        })
                        .width(224.)
                        .into_any_element(),
                    );
                }
            }
        }

        let header = show_create.then(|| {
            SidebarMenuButton::new(
                "nav-new-dashboard",
                "plus",
                t("dashboard.new_dashboard", cx),
            )
            .dashed(true)
            .collapsed(collapsed)
            .on_click(row.act(|shell, _, cx| shell.create_dashboard(cx)))
            .into_any_element()
        });
        let toggle = row.shell.clone();
        let hinted = |button: AnyElement, keys: &'static str, cx: &App| -> AnyElement {
            if !hints {
                return button;
            }
            with_badge(button, 6., keys, cx)
        };
        let settings_button =
            SidebarMenuButton::new("nav-settings", "settings", t("nav_tooltip.settings", cx))
                .active(route.as_ref() == "settings")
                .collapsed(collapsed)
                .action_slot(hints)
                .on_click(row.select("settings"))
                .into_any_element();
        // A pin toggle while peeking is on (`navToggleLabelKey`).
        let toggle_icon = match (pin_toggle, sidebar_open) {
            (true, true) => "pin-off",
            (true, false) => "pin",
            (false, _) => "panel-left",
        };
        let toggle_button = SidebarMenuButton::new(
            "nav-toggle",
            toggle_icon,
            t(toggle_label_key(sidebar_open, pin_toggle), cx),
        )
        .collapsed(collapsed)
        .action_slot(hints)
        .on_click(move |_, cx| toggle.update(cx, |shell, cx| shell.toggle_nav(cx)))
        .into_any_element();
        let footer = [
            hinted(settings_button, ",", cx),
            hinted(toggle_button, "B", cx),
        ];
        let sidebar = Sidebar::new("nav")
            .width(width)
            .collapsed(collapsed)
            .header(header)
            .content(content)
            .footer(footer)
            .backdrop(frost);
        // `AppNavMenuContent`'s own context menu: the list area, with New
        // Dashboard (here it spans the whole column).
        let outer = if collapsed {
            vrcx_0_native_kit::sidebar::SIDEBAR_WIDTH_ICON
        } else {
            width
        };
        let list_row = row;
        let menu = ContextMenu::deferred("nav-list-menu", sidebar, move |_, cx| {
            list_row.context_entries(None, true, has_notifications, marking, cx)
        })
        .width(224.)
        .fill();
        if !peeking {
            let column = div()
                .relative()
                .flex_none()
                .h_full()
                .w(px(outer))
                .children(hit_area)
                .child(menu)
                .into_any_element();
            return column;
        }
        // `[data-peek='true']`: over the content (`z-20 shadow-xl`), on
        // `--vrcx-0-app-surface` over `--background`.
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .w(px(width))
            .occlude()
            .bg(p.get("background"))
            .shadow(vec![
                gpui::BoxShadow {
                    color: gpui::hsla(0., 0., 0., 0.1),
                    offset: gpui::point(px(0.), px(20.)),
                    blur_radius: px(25.),
                    spread_radius: px(-5.),
                    inset: false,
                },
                gpui::BoxShadow {
                    color: gpui::hsla(0., 0., 0., 0.1),
                    offset: gpui::point(px(0.), px(8.)),
                    blur_radius: px(10.),
                    spread_radius: px(-6.),
                    inset: false,
                },
            ])
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(p.get("vrcx-0-app-surface")),
            )
            .children(hit_area)
            .child(menu)
            .into_any_element()
    }

    /// The nav's drag edge (`data-vrcx-0-resize="nav"`): a gutter-wide strip
    /// right of the expanded sidebar.
    pub(super) fn nav_resizer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Shown while the nav is open or peeking (`navVisuallyOpen`).
        let peeking = self.nav_peeking(cx);
        let s = self.session.read(cx);
        if s.nav_collapsed && !peeking {
            *self.nav_peek.resizer_hitbox.borrow_mut() = None;
            return None;
        }
        let left = nav_width(s);
        let hit_area = self.nav_resizer_hit_area();
        let shell = cx.entity().downgrade();
        Some(
            div()
                .id("nav-resizer")
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(left))
                .w(px(vrcx_0_native_kit::theme::metric(
                    "vrcx-0-main-content-gutter",
                    GUTTER,
                )))
                .cursor_col_resize()
                .child(hit_area)
                .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                    let _ = shell.update(cx, |shell, cx| {
                        shell.nav_resizing = true;
                        cx.notify();
                    });
                    cx.stop_propagation();
                })
                .into_any_element(),
        )
    }

    /// `setNavWidthPreference`: clamped, stored when the drag ends.
    pub(super) fn set_nav_width(&mut self, width: f32, save: bool, cx: &mut Context<Self>) {
        let width = normalize_nav_width(Some(width));
        self.session.update(cx, |s, cx| {
            if s.nav_width != width {
                s.nav_width = width;
                cx.notify();
            }
            if save {
                s.set_config(vec![("navWidth", width.to_string())], cx);
            }
        });
        cx.notify();
    }

    /// "Customize Navigation" (`NAV_CUSTOMIZE`): the editor dialog.
    pub(super) fn open_custom_nav(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.clone();
        crate::dialogs::custom_nav::open(&session, window, cx);
    }

    /// `ShortcutHintPanel` for the collapsed nav: the entries with their
    /// positions, then Settings and the collapse toggle.
    pub(super) fn collapsed_hints(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.hints_visible || self.nav_peeking(cx) {
            return None;
        }
        let s = self.session.read(cx);
        if !s.nav_collapsed {
            return None;
        }
        let pin_toggle = s.pref_bool("navPeekOnHover", true);
        let entries: Vec<crate::dialogs::shortcuts::HintItem> = shortcut_entries(&s.nav)
            .iter()
            .enumerate()
            .map(|(n, entry)| crate::dialogs::shortcuts::HintItem {
                icon: entry.icon.clone(),
                label: label(entry, cx),
                keys: (n + 1).to_string().into(),
            })
            .collect();
        let utility = vec![
            crate::dialogs::shortcuts::HintItem {
                icon: "settings".into(),
                label: t("nav_tooltip.settings", cx),
                keys: ",".into(),
            },
            crate::dialogs::shortcuts::HintItem {
                icon: (if pin_toggle { "pin" } else { "panel-left-open" }).into(),
                label: t(toggle_label_key(false, pin_toggle), cx),
                keys: "B".into(),
            },
        ];
        let panel = crate::dialogs::shortcuts::hint_panel(vec![entries, utility], window, cx)?;
        Some(
            div()
                .absolute()
                .bottom(px(12.))
                .left(px(vrcx_0_native_kit::sidebar::SIDEBAR_WIDTH_ICON + 8.))
                .child(panel)
                .into_any_element(),
        )
    }

    /// `useShortcutHandler('nav-position')`: Ctrl+1..9 selects the nth entry
    /// (folders flattened) once signed in.
    pub(super) fn nav_shortcut(&mut self, position: usize, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        if !s.ready() {
            return;
        }
        let key = shortcut_entries(&s.nav)
            .get(position.wrapping_sub(1))
            .map(|entry| entry.key.clone());
        if let Some(key) = key {
            self.select_entry(&key, cx);
        }
    }

    /// `handleSelectEntry`: a tool entry triggers its tool, others change
    /// the route. A tool that is not a routed page opens its dialog or runs
    /// its action on the next render (`dialogs::tools::open_tool`).
    pub(super) fn select_entry(&mut self, key: &str, cx: &mut Context<Self>) {
        if is_tool_key(key) && !ROUTE_TOOLS.contains(&key) {
            self.pending_tool = Some(key.to_string());
            cx.notify();
            return;
        }
        self.route = key.to_string().into();
        // `removeShellMenuNotify(activeIndex)`.
        self.session.update(cx, |s, cx| {
            if s.notified_menus.iter().any(|k| k == key) {
                s.notified_menus.retain(|k| k != key);
                cx.notify();
            }
        });
        cx.notify();
    }

    fn toast_nav(&self, kind: ToastKind, title: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.toaster.update(cx, |toaster, cx| {
            toaster.show(ToastOptions::new(kind, title), cx);
        });
    }

    /// `createDashboardFromNav`: an empty dashboard, then its page.
    fn create_dashboard(&mut self, cx: &mut Context<Self>) {
        let name = t("dashboard.default_name", cx).to_string();
        let id = self.session.update(cx, |s, cx| {
            let (id, json) = nav::add_dashboard(&s.dashboards_raw, &name);
            s.set_nav_config_or(
                None,
                Some(json),
                "component.app_nav_menu.toast.failed_to_create_dashboard",
                cx,
            );
            id
        });
        self.select_entry(&format!("dashboard-{id}"), cx);
    }

    /// `editDashboard`: opens the dashboard's page in edit mode.
    fn edit_dashboard(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(id) = dashboard_id(key) {
            crate::dashboard::request_edit(id, cx);
            self.select_entry(key, cx);
        }
    }

    /// `deleteDashboardFromNav`: confirm, delete, leave its page for Feed.
    fn delete_dashboard(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if dashboard_id(key).is_none() {
            return;
        }
        let options = Confirm {
            title: t("dashboard.confirmations.delete_title", cx).to_string(),
            description: t("dashboard.confirmations.delete_description", cx).to_string(),
            destructive: true,
            ..Default::default()
        };
        let shell = cx.entity();
        let key = key.to_string();
        modal::confirm(
            options,
            move |ok, _, cx| {
                if ok {
                    shell.update(cx, |shell, cx| shell.remove_dashboard(&key, cx));
                }
            },
            window,
            cx,
        );
    }

    fn remove_dashboard(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(id) = dashboard_id(key) else {
            return;
        };
        self.session.update(cx, |s, cx| {
            let json = nav::remove_dashboard(&s.dashboards_raw, id);
            s.set_nav_config_or(
                None,
                Some(json),
                "component.app_nav_menu.toast.failed_to_delete_dashboard",
                cx,
            );
        });
        if self.route.as_ref() == key {
            self.select_entry("feed", cx);
        }
        cx.notify();
    }

    /// `unpinToolEntry`: drops the tool from the stored layout.
    fn unpin_tool(&mut self, key: &str, cx: &mut Context<Self>) {
        if !is_tool_key(key) {
            return;
        }
        let stored = self.session.read(cx).nav_layout_raw.clone();
        match nav::remove_key_from_layout(&stored, key) {
            Some(layout) => {
                self.session
                    .update(cx, |s, cx| s.set_nav_config(Some(layout), None, cx));
                let title = t("nav_menu.custom_nav.unpinned", cx);
                self.toast_nav(ToastKind::Success, title, cx);
            }
            None => {
                let title = t(
                    "component.app_nav_menu.toast.failed_to_unpin_tool_from_navigation",
                    cx,
                );
                self.toast_nav(ToastKind::Error, title, cx);
            }
        }
    }
}
