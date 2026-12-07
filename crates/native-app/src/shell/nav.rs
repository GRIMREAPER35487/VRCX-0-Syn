//! `AppNavMenu`: the nav sidebar.

use super::*;

impl Shell {
    pub(super) fn nav(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.session.read(cx);
        let collapsed = s.nav_collapsed;
        let show_create = s.pref_bool("showNewDashboardButton", true);
        let items = s.nav.clone();
        let entity = cx.entity();
        let route = self.route.clone();

        let select = |key: String| {
            let e = entity.clone();
            move |_: &mut Window, cx: &mut App| {
                let key = key.clone();
                e.update(cx, |shell, cx| {
                    shell.route = key.into();
                    cx.notify();
                })
            }
        };

        let mut content: Vec<AnyElement> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            match item {
                MenuItem::Entry(entry) => content.push(
                    SidebarMenuButton::new(("nav", i), entry.icon.clone(), label(entry, cx))
                        .active(route.as_ref() == entry.key)
                        .collapsed(collapsed)
                        .on_click(select(entry.key.clone()))
                        .into_any_element(),
                ),
                MenuItem::Folder {
                    id,
                    icon,
                    title,
                    children,
                } => {
                    let owns = children.iter().any(|c| route.as_ref() == c.key);
                    let open = self.folders.get(id).copied().unwrap_or(owns);
                    let e = entity.clone();
                    let folder_id = id.clone();
                    let button =
                        SidebarMenuButton::new(("nav-folder", i), icon.clone(), title.clone())
                            .folder(open)
                            .active(owns)
                            .collapsed(collapsed)
                            .on_click(move |_, cx| {
                                let folder_id = folder_id.clone();
                                e.update(cx, |shell, cx| {
                                    shell.folders.insert(folder_id, !open);
                                    cx.notify();
                                })
                            });
                    let sub = (open && !collapsed).then(|| {
                        let subs = children.iter().enumerate().map(|(j, child)| {
                            SidebarMenuSubButton::new(
                                ("nav-sub", i * 100 + j),
                                child.icon.clone(),
                                label(child, cx),
                            )
                            .active(route.as_ref() == child.key)
                            .on_click(select(child.key.clone()))
                            .into_any_element()
                        });
                        sidebar_menu_sub(subs, cx)
                    });
                    content.push(sidebar_folder(button, sub));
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
            .into_any_element()
        });
        let toggle = entity.clone();
        let footer = [
            SidebarMenuButton::new("nav-settings", "settings", t("nav_tooltip.settings", cx))
                .active(route.as_ref() == "settings")
                .collapsed(collapsed)
                .on_click(select("settings".into()))
                .into_any_element(),
            SidebarMenuButton::new(
                "nav-toggle",
                if collapsed {
                    "panel-left-open"
                } else {
                    "panel-left"
                },
                t(
                    if collapsed {
                        "nav_tooltip.expand_nav"
                    } else {
                        "nav_tooltip.collapse_nav"
                    },
                    cx,
                ),
            )
            .collapsed(collapsed)
            .on_click(move |_, cx| toggle.update(cx, |shell, cx| shell.toggle_nav(cx)))
            .into_any_element(),
        ];
        Sidebar::new("nav")
            .collapsed(collapsed)
            .header(header)
            .content(content)
            .footer(footer)
            .into_any_element()
    }

    // ------------------------------------------------------------ Status bar
}
